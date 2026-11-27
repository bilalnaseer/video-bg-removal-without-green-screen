# AGENTS.md

Guidance for AI coding agents (Claude Code, Codex, etc.) and humans working on this repository.

## Project in one paragraph

A desktop app (Windows 10/11 and macOS 13+) that removes the background from a talking-head video
without a green screen, keeps the person plus any objects the user marks (laptop, mic, desk…), and
exports a transparent ProRes 4444 `.mov` for Camtasia. Built with Rust + Tauri 2. The full plan is in
[PLAN.md](PLAN.md); the working behaviour the app must match is in [`reference/`](reference/).

## Rules for every change (mandatory)

1. **Log every change in two places, in the same commit as the change:**
   - [CHANGELOG.md](CHANGELOG.md): a user-facing entry under `## [Unreleased]`, grouped by
     `Added` / `Changed` / `Fixed` / `Removed` ([Keep a Changelog](https://keepachangelog.com) style).
   - The **Agent log** at the bottom of this file: date, what was done, files touched, and anything the
     next agent must know (open problems, decisions, verification status).
2. **Keep the repository private** until the owner says otherwise. Never change its visibility.
3. **Do not commit** large binaries, build output, secrets or downloaded tools: `target/`,
   `node_modules/`, `app/src-tauri/binaries/`, model files under `models/*.onnx`/`*.tflite`
   (fetched by scripts, verified by checksum), `.env`.
4. **The matte maths must stay identical** to PLAN.md §2 and `reference/render.py`. Any change to it
   needs updated unit tests and a note in the log.
5. Respect licences (PLAN.md §11): LGPL ffmpeg only, no GPL components (e.g. Robust Video Matting).
6. **No co-author or AI attribution** in commits, PR descriptions or GitHub comments: no
   `Co-Authored-By:` trailers, no "Generated with" lines. Plain messages only.

## Repository layout (target, see PLAN.md §7)

```
Cargo.toml                 Rust workspace
crates/bgr-engine/         decode, segment, matte ops, keep merge, encode (no UI)
crates/bgr-cli/            `bgr render …` command line (replaces reference/render.py)
app/src-tauri/             Tauri shell (later milestone)
app/ui/                    TypeScript + Vite UI ported from reference/web-preview.html
models/                    model files (not committed) + checksums
tools/                     developer-only scripts (model conversion, fetching)
reference/                 the original working web preview, render script and sample clip
```

## Commands

```bash
cargo build --workspace          # build everything
cargo test --workspace           # unit + golden tests
cargo run -p bgr-cli -- --help   # the CLI
```

Requirements on a developer machine: Rust (stable, via rustup), ffmpeg + ffprobe on PATH.

## Conventions

- Rust 2021 edition, `cargo fmt` and `cargo clippy` clean.
- Matte values are `f32` in `0.0..=1.0` internally; 8-bit only at I/O boundaries.
- Pixel settings (`grow`, `feather`, `keepFeather`) are given in **source-video pixels** and scaled to
  the processing size, exactly like `reference/render.py`.
- Errors: `thiserror` in the engine, `anyhow` in binaries.

## Agent log

Newest first. One entry per change set.

### 2026-11-28 — Run instructions + app builds in CI
- `README.md` rewritten around running the app: Mac and Windows, each with "download from CI" and
  "build it yourself", ffmpeg install, the unsigned-app warnings (Gatekeeper "Open Anyway" /
  SmartScreen "Run anyway"), a usage guide with all tool shortcuts, and a developer section.
- CI: new `app` job (macOS → zipped `.app`, Windows → NSIS installer `.exe`, uploaded as artifacts
  for 14 days). The `test` job now excludes `bgr-app`, because compiling the app crate needs the built
  UI (`app/ui/dist`); the app job runs `npm run build` first, then clippy on `bgr-app`.
- `tools/build-app-windows.ps1` (builds the installer on a Windows PC). Fixed a clippy lint in
  `preview.rs` (`as_chunks`).
- Known gaps: the macOS build is Apple Silicon only (`macos-latest`); downloads from a private repo
  need repo access; no signing; Windows needs ffmpeg on PATH (winget adds it to the user PATH;
  sign out and back in first).

### 2026-11-28 — Desktop app: viewer, keep tools, export, installable .app
- Files: `app/` (Tauri 2: `src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,
  icons/,src/main.rs}`, `ui/{index.html,src/{main,viewer,keep}.ts,src/style.css}`, `package.json`,
  `vite.config.ts`, `tsconfig.json`), `crates/bgr-engine/src/preview.rs`, `tests/preview.rs`,
  `keep.rs` (save), `settings.rs` (preset writer), `render.rs` (`keep_matte`), workspace
  `Cargo.toml` (member + dev opt-levels), `tools/install-app-mac.sh`.
- **Design decision (deviates from PLAN §5.1):** the preview does NOT port the matte maths to a
  WebGL shader. `PreviewSession` runs the export's own Rust code on cached raw mattes; the shader only
  composites. So preview == export by construction (test: ≤1/255, 8-bit rounding, in random order and
  at the clip edges). Raw mattes are cached at 16 bits; 8-bit caching gave 2/255 because the
  smoothstep magnifies rounding.
- Frames go to the UI over the `bgr://` protocol (`/frame/<n>`, `http://bgr.localhost/` on Windows) as
  raw RGBA (A = final alpha). Keep mask: UI canvas at video resolution, sent to Rust as raw gray bytes
  (`set_keep_mask`, u32 w/h header) after each edit; the shader shows the unblurred mask until the
  engine's frame arrives. Export runs `render::render` on a thread with `export-progress/done/error`
  events and a cancel flag.
- macOS GUI apps don't inherit the shell PATH: `main.rs` adds `/opt/homebrew/bin` and `/usr/local/bin`
  until ffmpeg is bundled (M5). Windows has no such fallback yet: ffmpeg must be on PATH.
- Built and installed `/Applications/Background Removal.app` (53 MB, model inside, unsigned; locally
  built, so no Gatekeeper prompt on this Mac). It launches (process seen); the window was not checked
  visually (no Accessibility permission for Claude).
- **Owner tested the installed app on their Mac: "App is working well"** (keep tools + export).
  Not checked by Claude in the GUI. Not done: audio in the preview, a `.bgr` project file, batch, the app build in CI,
  signing.

### 2026-11-27 — CI on Windows + macOS
- Files: `.github/workflows/ci.yml`, `.gitattributes`, `tools/requirements-convert.txt`,
  `crates/bgr-engine/tests/common/mod.rs` (shared `root()` + `model_and_ffmpeg()`), golden/render tests.
- Jobs: `model` (ubuntu: fetch .tflite → convert with pinned tensorflow/tf2onnx; cached by the
  hash of the tools; checksum mismatch is only a warning) → `test` matrix `macos-latest`,
  `windows-latest` (fmt, clippy `-D warnings`, `cargo test --release` with `BGR_REQUIRE_MODEL=1`,
  CLI smoke render + ffprobe check, upload `bgr` binaries).
- ffmpeg in CI: Homebrew on macOS (GPL build, testing only); on Windows the **LGPL** build
  `ffmpeg-master-latest-win64-lgpl.zip` from BtbN/FFmpeg-Builds (GitHub Releases). Chocolatey was
  tried first: its feed returned 504 and `choco` still exited 0, so ffmpeg was silently missing.
  The BtbN LGPL builds are a candidate for the app's bundled sidecar.
- First run: macOS ✅ (all tests incl. golden + render, using the ONNX converted on Linux);
  Windows ❌ only because of the ffmpeg install. The ONNX converted on Linux has a different
  checksum from the Mac one (warning only); the golden test still passes with it.
- **Second run all green** (run 46050636185). Golden vs MediaPipe, mean/p99.9/max in /255:
  macOS arm64 0.31 / ≤1.8 / ≤4.5; Windows x64 0.33–0.35 / ≤5.1 / ≤8.6. So the Linux-converted
  ONNX + pyke ORT stays well inside tolerance on both. CLI smoke render (2 s, 720p): macOS runner 18 fps,
  Windows runner **5.8 fps**. CI VMs are slow, but the matte ops are single-threaded, so `rayon`
  is the next performance step.
- CI skips commits that only change `*.md` files (saves minutes).
- Cost note: the repo is private, so Actions minutes count against the account's quota (macOS
  minutes ×10, Windows ×2).

### 2026-11-27 — M0 spike (b) / M1 core: `bgr render` matches `render.py` ✅
- Files: `crates/bgr-engine/src/{ffmpeg,render}.rs`, `segment.rs` (shared ORT env), `matte.rs`
  (temporal start fix), `error.rs` (`Ffmpeg`, `Cancelled`), `crates/bgr-engine/tests/render.rs`,
  `crates/bgr-cli/src/main.rs` (+`ctrlc`), `tools/compare_render.py`.
- **Correction to the first log entry:** the "fade-in quirk" was wrong. My first measurement
  started at value 0, which hid it: `tmix` fills missing history with copies of the *first frame*.
  Re-measured with a non-zero start; `TemporalBlend` now does the same, and the test covers both cases.
- **`bgr render` vs `render.py` on `sample.mp4` + `sample-keep-mask.png`** (default settings,
  `tools/compare_render.py`): 200/200 frames; colour bit-identical; alpha mean 0.050/255 on every
  frame, p99.9 ≈ 10/255, worst pixel 61/255 (a borderline blob beside the mic stand, where the model
  is ~0.5 and the smoothstep amplifies the ORT-build difference ~4×; looks the same by eye).
  ~0.14% of pixels differ by more than 8/255.
- Speed: 200 frames of 720p in 5.0 s (**40 fps**, CPU, Apple Silicon, release build), about the same
  as render.py. No parallelism (rayon) or GPU providers yet.
- Fixed: `ort` allows one environment per process; `segment::environment()` shares it (two
  renders in parallel failed before). Covered by running the render tests in parallel.
- Verified: `cargo test --workspace --release` (26 pass, 3 runs in a row), clippy clean, CLI error
  paths (missing video/model, empty range → partial file deleted).
- Output is `yuva444p12le` when probed. That's how ffmpeg reports ProRes 4444 decoding; we encode
  from `yuva444p10le` exactly like render.py.
- Not done yet in M1: a stored golden test against render.py's output (needs the reference .mov,
  ~200 MB, so it's not committed; regenerate with `tools/compare_render.py`), CI on Windows/macOS,
  rayon for the matte ops, a progress ETA, the VFR→CFR `fps` filter (PLAN §5.3), and HDR/10-bit
  detection. Camtasia import is not checked yet (needs the owner).

### 2026-11-27 — M0 spike (a): model → ONNX → Rust, matches MediaPipe ✅
- Files: `crates/bgr-engine/src/segment.rs`, `crates/bgr-engine/tests/golden.rs`,
  `crates/bgr-engine/tests/golden/mp_background_{0000,0050,0100,0150}.png`, `tools/convert_model.py`,
  `tools/compare_model.py`, `models/checksums.sha256`, `models/README.md`, `Cargo.toml` (`ort`),
  `error.rs` (`Error::Model`).
- Model downloaded with the owner's OK (16 MB, Google's MediaPipe model storage).
- **MediaPipe's CPU recipe** (found by sweeping in `compare_model.py --sweep`): input bilinear resize
  to 256 with **top-left mapping** (`src = dst·in/out`), normalise `v/127.5−1`, softmax over 6 classes,
  channel 0 = background, output bilinear resize with **half-pixel mapping**. Python ONNX vs MediaPipe:
  mean 0.022/255, max 5.3/255 over 20 frames. Other mappings gave max 100–200/255 at edges.
