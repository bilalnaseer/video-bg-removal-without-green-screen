//! Keep mask: the areas (laptop, mic, desk…) that stay opaque regardless of the person model.
//! Compatible with the web preview's `keep_mask.png` (8-bit gray, white = keep).

use crate::matte::{gaussian_blur, resize, Matte};
use crate::{Error, Result};
use std::path::Path;

/// Load a keep mask PNG (any colour type; converted to 8-bit luma like ffmpeg `format=gray`).
pub fn load(path: &Path) -> Result<Matte> {
    let img = image::open(path)
        .map_err(|source| Error::Image {
            path: path.to_path_buf(),
            source,
        })?
        .into_luma8();
    let (w, h) = img.dimensions();
    Ok(Matte::from_u8(w as usize, h as usize, img.as_raw()))
}

/// Scale the mask to the video size and feather it (`keep_sigma` is in full-res pixels).
pub fn prepare(mask: &Matte, width: usize, height: usize, keep_sigma: Option<f32>) -> Matte {
    let m = resize(mask, width, height);
    match keep_sigma {
        Some(s) => gaussian_blur(&m, s),
        None => m,
    }
}

/// Save a keep mask as an 8-bit grayscale PNG (white = keep), the format the web preview and
/// `render.py` use.
pub fn save(mask: &Matte, path: &Path) -> Result<()> {
    image::GrayImage::from_raw(mask.width as u32, mask.height as u32, mask.to_u8())
        .expect("mask size")
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|source| Error::Image {
            path: path.to_path_buf(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip() {
        let mut m = Matte::filled(7, 3, 0.0);
        m.data[4] = 1.0;
        m.data[10] = 0.5;
        let p = std::env::temp_dir().join(format!("bgr-keep-{}.png", std::process::id()));
        save(&m, &p).unwrap();
        let back = load(&p).unwrap();
        std::fs::remove_file(&p).ok();
        assert_eq!(back.to_u8(), m.to_u8());
    }
}
