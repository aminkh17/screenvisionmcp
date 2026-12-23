$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
$DistDir = Join-Path $RootDir "dist"

Push-Location $RootDir
try {
    Write-Host "Building EagleEye Windows release binaries..."
    cargo build --release --workspace

    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    Copy-Item "target\release\eagleeye.exe" (Join-Path $DistDir "eagleeye.exe") -Force
    Copy-Item "target\release\eagleeye-mcp.exe" (Join-Path $DistDir "eagleeye-mcp.exe") -Force

    Write-Host "Done!"
    Write-Host "  Tray app:      $DistDir\eagleeye.exe"
    Write-Host "  Stdio bridge:  $DistDir\eagleeye-mcp.exe"
} finally {
    Pop-Location
}
