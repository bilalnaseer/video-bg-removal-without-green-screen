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

### 2026-11-27 — Removed co-author trailer
- Rewrote the initial commit to drop its `Co-Authored-By` trailer and force-pushed `main`
  (new SHA `0ab016d`). Added rule 6: no co-author or AI attribution in commits, PRs or comments.

### 2026-11-27 — Repository setup
- Created `AGENTS.md`, `CHANGELOG.md`, `.gitignore`; initialised git and created the private GitHub
  repository `video-bg-removal-without-green-screen`.
- Status of the plan: M0 not started yet at the time of this entry.
