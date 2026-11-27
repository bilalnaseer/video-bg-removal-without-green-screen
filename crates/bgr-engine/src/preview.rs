//! Preview session: random access to frames with the **same** matte maths as the export, so the
//! preview is exactly what gets rendered (PLAN §5.3, by construction instead of a shader port).
//!
//! Frames are decoded at the processing size (≤ 1280 px wide) by a sequential ffmpeg decoder that
//! restarts with an accurate seek when the request jumps. Each decoded frame is segmented once;
//! the RGB and the raw person confidence are cached (LRU, byte budget). Changing a slider only
//! re-runs the cheap matte ops on cached data.

use crate::ffmpeg::{self, Process, Range};
use crate::keep;
use crate::matte::{merge_keep, processing_size, resize, shape_person, Matte, MatteParams};
use crate::probe::{self, VideoInfo};
use crate::segment::Segmenter;
use crate::{Error, Result, Settings};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ChildStdout;
use std::sync::Arc;

/// Default cache budget for decoded frames + raw mattes.
pub const DEFAULT_CACHE_BYTES: usize = 512 * 1024 * 1024;
/// Forward gaps up to this many frames are read through instead of seeking.
const READ_THROUGH: usize = 12;

/// One decoded frame at preview size.
pub struct RawFrame {
    pub rgb: Vec<u8>,
    /// Person confidence (`1 − background`), 0..=65535. 16 bits, because the threshold
    /// smoothstep magnifies 8-bit rounding into visible (2/255) differences from the export.
    pub person: Vec<u16>,
}

struct Decoder {
    proc: Process,
    stdout: ChildStdout,
    next: usize,
}

/// A video opened for previewing.
pub struct PreviewSession {
    pub info: VideoInfo,
    /// Preview (processing) size.
    pub width: usize,
    pub height: usize,
    /// Number of frames (estimated from the duration until the end has been read).
    pub frame_count: usize,
    video: PathBuf,
    seg: Segmenter,
    decoder: Option<Decoder>,
    cache: HashMap<usize, Arc<RawFrame>>,
    lru: VecDeque<usize>,
    cache_bytes: usize,
    budget: usize,
    settings: Settings,
    params: MatteParams,
    shaped: HashMap<usize, Arc<Matte>>,
    keep_src: Option<Matte>,
    keep: Option<Matte>,
}

