# Background Removal Without a Green Screen

A desktop app for Mac and Windows that removes the background from a talking-head video. It keeps
the person plus any objects you mark, such as a laptop or a mic, and exports a transparent ProRes
4444 `.mov` for Camtasia.

- **The plan:** [PLAN.md](PLAN.md) · **What changed:** [CHANGELOG.md](CHANGELOG.md) ·
  **Working on the code:** [AGENTS.md](AGENTS.md)
- **Status:** working app with preview, keep-area tools and export. It is not signed yet, so macOS
  and Windows warn the first time you open it (steps below). ffmpeg is not bundled yet: install it
  once (steps below).

---

## Run the app on a Mac

Apple Silicon Macs (M1 or later), macOS 13 or newer.

### 1. Install ffmpeg (once)

The app uses ffmpeg to read and write video. With [Homebrew](https://brew.sh):

```bash
brew install ffmpeg
```

### 2. Get the app

**Option A: download it (easiest).**

1. On GitHub, open the repository → **Actions** → the latest run of **CI** with a green tick.
2. At the bottom, under **Artifacts**, download **Background-Removal-macOS-arm64**.
3. Unzip it and drag **Background Removal.app** into your **Applications** folder.
4. The first time only: double-click the app. macOS says it can't check the app, because it is
   not signed yet. Open **System Settings → Privacy & Security**, scroll down and click
   **Open Anyway** next to "Background Removal", then confirm. You can also clear the warning
   from Terminal:

   ```bash
   xattr -dr com.apple.quarantine "/Applications/Background Removal.app"
   ```

**Option B: build it on your Mac** (needs the developer setup under
[For developers](#for-developers)). This builds the app and installs it in Applications:

```bash
tools/install-app-mac.sh
```

### 3. Open it

Double-click **Background Removal** in Applications, or press Cmd+Space and type "Background".
To keep it in the Dock: while it runs, right-click its Dock icon → **Options → Keep in Dock**.

---

## Run the app on Windows

Windows 10 or 11, 64-bit.

### 1. Install ffmpeg (once)

In PowerShell:

```powershell
winget install Gyan.FFmpeg
```

Then sign out and back in (or restart), so the app can find ffmpeg.

### 2. Get the app

**Option A: download the installer (easiest).**

1. On GitHub, open the repository → **Actions** → the latest run of **CI** with a green tick.
2. At the bottom, under **Artifacts**, download **Background-Removal-Windows-x64-setup** and unzip it.
3. Double-click the `Background Removal_…_x64-setup.exe` inside.
4. Windows shows "Windows protected your PC", because the app is not signed yet. Click
   **More info → Run anyway**, then follow the installer.

**Option B: build it on your PC** (needs the developer setup under
[For developers](#for-developers), plus the model file from the **onnx-model** artifact in the
same CI run, saved as `models\selfie_multiclass.onnx`):

```powershell
powershell -ExecutionPolicy Bypass -File tools\build-app-windows.ps1
```

It prints the path of the installer it made. Double-click that to install.

### 3. Open it

Start menu → **Background Removal**.

---

## Using the app

1. **Open a video:** drag it onto the window, or click **Open video…** (Cmd/Ctrl+O). A
   `keep_mask.png` or `bg-removal-preset.json` next to the video is loaded automatically.
2. **Tune the person edge** with the sliders on the right. Switch between **Result**, **Matte**
   and **Overlay** (keys 1, 2, 3) to check the edges. Pick a preview background to judge them;
   the export is always transparent.
3. **Mark objects to keep** (laptop, mic, desk) with the tools above the preview:

   | Tool | Key | How |
   |---|---|---|
   | Brush | B | Paint over the object. `[` and `]` change the size. |
   | Box | X | Drag a rectangle. |
   | Polygon | P | Click around the outline point by point; click the first point, double-click or press Enter to close. Esc cancels. |
   | Lasso | L | Draw around the object freehand. |
   | Keep / Remove | K / R | Add keep areas, or erase them. |
   | Undo / Redo | Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z | |

   Keep areas assume a fixed camera: they stay in place on every frame.
4. **Play and check:** Space plays and pauses, ← and → step one frame (with Shift, 10 frames).
5. **Export:** click **Export…** (Cmd/Ctrl+E). Choose the file and the range: the whole clip, or
   **In to Out** (set those with **I** and **O** while playing or scrubbing). The `.mov` is saved
   next to the video by default. Export writes about 3.5 GB per minute of 1080p.
6. **In Camtasia:** import the `.mov`, put it on the track above your background, and remove any
   Background Removal effect from the clip.

Save your settings with **Preset → Save…** and your keep areas with **Save mask…** to reuse them
for other videos from the same camera setup.

---

## For developers

Requirements:

- **Mac:** Rust via `brew install rustup` and then `rustup default stable`; Node.js 20+; ffmpeg.
- **Windows:** [Rust](https://rustup.rs) with the MSVC toolchain (Visual Studio Build Tools);
  Node.js 20+ (`winget install OpenJS.NodeJS.LTS`); ffmpeg on PATH.

The person model is not in the repository. Fetch and convert it (Python 3.12, see
[models/README.md](models/README.md)), or download the **onnx-model** artifact from a CI run and
save it as `models/selfie_multiclass.onnx`:

```bash
tools/fetch_model.sh
python tools/convert_model.py
```

Run the app in development mode (it reloads when the UI changes):

```bash
cd app
npm install
npm run tauri dev
```

On a Mac where Rust came from Homebrew, run this first so the terminal finds it:
`export PATH=/opt/homebrew/opt/rustup/bin:$PATH`.

The command-line renderer (same engine, no window):

```bash
cargo run --release -p bgr-cli -- render reference/sample.mp4 reference/sample-keep-mask.png
```

Tests: `cargo test --workspace --release`. CI runs them on Windows and macOS on every push and
builds both apps. `reference/` holds the original web preview, render script and sample clip
that the app must match.
