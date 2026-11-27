# Background Removal Without a Green Screen: Desktop App Plan

Status: plan, not started · Written 2026-11-27 · Platforms: Windows 10/11 and macOS 13+

## 1. Goal

A desktop app for Windows and Mac that does what the web artifact and the render kit do today, with no
Python, no terminal and no separate files to manage:

1. Drag a video into the app.
2. Mark the objects to keep (laptop, mic, desk…) with a brush, a box or a shape.
3. Adjust the edges with sliders while watching a live preview.
4. Click **Export** and get a transparent video for Camtasia (ProRes 4444 `.mov`) next to the original.

Everything (the person model, ffmpeg and the matte maths) ships inside the installer.

## 2. What exists today (the reference)

These files are copied into `reference/`. They are the behaviour the app must match.

| File | What it proves |
|---|---|
| `reference/web-preview.html` | The full UI: viewer, Result/Matte/Overlay views, brush/box/shape keep tools, sliders, presets, WebGL shaders for the matte maths |
| `reference/render.py` | The export pipeline: decode, run the person model, shape the matte, merge it with the keep mask, encode ProRes 4444 with audio. Tested and working. |
| `reference/sample.mp4` + `sample-keep-mask.png` | Test clip and its keep mask, used for the golden tests |

How the effect works (this must stay identical):

```
person = 1 − background confidence          (MediaPipe selfie multiclass model)
person = grow/shrink(person, grow px)       (morphological max/min)
person = smoothstep(thr − soft, thr + soft, person)
person = blur(person, feather px)
person = temporal blend(person, neighbours, smoothing)
alpha  = max(person, blur(keep_mask, keep feather px))
output = video + alpha  →  ProRes 4444 .mov (+ original audio)
```

## 3. Feature list

