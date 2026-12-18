$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$project = Join-Path $root 'native\nofish-desktop'
$release = Join-Path $project 'target\release'
$dest = Join-Path $root 'bin\Nofish'
$exe = Join-Path $dest 'Nofish.exe'
Push-Location $project
try {
    cargo build --no-default-features --release --locked --target-dir target
    if ($LASTEXITCODE) { throw 'Rust build failed.' }
} finally {
    Pop-Location
}
if (Get-Process -Name Nofish -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
    throw "Please exit Nofish before replacing $exe"
}
$fonts = Join-Path $dest 'fonts'
New-Item -Path $fonts -ItemType Directory -Force | Out-Null
foreach ($name in 'OPPO Sans 4.0.ttf','OPPO Sans 4.0 License Notice.txt') {
    Copy-Item -LiteralPath (Join-Path $release "fonts\$name") -Destination $fonts
}
Copy-Item -LiteralPath (Join-Path $release 'Nofish.exe') -Destination $exe
Write-Output $exe