- Conversion: `tflite2onnx` fails (no SUM op); `tf2onnx` works (needs tensorflow, Python 3.12 venv,
  kept outside the repo). tflite vs ONNX raw outputs: max 2.4e-5. The 3 nearest Resize nodes used the
  deprecated `tf_half_pixel_for_nn`; rewritten to `asymmetric`+`floor` (identical for 2× scale).
- **ORT build differences:** Rust's `ort` 2.0.0-rc.15 links pyke's static ONNX Runtime 1.31.0. With
  byte-identical inputs it differs from the PyPI wheel (1.31.0 and 1.32.0 alike) by mean 0.05/255,
  max 9/255 on a few borderline pixels. It's build-level numerics, not our code. So the golden test
  uses mean < 1, p99.9 < 8, max < 32 (/255). Expect larger gaps with CoreML/DirectML later.
- Verified: `cargo test --workspace --release` (20 pass, incl. golden), clippy clean.
- Python envs: `.venv/` (git-ignored, Python 3.12: mediapipe 1.2.3, onnxruntime 1.32, numpy) for
  `compare_model.py`; the tensorflow conversion venv lived in the session scratchpad. Recreate per
  the docstrings.
- Next: M0 spike (b), the ffmpeg pipe from Rust (decode → segment → matte → encode ProRes 4444), which
  is basically M1's `bgr render`. Then the golden comparison against `render.py`'s output (needs the
  `.venv` + ffmpeg).