### Must have (parity with the artifact and the render kit)
- Open a video by dragging it onto the window or through File → Open (MP4, MOV, MKV; H.264, HEVC, ProRes).
- Viewer with **Result / Matte / Overlay** views, play/pause, a scrub bar, frame stepping and a time readout.
- **Person settings:** threshold, edge softness, grow/shrink (px), edge blur (px), flicker smoothing.
- **Keep areas:** Brush, Box and Shape tools, each in Keep or Remove mode; brush size; undo/redo; clear; show/hide the keep overlay; keep edge blur.
- Import/export the keep mask as PNG (compatible with today's `keep_mask.png`).
- **Preview background:** transparent (checkerboard), colour, blurred or image.
- **Presets:** save, load and reset, compatible with today's `bg-removal-preset.json`.
- Save a still frame as PNG.
- **Export:** ProRes 4444 `.mov` with transparency and the original audio, saved next to the video by default.

### New in the app (replaces the terminal steps)
- **Trim, In/Out points:** set them on the timeline instead of typing `--start` and `--duration`.
- **Export dialog:** format, destination, range, and quality model.
- **Progress:** progress bar, frames per second and time remaining, with Cancel; a notification when it finishes.
- **Project file (`.bgr`):** saves the video path, settings, keep mask and In/Out points, so work can be reopened.
- **Batch queue:** several videos from the same camera setup share one mask and preset and export one after another.
- **Recent projects** on the start screen.
- **Extra export formats:** WebM VP9 with alpha; PNG sequence; flattened MP4 (H.264) with the chosen colour, blur or image background, for tools without alpha support.
- **Keyboard shortcuts:** Space (play), B/X/S (tools), K/R (keep/remove), `[` `]` (brush size), I/O (in/out), Cmd/Ctrl+Z / Shift+Z (undo/redo).
- **Updates:** the app checks for new versions on start (Tauri updater).

### Later (phase 2)
- **Edge refinement with a guided filter**, which uses the frame's colours to sharpen hair and shirt edges. This gives the biggest quality gain for the least work.
- **"High quality" model option:** MODNet (Apache-2.0) or a BiRefNet-lite for slower but finer mattes.
- **Click-to-select keep areas:** click the laptop and an object segmenter suggests its outline.
- **Moving keep areas:** keyframed or tracked masks for objects that move.
- **GPU matte maths in Rust (wgpu)** for faster 4K export.

## 4. Technology choices

| Layer | Choice | Why |
|---|---|---|
| App shell | **Tauri 2** (Rust) | Small native app with the system web view (WebView2 on Windows, WKWebView on Mac); Rust backend as requested; built-in bundler, signing and updater |
| UI | TypeScript + Vite, no framework (or Svelte if the UI grows) | The artifact's UI and WebGL shaders can be ported almost as-is |
| Person model | MediaPipe *selfie multiclass 256×256* converted to **ONNX** | Same model the preview and the render kit use today, so results stay the same; Apache-2.0 |
| Model runtime | **`ort` crate** (ONNX Runtime) | Mature Rust bindings; GPU through **CoreML** on Mac and **DirectML** on Windows, CPU fallback everywhere |
| Decode / encode | **ffmpeg**, bundled as a sidecar program (LGPL build) and driven from Rust | Reads every camera format; has the ProRes 4444 encoder Camtasia needs; avoids complex linking |
| Matte maths | Rust (`rayon`, SIMD-friendly loops); same formulas as the WebGL shader | One implementation is the source of truth for export; the shader mirrors it for the live preview |
| Images / IO | `image`, `serde`/`serde_json`, `tokio`, `anyhow`/`thiserror`, `tracing` | Standard, well supported |
| Packaging | Tauri bundler: Windows **NSIS .exe** (+ MSI), macOS **.dmg** (universal: Apple Silicon + Intel) | One command per platform; CI builds both |
| CI | GitHub Actions matrix: `windows-latest`, `macos-latest` | Builds, tests and signs both installers on every tag |

**Why not do everything in the web view (WASM MediaPipe, like the artifact)?** It would work for the
preview, but long 1080p/4K exports need native decoding, a native model with GPU acceleration, and
writing multi-GB files, all of which belong in Rust. Running the same model in Rust for both preview and
export also guarantees what you see is what you export.

## 5. Architecture

```
┌──────────────────────── Tauri app ─────────────────────────┐
│  UI (TypeScript, WebGL2)                                    │
│   viewer · timeline · keep tools · sliders · export dialog  │
│        ▲ frames + raw mattes (binary)      │ commands, JSON │
│        │                                   ▼                │
│  Rust core (src-tauri)                                      │
│   project · preview server · export jobs · settings         │
│        │                                                    │
│  bgr-engine crate (shared with a CLI)                       │
│   decode ─► segment (ort) ─► matte ops ─► merge keep ─► encode
│     │                                                 │     │
│   ffmpeg sidecar (read frames)          ffmpeg sidecar (ProRes 4444 + audio)
└─────────────────────────────────────────────────────────────┘
```

### 5.1 Preview path (live sliders)
1. Rust decodes the current frame at preview size (≤1280 px wide) and runs the model once per frame.
2. It sends the **RGBA frame** and the **raw person confidence** (8-bit) to the UI through a Tauri custom protocol (`bgr://frame/<n>`), as binary rather than JSON.
3. The UI's WebGL shader applies threshold, grow, feather, keep union and background. **Moving a slider re-runs only the shader**, so it is instant and the model is not re-run.
4. Raw mattes are cached per frame (LRU, ~500 MB cap) so scrubbing back and forth is instant.
5. Playback: Rust streams frames ahead into a ring buffer; flicker smoothing in the preview uses the cached neighbours.
6. Audio in the preview: the original track is played in the UI from a temporary WAV, kept in sync with the video clock.

### 5.2 Export path
1. `ffmpeg -ss in -t dur -i video -vf fps=…,scale=… -f rawvideo rgb24 -` → Rust.
2. Rust runs the model on each frame, applies the matte ops (grow → threshold → feather → centred 5-tap temporal blend), takes the max with the feathered keep mask, and upscales to full resolution.
3. Rust → `ffmpeg -i video (colour + audio) -f rawvideo gray -i - … alphamerge → prores_ks 4444 yuva444p10le, pcm_s16le` → `.mov`.
4. The job runs on a worker thread with progress events (`export://progress`) and can be cancelled; partial files are deleted on cancel.

### 5.3 Matching preview and export
- The matte maths lives in `bgr-engine::matte`, with unit tests. The WebGL shader is a port of the same functions, checked by a parity test: render the same frame both ways and compare them (mean difference < 1/255, max < 8/255).
- **Variable frame rate:** phone videos often have a variable frame rate. They are converted to a constant rate at import (`fps` filter), so the preview and the export see the same frames.
- **Colour range:** full-range camera files (`yuvj420p`, like `MVI_2035.MP4`) keep their range end to end.

### 5.4 Project file `.bgr` (JSON, plus the mask PNG embedded as base64)
```json
{
  "version": 1,
  "video": "C:/Videos/MVI_2035.MP4",
  "range": { "in": 28.133, "out": 69.533 },
  "settings": { "threshold": 0.5, "softness": 0.12, "grow": 0, "feather": 2,
                "smoothing": 0.4, "keepFeather": 1 },
  "preview": { "background": "transparent", "colour": "#1f6feb", "blur": 18 },
  "keepMask": "data:image/png;base64,…",
  "export": { "format": "prores4444", "folder": null }
}
```
Today's `bg-removal-preset.json` and `keep_mask.png` can be imported directly.

## 6. Screens

1. **Start:** a large drop zone ("Drop a video here"), Open video, Open project, and recent projects.
2. **Editor** (the artifact's layout):
   - **Left (large):** viewer with view toggle (Result/Matte/Overlay), tool bar (Pointer, Brush, Box, Shape, Keep/Remove, Size, Undo, Redo, Clear), and a timeline below with In/Out handles.
   - **Right panel:** Person · Keep areas · Preview background · Preset, matching the artifact.
   - **Top bar:** project name, Save, and **Export** as the main button.
3. **Export dialog:** format (ProRes 4444 is the default), range (whole clip or In–Out), destination, then **Export**. Each running export gets a progress card: progress bar, fps, time remaining, Cancel, and "Show in Finder/Explorer" when done.
4. **Batch:** a queue list where you add videos, apply the current mask and preset to all of them, and export them all.

## 7. Repository layout

```
video-background-removal-without-green-screen/
├─ PLAN.md · README.md · LICENSE · THIRD_PARTY_LICENSES.md
├─ Cargo.toml                    # workspace
├─ crates/
│  ├─ bgr-engine/                # decode, segment, matte ops, keep merge, encode (no UI)
│  │  ├─ src/{decode,segment,matte,keep,encode,project}.rs
│  │  └─ tests/golden.rs         # sample.mp4 + mask → expected mattes
│  └─ bgr-cli/                   # `bgr render video.mp4 --mask … --preset …` (replaces render.py)
├─ app/
│  ├─ src-tauri/                 # Tauri commands, preview protocol, export jobs, updater
│  │  └─ binaries/               # ffmpeg-<target-triple> sidecars (fetched in CI, not committed)
│  └─ ui/                        # TypeScript + Vite, ported from reference/web-preview.html
├─ models/selfie_multiclass.onnx # converted + checksum; conversion script in tools/
├─ tools/convert_model.py        # one-off tflite → ONNX (developer machine only)
└─ reference/                    # today's working artifact + render script + sample
```

## 8. Milestones

Estimates assume one developer working with Claude Code; they are rough and will be revised after M0.

| # | Milestone | Result | Est. |
|---|---|---|---|
| M0 | **Spikes** | (a) Convert the model to ONNX and confirm the mattes match MediaPipe within tolerance on `sample.mp4`; (b) ffmpeg sidecar piping on Windows + Mac; (c) send 1280×720 frames to the web view at 25 fps on Windows (WebView2) | 3–5 days |
| M1 | **Engine + CLI** | `bgr-cli` produces the same `.mov` as `render.py` (golden test); runs on both OSes in CI | 1–1.5 weeks |
| M2 | **App shell + viewer** | Drag-and-drop open, decode, play/scrub, Result/Matte/Overlay, sliders driving the shader | 1.5–2 weeks |
| M3 | **Keep tools + projects** | Brush/Box/Shape, undo/redo, mask import/export, presets, `.bgr` save/open, recent projects | 1 week |
| M4 | **Export** | Export dialog, In/Out, progress/cancel, ProRes + WebM + PNG + flattened MP4, notifications | 1 week |
| M5 | **Packaging** | Signed Windows installer, signed and notarized Mac `.dmg`, auto-update, CI release on tag | 1 week |
| M6 | **Team beta** | Installed on team machines; Camtasia import checked on both OSes; fixes | 1 week |

**Done means:** a teammate on Windows and one on Mac each install from a single file, drop
`MVI_2035.MP4`, brush the laptop and mic, export, and drop the `.mov` into Camtasia with transparency
working, without opening a terminal.

## 9. Testing

- **Unit:** each matte op (grow, smoothstep, feather, temporal, keep merge) against hand-computed arrays.
- **Golden:** `sample.mp4` + `sample-keep-mask.png` + a fixed preset → mattes at fixed frames, compared to stored PNGs (tolerance-based, per OS).
- **Parity:** WebGL preview vs Rust export on the same frame (headless WebView test).
- **End-to-end (CI, both OSes):** CLI export of 2 s → check the codec (`prores`), pixel format (`yuva444p*`), frame count, audio present, and that alpha is non-trivial.
- **Manual checklist per release:** install on a clean machine, drag-drop, all tools, export each format, import into Camtasia (Windows and Mac), uninstall.

## 10. Distribution, signing and size

- **Installer size:** about 90–140 MB (app ~15 MB, ffmpeg ~30–60 MB, ONNX Runtime + GPU providers ~30–50 MB, model 16 MB).
- **macOS:** an Apple Developer ID ($99/year) is needed to sign and notarize. Without it, macOS blocks the app and each user must approve it in System Settings → Privacy & Security.
- **Windows:** a code-signing certificate is needed. Azure Trusted Signing costs about $10/month; an OV certificate costs roughly $200–400/year. Without one, SmartScreen shows "Windows protected your PC" (More info → Run anyway).
- **Updates:** Tauri updater with a signed JSON feed (GitHub Releases works).

## 11. Licences to respect

| Component | Licence | Notes |
|---|---|---|
| Tauri, `ort`, ONNX Runtime | MIT / Apache-2.0 | Include notices |
| MediaPipe selfie models | Apache-2.0 | Confirm on the model card at M0; include notice |
| ffmpeg | **LGPL** build only (no `--enable-gpl`, no x264) | Ship as a separate executable; include licence + source link. ProRes encoding and H.264/HEVC decoding need no GPL parts. |
| Robust Video Matting | GPL-3.0 | **Avoid** unless the app itself is GPL |

## 12. Risks and how to handle them

| Risk | Impact | Plan |
|---|---|---|
| tflite → ONNX conversion changes the output | Preview/export no longer match today's results | Check in M0. Fallbacks: run the `.tflite` with the TFLite C API (`tflitec` crate), or switch to an ONNX-native model (MODNet). |
| WebView2 frame transfer too slow | Choppy preview on Windows | Send JPEG frames + 8-bit mattes, lower preview size while playing, or draw the viewer natively with `wgpu` |
| ProRes 4444 alpha not kept by Camtasia on Windows | Exports unusable for Windows users | **Confirm now** with today's render kit; otherwise make WebM VP9 alpha or another format the Windows default |
| GPU differences between laptops | Crashes or slowdowns | CPU fallback is always available; a "Use GPU" toggle in Settings; log which provider is used |
| Huge output files (≈3.5 GB/min) | Full disks | Show the estimated size before export; warn when free space is low |
| iPhone HDR (HLG) or 10-bit footage | Washed-out colours | Detect at import; tone-map to SDR with a notice |
| Fixed keep mask, but the camera moved | Wall shows through or objects get cut | "Keep areas assume a fixed camera" hint; moving keep areas in phase 2 |

## 13. Open questions for you

1. Is the app **internal only** (your team) or will it be **distributed publicly**? This affects signing, the update channel and licence choices.
2. Is there a budget for **code-signing** (Apple $99/year and Windows ~$10/month or more)?
3. Which **Camtasia versions** does the team use on Windows and Mac? Has ProRes 4444 transparency been confirmed on **Windows** Camtasia?
4. Typical clip **length and resolution** (1080p vs 4K)? This sets the performance targets.
5. Is the **flattened MP4 with a background** worth including in v1, or is transparent ProRes enough?
6. Should the code live on **GitHub** (needed for the CI builds and the updater as planned)?

## 14. First steps when work starts

1. `cargo new` the workspace; add `crates/bgr-engine` and `crates/bgr-cli`.
2. M0 spike (a): convert the model, run it with `ort` on `reference/sample.mp4`, and compare it to MediaPipe's output.
3. M0 spike (b): pipe frames through the ffmpeg sidecar on both OSes.
4. Port `reference/render.py` into `bgr-cli` and make the golden test pass.
5. Scaffold the Tauri app and port `reference/web-preview.html` into `app/ui`.
