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
