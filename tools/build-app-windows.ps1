# Build the desktop app on Windows and produce an installer (.exe).
# Needs: Rust (rustup, MSVC toolchain), Node.js 20+, the ONNX model in models\, ffmpeg on PATH.
# Run from PowerShell:  powershell -ExecutionPolicy Bypass -File tools\build-app-windows.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not (Test-Path "models\selfie_multiclass.onnx")) {
  Write-Error "Model missing: models\selfie_multiclass.onnx. Download the 'onnx-model' artifact from the latest CI run on GitHub (Actions tab) and put the file in the models folder."
}
foreach ($tool in "cargo", "npm") {
  if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Write-Error "$tool not found. Install Rust (https://rustup.rs) and Node.js (winget install OpenJS.NodeJS.LTS), then open a new PowerShell window." }
}
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
  Write-Warning "ffmpeg not found. The app needs it to read and write video: winget install Gyan.FFmpeg"
}

Push-Location app
npm install
npx tauri build --bundles nsis
Pop-Location

$installer = Get-ChildItem "target\release\bundle\nsis\*.exe" | Select-Object -First 1
Write-Host "Installer: $($installer.FullName)"
Write-Host "Double-click it to install Background Removal."
