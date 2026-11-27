//! Shared helpers for the integration tests.

use std::path::PathBuf;
use std::process::Command;

/// The repository root.
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ONNX model, if it and ffmpeg are available. Tests that need them skip when they are
/// missing, unless `BGR_REQUIRE_MODEL` is set (as in CI), in which case they fail.
pub fn model_and_ffmpeg(test: &str) -> Option<PathBuf> {
    let model = root().join("models/selfie_multiclass.onnx");
    let ffmpeg = Command::new("ffmpeg").arg("-version").output().is_ok();
    if model.is_file() && ffmpeg {
        return Some(model);
    }
    let why = format!(
        "{test}: model present = {}, ffmpeg present = {ffmpeg}",
        model.is_file()
    );
    if std::env::var_os("BGR_REQUIRE_MODEL").is_some() {
        panic!("{why} (BGR_REQUIRE_MODEL is set)");
    }
    eprintln!("{why}; skipping");
    None
}
