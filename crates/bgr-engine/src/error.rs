use std::path::PathBuf;

/// Errors produced by the engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid preset: {0}")]
    Preset(String),
    #[error("could not load keep mask {path}: {source}")]
    Image {
        path: PathBuf,
        #[source]
        source: image::ImageError,
    },
    #[error("{tool} not found on PATH; install ffmpeg (Windows: winget install Gyan.FFmpeg, macOS: brew install ffmpeg)")]
    ToolMissing { tool: &'static str },
    #[error("ffmpeg: {0}")]
    Ffmpeg(String),
    #[error("cancelled")]
    Cancelled,
    #[error("model error: {0}")]
    Model(String),
    #[error("ffprobe failed for {path}: {message}")]
    Probe { path: PathBuf, message: String },
}

pub type Result<T> = std::result::Result<T, Error>;
