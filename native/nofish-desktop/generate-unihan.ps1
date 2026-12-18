#requires -Version 7.2
[CmdletBinding()]
param(
    [string] $ZipPath = "$([IO.Path]::GetTempPath())Nofish-Unihan-17.0.0.zip",
    [string] $OutputPath = "$PSScriptRoot/assets/unihan-mandarin-17.txt"
)
$ErrorActionPreference = 'Stop'
$source = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ZipPath)
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ($source -eq $dest) { throw '压缩包和输出文件必须分开。' }
$pin = 'f7a48b2b545acfaa77b2d607ae28747404ce02baefee16396c5d2d7a8ef34b5e'
$download = $null
$pending = "$dest.$([guid]::NewGuid()).tmp"
try {
    if (![IO.File]::Exists($source)) {
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($source))
        $download = "$source.$([guid]::NewGuid()).tmp"
        Invoke-WebRequest -Uri 'https://www.unicode.org/Public/17.0.0/ucd/Unihan.zip' -OutFile $download -TimeoutSec 120
    }
    $inputFile = $download ?? $source
    if ((Get-FileHash -LiteralPath $inputFile).Hash -ne $pin) { throw 'Unicode 17 数据校验失败，未覆盖原字表。' }
    if ($download) { [IO.File]::Move($download, $source) }

    # 逐行转换官方读音表，优先采用首个读音。去掉组合音标，保持原搜索键格式。
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
    $rows = 0
    $zip = [IO.Compression.ZipFile]::OpenRead($source)
    try {
        $readings = $zip.GetEntry('Unihan_Readings.txt')
        if (!$readings) { throw '未找到普通话读音表。' }
        $stream = [IO.StreamReader]::new($readings.Open())
        try {
            $sink = [IO.StreamWriter]::new($pending, $false, [Text.Encoding]::ASCII)
            try {
                $sink.NewLine = [string][char]10
                while (!$stream.EndOfStream) {
                    $record = $stream.ReadLine().Split([char]9)
                    if ($record.Length -ne 3 -or $record[1] -cne 'kMandarin') { continue }
                    $syllable = ($record[2] -split '\s+',2)[0].ToLowerInvariant().Normalize('FormD') -replace '\p{Mn}', ''
                    if ($syllable -cnotmatch '^[a-z]+$') { throw "读音异常 $($record[0])" }
                    $sink.WriteLine('{0}{1}{2}', $record[0], [char]9, $syllable)
                    $rows++
                }
            } finally { $sink.Dispose() }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    if ($rows -ne 44348) { throw "Unicode 17 字表条数异常，得到 $rows 条。" }
    [IO.File]::Move($pending, $dest, $true)
    Get-FileHash -LiteralPath $dest
} finally {
    if ($download) { [IO.File]::Delete($download) }
    [IO.File]::Delete($pending)
}
