//! Preview parity: the preview session's alpha must equal the exported alpha, frame for frame,
//! including random-access order (seeking) and the clip edges (temporal blend timing).

mod common;
use bgr_engine::ffmpeg::Range;
use bgr_engine::matte::MatteParams;
use bgr_engine::preview::PreviewSession;
use bgr_engine::render::{render, RenderOptions};
use bgr_engine::{keep, Settings};
use common::{model_and_ffmpeg, root};
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[test]
fn preview_alpha_matches_export_in_any_order() {
    let Some(model) = model_and_ffmpeg("preview") else {
        return;
    };
    let video = root().join("reference/sample.mp4");
    let mask_path = root().join("reference/sample-keep-mask.png");
    let settings = Settings {
        grow: 2.0,
        feather: 3.0,
        smoothing: 0.5,
        ..Settings::default()
    };
    let out = std::env::temp_dir().join(format!("bgr-preview-parity-{}.mov", std::process::id()));
    let opts = RenderOptions {
        video: video.clone(),
        output: out.clone(),
        keep_mask: Some(mask_path.clone()),
        keep_matte: None,
        settings,
        model: model.clone(),
        range: Range::default(),
    };
    let summary = render(&opts, &AtomicBool::new(false), |_| {}).unwrap();
    let (w, h) = (summary.info.width as usize, summary.info.height as usize);
    let exported = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(&out)
        .args([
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
    std::fs::remove_file(&out).ok();
    assert_eq!(exported.len(), w * h * summary.frames);

    let mut session = PreviewSession::open(&video, &model).unwrap();
    session.set_settings(settings);
    let params = MatteParams::new(&settings, session.width as u32, summary.info.width);
    let keep_full = keep::prepare(&keep::load(&mask_path).unwrap(), w, h, params.keep_sigma);
    let last = summary.frames - 1;
    for n in [100, 5, 0, 1, last, last - 1, 2, 101, 150] {
        let a = session.alpha_full(n, Some(&keep_full)).unwrap().to_u8();
        let e = &exported[n * w * h..(n + 1) * w * h];
        let max = a.iter().zip(e).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
        eprintln!("frame {n}: max diff {max}/255");
        assert!(
            max <= 1,
            "frame {n}: preview differs from export by {max}/255"
        );
    }
    assert_eq!(session.frame_count, summary.frames);
}
