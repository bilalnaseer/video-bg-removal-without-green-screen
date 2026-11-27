//! The export pipeline: decode → segment → shape matte → temporal blend → upscale → keep merge →
//! encode ProRes 4444 with the original audio. Replaces `reference/render.py`.

use crate::ffmpeg::{self, Process, Range};
use crate::keep;
use crate::matte::{
    merge_keep, processing_size, resize, shape_person, Matte, MatteParams, TemporalBlend,
};
use crate::probe::{self, VideoInfo};
use crate::segment::Segmenter;
use crate::{Error, Result, Settings};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// What to render.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub video: PathBuf,
    pub output: PathBuf,
    /// Keep mask PNG; `None` keeps only the person.
    pub keep_mask: Option<PathBuf>,
    /// Keep mask already in memory (e.g. painted in the app); used instead of `keep_mask`.
    pub keep_matte: Option<Matte>,
    pub settings: Settings,
    /// The ONNX person model.
    pub model: PathBuf,
    pub range: Range,
}

/// Progress, reported after every encoded frame.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    /// Frames written so far.
    pub frames: usize,
    /// Expected total, from the duration and frame rate (an estimate).
    pub total: Option<usize>,
    /// Frames per second so far.
    pub fps: f64,
}

/// Result of a finished render.
#[derive(Debug, Clone)]
pub struct RenderSummary {
    pub frames: usize,
    pub seconds: f64,
    pub output: PathBuf,
    pub info: VideoInfo,
}

/// Default output path: `<video stem>_bg_removed.mov` next to the video.
pub fn default_output(video: &Path) -> PathBuf {
    let stem = video
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    video.with_file_name(format!("{stem}_bg_removed.mov"))
}

/// Estimated number of frames in the range.
pub fn estimate_frames(info: &VideoInfo, range: Range) -> Option<usize> {
    let full = info.duration?;
    let start = range.start.unwrap_or(0.0).max(0.0);
    let len = range
        .duration
        .map_or(full - start, |d| d.min(full - start))
        .max(0.0);
    Some((len * info.fps()).round() as usize)
}

/// Run a render. Set `cancel` to stop early; the partial output file is then deleted.
pub fn render(
    opts: &RenderOptions,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(Progress),
) -> Result<RenderSummary> {
    if !opts.video.is_file() {
        return Err(Error::Io {
            path: opts.video.clone(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "video not found"),
        });
    }
    let info = probe::probe(&opts.video)?;
    let (sw, sh) = processing_size(info.width, info.height);
    let (w, h) = (info.width as usize, info.height as usize);
    let params = MatteParams::new(&opts.settings, sw, info.width);
    let keep = match (&opts.keep_matte, &opts.keep_mask) {
        (Some(m), _) => Some(keep::prepare(m, w, h, params.keep_sigma)),
        (None, Some(p)) => Some(keep::prepare(&keep::load(p)?, w, h, params.keep_sigma)),
        (None, None) => None,
    };
    let mut seg = Segmenter::new(&opts.model)?;

    let mut dec = Process::spawn(
        &ffmpeg::decode_args(&opts.video, opts.range, sw, sh),
        false,
        true,
    )?;
    let mut enc = match Process::spawn(
        &ffmpeg::encode_args(
            &opts.video,
            opts.range,
            info.width,
            info.height,
            info.frame_rate,
            &opts.output,
        ),
        true,
        false,
    ) {
        Ok(e) => e,
        Err(e) => {
            dec.kill();
            return Err(e);
        }
    };

    let total = estimate_frames(&info, opts.range);
    let started = Instant::now();
    let result = (|| -> Result<usize> {
        let mut stdout = dec.child.stdout.take().expect("decoder stdout");
        let mut stdin = enc.child.stdin.take().expect("encoder stdin");
        let mut temporal = TemporalBlend::new(params.temporal_weights);
        let mut frame = vec![0u8; sw as usize * sh as usize * 3];
        let mut written = 0usize;
        let mut emit = |m: Matte, stdin: &mut dyn Write| -> Result<()> {
            let full = resize(&m, w, h);
            let alpha = match &keep {
                Some(k) => merge_keep(&full, k),
                None => full,
            };
            stdin
                .write_all(&alpha.to_u8())
                .map_err(|e| Error::Ffmpeg(format!("writing to encoder: {e}")))?;
            written += 1;
            on_progress(Progress {
                frames: written,
                total,
                fps: written as f64 / started.elapsed().as_secs_f64(),
            });
            Ok(())
        };
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if !read_frame(&mut stdout, &mut frame)? {
                break;
            }
            let person = seg.person(&frame, sw as usize, sh as usize)?;
            if let Some(m) = temporal.push(shape_person(&person, &params)) {
                emit(m, &mut stdin)?;
            }
        }
        for m in temporal.finish() {
            emit(m, &mut stdin)?;
        }
        drop(stdin); // closes the pipe so the encoder can finish
        Ok(written)
    })();

    match result {
        Ok(frames) => {
            dec.finish("decoding")?;
            if let Err(e) = enc.finish("encoding") {
                let _ = std::fs::remove_file(&opts.output);
                return Err(e);
            }
            if frames == 0 {
                let _ = std::fs::remove_file(&opts.output);
                return Err(Error::Ffmpeg(
                    "no frames decoded (check --start/--duration)".into(),
                ));
            }
            Ok(RenderSummary {
                frames,
                seconds: started.elapsed().as_secs_f64(),
                output: opts.output.clone(),
                info,
            })
        }
        Err(e) => {
            let msg = enc.stderr_text();
            dec.kill();
            enc.kill();
            let _ = std::fs::remove_file(&opts.output);
            match e {
                Error::Ffmpeg(m) if !msg.is_empty() => {
                    Err(Error::Ffmpeg(format!("{m}; ffmpeg said: {msg}")))
                }
                e => Err(e),
            }
        }
    }
}

/// Fill `buf` with one frame; `Ok(false)` at a clean end of stream.
fn read_frame(r: &mut impl Read, buf: &mut [u8]) -> Result<bool> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Ffmpeg(format!("reading decoded frames: {e}"))),
        }
    }
    Ok(got == buf.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_output_name() {
        assert_eq!(
            default_output(Path::new("/v/MVI_2035.MP4")),
            PathBuf::from("/v/MVI_2035_bg_removed.mov")
        );
    }

    #[test]
    fn frame_estimate() {
        let info = VideoInfo {
            width: 1280,
            height: 720,
            frame_rate: (25, 1),
            pix_fmt: "yuv420p".into(),
            duration: Some(8.0),
            has_audio: false,
        };
        assert_eq!(estimate_frames(&info, Range::default()), Some(200));
        assert_eq!(
            estimate_frames(
                &info,
                Range {
                    start: Some(2.0),
                    duration: None
                }
            ),
            Some(150)
        );
        assert_eq!(
            estimate_frames(
                &info,
                Range {
                    start: Some(6.0),
                    duration: Some(5.0)
                }
            ),
            Some(50)
        );
    }
}
