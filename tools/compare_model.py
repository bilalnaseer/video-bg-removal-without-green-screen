"""M0 spike (a): check that the ONNX model + our pre/post-processing matches MediaPipe.

Runs MediaPipe's ImageSegmenter (the reference used by render.py and the web preview) and the
converted ONNX model on frames of a video, and reports how far apart the background confidence
masks are. It can also write MediaPipe's masks as golden PNGs for the Rust tests.

MediaPipe's CPU recipe, found by this script (bgr-engine::segment implements the same):
  1. Resize the RGB frame to 256x256 with bilinear filtering and *top-left* pixel mapping
     (src = dst * in/out, no half-pixel offset; OpenCV warpAffine style).
  2. Normalise to -1..1 (v / 127.5 - 1), NHWC float32.
  3. Softmax over the 6 output channels; channel 0 is background.
  4. Resize channel 0 back to the frame size with bilinear filtering and *half-pixel* mapping.

usage (developer machine only, Python 3.9-3.12):
  uv venv -p 3.12 .venv && uv pip install -p .venv mediapipe numpy onnxruntime
  .venv/bin/python tools/compare_model.py [VIDEO] [--every 50] [--write-golden DIR] [--sweep]
"""
import argparse, json, os, subprocess
import numpy as np


def resize_bilinear(img, w, h, mapping="half"):
    """Bilinear resize with clamped edges.

    mapping: "half" (src = (dst + .5) * in/out - .5), "asym" (src = dst * in/out) or
    "corners" (src = dst * (in-1)/(out-1)).
    """
    ih, iw = img.shape[:2]

    def axis(n_out, n_in):
        o = np.arange(n_out, dtype=np.float64)
        c = {"half": (o + 0.5) * n_in / n_out - 0.5,
             "asym": o * n_in / n_out,
             "corners": o * (n_in - 1) / max(n_out - 1, 1)}[mapping]
        c = np.clip(c, 0, n_in - 1)
        i0 = np.floor(c).astype(int)
        i1 = np.minimum(i0 + 1, n_in - 1)
        return i0, i1, (c - i0).astype(np.float32)

    y0, y1, fy = axis(h, ih)
    x0, x1, fx = axis(w, iw)
    img = img.astype(np.float32)
    if img.ndim == 2:
        img = img[..., None]
    fx = fx[None, :, None]
    top = img[y0][:, x0] * (1 - fx) + img[y0][:, x1] * fx
    bot = img[y1][:, x0] * (1 - fx) + img[y1][:, x1] * fx
    out = top * (1 - fy[:, None, None]) + bot * fy[:, None, None]
    return out[..., 0] if out.shape[-1] == 1 else out


def softmax(z):
    e = np.exp(z - z.max(-1, keepdims=True))
    return e / e.sum(-1, keepdims=True)


def onnx_background(sess, frame, in_map="asym", out_map="half"):
    h, w = frame.shape[:2]
    x = (resize_bilinear(frame, 256, 256, in_map) / 127.5 - 1.0)[None].astype(np.float32)
    y = softmax(sess.run(None, {sess.get_inputs()[0].name: x})[0][0])
    return resize_bilinear(y[..., 0], w, h, out_map)


def report(name, diffs):
    d = np.stack(diffs)
    print(f"{name:28} mean {d.mean() * 255:7.3f}/255   p99 {np.percentile(d, 99) * 255:6.1f}/255   "
          f"max {d.max() * 255:6.1f}/255")
    return d


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("video", nargs="?", default="reference/sample.mp4")
    ap.add_argument("--every", type=int, default=50, help="use every Nth frame")
    ap.add_argument("--tflite", default="models/selfie_multiclass.tflite")
    ap.add_argument("--onnx", default="models/selfie_multiclass.onnx")
    ap.add_argument("--write-golden", metavar="DIR", help="write MediaPipe background masks as PNGs")
    ap.add_argument("--sweep", action="store_true", help="also try the other resize mappings")
    a = ap.parse_args()

    import mediapipe as mp
    import onnxruntime as ort
    from mediapipe.tasks.python import BaseOptions, vision

    info = json.loads(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                                      "stream=width,height", "-of", "json", a.video],
                                     capture_output=True, text=True, check=True).stdout)["streams"][0]
    w, h = info["width"], info["height"]
    raw = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", a.video, "-vf", f"select=not(mod(n\\,{a.every}))",
                          "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
                         capture_output=True, check=True).stdout
    frames = np.frombuffer(raw, np.uint8).reshape(-1, h, w, 3)
    print(f"{len(frames)} frames of {w}x{h} from {a.video} (every {a.every}th)")

    seg = vision.ImageSegmenter.create_from_options(vision.ImageSegmenterOptions(
        base_options=BaseOptions(model_asset_path=a.tflite, delegate=BaseOptions.Delegate.CPU),
        running_mode=vision.RunningMode.IMAGE, output_confidence_masks=True, output_category_mask=False))
    # copy(): the mask buffer belongs to MediaPipe and is reused.
    refs = [seg.segment(mp.Image(image_format=mp.ImageFormat.SRGB, data=np.ascontiguousarray(f)))
            .confidence_masks[0].numpy_view().reshape(h, w).copy() for f in frames]
    sess = ort.InferenceSession(a.onnx)

    combos = [("asym", "half")]
    if a.sweep:
        combos += [(i, o) for i in ("half", "asym", "corners") for o in ("half", "asym", "corners")
                   if (i, o) != ("asym", "half")]
    for in_map, out_map in combos:
        report(f"in {in_map} / out {out_map}",
               [np.abs(onnx_background(sess, f, in_map, out_map) - r) for f, r in zip(frames, refs)])

    if a.write_golden:
        os.makedirs(a.write_golden, exist_ok=True)
        for i, r in enumerate(refs):
            n = i * a.every
            path = os.path.join(a.write_golden, f"mp_background_{n:04d}.png")
            subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray",
                            "-s", f"{w}x{h}", "-i", "-", "-frames:v", "1", path],
                           input=(np.clip(r, 0, 1) * 255).round().astype(np.uint8).tobytes(), check=True)
            print("wrote", path)


if __name__ == "__main__":
    main()
