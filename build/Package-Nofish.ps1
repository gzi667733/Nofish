# Release a clean, standalone x64 binary without touching the installed copy.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$dest = Join-Path $root 'dist'
$old = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
Push-Location (Join-Path $root 'native\nofish-desktop')
try {
    $lock = [IO.File]::ReadAllText((Resolve-Path 'Cargo.lock').Path).Replace([string][char]13,'')
    $sha = [Security.Cryptography.SHA256]::Create()
    $hash = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($lock))).Replace('-','')
    $sha.Dispose()
    if ((Get-Content assets/rust-notices.txt -TotalCount 1) -notmatch $hash) {
        throw 'Update assets/rust-notices.txt for this Cargo.lock first.'
    }
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-Ctarget-feature=+crt-static --remap-path-prefix=$root=Nofish --remap-path-prefix=$env:USERPROFILE=build-user"
    cargo build --no-default-features --locked --release --target $target --features single-exe --target-dir target
    if ($LASTEXITCODE) {throw 'Build failed'}
    $source = "target\$target\release\Nofish.exe"
    $null = New-Item -ItemType Directory -Path $dest -Force
    $exe = Join-Path $dest 'Nofish.exe'
    Copy-Item -LiteralPath $source -Destination $exe
    $checksum = Get-FileHash -LiteralPath $exe -Algorithm SHA256
    Set-Content -LiteralPath (Join-Path $dest 'Nofish.exe.sha256') -Value ($checksum.Hash.ToLowerInvariant() + '  Nofish.exe') -Encoding Ascii
    $checksum
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $old
    Pop-Location
}
