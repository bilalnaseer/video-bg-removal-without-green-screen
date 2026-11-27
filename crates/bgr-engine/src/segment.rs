//! Person segmentation with the MediaPipe *selfie multiclass 256×256* model converted to ONNX.
//!
//! Reproduces MediaPipe's CPU pipeline (found and checked by `tools/compare_model.py`;
//! mean difference 0.02/255, max 5.3/255 on `reference/sample.mp4`):
//! 1. bilinear resize of the RGB frame to 256×256 with **top-left** pixel mapping
//!    (`src = dst · in/out`);
//! 2. normalise to −1..1 (`v / 127.5 − 1`), NHWC float32;
//! 3. softmax over the 6 classes (background, hair, body-skin, face-skin, clothes, others);
//! 4. bilinear resize of the background channel back to the frame size with **half-pixel**
//!    mapping.
//!
//! The person confidence is `1 − background`.

use crate::matte::Matte;
use crate::{Error, Result};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;
use std::sync::Mutex;

/// Model input/output side length.
pub const MODEL_SIZE: usize = 256;
/// Number of output classes; channel 0 is background.
pub const CLASSES: usize = 6;

fn model_err(e: impl std::fmt::Display) -> Error {
    Error::Model(e.to_string())
}

/// ONNX Runtime allows one environment per process; every `Segmenter` shares it.
fn environment() -> Result<Environment> {
    static ENV: Mutex<Option<Environment>> = Mutex::new(None);
    let mut slot = ENV
        .lock()
        .map_err(|_| Error::Model("environment lock poisoned".into()))?;
    if let Some(env) = slot.as_ref() {
        return Ok(env.clone());
    }
    let env = ort::init().with_name("bgr").build().map_err(model_err)?;
    *slot = Some(env.clone());
    Ok(env)
}

/// A loaded segmentation model.
pub struct Segmenter {
    session: Session,
    _env: Environment,
}

impl Segmenter {
    /// Load the ONNX model (CPU execution provider for now).
    pub fn new(model: &Path) -> Result<Self> {
        if !model.is_file() {
            return Err(Error::Model(format!(
                "model not found: {} (run tools/fetch_model.sh and tools/convert_model.py)",
                model.display()
            )));
        }
        let env = environment()?;
        let session = Session::builder(&env)
            .map_err(model_err)?
            .commit_from_file(model)
            .map_err(model_err)?;
        Ok(Self { session, _env: env })
    }

    /// Background probability at 256×256.
    pub fn background_256(&mut self, rgb: &[u8], width: usize, height: usize) -> Result<Matte> {
        let input = preprocess(rgb, width, height);
        let tensor =
            Tensor::from_array(([1usize, MODEL_SIZE, MODEL_SIZE, 3], input)).map_err(model_err)?;
        let outputs = self.session.run(ort::inputs![tensor]).map_err(model_err)?;
        let (shape, logits) = outputs[0].try_extract_tensor::<f32>().map_err(model_err)?;
        if logits.len() != MODEL_SIZE * MODEL_SIZE * CLASSES {
            return Err(Error::Model(format!("unexpected output shape {shape:?}")));
        }
        Ok(Matte {
            width: MODEL_SIZE,
            height: MODEL_SIZE,
            data: logits
                .as_chunks::<CLASSES>()
                .0
                .iter()
                .map(|c| softmax_first(c))
                .collect(),
        })
    }

    /// Background probability at the frame size (what MediaPipe's confidence mask 0 holds).
    pub fn background(&mut self, rgb: &[u8], width: usize, height: usize) -> Result<Matte> {
        let small = self.background_256(rgb, width, height)?;
        Ok(resize_bilinear_half(&small, width, height))
    }

    /// Person confidence (`1 − background`) at the frame size: the raw input of the matte ops.
    pub fn person(&mut self, rgb: &[u8], width: usize, height: usize) -> Result<Matte> {
        let mut m = self.background(rgb, width, height)?;
        m.data.iter_mut().for_each(|v| *v = 1.0 - *v);
        Ok(m)
    }
}

