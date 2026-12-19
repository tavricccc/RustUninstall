# Builds the app and its installer into dist\.
# -PerUser makes one that needs no administrator rights, for trying the installer script.
param([switch]$PerUser)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot

$makensis = @(
    $env:MAKENSIS
    (Get-Command makensis -ErrorAction Ignore).Source
    "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
    "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) {
    throw 'NSIS was not found. Install it from https://nsis.sourceforge.io or set MAKENSIS to makensis.exe.'
}

$manifest = Join-Path $root 'Cargo.toml'
cargo build --release -p rustuninstall-app --manifest-path $manifest
if ($LASTEXITCODE) { throw 'The build failed.' }
$metadata = cargo metadata --format-version 1 --no-deps --manifest-path $manifest | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -eq 'rustuninstall-app').version

$dist = New-Item -ItemType Directory -Force (Join-Path $root 'dist')
$suffix = $PerUser ? 'user-setup' : 'setup'
$out = Join-Path $dist "RustUninstall-$version-$suffix.exe"
$options = @(
    '/V2', '/WX', '/INPUTCHARSET', 'UTF8'
    "/DVERSION=$version"
    "/DSOURCE_EXE=$($metadata.target_directory)\release\rustuninstall-app.exe"
    "/DSOURCE_ICON=$root\crates\rustuninstall-app\assets\icon.ico"
    "/DOUT_FILE=$out"
)
if ($PerUser) { $options += '/DPER_USER' }
& $makensis @options (Join-Path $PSScriptRoot 'rustuninstall.nsi')
if ($LASTEXITCODE) { throw 'Building the installer failed.' }
Write-Output $out
