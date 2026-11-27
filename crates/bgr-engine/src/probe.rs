//! Video metadata via `ffprobe`.

use crate::{Error, Result};
use std::path::Path;
use std::process::Command;

/// Basic facts about the first video stream.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// Frame rate as `num/den`, e.g. `25/1` or `30000/1001`.
    pub frame_rate: (u32, u32),
    pub pix_fmt: String,
    pub duration: Option<f64>,
    pub has_audio: bool,
}

impl VideoInfo {
    pub fn fps(&self) -> f64 {
        self.frame_rate.0 as f64 / self.frame_rate.1.max(1) as f64
    }
}

/// Parse ffprobe's JSON (`-show_streams -show_format`).
pub fn parse_ffprobe_json(json: &str) -> std::result::Result<VideoInfo, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let streams = v["streams"].as_array().ok_or("no streams")?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or("no video stream")?;
    let width = video["width"].as_u64().ok_or("missing width")? as u32;
    let height = video["height"].as_u64().ok_or("missing height")? as u32;
    let rate = video["r_frame_rate"].as_str().ok_or("missing frame rate")?;
    let (n, d) = rate.split_once('/').unwrap_or((rate, "1"));
    let frame_rate = (
        n.parse().map_err(|_| format!("bad frame rate {rate}"))?,
        d.parse().map_err(|_| format!("bad frame rate {rate}"))?,
    );
    let duration = video["duration"]
        .as_str()
        .or_else(|| v["format"]["duration"].as_str())
        .and_then(|s| s.parse().ok());
    Ok(VideoInfo {
        width,
        height,
        frame_rate,
        pix_fmt: video["pix_fmt"].as_str().unwrap_or("").to_string(),
        duration,
        has_audio: streams.iter().any(|s| s["codec_type"] == "audio"),
    })
}

/// Run `ffprobe` on a file.
pub fn probe(path: &Path) -> Result<VideoInfo> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(path)
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::ToolMissing { tool: "ffprobe" },
            _ => Error::Io {
                path: path.to_path_buf(),
                source: e,
            },
        })?;
    if !out.status.success() {
        return Err(Error::Probe {
            path: path.to_path_buf(),
            message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    parse_ffprobe_json(&String::from_utf8_lossy(&out.stdout)).map_err(|message| Error::Probe {
        path: path.to_path_buf(),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_output() {
        let json = r#"{"streams":[
            {"codec_type":"video","width":1920,"height":1080,"r_frame_rate":"30000/1001","pix_fmt":"yuvj420p"},
            {"codec_type":"audio"}],"format":{"duration":"12.5"}}"#;
        let i = parse_ffprobe_json(json).unwrap();
        assert_eq!(
            (i.width, i.height, i.frame_rate),
            (1920, 1080, (30000, 1001))
        );
        assert_eq!(i.duration, Some(12.5));
        assert!(i.has_audio);
        assert!((i.fps() - 29.97).abs() < 0.01);
        assert!(parse_ffprobe_json(r#"{"streams":[{"codec_type":"audio"}]}"#).is_err());
    }
}