/// Softmax probability of class 0 among the given logits.
fn softmax_first(logits: &[f32]) -> f32 {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let sum: f32 = logits.iter().map(|v| (v - max).exp()).sum();
    (logits[0] - max).exp() / sum
}

/// Source indices and weights for one axis of a bilinear resize.
fn axis(n_out: usize, n_in: usize, half_pixel: bool) -> Vec<(usize, usize, f32)> {
    let scale = n_in as f64 / n_out as f64;
    (0..n_out)
        .map(|o| {
            let c = if half_pixel {
                (o as f64 + 0.5) * scale - 0.5
            } else {
                o as f64 * scale
            };
            let c = c.clamp(0.0, (n_in - 1) as f64);
            let i0 = c.floor() as usize;
            (i0, (i0 + 1).min(n_in - 1), (c - i0 as f64) as f32)
        })
        .collect()
}

/// RGB24 frame → 256×256×3 float32 in −1..1, MediaPipe's top-left-mapped bilinear resize.
pub fn preprocess(rgb: &[u8], width: usize, height: usize) -> Vec<f32> {
    assert_eq!(rgb.len(), width * height * 3, "frame size mismatch");
    let ys = axis(MODEL_SIZE, height, false);
    let xs = axis(MODEL_SIZE, width, false);
    let px = |x: usize, y: usize, c: usize| rgb[(y * width + x) * 3 + c] as f32;
    let mut out = Vec::with_capacity(MODEL_SIZE * MODEL_SIZE * 3);
    for &(y0, y1, fy) in &ys {
        for &(x0, x1, fx) in &xs {
            for c in 0..3 {
                let top = px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx;
                let bot = px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx;
                out.push((top * (1.0 - fy) + bot * fy) / 127.5 - 1.0);
            }
        }
    }
    out
}

/// Bilinear resize with half-pixel mapping and clamped edges (MediaPipe's mask upscale).
pub fn resize_bilinear_half(m: &Matte, width: usize, height: usize) -> Matte {
    let ys = axis(height, m.height, true);
    let xs = axis(width, m.width, true);
    let at = |x: usize, y: usize| m.data[y * m.width + x];
    let mut data = Vec::with_capacity(width * height);
    for &(y0, y1, fy) in &ys {
        for &(x0, x1, fx) in &xs {
            let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
            let bot = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
            data.push(top * (1.0 - fy) + bot * fy);
        }
    }
    Matte {
        width,
        height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn softmax_first_is_a_probability() {
        assert!((softmax_first(&[0.0; 6]) - 1.0 / 6.0).abs() < 1e-6);
        assert!(softmax_first(&[10.0, 0.0, 0.0, 0.0, 0.0, 0.0]) > 0.99);
        assert!(softmax_first(&[1000.0, 0.0, 0.0, 0.0, 0.0, 0.0]).is_finite());
    }

    #[test]
    fn preprocess_uses_top_left_mapping_and_range() {
        // 512 px wide gradient: top-left mapping samples source x = 2·dst exactly.
        let (w, h) = (512, 2);
        let rgb: Vec<u8> = (0..h)
            .flat_map(|_| (0..w).flat_map(|x| [(x / 2) as u8, 0, 255]))
            .collect();
        let t = preprocess(&rgb, w, h);
        assert_eq!(t.len(), 256 * 256 * 3);
        assert!((t[0] - (-1.0)).abs() < 1e-6); // R = 0
        assert!((t[2] - 1.0).abs() < 1e-6); // B = 255
        assert!((t[3 * 10] - (10.0 / 127.5 - 1.0)).abs() < 1e-5); // dst x=10 ← src x=20 → R=10
    }

    #[test]
    fn upscale_half_pixel_keeps_flat_and_centres() {
        let m = Matte {
            width: 2,
            height: 1,
            data: vec![0.0, 1.0],
        };
        let r = resize_bilinear_half(&m, 4, 1);
        assert_eq!(r.data, vec![0.0, 0.25, 0.75, 1.0]);
    }
}
