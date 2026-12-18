#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int] $RootProcessId,
    [Parameter(Mandatory)][string] $OutputDirectory,
    [ValidateRange(5,600)][int] $Seconds = 30
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/Nofish.Diagnostics.psm1" -Scope Local
$null = Get-Process -Id $RootProcessId
$folder = New-Item -ItemType Directory -Path $OutputDirectory
$marker = Join-Path $folder.FullName 'phase.txt'
$metrics = Join-Path $folder.FullName 'process-group.json'
[IO.File]::WriteAllText($marker, 'observational-baseline')
# 两份报告使用同一个时钟和进程集合，避免并行查询产生时间偏差。
Start-NofishSampling -RootProcessId $RootProcessId -PhaseFile $marker -OutputPath $metrics -MaximumSeconds $Seconds -CollectGpu
$session = Get-Content -LiteralPath $metrics -Raw | ConvertFrom-Json
$rows = foreach ($sample in $session.samples) {
    if (!$sample.gpuMemory) { continue }
    @{
        timestamp = $sample.timestamp
        elapsedSeconds = $sample.elapsedSeconds
        members = $sample.gpuMemory
        dedicatedBytes = $sample.gpuDedicatedBytes
        sharedBytes = $sample.gpuSharedBytes
        committedBytes = $sample.gpuCommittedBytes
    }
}
Write-NofishReport (Join-Path $folder.FullName 'gpu-memory.json') @{
    rootProcessId = $RootProcessId
    samples = @($rows)
    source = 'Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory'
    unavailable = @($rows).Count -eq 0
    presentedFpsMeasured = $false
    limitation = '显存与进程提交量分列，不能相加。此工具不测量实际呈现帧率。'
}
