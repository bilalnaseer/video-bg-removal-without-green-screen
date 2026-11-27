# Background Removal Without a Green Screen

A planned desktop app for Windows and Mac that removes the background from a talking-head video and
keeps the person plus any objects you mark, such as a laptop or a mic. It exports a transparent video
for Camtasia. You won't need to install Python or use the terminal.

- **The plan:** [PLAN.md](PLAN.md) covers features, architecture (Rust + Tauri), milestones, risks and open questions.
- **The working reference:** `reference/`
  - `web-preview.html`: the web preview with the keep-area tools and settings
  - `render.py`: the working render pipeline (ProRes 4444 with alpha)
  - `sample.mp4`, `sample-keep-mask.png`: the test clip and its keep mask

Status: M1 in progress. `bgr render` (Rust command line) already produces the same transparent
ProRes 4444 `.mov` as `reference/render.py`. The desktop app is not built yet. See
[CHANGELOG.md](CHANGELOG.md).

## Try the command line (developers)

```bash
tools/fetch_model.sh                                   # person model (.tflite)
python tools/convert_model.py                          # → models/selfie_multiclass.onnx (see models/README.md)
cargo run --release -p bgr-cli -- render reference/sample.mp4 reference/sample-keep-mask.png
```

Needs Rust and ffmpeg on PATH.
