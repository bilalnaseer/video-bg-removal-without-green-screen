//! `bgr`: command-line front end for the background removal engine.

use anyhow::{bail, Context, Result};
use bgr_engine::ffmpeg::Range;
use bgr_engine::matte::{processing_size, MatteParams};
use bgr_engine::render::{self, RenderOptions};
use bgr_engine::{probe, Settings};
use clap::{Parser, Subcommand};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MODEL_FILE: &str = "selfie_multiclass.onnx";

#[derive(Parser)]
#[command(
    name = "bgr",
    version,
    about = "Background removal without a green screen"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render a transparent ProRes 4444 .mov (with the original audio) for Camtasia.
    Render {
        /// The input video.
        video: PathBuf,
        /// Keep mask PNG (default: keep_mask.png next to the video, if present).
        keep_mask: Option<PathBuf>,
        /// Preset .json from the web preview (default: bg-removal-preset.json next to the video).
        #[arg(short, long)]
        preset: Option<PathBuf>,
        /// Output .mov (default: <video>_bg_removed.mov next to the video).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Seconds into the video to start.
        #[arg(long)]
        start: Option<f64>,
        /// Seconds to render.
        #[arg(long)]
        duration: Option<f64>,
        /// ONNX person model (default: $BGR_MODEL, then models/ next to the executable or here).
        #[arg(long)]
        model: Option<PathBuf>,
    },
    /// Show what a render would use: video facts, processing size and the resolved settings.
    Info {
        /// The input video.
        video: PathBuf,
        /// Preset .json saved from the web preview (default: bg-removal-preset.json next to the video).
        #[arg(short, long)]
        preset: Option<PathBuf>,
    },
}

fn beside(video: &Path, name: &str) -> Option<PathBuf> {
    let p = video.parent().unwrap_or(Path::new(".")).join(name);
    p.is_file().then_some(p)
}

fn load_settings(video: &Path, preset: Option<PathBuf>) -> Result<(Settings, Option<PathBuf>)> {
    let preset = preset.or_else(|| beside(video, "bg-removal-preset.json"));
    let settings = match &preset {
        Some(p) => {
            Settings::load_preset(p).with_context(|| format!("loading preset {}", p.display()))?
        }
        None => Settings::default(),
    };
    Ok((settings, preset))
}

fn find_model(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = explicit.or_else(|| std::env::var_os("BGR_MODEL").map(PathBuf::from)) {
        return Ok(p);
    }
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        candidates.push(dir.join("models").join(MODEL_FILE));
    }
    candidates.push(PathBuf::from("models").join(MODEL_FILE));
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../models")
            .join(MODEL_FILE),
    );
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .context("person model not found; run tools/fetch_model.sh and tools/convert_model.py, or pass --model")
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Render {
            video,
            keep_mask,
            preset,
            output,
            start,
            duration,
            model,
        } => {
            if !video.is_file() {
                bail!("video not found: {}", video.display());
            }
            let (settings, preset) = load_settings(&video, preset)?;
            let keep_mask = keep_mask.or_else(|| beside(&video, "keep_mask.png"));
            let opts = RenderOptions {
                output: output.unwrap_or_else(|| render::default_output(&video)),
                keep_mask,
                keep_matte: None,
                settings,
                model: find_model(model)?,
                range: Range { start, duration },
                video,
            };
            eprintln!(
                "Preset:    {}",
                preset.map_or("none, using default settings".into(), |p| p
                    .display()
                    .to_string())
            );
            eprintln!(
                "Keep mask: {}",
                opts.keep_mask
                    .as_ref()
                    .map_or("none (person only)".into(), |p| p.display().to_string())
            );
            eprintln!("Output:    {}", opts.output.display());

            let cancel = Arc::new(AtomicBool::new(false));
            let c = cancel.clone();
            ctrlc::set_handler(move || c.store(true, Ordering::Relaxed))
                .context("installing Ctrl-C handler")?;

            let summary = render::render(&opts, &cancel, |p| {
                let total = p.total.map_or(String::new(), |t| format!("/{t}"));
                eprint!("\rframe {}{total}  {:.1} fps   ", p.frames, p.fps);
                let _ = std::io::stderr().flush();
            })?;
            eprintln!(
                "\nDone: {} frames in {:.1}s ({:.1} fps) -> {}",
                summary.frames,
                summary.seconds,
                summary.frames as f64 / summary.seconds,
                summary.output.display()
            );
        }
        Command::Info { video, preset } => {
            let info =
                probe::probe(&video).with_context(|| format!("probing {}", video.display()))?;
            let (settings, preset) = load_settings(&video, preset)?;
            let (sw, sh) = processing_size(info.width, info.height);
            let params = MatteParams::new(&settings, sw, info.width);
            let out = serde_json::json!({
                "video": video,
                "size": [info.width, info.height],
                "fps": format!("{}/{}", info.frame_rate.0, info.frame_rate.1),
                "pixFmt": info.pix_fmt,
                "duration": info.duration,
                "audio": info.has_audio,
                "processingSize": [sw, sh],
                "preset": preset,
                "settings": settings,
                "matte": {
                    "growSteps": params.grow_steps,
                    "lo": params.lo,
                    "hi": params.hi,
                    "featherSigma": params.feather_sigma,
                    "temporalWeights": params.temporal_weights,
                    "keepSigma": params.keep_sigma,
                },
            });
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
    }
    Ok(())
}
