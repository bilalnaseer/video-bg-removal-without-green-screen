//! Matte operations: the export-side source of truth for the effect.
//!
//! Each step mirrors the ffmpeg filter chain built by `matte_filters()` in
//! `reference/render.py`. Known approximations (to be bounded by the golden test):
//! - `gaussian_blur` is a true Gaussian; ffmpeg's `gblur` is an IIR approximation.
//! - `resize` uses Catmull-Rom; ffmpeg's `bicubic` scaler uses slightly different
//!   coefficients.
//! - Values stay `f32` throughout; ffmpeg rounds to 8 bits after every filter.

use crate::Settings;
use std::collections::VecDeque;

/// A single-channel matte with values in `0.0..=1.0`, row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct Matte {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Matte {
    /// A matte filled with `value`.
    pub fn filled(width: usize, height: usize, value: f32) -> Self {
        Self {
            width,
            height,
            data: vec![value; width * height],
        }
    }

    /// Build from 8-bit values (0 = transparent, 255 = opaque).
    pub fn from_u8(width: usize, height: usize, bytes: &[u8]) -> Self {
        assert_eq!(bytes.len(), width * height, "matte size mismatch");
        Self {
            width,
            height,
            data: bytes.iter().map(|&b| b as f32 / 255.0).collect(),
        }
    }

    /// Convert to 8-bit values, rounding to nearest.
    pub fn to_u8(&self) -> Vec<u8> {
        self.data
            .iter()
            .map(|&v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    }

    #[inline]
    fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.data[y * self.width + x]
    }
}

/// The size the model and matte run at: at most 1280 px wide, both sides even
/// (same rule as `render.py`).
pub fn processing_size(width: u32, height: u32) -> (u32, u32) {
    let mut sw = width.min(1280);
    sw -= sw % 2;
    let sh = ((height as f64 * sw as f64 / width as f64 / 2.0).round() as u32) * 2;
    (sw, sh)
}

/// Settings converted to the processing size (`k = processing width / source width`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatteParams {
    /// Number of 3×3 dilation (positive) or erosion (negative) passes.
    pub grow_steps: i32,
    pub lo: f32,
    pub hi: f32,
    /// Gaussian sigma of the person feather, if any.
    pub feather_sigma: Option<f32>,
    /// Temporal weights `(s², s, 1, s, s²)`, if smoothing is on.
    pub temporal_weights: Option<[f32; 5]>,
    /// Gaussian sigma of the keep-mask feather at full resolution, if any.
    pub keep_sigma: Option<f32>,
}

impl MatteParams {
    pub fn new(s: &Settings, processing_width: u32, source_width: u32) -> Self {
        let k = processing_width as f32 / source_width as f32;
        let lo = (s.threshold - s.softness).max(0.0);
        let hi = (s.threshold + s.softness + 0.002).min(1.0);
        let sm = s.smoothing;
        Self {
            grow_steps: (s.grow * k).round() as i32,
            lo,
            hi,
            feather_sigma: (s.feather > 0.0).then(|| (s.feather * k / 2.0).max(0.3)),
            temporal_weights: (sm >= 0.01).then_some([sm * sm, sm, 1.0, sm, sm * sm]),
            keep_sigma: (s.keep_feather > 0.0).then(|| s.keep_feather / 2.0),
        }
    }
}

/// One 3×3 max (dilate) or min (erode) pass, edges clamped (ffmpeg `dilation`/`erosion`).
pub fn morph3x3(m: &Matte, dilate: bool) -> Matte {
    let (w, h) = (m.width as isize, m.height as isize);
    let mut out = Vec::with_capacity(m.data.len());
    for y in 0..h {
        for x in 0..w {
            let mut v = m.at(x, y);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let n = m.at(x + dx, y + dy);
                    v = if dilate { v.max(n) } else { v.min(n) };
                }
            }
            out.push(v);
        }
    }
    Matte {
        width: m.width,
        height: m.height,
        data: out,
    }
}

/// Grow (`steps > 0`) or shrink (`steps < 0`) by repeated 3×3 passes.
pub fn grow(m: &Matte, steps: i32) -> Matte {
    let mut cur = m.clone();
    for _ in 0..steps.unsigned_abs() {
        cur = morph3x3(&cur, steps > 0);
    }
    cur
}

