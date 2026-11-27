//! Effect settings, compatible with the web preview's `bg-removal-preset.json`.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The person-matte and keep-mask settings.
///
/// Pixel values (`grow`, `feather`, `keep_feather`) are in **source-video pixels**.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Person confidence threshold, 0.05..=0.95.
    pub threshold: f32,
    /// Edge softness around the threshold, 0..=0.45.
    pub softness: f32,
    /// Grow (positive) or shrink (negative) the person matte, in px, -12..=12.
    pub grow: f32,
    /// Gaussian edge blur of the person matte, in px, 0..=12.
    pub feather: f32,
    /// Flicker smoothing (temporal blend strength), 0..=0.9.
    pub smoothing: f32,
    /// Gaussian edge blur of the keep mask, in px, 0..=8.
    pub keep_feather: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            softness: 0.12,
            grow: 0.0,
            feather: 2.0,
            smoothing: 0.4,
            keep_feather: 1.0,
        }
    }
}

/// (key, min, max) for each setting, matching the sliders in the web preview.
const RANGES: [(&str, f32, f32); 6] = [
    ("threshold", 0.05, 0.95),
    ("softness", 0.0, 0.45),
    ("grow", -12.0, 12.0),
    ("feather", 0.0, 12.0),
    ("smoothing", 0.0, 0.9),
    ("keepFeather", 0.0, 8.0),
];

impl Settings {
    /// Parse a preset JSON saved by the web preview. Unknown keys (preview background,
    /// video size, …) are ignored; missing keys keep their defaults; numbers are
    /// clamped to the slider ranges like the web preview does.
    pub fn from_preset_json(text: &str) -> Result<Self> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| Error::Preset(e.to_string()))?;
        let obj = value
            .as_object()
            .ok_or_else(|| Error::Preset("expected a JSON object".into()))?;
        let mut s = Self::default();
        for (key, min, max) in RANGES {
            let Some(v) = obj.get(key) else { continue };
            let n = match v {
                serde_json::Value::Number(n) => n.as_f64(),
                serde_json::Value::String(t) => t.trim().parse::<f64>().ok(),
                _ => None,
            }
            .ok_or_else(|| Error::Preset(format!("`{key}` is not a number")))?;
            let n = (n as f32).clamp(min, max);
            match key {
                "threshold" => s.threshold = n,
                "softness" => s.softness = n,
                "grow" => s.grow = n,
                "feather" => s.feather = n,
                "smoothing" => s.smoothing = n,
                _ => s.keep_feather = n,
            }
        }
        Ok(s)
    }

    /// Preset JSON in the web preview's format (`bg-removal-preset.json`), so files saved by the
    /// app load in the web page and in `render.py` too.
    pub fn to_preset_json(&self, video_size: Option<(u32, u32)>) -> String {
        let mut o = serde_json::json!({
            "effect": "keep-object-background-removal",
            "version": 1,
            "threshold": round(self.threshold),
            "softness": round(self.softness),
            "grow": round(self.grow),
            "feather": round(self.feather),
            "smoothing": round(self.smoothing),
            "keepFeather": round(self.keep_feather),
        });
        if let Some((w, h)) = video_size {
            o["videoSize"] = serde_json::json!([w, h]);
        }
        serde_json::to_string_pretty(&o).expect("preset json")
    }

    /// Load a preset file from disk.
    pub fn load_preset(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_preset_json(&text)
    }
}

/// f32 → f64 rounded to 4 decimals, so 0.12f32 is written as 0.12, not 0.11999999731779099.
fn round(v: f32) -> f64 {
    (v as f64 * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_round_trip() {
        let s = Settings {
            threshold: 0.62,
            grow: -3.0,
            keep_feather: 2.5,
            ..Settings::default()
        };
        let json = s.to_preset_json(Some((1920, 1080)));
        assert!(json.contains("\"softness\": 0.12"), "{json}");
        assert!(json.contains("\"effect\": \"keep-object-background-removal\""));
        assert_eq!(Settings::from_preset_json(&json).unwrap(), s);
    }

    #[test]
    fn defaults_match_reference() {
        let s = Settings::default();
        assert_eq!(
            (
                s.threshold,
                s.softness,
                s.grow,
                s.feather,
                s.smoothing,
                s.keep_feather
            ),
            (0.5, 0.12, 0.0, 2.0, 0.4, 1.0)
        );
    }

    #[test]
    fn parses_web_preset_and_ignores_extras() {
        let json = r##"{"effect":"keep-object-background-removal","version":1,
            "threshold":0.6,"softness":0.1,"grow":-2,"feather":3,"smoothing":0.5,
            "keepFeather":2,"bgBlur":18,"previewModel":"multiclass",
            "previewBackground":"transparent","previewColour":"#1f6feb","videoSize":[1280,720]}"##;
        let s = Settings::from_preset_json(json).unwrap();
        assert_eq!(s.threshold, 0.6);
        assert_eq!(s.grow, -2.0);
        assert_eq!(s.keep_feather, 2.0);
    }

    #[test]
    fn missing_keys_default_and_values_clamp() {
        let s = Settings::from_preset_json(r#"{"grow": 40, "threshold": "0.7"}"#).unwrap();
        assert_eq!(s.grow, 12.0);
        assert_eq!(s.threshold, 0.7);
        assert_eq!(s.feather, 2.0);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Settings::from_preset_json("[]").is_err());
        assert!(Settings::from_preset_json(r#"{"grow": true}"#).is_err());
        assert!(Settings::from_preset_json("not json").is_err());
    }
}
