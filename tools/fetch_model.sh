#!/usr/bin/env bash
# Fetch the MediaPipe selfie multiclass model (Apache-2.0) into models/ and verify it.
# The first run records the checksum in models/checksums.sha256; commit that file.
set -euo pipefail
cd "$(dirname "$0")/.."
URL="https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_multiclass_256x256/float32/latest/selfie_multiclass_256x256.tflite"
OUT="models/selfie_multiclass.tflite"
SUMS="models/checksums.sha256"
mkdir -p models
[ -f "$OUT" ] || curl -fL --retry 3 -o "$OUT" "$URL"
if grep -q " $OUT\$" "$SUMS" 2>/dev/null; then
  grep " $OUT\$" "$SUMS" | shasum -a 256 -c -
else
  shasum -a 256 "$OUT" >> "$SUMS"
  echo "Recorded checksum for $OUT in $SUMS"
fi
