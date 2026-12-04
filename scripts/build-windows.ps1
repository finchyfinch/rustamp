# Build RustAmp for Windows and stage a portable folder + zip.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Target i686-pc-windows-msvc
#
# There is nothing to install: the result is a single .exe plus an assets
# folder. Audio goes through WASAPI and the UI through GDI, both part of
# Windows, so there are no redistributables to ship.

param(
    [string]$Target = "",
    [string]$OutDir = "dist",
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found. Install Rust from https://rustup.rs and re-run."
}

$targetArgs = @()
if ($Target) {
    $targetArgs = @("--target", $Target)
    Write-Host "Ensuring target $Target is installed..."
    rustup target add $Target | Out-Null
}

if (-not $SkipTests) {
    Write-Host "== Running tests =="
    cargo test --workspace @targetArgs
    if ($LASTEXITCODE -ne 0) { throw "tests failed" }
}

Write-Host "== Building release =="
cargo build --release -p rustamp @targetArgs
if ($LASTEXITCODE -ne 0) { throw "build failed" }

$binDir = if ($Target) { "target\$Target\release" } else { "target\release" }
$exe = Join-Path $binDir "rustamp.exe"
if (-not (Test-Path $exe)) { throw "expected $exe to exist" }

$stage = Join-Path $OutDir "RustAmp-windows"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $stage | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage "skins") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $stage "soundfont") | Out-Null

Copy-Item $exe $stage
Copy-Item "README.md" $stage -ErrorAction SilentlyContinue
Copy-Item "LICENSE" $stage -ErrorAction SilentlyContinue
# The default skin is compiled into the binary; these are extras to choose
# from in Options -> Skins.
Get-ChildItem "assets\skins\*.wsz" -ErrorAction SilentlyContinue |
    Copy-Item -Destination (Join-Path $stage "skins")
# Who made each skin, and on what terms.
Copy-Item "assets\skins\README.md" (Join-Path $stage "skins") -ErrorAction SilentlyContinue
# The General MIDI SoundFont, so .mid files play without any setup. It is
# GPL-licensed data shipped alongside the program, not linked into it.
Get-ChildItem "assets\soundfont\*" -ErrorAction SilentlyContinue |
    Copy-Item -Destination (Join-Path $stage "soundfont")
# The tag editor's font is compiled into the exe; its licence (OFL) has to
# travel with it.
Copy-Item "assets\fonts\LICENSE" (Join-Path $stage "LICENSE-LiberationSans.txt") -ErrorAction SilentlyContinue

$zip = Join-Path $OutDir "RustAmp-windows.zip"
Remove-Item -Force $zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage\*" -DestinationPath $zip

$size = [math]::Round((Get-Item $exe).Length / 1MB, 1)
Write-Host ""
Write-Host "Built rustamp.exe ($size MB)"
Write-Host "  folder: $stage"
Write-Host "  zip:    $zip"
Write-Host ""
Write-Host "Run it with: $stage\rustamp.exe"
