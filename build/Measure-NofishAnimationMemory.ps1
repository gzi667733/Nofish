#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int] $RootProcessId,
    [Parameter(Mandatory)][string] $PhaseFile,
    [Parameter(Mandatory)][string] $OutputPath,
    [ValidateNotNullOrEmpty()][string] $Phase = 'rapid-interaction',
    [ValidateRange(1,86400)][int] $MaximumSeconds = 900
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/Nofish.Diagnostics.psm1" -Scope Local
Start-NofishSampling @PSBoundParameters -Phase $Phase -MaximumSeconds $MaximumSeconds -IncludeAllDescendants
