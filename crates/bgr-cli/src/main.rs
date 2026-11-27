//! `bgr`: command-line front end for the background removal engine.

use anyhow::{Context, Result};
use bgr_engine::{matte::processing_size, matte::MatteParams, probe, Settings};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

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
    /// Show what a render would use: video facts, processing size and the resolved settings.
    Info {
        /// The input video.
        video: PathBuf,
        /// Preset .json saved from the web preview (default: bg-removal-preset.json next to the video).
        #[arg(short, long)]
        preset: Option<PathBuf>,
    },
}

fn resolve_preset(video: &std::path::Path, preset: Option<PathBuf>) -> Option<PathBuf> {
    preset.or_else(|| {
        let p = video.parent()?.join("bg-removal-preset.json");
        p.is_file().then_some(p)
    })
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Info { video, preset } => {
            let info =
                probe::probe(&video).with_context(|| format!("probing {}", video.display()))?;
            let preset = resolve_preset(&video, preset);
            let settings = match &preset {
                Some(p) => Settings::load_preset(p)?,
                None => Settings::default(),
            };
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
