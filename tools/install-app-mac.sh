#!/usr/bin/env bash
# Build the desktop app (release) and install it as /Applications/Background Removal.app.
# Needs Rust, Node and the ONNX model (tools/fetch_model.sh + tools/convert_model.py).
# Until ffmpeg ships inside the app (M5), it uses the Homebrew ffmpeg.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
[ -f models/selfie_multiclass.onnx ] || { echo "Model missing: run tools/fetch_model.sh and tools/convert_model.py"; exit 1; }
command -v ffmpeg >/dev/null || [ -x /opt/homebrew/bin/ffmpeg ] || echo "Warning: ffmpeg not found; install it with: brew install ffmpeg"
(cd app && npm install --silent && npm run tauri build -- --bundles app)
APP="target/release/bundle/macos/Background Removal.app"
pkill -f "Background Removal.app/Contents/MacOS/bgr-app" 2>/dev/null || true
rm -rf "/Applications/Background Removal.app"
ditto "$APP" "/Applications/Background Removal.app"
echo "Installed /Applications/Background Removal.app"
