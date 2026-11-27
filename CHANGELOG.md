# Changelog

All notable changes to this project are recorded here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project will use
[Semantic Versioning](https://semver.org/) once it has releases.

## [Unreleased]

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
