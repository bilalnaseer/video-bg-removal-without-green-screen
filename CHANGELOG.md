# Changelog

All notable changes to this project are recorded here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project will use
[Semantic Versioning](https://semver.org/) once it has releases.

## [Unreleased]

### Added
- README: how to install and run the app on Mac and Windows, and how to use it.
- CI builds the app on every push: a macOS `.app` (zip) and a Windows installer (`.exe`),
  downloadable from the run's Artifacts.
- `tools/build-app-windows.ps1` to build the Windows installer locally.

### Added
- **Desktop app (Tauri 2), first version** (`app/`): open a video by drag-and-drop or
  File → Open; Result / Matte / Overlay views; play, scrub, frame stepping; Person and keep
  sliders; preview backgrounds (transparent, colour, blurred, image); presets load/save/reset
  (compatible with `bg-removal-preset.json`).
- **Keep-area tools:** Brush, Box, Polygon and Lasso, in Keep or Remove mode, brush size, undo/redo,
  clear, load/save `keep_mask.png`; `keep_mask.png` and the preset next to a video load automatically.
- **Export** from the app: ProRes 4444 `.mov` with alpha + audio, whole clip or In→Out (I/O keys),
  size estimate, progress with fps and time left, Cancel, Show in Finder/Explorer.
- `bgr-engine::preview::PreviewSession`: random-access preview frames computed with the export's
  own matte code, so the preview matches the export (parity test: ≤1/255 on every checked frame).
- `tools/install-app-mac.sh`: builds the app and installs it as
  `/Applications/Background Removal.app` (double-click to start). App icon added.
- `bgr-engine::keep::save`, `Settings::to_preset_json`, `RenderOptions::keep_matte`.

### Added
- GitHub Actions CI (`.github/workflows/ci.yml`): converts the model once on Linux, then builds,
  lints and tests on **Windows and macOS** (unit, golden vs MediaPipe, end-to-end render, CLI smoke
  test) and uploads the `bgr` command-line binaries as build artifacts.
- `tools/requirements-convert.txt` with pinned converter versions; `.gitattributes`.
- CI on Windows installs an LGPL ffmpeg build from GitHub Releases (Chocolatey's feed was unreliable).
- Integration tests fail instead of skipping when `BGR_REQUIRE_MODEL` is set (used in CI).
- CI is skipped for commits that only change Markdown files.

### Added
- `bgr render VIDEO [KEEP_MASK] [-p preset] [-o out.mov] [--start s] [--duration s] [--model m]`:
  full export to ProRes 4444 `.mov` with alpha and the original audio (PCM), replacing
  `reference/render.py`. Finds `keep_mask.png` / `bg-removal-preset.json` next to the video like
  the script, shows progress, stops on Ctrl-C and deletes the partial file.
- `bgr-engine::render` (pipeline with progress callback and cancel flag, reusable by the app) and
  `bgr-engine::ffmpeg` (decode/encode commands, stderr captured for error messages).
- End-to-end tests: 1 s render with audio and a keep mask (codec, pixel format, frame count,
  audio, non-trivial alpha) and cancel-deletes-partial-file.
- `tools/compare_render.py`: frame-by-frame alpha/colour comparison of two renders.

### Fixed
- Flicker smoothing at the start of a clip: ffmpeg's `tmix` fills missing history with copies of
  the first frame, not zeros. The first two frames are no longer more transparent than the
  reference.
- Several segmenters in one process (e.g. preview + export) failed with "only one environment is
  allowed per process"; they now share one ONNX Runtime environment.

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
