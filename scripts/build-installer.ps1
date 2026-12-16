# Run after scripts/prepare-ort.ps1 and the bundled release build.
[CmdletBinding()]
param(
    [switch] $FetchCompiler,
    [string] $BinaryDir = "$PSScriptRoot/../target/release"
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$bin = (Resolve-Path -LiteralPath $BinaryDir).Path
if (!$env:VIRO_ORT_DIR) { throw 'Run . ./scripts/prepare-ort.ps1 before building the release binaries.' }
$ort = (Resolve-Path -LiteralPath $env:VIRO_ORT_DIR).Path
$output = (New-Item -ItemType Directory -Force -Path "$root/target/installer").FullName
$manifest = Get-Content -LiteralPath "$root/Cargo.toml" -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([0-9A-Za-z.+-]+)"') { throw 'Missing package version' }
$version = $Matches[1]

if ($FetchCompiler) {
    # A fresh extraction keeps cached compiler DLLs out of the build.
    $dir = New-Item -ItemType Directory -Path "$root/target/iscc-$([guid]::NewGuid())"
    $zip = Join-Path $dir.FullName 'compiler.zip'
    $url = 'https://api.nuget.org/v3-flatcontainer/tools.innosetup/7.1.1/tools.innosetup.7.1.1.nupkg'
    curl.exe --proto '=https' --proto-redir '=https' --max-filesize 33554432 -fsSL $url -o $zip
    if ($LASTEXITCODE) { throw 'Inno Setup download failed' }
    if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne '116cc1548c861f2f9bb9aef9b3017ed834e49804b6435853a8b6ba2e8f76ba67') {
        throw 'Unexpected Inno Setup compiler archive digest'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath "$dir/compiler"
    $compiler = "$dir/compiler/tools/ISCC.exe"
} else {
    $compiler = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
    if (!$compiler) { $compiler = "${env:ProgramFiles}\Inno Setup 7\ISCC.exe" }
}
$source = Join-Path $root 'installer'
& $compiler "/DReleaseVersion=$version" "/DBinDir=$bin" "/DOrtDir=$ort" "/O$output" "$source/Viro-Wpf-Engine.iss"
if ($LASTEXITCODE) { throw 'Engine compilation failed' }
$engine = "$output\Viro-$version-Wpf-Engine.exe"
$digestFile = "$output\engine.sha256"
(Get-FileHash -LiteralPath $engine -Algorithm SHA256).Hash | Set-Content -LiteralPath $digestFile -Encoding ascii
$final = "$output\Viro-Setup-x64.exe"
$net = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
$opts = @('/nologo', '/target:winexe', '/platform:x64', '/langversion:5', '/optimize+',
    "/out:$final", "/win32manifest:$source\ViroSetup.manifest", "/win32icon:$source\viro.ico",
    "/resource:$engine,ViroSetupPayload", "/resource:$digestFile,ViroSetupPayloadSha256",
    "/resource:$source\viro-mark.png,Viro.Installer.Art.Mark.png")
foreach ($r in 'PresentationCore','PresentationFramework','WindowsBase','System.Xaml','UIAutomationTypes','UIAutomationProvider','System.Web.Extensions') {
    $full = Join-Path "$net\WPF" "$r.dll"
    if (!(Test-Path -LiteralPath $full)) { $full = Join-Path $net "$r.dll" }
    $opts += "/reference:$full"
}
$assembly = Get-Content "$source/AssemblyInfo.cs.in" -Raw
$assembly.Replace('@VERSION@', $version) | Set-Content "$output\AssemblyInfo.cs" -Encoding ascii
$sources = 'Program.cs','MainWindow.cs','CinematicHero.cs','SetupBackend.cs' | ForEach-Object { Join-Path $source $_ }
& "$net/csc.exe" @opts @sources "$output\AssemblyInfo.cs"
if ($LASTEXITCODE) { throw 'Wrapper compilation failed' }
Get-FileHash -LiteralPath $final -Algorithm SHA256