### 2026-11-27 — Workspace + engine matte maths (PLAN §14 step 1)
- Files: `Cargo.toml`, `crates/bgr-engine/{Cargo.toml,src/{lib,error,settings,matte,keep,probe}.rs,tests/reference.rs}`,
  `crates/bgr-cli/{Cargo.toml,src/main.rs}`, `tools/fetch_model.sh`, `models/README.md`.
- Toolchain: Rust 1.100 via Homebrew `rustup` (binaries in `/opt/homebrew/opt/rustup/bin`, not on the
  default PATH; prefix commands with `export PATH=/opt/homebrew/opt/rustup/bin:$PATH`).
- Verified: `cargo test --workspace` (16 pass), `cargo clippy --workspace --all-targets -D warnings`
  clean, `bgr info reference/sample.mp4` works.
- **Temporal blend quirk, mirrored on purpose:** measured ffmpeg `tmix` keeps the full weight sum as
  the divisor when fewer than 5 frames exist, so the first two output frames fade in from 0
  (more transparent), and the last two outputs repeat output n−3. `TemporalBlend` reproduces this to
  stay identical to `render.py`. Fixing it (renormalising at the edges) is a product decision for
  the owner; it would change results vs the reference.
- Known approximations vs ffmpeg (to be bounded by the golden test in M1): true Gaussian vs `gblur`
  IIR, Catmull-Rom vs swscale bicubic, f32 throughout vs 8-bit after every filter.
- Next: M0 spike (a): run `tools/fetch_model.sh` (not run yet, needs the owner's OK to download the
  ~16 MB model), convert tflite → ONNX, run it with the `ort` crate, compare to MediaPipe.

### 2026-11-27 — Removed co-author trailer
- Rewrote the initial commit to drop its `Co-Authored-By` trailer and force-pushed `main`
  (new SHA `0ab016d`). Added rule 6: no co-author or AI attribution in commits, PRs or comments.

### 2026-11-27 — Repository setup
- Created `AGENTS.md`, `CHANGELOG.md`, `.gitignore`; initialised git and created the private GitHub
  repository `video-bg-removal-without-green-screen`.
- Status of the plan: M0 not started yet at the time of this entry.
