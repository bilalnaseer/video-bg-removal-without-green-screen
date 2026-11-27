//! Golden test: the ONNX segmenter must match MediaPipe's background mask on `reference/sample.mp4`.
//! Golden PNGs were written by `tools/compare_model.py --write-golden` (MediaPipe, CPU delegate).
//!
//! Tolerances (in /255): mean < 1, 99.9th percentile < 8, max < 32. Different ONNX Runtime
//! builds (pyke's static 1.31 vs the PyPI wheel) differ by up to ~9/255 on a handful of
//! borderline pixels with identical inputs, so a strict max would test the build, not our code.
//! Skips (with a message) when the model or ffmpeg is missing.
//!
//! Set `BGR_DUMP=<dir>` to write the preprocessed input and the 256×256 background
//! probabilities as raw little-endian f32 files for comparison with Python.

use bgr_engine::segment::Segmenter;
use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn frame(n: usize, w: usize, h: usize) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(root().join("reference/sample.mp4"))
        .args(["-vf", &format!("select=eq(n\\,{n})"), "-frames:v", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .expect("run ffmpeg");
    assert_eq!(out.stdout.len(), w * h * 3, "ffmpeg frame {n}");
    out.stdout
}

#[test]
fn onnx_matches_mediapipe_on_sample() {
    let model = root().join("models/selfie_multiclass.onnx");
    if !model.is_file() || Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("model or ffmpeg missing; skipping golden test");
        return;
    }
    let mut seg = Segmenter::new(&model).unwrap();
    let (w, h) = (1280, 720);
    for n in [0, 50, 100, 150] {
        let golden_path = root().join(format!(
            "crates/bgr-engine/tests/golden/mp_background_{n:04}.png"
        ));
        let golden = image::open(&golden_path).unwrap().into_luma8();
        let rgb = frame(n, w, h);
        if let Ok(dir) = std::env::var("BGR_DUMP") {
            let pre = bgr_engine::segment::preprocess(&rgb, w, h);
            let b256 = seg.background_256(&rgb, w, h).unwrap();
            let bytes = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
            std::fs::write(format!("{dir}/pre_{n}.f32"), bytes(&pre)).unwrap();
            std::fs::write(format!("{dir}/bg256_{n}.f32"), bytes(&b256.data)).unwrap();
        }
        let bg = seg.background(&rgb, w, h).unwrap();
        let mut diffs: Vec<f32> = bg
            .data
            .iter()
            .zip(golden.as_raw())
            .map(|(a, b)| (a * 255.0 - *b as f32).abs())
            .collect();
        diffs.sort_by(f32::total_cmp);
        let mean = diffs.iter().map(|&d| d as f64).sum::<f64>() / diffs.len() as f64;
        let p999 = diffs[diffs.len() * 999 / 1000];
        let max = *diffs.last().unwrap();
        eprintln!("frame {n}: mean {mean:.3}/255, p99.9 {p999:.2}/255, max {max:.1}/255");
        assert!(mean < 1.0, "frame {n}: mean diff {mean}/255");
        assert!(p999 < 8.0, "frame {n}: p99.9 diff {p999}/255");
        assert!(max < 32.0, "frame {n}: max diff {max}/255");
    }
}
