#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateRange(1,2147483647)][int] $RootProcessId,
    [Parameter(Mandatory)][string] $PhaseFile,
    [Parameter(Mandatory)][string] $OutputPath,
    [ValidateRange(1,86400)][int] $MaximumSeconds = 2700,
    [switch] $CollectGpu,
    [switch] $IncludeAllDescendants
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/Nofish.Diagnostics.psm1" -Scope Local
Start-NofishSampling @PSBoundParameters -MaximumSeconds $MaximumSeconds
