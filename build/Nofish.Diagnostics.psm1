#requires -Version 7.2
$ErrorActionPreference = 'Stop'

function Write-NofishReport($Path, $Data) {
    $file = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($file))
    $partial = "$file.$([guid]::NewGuid()).tmp"
    try {
        [IO.File]::WriteAllText($partial, (ConvertTo-Json -InputObject $Data -Depth 10))
        [IO.File]::Move($partial, $file, $true)
    } finally { [IO.File]::Delete($partial) }
}

function Initialize-NofishCounters {
    if (![Environment]::Is64BitProcess -or !$IsWindows) { throw '请使用 Windows x64 上的 64 位 PowerShell。' }
    if ('NofishTools.WindowsMemory' -as [type]) { return }
    # 诊断脚本按需加载只读接口，产品不引用此模块。结构尺寸按 x64 的 Windows SDK 定义。
    Add-Type -Namespace NofishTools -Name WindowsMemory -MemberDefinition @'
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool K32GetProcessMemoryInfo(
        Microsoft.Win32.SafeHandles.SafeProcessHandle handle, [Out] long[] data, uint length);

    public static long? PrivateResident(System.Diagnostics.Process process) {
        // EX2 的第 80 字节为专用工作集。旧系统没有该字段时保留空值。
        var counters = new long[12];
        counters[0] = 96;
        counters[10] = -1;
        if (!K32GetProcessMemoryInfo(process.SafeHandle, counters, 96) || counters[10] < 0)
            return null;
        return counters[10];
    }

    [StructLayout(LayoutKind.Explicit, Size = 48)]
    public struct Page {
        [FieldOffset(0)] public long Address;
        [FieldOffset(8)] public long AllocationBase;
        [FieldOffset(16)] public uint AllocationProtection;
        [FieldOffset(24)] public long Bytes;
        [FieldOffset(32)] public uint State;
        [FieldOffset(36)] public uint Protection;
        [FieldOffset(40)] public uint Type;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern UIntPtr VirtualQueryEx(
        Microsoft.Win32.SafeHandles.SafeProcessHandle handle, IntPtr start, out Page page, UIntPtr capacity);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern uint K32GetMappedFileNameW(
        Microsoft.Win32.SafeHandles.SafeProcessHandle handle, IntPtr start, System.Text.StringBuilder path, uint length);

    public static System.Collections.Generic.IEnumerable<object> Committed(System.Diagnostics.Process process) {
        var handle = process.SafeHandle;
        var paths = new System.Collections.Generic.Dictionary<long,string>();
        long cursor = 0;
        while (true) {
            Page page;
            if (VirtualQueryEx(handle, new IntPtr(cursor), out page, (UIntPtr)48) == UIntPtr.Zero) {
                int error = Marshal.GetLastWin32Error();
                if (cursor != 0 && error == 87) yield break;
                throw new System.ComponentModel.Win32Exception(error);
            }
            long next = checked(page.Address + page.Bytes);
            if (next <= cursor) throw new InvalidOperationException("内存区域范围无效");
            cursor = next;
            if (page.State != 0x1000) continue;
            string file = "";
            if (page.Type != 0x20000 && !paths.TryGetValue(page.AllocationBase, out file)) {
                var name = new System.Text.StringBuilder(32768);
                file = K32GetMappedFileNameW(handle, new IntPtr(page.Address), name, (uint)name.Capacity) == 0
                    ? "" : name.ToString();
                paths[page.AllocationBase] = file;
            }
            yield return new { page.Address, page.AllocationBase, page.Bytes, page.Type,
                               page.Protection, page.AllocationProtection, MappedFile = file };
        }
    }
'@
}

function Get-NofishLayout([int]$Id, $Output) {
    Initialize-NofishCounters
    $target = Get-Process -Id $Id
    try {
        $identity = @{
            id = $Id
            startTime = $target.StartTime
            path = $target.Path
            privateBytes = $target.PrivateMemorySize64
            workingBytes = $target.WorkingSet64
        }
        $blocks = @([NofishTools.WindowsMemory]::Committed($target))
        if ($target.HasExited) { throw '采集期间进程已退出。' }
        $classes = @{ 131072 = 'MEM_PRIVATE'; 262144 = 'MEM_MAPPED'; 16777216 = 'MEM_IMAGE' }
        $totals = foreach ($set in ($blocks | Group-Object -Property Type)) {
            [pscustomobject]@{
                type = $classes[[int]$set.Name] ?? $set.Name
                regions = $set.Count
                committedRegionBytes = ($set.Group | Measure-Object -Property Bytes -Sum).Sum
            }
        }
        Write-NofishReport $Output @{
            recordedUtc = [datetime]::UtcNow.ToString('o')
            identity = $identity
            committedByRegionType = @($totals)
            regions = $blocks
            forcedGc = $false
            memoryMutated = $false
            limitation = '统计已提交的虚拟地址区域。映射文件可能共享，不能作为物理内存占用相加。'
        }
        $totals
    } finally { $target.Dispose() }
}

function Get-NofishStage([string]$File) {
    if (!(Test-Path -LiteralPath $File -PathType Leaf)) { return 'starting' }
    try {
        $value = (Get-Content -LiteralPath $File -Raw -Encoding utf8).Trim()
        if ($value.StartsWith('{')) { return ($value | ConvertFrom-Json).phase }
        return $value
    } catch { return $null }
}

function Update-NofishTree($Root, $Pool, $All) {
    # 快照按父进程分组。已发现的子进程持有原始进程句柄，避免编号复用导致误计。
    $children = @{}
    foreach ($p in (Get-CimInstance -ClassName Win32_Process -Property ProcessId,ParentProcessId,Name)) {
        $parent = [int]$p.ParentProcessId
        if (!$children.ContainsKey($parent)) { $children[$parent] = [Collections.Generic.List[object]]::new() }
        $children[$parent].Add($p)
    }
    $queue = [Collections.Generic.Queue[int]]::new()
    foreach ($number in @($Pool.Keys)) {
        if ($Pool[$number].Process.HasExited) {
            $Pool[$number].Process.Dispose()
            $Pool.Remove($number)
        } else { $queue.Enqueue($number) }
    }
    while ($queue.Count) {
        $number = $queue.Dequeue()
        foreach ($child in $children[$number]) {
            $key = [int]$child.ProcessId
            if ($Pool.ContainsKey($key) -or (!$All -and $child.Name -ine "$($Root.ProcessName).exe")) { continue }
            $candidate = $null
            try {
                $candidate = Get-Process -Id $key
                if (!$All -and $candidate.Path -ine $Root.Path) { continue }
                if ($candidate.StartTime -lt $Pool[$number].Process.StartTime) { continue }
                $null = $candidate.SafeHandle
                $Pool[$key] = @{ Process=$candidate; Parent=$number; LastCpu=$null }
                $queue.Enqueue($key)
            } catch [Microsoft.PowerShell.Commands.ProcessCommandException] {
                continue
            } catch [System.ComponentModel.Win32Exception] {
                continue
            } catch [System.InvalidOperationException] {
                continue
            } finally {
                if ($candidate -and !$Pool.ContainsKey($key)) { $candidate.Dispose() }
            }
        }
    }
}

function Get-NofishGpu($Ids) {
    $data = @{ gpuEngines=$null; gpuDedicatedBytes=$null; gpuSharedBytes=$null; gpuCommittedBytes=$null; gpuMemory=$null }
    # 小进程组优先让系统筛选，避免把所有进程的每一条引擎记录都传入脚本。
    $query = @{}
    if (@($Ids).Count -le 24) {
        $query.Filter = ($Ids | ForEach-Object { "Name LIKE 'pid[_]$([int]$_)[_]%' " }) -join ' OR '
    }
    $filter = { $_.Name -match '^pid_([0-9]+)_' -and [int]$Matches[1] -in $Ids }
    try {
        $data.gpuEngines = @(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine @query -Property Name,UtilizationPercentage |
            Where-Object $filter | Select-Object Name,UtilizationPercentage)
    } catch { Write-Verbose $_ }
    try {
        $values = @(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory @query -Property Name,DedicatedUsage,SharedUsage,TotalCommitted |
            Where-Object $filter | Select-Object Name,DedicatedUsage,SharedUsage,TotalCommitted)
        $data.gpuMemory = $values
        if ($values.Count) {
            $data.gpuDedicatedBytes = ($values | Measure-Object -Property DedicatedUsage -Sum).Sum
            $data.gpuSharedBytes = ($values | Measure-Object -Property SharedUsage -Sum).Sum
            $data.gpuCommittedBytes = ($values | Measure-Object -Property TotalCommitted -Sum).Sum
        }
    } catch { Write-Verbose $_ }
    return $data
}

function Start-NofishSampling {
    param([int]$RootProcessId, [string]$PhaseFile, [string]$OutputPath, [int]$MaximumSeconds,
          [switch]$CollectGpu, [switch]$IncludeAllDescendants, [string]$Phase)
    Initialize-NofishCounters
    $fast = ![string]::IsNullOrEmpty($Phase)
    $period = if ($fast) { 50 } else { 1000 }
    $timeline = [Collections.Generic.List[object]]::new()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $refresh = 0
    $last = $null
    $report = [ordered]@{
        rootProcessId = $RootProcessId
        logicalProcessors = [Environment]::ProcessorCount
        intervalTargetSeconds = $period / 1000
        intervalTargetMilliseconds = $period
        phase = $Phase
        includeAllDescendants = [bool]$IncludeAllDescendants
        gpuRequested = [bool]$CollectGpu
        maximumObservedGapSeconds = 0.0
        unavailable = $false
        source = 'Windows 进程计数器与专用工作集'
        limitation = '采样峰值不代表瞬时峰值。缺失的计数器返回空值。'
        samples = $timeline
    }
    $root = Get-Process -Id $RootProcessId
    $pool = @{}
    try {
        $null = $root.SafeHandle
        $report.fileVersion = $root.MainModule.FileVersionInfo.FileVersion
        $pool[$RootProcessId] = @{ Process=$root; Parent=$root.Parent.Id; LastCpu=$null }
        # 首次初始化 GPU 提供程序可能耗时数秒，丢弃预热值，单独记录耗时。
        if ($CollectGpu) {
            $null = Get-NofishGpu @($RootProcessId)
            $report.gpuWarmupSeconds = $clock.Elapsed.TotalSeconds
            $clock.Restart()
        }
        while (!$root.HasExited -and $clock.Elapsed.TotalSeconds -lt $MaximumSeconds) {
            $due = $clock.ElapsedMilliseconds + $period
            $label = Get-NofishStage $PhaseFile
            if ($fast -and $label -ne $Phase) {
                if ($timeline.Count -and $null -ne $label) { break }
                Start-Sleep -Milliseconds 50
                continue
            }
            if ($clock.ElapsedMilliseconds -ge $refresh) {
                Update-NofishTree $root $pool $IncludeAllDescendants
                if (!$pool.ContainsKey($RootProcessId)) { break }
                $refresh = if ($fast) { $clock.ElapsedMilliseconds + 2000 } else { 0 }
            }
            $at = $clock.Elapsed.TotalSeconds
            $delta = 0.0
            $resident = 0L
            $commit = 0L
            $private = 0L
            $valid = $true
            $details = foreach ($entry in $pool.Values) {
                $proc = $entry.Process
                try {
                    if ($proc.HasExited) { continue }
                    $proc.Refresh()
                    $working = $proc.WorkingSet64
                    $bytes = $proc.PrivateMemorySize64
                    $local = [NofishTools.WindowsMemory]::PrivateResident($proc)
                    $cpu = $proc.TotalProcessorTime.TotalSeconds
                    if ($null -ne $entry.LastCpu) { $delta += $cpu - $entry.LastCpu }
                    $entry.LastCpu = $cpu
                    $resident += $working
                    $commit += $bytes
                    if ($null -eq $local) { $valid = $false } else { $private += $local }
                    [pscustomobject]@{
                        processId=$proc.Id; name="$($proc.ProcessName).exe"; parentId=$entry.Parent
                        privateCommitBytes=$bytes; workingBytes=$working; privateWorkingBytes=$local
                    }
                } catch {
                    if (!$proc.HasExited) { throw }
                }
            }
            if (!$details) { break }
            $row = @{
                timestamp = [DateTimeOffset]::Now.ToString('o')
                elapsedSeconds = $at
                phase = $label
                processCount = @($details).Count
                privateWorkingComplete = $valid
                workingBytes = $resident
                privateCommitBytes = $commit
                privateWorkingBytes = if ($valid) { $private }
                cpuPercent = $null
            }
            if (!$valid) { $report.unavailable = $true }
            if ($null -ne $last -and $at -gt $last) {
                $report.maximumObservedGapSeconds = [Math]::Max($at - $last, $report.maximumObservedGapSeconds)
                $row.cpuPercent = 100 * $delta / ($at - $last) / $report.logicalProcessors
            }
            $last = $at
            if (!$fast) { $row.members = @($details) }
            if ($CollectGpu) { $row += Get-NofishGpu $details.processId }
            $timeline.Add($row)
            if (!$fast -and $timeline.Count % 10 -eq 0) { Write-NofishReport $OutputPath $report }
            $wait = $due - $clock.ElapsedMilliseconds
            if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        }
    } finally {
        foreach ($item in $pool.Values) { $item.Process.Dispose() }
        if (!$pool.ContainsKey($RootProcessId)) { $root.Dispose() }
        Write-NofishReport $OutputPath $report
    }
}

Export-ModuleMember -Function Write-NofishReport, Start-NofishSampling, Get-NofishLayout
