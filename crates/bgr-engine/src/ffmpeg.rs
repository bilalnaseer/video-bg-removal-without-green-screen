//! Driving the `ffmpeg` executable: decoding frames to raw RGB and encoding ProRes 4444 with alpha.
//! Commands mirror `reference/render.py`. The app will later ship ffmpeg as a sidecar; for now
//! the executable is found on PATH (or set with `BGR_FFMPEG`).

use crate::{Error, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Part of the video to process, in seconds (both optional, like `--start`/`--duration`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Range {
    pub start: Option<f64>,
    pub duration: Option<f64>,
}

impl Range {
    fn args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(s) = self.start {
            a.extend(["-ss".into(), format!("{s}")]);
        }
        if let Some(d) = self.duration {
            a.extend(["-t".into(), format!("{d}")]);
        }
        a
    }
}

/// The ffmpeg executable to run.
pub fn ffmpeg_exe() -> String {
    std::env::var("BGR_FFMPEG").unwrap_or_else(|_| "ffmpeg".into())
}

/// Arguments for decoding the video, scaled to `width`×`height`, as raw RGB24 on stdout.
pub fn decode_args(video: &Path, range: Range, width: u32, height: u32) -> Vec<String> {
    let mut a: Vec<String> = vec!["-nostdin".into(), "-loglevel".into(), "error".into()];
    a.extend(range.args());
    a.extend(["-i".into(), video.display().to_string()]);
    a.extend([
        "-vf".into(),
        format!("scale={width}:{height}"),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "-".into(),
    ]);
    a
}

/// Arguments for encoding: colour and audio from `video`, 8-bit alpha frames (`width`×`height`)
/// from stdin, ProRes 4444 (`yuva444p10le`) + PCM audio into `out`.
pub fn encode_args(
    video: &Path,
    range: Range,
    width: u32,
    height: u32,
    frame_rate: (u32, u32),
    out: &Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-nostdin".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    a.extend(range.args());
    a.extend(["-i".into(), video.display().to_string()]);
    a.extend([
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "gray".into(),
        "-s".into(),
        format!("{width}x{height}"),
        "-r".into(),
        format!("{}/{}", frame_rate.0, frame_rate.1),
        "-i".into(),
        "-".into(),
        "-filter_complex".into(),
        "[0:v]setpts=PTS-STARTPTS,format=yuv444p10le[v];[1:v]format=gray[a];\
         [v][a]alphamerge,format=yuva444p10le[out]"
            .into(),
        "-map".into(),
        "[out]".into(),
        "-map".into(),
        "0:a?".into(),
        "-c:v".into(),
        "prores_ks".into(),
        "-profile:v".into(),
        "4444".into(),
        "-vendor".into(),
        "apl0".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        "-shortest".into(),
        out.display().to_string(),
    ]);
    a
}

/// A running ffmpeg process whose stderr is collected in the background.
pub struct Process {
    pub child: Child,
    stderr: Arc<Mutex<String>>,
    reader: Option<JoinHandle<()>>,
}

impl Process {
    /// Spawn ffmpeg with piped stdin/stdout as requested.
    pub fn spawn(args: &[String], stdin: bool, stdout: bool) -> Result<Self> {
        let exe = ffmpeg_exe();
        let mut child = Command::new(&exe)
            .args(args)
            .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
            .stdout(if stdout {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Error::ToolMissing { tool: "ffmpeg" },
                _ => Error::Ffmpeg(format!("could not start {exe}: {e}")),
            })?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let reader = child
            .stderr
            .take()
            .map(|s| spawn_collector(s, stderr.clone()));
        Ok(Self {
            child,
            stderr,
            reader,
        })
    }

    /// Wait for exit; error with ffmpeg's message on failure.
    pub fn finish(mut self, what: &str) -> Result<()> {
        let status = self
            .child
            .wait()
            .map_err(|e| Error::Ffmpeg(e.to_string()))?;
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        if status.success() {
            Ok(())
        } else {
            Err(Error::Ffmpeg(format!(
                "{what} failed ({status}): {}",
                self.stderr_text()
            )))
        }
    }

    /// Stop the process (used on cancel or error).
    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn stderr_text(&self) -> String {
        self.stderr
            .lock()
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }
}

fn spawn_collector(mut s: ChildStderr, into: Arc<Mutex<String>>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        if let Ok(mut g) = into.lock() {
            // Keep the tail only; ffmpeg errors are at the end.
            let start = buf.len().saturating_sub(4000);
            let start = (start..=buf.len())
                .find(|&i| buf.is_char_boundary(i))
                .unwrap_or(0);
            g.push_str(&buf[start..]);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_args() {
        assert!(Range::default().args().is_empty());
        let r = Range {
            start: Some(28.13),
            duration: Some(41.4),
        };
        assert_eq!(r.args(), vec!["-ss", "28.13", "-t", "41.4"]);
    }

    #[test]
    fn encode_args_match_reference_shape() {
        let a = encode_args(
            Path::new("in.mp4"),
            Range::default(),
            1920,
            1080,
            (25, 1),
            Path::new("o.mov"),
        );
        let s = a.join(" ");
        assert!(s.contains("-s 1920x1080 -r 25/1 -i -"));
        assert!(s.contains(
            "-c:v prores_ks -profile:v 4444 -vendor apl0 -c:a pcm_s16le -shortest o.mov"
        ));
        assert!(s.contains("-map 0:a?"));
    }
}
