# Explicit distribution preparation. Cargo itself never accesses the network for ORT.
$ErrorActionPreference = 'Stop'
$base = 'onnxruntime-win-x64-1.32.0'
$archive = Join-Path $PSScriptRoot "../target/$base.zip"
$dir = Join-Path $PSScriptRoot "../target/$base"
New-Item -ItemType Directory -Force -Path $dir | Out-Null
if (!(Test-Path -LiteralPath $archive)) {
    curl.exe --proto '=https' --proto-redir '=https' --max-filesize 96945131 -fsSL "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/$base.zip" -o "$archive.partial"
    if ($LASTEXITCODE) { throw 'ONNX Runtime download failed' }
    Move-Item -LiteralPath "$archive.partial" -Destination $archive
}
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne 'aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127') {
    throw "Unexpected ORT archive digest. Review $archive and retry."
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    foreach ($name in 'lib/onnxruntime.dll', 'LICENSE', 'ThirdPartyNotices.txt') {
        $entry = $zip.GetEntry("$base/$name")
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $dir $entry.Name), $true)
    }
} finally {
    $zip.Dispose()
}
$env:VIRO_ORT_DIR = (Resolve-Path $dir).Path
