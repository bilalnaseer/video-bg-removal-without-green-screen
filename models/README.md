# Models

Model files are not committed. Fetch and convert them with:

```bash
tools/fetch_model.sh                          # downloads the .tflite, checks its SHA-256
/path/to/venv/bin/python tools/convert_model.py   # .tflite → .onnx (needs tensorflow, tf2onnx, onnx)
```

| File | Source | Licence |
|---|---|---|
| `selfie_multiclass.tflite` | MediaPipe *selfie multiclass 256×256* (float32), Google model storage | Apache-2.0 |
| `selfie_multiclass.onnx` | converted from the above by `tools/convert_model.py` (opset 17, Resize fix) | Apache-2.0 |

`checksums.sha256` holds the expected SHA-256 of each file. The ONNX checksum was produced with
tensorflow 2.21.0, tf2onnx 1.17.0 and onnx 1.23.2 (Python 3.12); other versions may give a
different file with the same outputs.

Model: input `[1,256,256,3]` float32 RGB in −1..1 (NHWC); output `[1,256,256,6]` logits for
background, hair, body-skin, face-skin, clothes, others. See `crates/bgr-engine/src/segment.rs`
for the exact pre/post-processing that matches MediaPipe.
