# Background Removal Without a Green Screen

A planned desktop app for Windows and Mac that removes the background from a talking-head video and
keeps the person plus any objects you mark, such as a laptop or a mic. It exports a transparent video
for Camtasia. You won't need to install Python or use the terminal.

- **The plan:** [PLAN.md](PLAN.md) covers features, architecture (Rust + Tauri), milestones, risks and open questions.
- **The working reference:** `reference/`
  - `web-preview.html`: the web preview with the keep-area tools and settings
  - `render.py`: the working render pipeline (ProRes 4444 with alpha)
  - `sample.mp4`, `sample-keep-mask.png`: the test clip and its keep mask

Status: M0/M1 in progress. The Rust engine has the matte maths with tests and a `bgr info` command; segmentation and export are not built yet. See [CHANGELOG.md](CHANGELOG.md).
