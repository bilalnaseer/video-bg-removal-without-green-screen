"""Convert the MediaPipe selfie multiclass .tflite model to ONNX (developer machine only).

usage:
  uv venv -p 3.12 /tmp/conv && uv pip install -p /tmp/conv tensorflow tf2onnx onnx
  /tmp/conv/bin/python tools/convert_model.py

Steps:
1. tf2onnx --tflite → opset 17.
2. Rewrite the nearest-neighbour Resize nodes that use the deprecated
   `tf_half_pixel_for_nn` coordinate mode. For an integer scale s, TF's rule
   floor((x + 0.5) / s) equals floor(x / s), i.e. `asymmetric` + `floor`, which every
   ONNX Runtime version implements the same way. (Without this, ONNX Runtime builds
   disagreed by up to 9/255 on the output.)
3. Record the SHA-256 in models/checksums.sha256.
"""
import hashlib, os, subprocess, sys
import onnx
from onnx import helper, numpy_helper

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "models", "selfie_multiclass.tflite")
DST = os.path.join(ROOT, "models", "selfie_multiclass.onnx")


def fix_resize(model):
    init = {i.name: numpy_helper.to_array(i) for i in model.graph.initializer}
    fixed = 0
    for n in model.graph.node:
        if n.op_type != "Resize":
            continue
        attrs = {a.name: a for a in n.attribute}
        mode = helper.get_attribute_value(attrs["mode"]) if "mode" in attrs else b"nearest"
        ctm = attrs.get("coordinate_transformation_mode")
        if ctm is None or helper.get_attribute_value(ctm) != b"tf_half_pixel_for_nn":
            continue
        scales = init.get(n.input[2]) if len(n.input) > 2 else None
        if mode != b"nearest" or scales is None or any(float(s) != int(s) for s in scales):
            sys.exit(f"{n.name}: cannot rewrite tf_half_pixel_for_nn (mode {mode}, scales {scales})")
        n.attribute.remove(ctm)
        n.attribute.append(helper.make_attribute("coordinate_transformation_mode", "asymmetric"))
        if "nearest_mode" in attrs:
            n.attribute.remove(attrs["nearest_mode"])
        n.attribute.append(helper.make_attribute("nearest_mode", "floor"))
        fixed += 1
    return fixed


def main():
    if not os.path.isfile(SRC):
        sys.exit("Run tools/fetch_model.sh first.")
    subprocess.run([sys.executable, "-m", "tf2onnx.convert", "--tflite", SRC, "--output", DST,
                    "--opset", "17"], check=True)
    model = onnx.load(DST)
    print(f"rewrote {fix_resize(model)} Resize nodes")
    onnx.checker.check_model(model)
    onnx.save(model, DST)
    digest = hashlib.sha256(open(DST, "rb").read()).hexdigest()
    sums = os.path.join(ROOT, "models", "checksums.sha256")
    lines = [l for l in open(sums).read().splitlines() if not l.endswith("models/selfie_multiclass.onnx")] \
        if os.path.isfile(sums) else []
    lines.append(f"{digest}  models/selfie_multiclass.onnx")
    open(sums, "w").write("\n".join(lines) + "\n")
    print("ONNX model:", DST, digest)


if __name__ == "__main__":
    main()
