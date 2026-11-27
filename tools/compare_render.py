"""Compare two transparent renders (e.g. `bgr render` vs `reference/render.py`) frame by frame.

Reports per-frame alpha differences (in /255) and the colour difference, plus a summary, and can
save a side-by-side PNG of the worst frame's alphas and their difference.

usage: python tools/compare_render.py A.mov B.mov [--png worst.png]
needs: numpy, ffmpeg + ffprobe on PATH.
"""
import argparse, json, subprocess
import numpy as np


def size(path):
    s = json.loads(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                                   "stream=width,height", "-of", "json", path],
                                  capture_output=True, text=True, check=True).stdout)["streams"][0]
    return s["width"], s["height"]


def frames(path, w, h):
    """All frames as uint16 RGBA (16-bit), shape (n, h, w, 4)."""
    raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "rgba64le", "-"],
                         capture_output=True, check=True).stdout
    return np.frombuffer(raw, "<u2").reshape(-1, h, w, 4)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("a"); ap.add_argument("b")
    ap.add_argument("--png", help="save worst frame: alpha A | alpha B | |A-B|x4")
    a = ap.parse_args()
    w, h = size(a.a)
    if size(a.b) != (w, h):
        raise SystemExit(f"size mismatch: {size(a.b)} vs {(w, h)}")
    fa, fb = frames(a.a, w, h), frames(a.b, w, h)
    print(f"frames: {len(fa)} vs {len(fb)}")
    n = min(len(fa), len(fb))
    worst, rows = (0, -1), []
    for i in range(n):
        da = np.abs(fa[i, ..., 3].astype(np.float32) - fb[i, ..., 3]) / 257.0
        dc = np.abs(fa[i, ..., :3].astype(np.float32) - fb[i, ..., :3]) / 257.0
        rows.append((da.mean(), np.percentile(da, 99.9), da.max(), dc.max()))
        if da.mean() > worst[0]:
            worst = (da.mean(), i)
    r = np.array(rows)
    for i in list(range(min(3, n))) + [worst[1]] + list(range(max(n - 3, 3), n)):
        print(f"frame {i:4}: alpha mean {r[i, 0]:6.3f}  p99.9 {r[i, 1]:6.2f}  max {r[i, 2]:6.1f}   colour max {r[i, 3]:5.1f}")
    print(f"ALL  alpha mean {r[:, 0].mean():.3f}/255 (worst frame {worst[1]}: {worst[0]:.3f})  "
          f"p99.9 median {np.median(r[:, 1]):.2f}  max {r[:, 2].max():.1f}   colour max {r[:, 3].max():.1f}")
    if a.png:
        i = worst[1]
        A, B = fa[i, ..., 3] / 65535.0, fb[i, ..., 3] / 65535.0
        img = (np.clip(np.concatenate([A, B, np.abs(A - B) * 4], 1), 0, 1) * 255).astype(np.uint8)
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray", "-s",
                        f"{w * 3}x{h}", "-i", "-", "-frames:v", "1", a.png], input=img.tobytes(), check=True)
        print("wrote", a.png)


if __name__ == "__main__":
    main()
