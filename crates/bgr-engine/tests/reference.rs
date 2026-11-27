//! Tests against the files in `reference/` (need ffprobe on PATH for the probe test).

use bgr_engine::{keep, matte::MatteParams, probe, Settings};
use std::path::PathBuf;

fn reference(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference")
        .join(name)
}

#[test]
fn sample_keep_mask_loads_and_prepares() {
    let mask = keep::load(&reference("sample-keep-mask.png")).unwrap();
    assert_eq!((mask.width, mask.height), (1280, 720));
    let kept = mask.data.iter().filter(|&&v| v > 0.5).count();
    assert!(kept > 0 && kept < mask.data.len(), "mask should be partial");
    let p = MatteParams::new(&Settings::default(), 1280, 1280);
    let ready = keep::prepare(&mask, 1280, 720, p.keep_sigma);
    assert_eq!(ready.data.len(), 1280 * 720);
}

#[test]
fn sample_video_probes() {
    if std::process::Command::new("ffprobe")
        .arg("-version")
        .output()
        .is_err()
    {
        eprintln!("ffprobe not on PATH; skipping");
        return;
    }
    let info = probe::probe(&reference("sample.mp4")).unwrap();
    assert_eq!(
        (info.width, info.height, info.frame_rate),
        (1280, 720, (25, 1))
    );
    assert_eq!(info.pix_fmt, "yuvj420p");
}
