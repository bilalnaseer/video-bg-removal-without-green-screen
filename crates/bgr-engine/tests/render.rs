//! End-to-end render test (PLAN §9): render 1 s of the sample (with a test tone added as audio)
//! and check codec, pixel format, frame count, audio and that the alpha is non-trivial.
//! Skips when the model or ffmpeg is missing.

use bgr_engine::ffmpeg::Range;
use bgr_engine::render::{render, RenderOptions};
use bgr_engine::Settings;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn ffprobe(path: &std::path::Path, entries: &str) -> String {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_frames",
            "-show_entries",
            entries,
            "-of",
            "compact=p=1:nk=0",
        ])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn renders_prores_4444_with_alpha_and_audio() {
    let model = root().join("models/selfie_multiclass.onnx");
    if !model.is_file() || Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("model or ffmpeg missing; skipping render test");
        return;
    }
    let dir = std::env::temp_dir().join(format!("bgr-render-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("with_audio.mp4");
    let status = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-i"])
        .arg(root().join("reference/sample.mp4"))
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(status.success());

    let output = dir.join("out.mov");
    let opts = RenderOptions {
        video: input,
        output: output.clone(),
        keep_mask: Some(root().join("reference/sample-keep-mask.png")),
        settings: Settings::default(),
        model,
        range: Range {
            start: Some(2.0),
            duration: Some(1.0),
        },
    };
    let mut last = 0;
    let summary = render(&opts, &AtomicBool::new(false), |p| last = p.frames).unwrap();
    assert_eq!(summary.frames, 25);
    assert_eq!(last, 25);

    let v = ffprobe(
        &output,
        "stream=codec_type,codec_name,profile,pix_fmt,nb_read_frames",
    );
    eprintln!("{v}");
    assert!(v.contains("codec_name=prores|profile=4444"), "{v}");
    assert!(v.contains("pix_fmt=yuva444p"), "{v}");
    assert!(v.contains("nb_read_frames=25"), "{v}");
    assert!(v.contains("codec_name=pcm_s16le"), "no audio: {v}");

    // Alpha must contain both transparent and opaque areas.
    let alpha = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(&output)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "alphaextract",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(alpha.len(), 1280 * 720);
    let clear = alpha.iter().filter(|&&a| a < 16).count() as f64 / alpha.len() as f64;
    let solid = alpha.iter().filter(|&&a| a > 239).count() as f64 / alpha.len() as f64;
    eprintln!("transparent {clear:.2}, opaque {solid:.2}");
    assert!(
        clear > 0.3 && solid > 0.1,
        "alpha looks trivial: {clear} / {solid}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cancel_deletes_partial_output() {
    let model = root().join("models/selfie_multiclass.onnx");
    if !model.is_file() || Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let output = std::env::temp_dir().join(format!("bgr-cancel-{}.mov", std::process::id()));
    let opts = RenderOptions {
        video: root().join("reference/sample.mp4"),
        output: output.clone(),
        keep_mask: None,
        settings: Settings::default(),
        model,
        range: Range::default(),
    };
    let cancel = AtomicBool::new(false);
    let err = render(&opts, &cancel, |p| {
        if p.frames == 10 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    })
    .unwrap_err();
    assert!(matches!(err, bgr_engine::Error::Cancelled), "{err}");
    assert!(!output.exists(), "partial output left behind");
}
