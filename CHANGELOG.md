# Changelog

All notable changes to this project are recorded here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project will use
[Semantic Versioning](https://semver.org/) once it has releases.

## [Unreleased]

### Added
- `bgr-engine::segment`: runs the person model (MediaPipe selfie multiclass, converted to ONNX)
  through ONNX Runtime (`ort` crate) with MediaPipe's exact pre/post-processing; returns the
  background or person confidence at frame size.
- Golden test `crates/bgr-engine/tests/golden.rs` with 4 MediaPipe masks from
  `reference/sample.mp4`; the Rust segmenter matches them (mean 0.33/255, p99.9 ≤ 4/255).
- `tools/convert_model.py`: `.tflite` → `.onnx` conversion, rewrites deprecated Resize modes and
  records the checksum.
- `tools/compare_model.py`: compares the ONNX model with MediaPipe and writes golden masks.
- `models/checksums.sha256` with the checksums of the `.tflite` and `.onnx` models.

### Added
- Rust workspace (`Cargo.toml`) with two crates: `bgr-engine` and `bgr-cli`.
- `bgr-engine::settings`: reads the web preview's `bg-removal-preset.json` (unknown keys ignored,
  values clamped to the slider ranges).
- `bgr-engine::matte`: processing size, grow/shrink, smoothstep threshold, Gaussian feather,
  streaming 5-frame temporal blend (timing identical to `render.py`, checked against numbers measured
  from ffmpeg), resize and keep merge.
- `bgr-engine::keep`: loads `keep_mask.png`, scales and feathers it.
- `bgr-engine::probe`: video facts through `ffprobe`.
- `bgr info VIDEO [-p preset.json]`: prints the video facts, processing size and resolved settings.
- 16 tests (unit tests plus tests on `reference/sample.mp4` and `reference/sample-keep-mask.png`).
- `tools/fetch_model.sh` and `models/README.md` for fetching the MediaPipe model with a checksum.

### Changed
- `AGENTS.md`: commits, PRs and GitHub comments must not carry co-author or AI attribution lines.

### Added
- `AGENTS.md` with the rules for working on the repository and an agent log.
- `CHANGELOG.md` (this file).
- `.gitignore` for Rust, Node, OS files, downloaded models and ffmpeg sidecars.
- Initial import of `PLAN.md`, `README.md` and the `reference/` folder (web preview, render script,
  sample clip and keep mask).
