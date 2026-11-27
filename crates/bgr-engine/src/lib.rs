//! Background removal engine.
//!
//! The matte maths in [`matte`] is the source of truth for export; it mirrors
//! `reference/render.py` (and the WebGL shader in `reference/web-preview.html`):
//!
//! ```text
//! person = 1 − background confidence
//! person = grow/shrink(person, grow px)
//! person = smoothstep(thr − soft, thr + soft, person)
//! person = blur(person, feather px)
//! person = temporal blend(person, neighbours, smoothing)
//! alpha  = max(person, blur(keep_mask, keep feather px))
//! ```

pub mod error;
pub mod ffmpeg;
pub mod keep;
pub mod matte;
pub mod preview;
pub mod probe;
pub mod render;
pub mod segment;
pub mod settings;

pub use error::{Error, Result};
pub use matte::Matte;
pub use settings::Settings;