/// Hermite smoothstep between `lo` and `hi`, applied in place.
pub fn smoothstep(m: &mut Matte, lo: f32, hi: f32) {
    let span = (hi - lo).max(f32::EPSILON);
    for v in &mut m.data {
        let t = ((*v - lo) / span).clamp(0.0, 1.0);
        *v = t * t * (3.0 - 2.0 * t);
    }
}

fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let r = (sigma * 3.0).ceil().max(1.0) as isize;
    let mut k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Separable Gaussian blur with clamped edges.
pub fn gaussian_blur(m: &Matte, sigma: f32) -> Matte {
    if sigma <= 0.0 {
        return m.clone();
    }
    let k = gaussian_kernel(sigma);
    let r = (k.len() / 2) as isize;
    let (w, h) = (m.width as isize, m.height as isize);
    let mut tmp = vec![0.0f32; m.data.len()];
    for y in 0..h {
        for x in 0..w {
            tmp[(y * w + x) as usize] = k
                .iter()
                .enumerate()
                .map(|(i, kv)| kv * m.at(x + i as isize - r, y))
                .sum();
        }
    }
    let mid = Matte {
        width: m.width,
        height: m.height,
        data: tmp,
    };
    let mut out = vec![0.0f32; m.data.len()];
    for y in 0..h {
        for x in 0..w {
            out[(y * w + x) as usize] = k
                .iter()
                .enumerate()
                .map(|(i, kv)| kv * mid.at(x, y + i as isize - r))
                .sum();
        }
    }
    Matte {
        width: m.width,
        height: m.height,
        data: out,
    }
}

/// Per-frame shaping: grow/shrink → smoothstep → feather. `raw` is the person
/// confidence (1 − background confidence) at processing size.
pub fn shape_person(raw: &Matte, p: &MatteParams) -> Matte {
    let mut m = grow(raw, p.grow_steps);
    smoothstep(&mut m, p.lo, p.hi);
    match p.feather_sigma {
        Some(s) => gaussian_blur(&m, s),
        None => m,
    }
}

/// Streaming centred 5-frame temporal blend, identical in timing to `render.py`'s
/// `tmix=frames=5 … ,trim=start_frame=2, … ,tpad=stop=2:stop_mode=clone`:
///
/// - output `j` = Σ w·frame[j−2..=j+2] / Σw, where frames before the start are copies of
///   the first frame (ffmpeg `tmix` fills its history that way);
/// - the last two outputs repeat output `n−3`.
///
/// Push frames in order with [`push`](Self::push); call [`finish`](Self::finish) at the
/// end. Every pushed frame produces exactly one output overall.
#[derive(Debug)]
pub struct TemporalBlend {
    weights: Option<[f32; 5]>,
    window: VecDeque<Matte>,
    last: Option<Matte>,
    pushed: usize,
    emitted: usize,
}

impl TemporalBlend {
    pub fn new(weights: Option<[f32; 5]>) -> Self {
        Self {
            weights,
            window: VecDeque::with_capacity(5),
            last: None,
            pushed: 0,
            emitted: 0,
        }
    }

    /// Add the next shaped frame; returns an output frame when one is ready.
    pub fn push(&mut self, frame: Matte) -> Option<Matte> {
        self.pushed += 1;
        let Some(w) = self.weights else {
            self.emitted += 1;
            return Some(frame);
        };
        if self.window.is_empty() {
            // ffmpeg's tmix starts with its history filled with the first frame.
            self.window.extend(std::iter::repeat_n(frame.clone(), 4));
        }
        if self.window.len() == 5 {
            self.window.pop_front();
        }
        self.window.push_back(frame);
        let total: f32 = w.iter().sum();
        let newest = &self.window[self.window.len() - 1];
        let mut data = vec![0.0f32; newest.data.len()];
        // weights[0] applies to the newest frame (ffmpeg's order; the weights are symmetric).
        for (wi, f) in w.iter().zip(self.window.iter().rev()) {
            for (d, v) in data.iter_mut().zip(&f.data) {
                *d += wi * v;
            }
        }
        data.iter_mut().for_each(|d| *d /= total);
        let mixed = Matte {
            width: newest.width,
            height: newest.height,
            data,
        };
        self.last = Some(mixed.clone());
        if self.pushed >= 3 {
            self.emitted += 1;
            Some(mixed)
        } else {
            None
        }
    }

