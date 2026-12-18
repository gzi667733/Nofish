#requires -Version 7.2
[CmdletBinding()]
param([string] $OutputPath = 'Reports/environment.json')
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/Nofish.Diagnostics.psm1" -Scope Local

# 限定采集字段，报告不含用户名、计算机名、序列号或桌面内容。
$versionKey = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SOFTWARE\Microsoft\Windows NT\CurrentVersion')
try {
    $summary = [ordered]@{
        timestamp = [DateTimeOffset]::Now.ToString('o')
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        displayVersion = $versionKey.GetValue('DisplayVersion')
        edition = $versionKey.GetValue('EditionID')
        build = $versionKey.GetValue('CurrentBuild')
        ubr = $versionKey.GetValue('UBR')
        dwmVersion = (Get-Item -LiteralPath ([IO.Path]::Combine([Environment]::SystemDirectory, 'dwmapi.dll'))).VersionInfo.FileVersion
    }
} finally { $versionKey.Dispose() }
$summary.cpu = @(Get-CimInstance -ClassName Win32_Processor -Property Name,NumberOfLogicalProcessors |
    Select-Object Name,NumberOfLogicalProcessors)
$summary.gpu = @(Get-CimInstance -ClassName Win32_VideoController -Property Name,DriverVersion,AdapterRAM |
    Select-Object Name,DriverVersion,AdapterRAM)
$summary.hypervisorPresent = (Get-CimInstance -ClassName Win32_ComputerSystem -Property HypervisorPresent).HypervisorPresent
$summary.note = '显卡清单不代表实际渲染设备。AdapterRAM 为系统报告值，可能有容量上限。'
Write-NofishReport $OutputPath $summary
