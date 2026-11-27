"""Keep-object background removal: render a transparent ProRes 4444 .mov for Camtasia.

Works on Windows and macOS. Uses the same MediaPipe person model as the web page,
so the result matches the preview, and the preset + keep mask saved from the page.

usage:
  python render.py VIDEO [KEEP_MASK.png] [-p preset.json] [-o out.mov] [--start 28.13] [--duration 41.4]
  Without KEEP_MASK / -p it uses keep_mask.png and bg-removal-preset.json from the video's folder.
needs: Python 3.9-3.12 with `pip install mediapipe numpy`, and ffmpeg + ffprobe on PATH.
"""
import argparse, json, os, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
MODELS = {"multiclass": "selfie_multiclass.tflite", "landscape": "selfie_landscape.tflite"}
DEFAULTS = {"threshold": .5, "softness": .12, "grow": 0, "feather": 2, "smoothing": .4, "keepFeather": 1}


def matte_filters(p, sw, w):
    """ffmpeg chains for the person matte and the keep mask, mirroring the page's shader.
    Pixel settings are in source-video pixels; the matte is processed at its own (smaller) size sw."""
    k = sw / w
    f = []
    g = int(round(p["grow"] * k))
    f += ["dilation"] * g if g > 0 else ["erosion"] * -g
    lo = max(p["threshold"] - p["softness"], 0.0)
    hi = min(p["threshold"] + p["softness"] + 0.002, 1.0)
    f.append(f"lut=y='st(0,clip((val/255-{lo:.4f})/{hi - lo:.4f},0,1));255*ld(0)*ld(0)*(3-2*ld(0))'")
    if p["feather"] > 0:
        f.append(f"gblur=sigma={max(p['feather'] * k / 2, 0.3):.3f}")
    s, shift = p["smoothing"], 0
    if s >= 0.01:  # centred blend of 5 frames, shifted back so the matte does not lag
        f.append("tmix=frames=5:weights='" + " ".join(f"{x:.4f}" for x in (s * s, s, 1, s, s * s)) + "'")
        shift = 2
    keep = f"gblur=sigma={p['keepFeather'] / 2:.3f}" if p["keepFeather"] > 0 else "null"
    return ",".join(f), keep, shift


def probe(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                          "stream=width,height,r_frame_rate", "-of", "json", path],
                         capture_output=True, text=True, check=True).stdout
    s = json.loads(out)["streams"][0]
    return s["width"], s["height"], s["r_frame_rate"]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("video"); ap.add_argument("keep_mask", nargs="?")
    ap.add_argument("-p", "--preset", help="preset .json saved from the web page")
    ap.add_argument("-o", "--output", help="output .mov (default: <video>_bg_removed.mov)")
    ap.add_argument("--start", type=float, help="seconds into the video to start")
    ap.add_argument("--duration", type=float, help="seconds to render")
    ap.add_argument("--model", choices=MODELS, default="multiclass")
    a = ap.parse_args()

    for tool in ("ffmpeg", "ffprobe"):
        if not shutil.which(tool):
            sys.exit(f"{tool} not found. Install it (Windows: winget install Gyan.FFmpeg) and open a new terminal.")
    import numpy as np
    import mediapipe as mp
    from mediapipe.tasks.python import BaseOptions, vision

    folder = os.path.dirname(os.path.abspath(a.video))
    if not os.path.isfile(a.video):
        sys.exit(f"Video not found: {a.video}")
    a.keep_mask = a.keep_mask or os.path.join(folder, "keep_mask.png")
    if not os.path.isfile(a.keep_mask):
        sys.exit(f"Keep mask not found: {a.keep_mask}\nSave it from the web page (Save mask .png) next to the video.")
    if not a.preset and os.path.isfile(os.path.join(folder, "bg-removal-preset.json")):
        a.preset = os.path.join(folder, "bg-removal-preset.json")
    print("Preset:", a.preset or "none, using default settings")
    p = dict(DEFAULTS)
    if a.preset:
        p.update({k: float(v) for k, v in json.load(open(a.preset, encoding="utf-8")).items() if k in DEFAULTS})
    out = a.output or os.path.splitext(a.video)[0] + "_bg_removed.mov"
    w, h, fps = probe(a.video)
    sw = min(w, 1280); sw -= sw % 2
    sh = int(round(h * sw / w / 2)) * 2
    rng = (["-ss", str(a.start)] if a.start is not None else []) + (["-t", str(a.duration)] if a.duration is not None else [])
    pf, kf, shift = matte_filters(p, sw, w)

    seg = vision.ImageSegmenter.create_from_options(vision.ImageSegmenterOptions(
        base_options=BaseOptions(model_asset_path=os.path.join(HERE, "models", MODELS[a.model])),
        running_mode=vision.RunningMode.VIDEO, output_confidence_masks=True, output_category_mask=False))

    dec = subprocess.Popen(["ffmpeg", "-loglevel", "error", *rng, "-i", a.video, "-vf", f"scale={sw}:{sh}",
                            "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], stdout=subprocess.PIPE)
    graph = (f"[1]{pf},trim=start_frame={shift},setpts=PTS-STARTPTS,tpad=stop={shift}:stop_mode=clone,"
             f"scale={w}:{h}:flags=bicubic[p];"
             f"[2]format=gray,scale={w}:{h},{kf}[s];[p][s]blend=all_mode=lighten:shortest=1[a];"
             f"[0:v]setpts=PTS-STARTPTS,format=yuv444p10le[v];[v][a]alphamerge,format=yuva444p10le[out]")
    enc = subprocess.Popen(["ffmpeg", "-loglevel", "error", "-stats", "-y", *rng, "-i", a.video,
                            "-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{sw}x{sh}", "-r", fps, "-i", "-",
                            "-loop", "1", "-i", a.keep_mask, "-filter_complex", graph,
                            "-map", "[out]", "-map", "0:a?", "-c:v", "prores_ks", "-profile:v", "4444",
                            "-vendor", "apl0", "-c:a", "pcm_s16le", "-shortest", out], stdin=subprocess.PIPE)
    num, den = (int(x) for x in fps.split("/"))
    size, n = sw * sh * 3, 0
    try:
        while True:
            buf = dec.stdout.read(size)
            if len(buf) < size:
                break
            frame = np.frombuffer(buf, np.uint8).reshape(sh, sw, 3)
            res = seg.segment_for_video(mp.Image(image_format=mp.ImageFormat.SRGB, data=frame), int(n * 1000 * den / num))
            masks = res.confidence_masks
            m = masks[0].numpy_view()
            person = 1.0 - m if len(masks) > 1 else m   # multiclass: mask 0 is background
            enc.stdin.write((np.clip(person, 0, 1) * 255).astype(np.uint8).tobytes())
            n += 1
    finally:
        enc.stdin.close(); dec.wait(); enc.wait(); seg.close()
    if enc.returncode:
        sys.exit("ffmpeg failed; see the message above.")
    print(f"\nDone: {n} frames -> {out}")


if __name__ == "__main__":
    main()