    /// Flush the remaining outputs (copies of the last blended frame).
    pub fn finish(&mut self) -> Vec<Matte> {
        let mut out = Vec::new();
        if let Some(last) = &self.last {
            while self.emitted < self.pushed {
                out.push(last.clone());
                self.emitted += 1;
            }
        }
        out
    }
}

/// Resize a matte with Catmull-Rom (bicubic) filtering.
pub fn resize(m: &Matte, width: usize, height: usize) -> Matte {
    if m.width == width && m.height == height {
        return m.clone();
    }
    let img: image::ImageBuffer<image::Luma<f32>, Vec<f32>> =
        image::ImageBuffer::from_raw(m.width as u32, m.height as u32, m.data.clone())
            .expect("matte buffer size");
    let out = image::imageops::resize(
        &img,
        width as u32,
        height as u32,
        image::imageops::FilterType::CatmullRom,
    );
    let mut data = out.into_raw();
    data.iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    Matte {
        width,
        height,
        data,
    }
}

/// `alpha = max(person, keep)` (ffmpeg `blend=all_mode=lighten`).
pub fn merge_keep(person: &Matte, keep: &Matte) -> Matte {
    assert_eq!(
        (person.width, person.height),
        (keep.width, keep.height),
        "size mismatch"
    );
    let data = person
        .data
        .iter()
        .zip(&keep.data)
        .map(|(a, b)| a.max(*b))
        .collect();
    Matte {
        width: person.width,
        height: person.height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn processing_size_matches_reference() {
        assert_eq!(processing_size(1280, 720), (1280, 720));
        assert_eq!(processing_size(1920, 1080), (1280, 720));
        assert_eq!(processing_size(3840, 2160), (1280, 720));
        assert_eq!(processing_size(1081, 1921), (1080, 1920));
        assert_eq!(processing_size(640, 480), (640, 480));
    }

    #[test]
    fn params_scale_pixel_settings() {
        let s = Settings {
            grow: 3.0,
            feather: 2.0,
            ..Settings::default()
        };
        let p = MatteParams::new(&s, 1280, 1920);
        assert_eq!(p.grow_steps, 2); // 3 * 2/3 = 2
        assert!(approx(
            p.feather_sigma.unwrap(),
            2.0 * (1280.0 / 1920.0) / 2.0,
            1e-6
        ));
        assert!(approx(p.lo, 0.38, 1e-6));
        assert!(approx(p.hi, 0.622, 1e-6));
        let w = p.temporal_weights.unwrap();
        for (a, b) in w.iter().zip([0.16, 0.4, 1.0, 0.4, 0.16]) {
            assert!(approx(*a, b, 1e-6), "{a} vs {b}");
        }
        assert_eq!(p.keep_sigma, Some(0.5));
        let off = Settings {
            feather: 0.0,
            smoothing: 0.0,
            keep_feather: 0.0,
            ..Settings::default()
        };
        let p = MatteParams::new(&off, 1280, 1280);
        assert_eq!(
            (p.feather_sigma, p.temporal_weights, p.keep_sigma),
            (None, None, None)
        );
        let tiny = Settings {
            feather: 0.1,
            ..Settings::default()
        };
        assert_eq!(MatteParams::new(&tiny, 1280, 1280).feather_sigma, Some(0.3));
    }

    #[test]
    fn grow_and_shrink_a_single_pixel() {
        let mut m = Matte::filled(5, 5, 0.0);
        m.data[12] = 1.0; // centre
        let g = grow(&m, 1);
        assert_eq!(g.data.iter().filter(|&&v| v == 1.0).count(), 9);
        let g2 = grow(&m, 2);
        assert_eq!(g2.data.iter().filter(|&&v| v == 1.0).count(), 25);
        assert_eq!(grow(&g, -1), m);
        assert_eq!(grow(&m, 0), m);
    }

    #[test]
    fn smoothstep_values() {
        let mut m = Matte {
            width: 5,
            height: 1,
            data: vec![0.0, 0.3, 0.5, 0.7, 1.0],
        };
        smoothstep(&mut m, 0.3, 0.7);
        let want = [0.0, 0.0, 0.5, 1.0, 1.0];
        for (a, b) in m.data.iter().zip(want) {
            assert!(approx(*a, b, 1e-6), "{a} vs {b}");
        }
        let mut q = Matte {
            width: 1,
            height: 1,
            data: vec![0.4],
        };
        smoothstep(&mut q, 0.3, 0.7); // t = .25 → .15625
        assert!(approx(q.data[0], 0.15625, 1e-6));
    }

    #[test]
    fn blur_preserves_mass_and_flat_fields() {
        let flat = Matte::filled(9, 7, 0.6);
        assert!(gaussian_blur(&flat, 2.0)
            .data
            .iter()
            .all(|v| approx(*v, 0.6, 1e-5)));
        let mut dot = Matte::filled(21, 21, 0.0);
        dot.data[10 * 21 + 10] = 1.0;
        let b = gaussian_blur(&dot, 1.5);
        let sum: f32 = b.data.iter().sum();
        assert!(approx(sum, 1.0, 1e-4));
        assert!(b.data[10 * 21 + 10] < 1.0 && b.data[10 * 21 + 11] > 0.0);
        assert!(approx(b.data[10 * 21 + 9], b.data[10 * 21 + 11], 1e-6));
    }

    fn run_temporal(values: &[f32], s: Option<f32>) -> Vec<f32> {
        let w = s.map(|s| [s * s, s, 1.0, s, s * s]);
        let mut t = TemporalBlend::new(w);
        let mut out: Vec<f32> = values
            .iter()
            .filter_map(|&v| t.push(Matte::filled(1, 1, v)))
            .map(|m| m.data[0])
            .collect();
        out.extend(t.finish().into_iter().map(|m| m.data[0]));
        out
    }

    /// Numbers measured with ffmpeg 8:
    /// `tmix=frames=5:weights='.25 .5 1 .5 .25',trim=start_frame=2,setpts=PTS-STARTPTS,
    ///  tpad=stop=2:stop_mode=clone` over 8 gray frames. The second case starts above 0, which
    /// shows that missing history is filled with copies of the first frame (not zeros).
    #[test]
    fn temporal_matches_ffmpeg_reference() {
        let cases: [([u8; 8], [u8; 8]); 2] = [
            (
                [0, 40, 80, 120, 160, 200, 240, 250],
                [16, 44, 80, 120, 160, 197, 197, 197],
            ),
            (
                [100, 140, 180, 200, 220, 240, 250, 60],
                [116, 142, 172, 198, 219, 216, 216, 216],
            ),
        ];
        for (input, want) in cases {
            let input: Vec<f32> = input.iter().map(|&v| v as f32 / 255.0).collect();
            let out = run_temporal(&input, Some(0.5));
            assert_eq!(out.len(), want.len());
            for (a, b) in out.iter().zip(want) {
                assert!(
                    ((a * 255.0) - b as f32).abs() <= 0.5,
                    "{} vs {b}",
                    a * 255.0
                );
            }
        }
    }

    #[test]
    fn temporal_off_is_passthrough_and_counts_match() {
        assert_eq!(run_temporal(&[0.1, 0.2, 0.3], None), vec![0.1, 0.2, 0.3]);
        assert_eq!(run_temporal(&[0.5], Some(0.4)).len(), 1);
        assert_eq!(run_temporal(&[0.5, 0.5], Some(0.4)).len(), 2);
        assert!(run_temporal(&[], Some(0.4)).is_empty());
    }

    #[test]
    fn resize_and_merge() {
        let m = Matte::filled(4, 2, 0.25);
        let r = resize(&m, 8, 4);
        assert_eq!((r.width, r.height), (8, 4));
        assert!(r.data.iter().all(|v| approx(*v, 0.25, 1e-5)));
        let keep = Matte {
            width: 2,
            height: 1,
            data: vec![0.0, 0.9],
        };
        let person = Matte {
            width: 2,
            height: 1,
            data: vec![0.4, 0.2],
        };
        assert_eq!(merge_keep(&person, &keep).data, vec![0.4, 0.9]);
    }

    #[test]
    fn u8_round_trip() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(Matte::from_u8(256, 1, &bytes).to_u8(), bytes);
    }
}