impl PreviewSession {
    /// Open a video for previewing with the given ONNX model.
    pub fn open(video: &Path, model: &Path) -> Result<Self> {
        let info = probe::probe(video)?;
        let (sw, sh) = processing_size(info.width, info.height);
        let frame_count = info
            .duration
            .map(|d| (d * info.fps()).round() as usize)
            .unwrap_or(0)
            .max(1);
        let settings = Settings::default();
        Ok(Self {
            params: MatteParams::new(&settings, sw, info.width),
            info,
            width: sw as usize,
            height: sh as usize,
            frame_count,
            video: video.to_path_buf(),
            seg: Segmenter::new(model)?,
            decoder: None,
            cache: HashMap::new(),
            lru: VecDeque::new(),
            cache_bytes: 0,
            budget: DEFAULT_CACHE_BYTES,
            settings,
            shaped: HashMap::new(),
            keep_src: None,
            keep: None,
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Change the effect settings (cheap: cached raw mattes are reused).
    pub fn set_settings(&mut self, s: Settings) {
        if s == self.settings {
            return;
        }
        let keep_changed = s.keep_feather != self.settings.keep_feather;
        self.settings = s;
        self.params = MatteParams::new(&s, self.width as u32, self.info.width);
        self.shaped.clear();
        if keep_changed {
            self.prepare_keep();
        }
    }

    /// Set (or clear) the keep mask, at any size; it is scaled to the preview size.
    pub fn set_keep_mask(&mut self, mask: Option<Matte>) {
        self.keep_src = mask;
        self.prepare_keep();
    }

    /// Load a keep mask PNG.
    pub fn load_keep_mask(&mut self, path: &Path) -> Result<()> {
        self.set_keep_mask(Some(keep::load(path)?));
        Ok(())
    }

    pub fn has_keep_mask(&self) -> bool {
        self.keep_src.is_some()
    }

    /// The keep mask as given (full resolution), if any.
    pub fn keep_mask(&self) -> Option<&Matte> {
        self.keep_src.as_ref()
    }

    /// The video file.
    pub fn video(&self) -> &Path {
        &self.video
    }

    fn prepare_keep(&mut self) {
        // The export feathers the keep mask at full resolution with sigma keepFeather/2; at the
        // preview size the same blur is scaled by k = preview width / source width.
        let k = self.width as f32 / self.info.width as f32;
        let sigma = self.params.keep_sigma.map(|s| (s * k).max(0.3));
        self.keep = self
            .keep_src
            .as_ref()
            .map(|m| keep::prepare(m, self.width, self.height, sigma));
    }

    /// Time of frame `n` in seconds.
    pub fn time_of(&self, n: usize) -> f64 {
        n as f64 / self.info.fps()
    }

    /// Decoded RGB + raw person confidence of frame `n` (cached).
    pub fn raw(&mut self, n: usize) -> Result<Arc<RawFrame>> {
        if let Some(f) = self.cache.get(&n).cloned() {
            self.touch(n);
            return Ok(f);
        }
        let need_seek = match &self.decoder {
            Some(d) => n < d.next || n > d.next + READ_THROUGH,
            None => true,
        };
        if need_seek {
            self.start_decoder(n)?;
        }
        loop {
            let idx = self.decoder.as_ref().expect("decoder").next;
            let mut rgb = vec![0u8; self.width * self.height * 3];
            let got = {
                let d = self.decoder.as_mut().expect("decoder");
                read_exact_or_eof(&mut d.stdout, &mut rgb)?
            };
            if !got {
                // End of the video: now we know the real frame count.
                if let Some(d) = self.decoder.take() {
                    d.proc.kill();
                }
                self.frame_count = idx.max(1);
                return Err(Error::Ffmpeg(format!(
                    "frame {n} is past the end ({idx} frames)"
                )));
            }
            self.decoder.as_mut().expect("decoder").next += 1;
            let frame = match self.cache.get(&idx).cloned() {
                Some(f) => f,
                None => {
                    let person = self
                        .seg
                        .person(&rgb, self.width, self.height)?
                        .data
                        .iter()
                        .map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16)
                        .collect();
                    let f = Arc::new(RawFrame { rgb, person });
                    self.insert(idx, f.clone());
                    f
                }
            };
            if idx == n {
                return Ok(frame);
            }
        }
    }

    fn start_decoder(&mut self, n: usize) -> Result<()> {
        if let Some(d) = self.decoder.take() {
            d.proc.kill();
        }
        // Seek half a frame early: ffmpeg outputs frames with pts ≥ start, so frame n comes first.
        let fps = self.info.fps();
        let start = if n == 0 {
            None
        } else {
            Some(((n as f64 - 0.5) / fps).max(0.0))
        };
        let args = ffmpeg::decode_args(
            &self.video,
            Range {
                start,
                duration: None,
            },
            self.width as u32,
            self.height as u32,
        );
        let mut proc = Process::spawn(&args, false, true)?;
        let stdout = proc.child.stdout.take().expect("decoder stdout");
        self.decoder = Some(Decoder {
            proc,
            stdout,
            next: n,
        });
        Ok(())
    }

    fn insert(&mut self, n: usize, f: Arc<RawFrame>) {
        self.cache_bytes += f.rgb.len() + f.person.len() * 2;
        self.cache.insert(n, f);
        self.lru.push_back(n);
        while self.cache_bytes > self.budget && self.lru.len() > 8 {
            if let Some(old) = self.lru.pop_front() {
                if let Some(f) = self.cache.remove(&old) {
                    self.cache_bytes -= f.rgb.len() + f.person.len() * 2;
                }
                self.shaped.remove(&old);
            }
        }
    }

    fn touch(&mut self, n: usize) {
        if let Some(pos) = self.lru.iter().position(|&x| x == n) {
            self.lru.remove(pos);
            self.lru.push_back(n);
        }
    }

    fn shaped(&mut self, n: usize) -> Result<Arc<Matte>> {
        if let Some(m) = self.shaped.get(&n) {
            return Ok(m.clone());
        }
        let raw = self.raw(n)?;
        let person = Matte {
            width: self.width,
            height: self.height,
            data: raw.person.iter().map(|&v| v as f32 / 65535.0).collect(),
        };
        let m = Arc::new(shape_person(&person, &self.params));
        if self.shaped.len() > 64 {
            self.shaped.clear();
        }
        self.shaped.insert(n, m.clone());
        Ok(m)
    }

    /// The person matte of frame `n` after the temporal blend, with the same timing as the
    /// export's `TemporalBlend`: neighbours before frame 0 are copies of frame 0, and the last
    /// two frames repeat frame `count − 3`.
    pub fn person_matte(&mut self, n: usize) -> Result<Matte> {
        let Some(w) = self.params.temporal_weights else {
            return Ok((*self.shaped(n)?).clone());
        };
        let count = self.frame_count;
        let j = if count >= 3 && n + 2 >= count {
            count - 3
        } else {
            n
        };
        let total: f32 = w.iter().sum();
        let mut data = vec![0.0f32; self.width * self.height];
        for (k, wk) in (-2i64..=2).zip(w) {
            let idx = (j as i64 + k).clamp(0, count.saturating_sub(1) as i64) as usize;
            let m = match self.shaped(idx) {
                Ok(m) => m,
                // The duration estimate may be one frame long; fall back to the centre frame.
                Err(_) => self.shaped(n)?,
            };
            for (d, v) in data.iter_mut().zip(&m.data) {
                *d += wk * v;
            }
        }
        data.iter_mut().for_each(|d| *d /= total);
        Ok(Matte {
            width: self.width,
            height: self.height,
            data,
        })
    }

    /// Final alpha (person ∪ keep) of frame `n` at preview size.
    pub fn alpha(&mut self, n: usize) -> Result<Matte> {
        let person = self.person_matte(n)?;
        Ok(match &self.keep {
            Some(k) => merge_keep(&person, k),
            None => person,
        })
    }

    /// RGBA of frame `n`: RGB = the video, A = the final alpha. This is what the viewer draws.
    pub fn rgba(&mut self, n: usize) -> Result<Vec<u8>> {
        let alpha = self.alpha(n)?.to_u8();
        let raw = self.raw(n)?;
        let mut out = Vec::with_capacity(self.width * self.height * 4);
        for (px, a) in raw.rgb.as_chunks::<3>().0.iter().zip(alpha) {
            out.extend_from_slice(px);
            out.push(a);
        }
        Ok(out)
    }

    /// Final alpha at full source resolution (for checking parity with the export).
    pub fn alpha_full(&mut self, n: usize, keep_full: Option<&Matte>) -> Result<Matte> {
        let person = resize(
            &self.person_matte(n)?,
            self.info.width as usize,
            self.info.height as usize,
        );
        Ok(match keep_full {
            Some(k) => merge_keep(&person, k),
            None => person,
        })
    }
}

impl Drop for PreviewSession {
    fn drop(&mut self) {
        if let Some(d) = self.decoder.take() {
            d.proc.kill();
        }
    }
}

fn read_exact_or_eof(r: &mut impl Read, buf: &mut [u8]) -> Result<bool> {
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
