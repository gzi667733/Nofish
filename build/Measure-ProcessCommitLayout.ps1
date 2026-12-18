#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int] $ProcessId,
    [Parameter(Mandatory)][string] $OutputPath
)
$ErrorActionPreference = 'Stop'
Import-Module "$PSScriptRoot/Nofish.Diagnostics.psm1" -Scope Local
Get-NofishLayout -Id $ProcessId -Output $OutputPath
