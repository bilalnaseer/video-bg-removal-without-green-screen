//! Desktop app shell (Tauri 2). The UI (app/ui) draws frames; all video work happens here,
//! in `bgr-engine`, with the same code as the export.
//!
//! Frames reach the UI through the `bgr://` protocol (`/frame/<n>`) as raw RGBA bytes
//! (RGB = video, A = final alpha) at the preview size: binary, no JSON or base64.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bgr_engine::ffmpeg::Range;
use bgr_engine::matte::Matte;
use bgr_engine::preview::PreviewSession;
use bgr_engine::render::{self, RenderOptions};
use bgr_engine::{keep, Settings};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::http::{Response, StatusCode};
use tauri::ipc::{InvokeBody, Request};
use tauri::{Emitter, Manager, State};

const MODEL_FILE: &str = "selfie_multiclass.onnx";

/// The open video, shared by commands and the frame protocol.
#[derive(Default, Clone)]
struct AppState(Arc<Mutex<Option<PreviewSession>>>);

/// The running export, if any.
#[derive(Default)]
struct ExportState {
    running: Mutex<bool>,
    cancel: Arc<AtomicBool>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExportProgress {
    frames: usize,
    total: Option<usize>,
    fps: f64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExportDone {
    output: String,
    frames: usize,
    seconds: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoMeta {
    path: String,
    name: String,
    width: u32,
    height: u32,
    preview_width: usize,
    preview_height: usize,
    fps: f64,
    frame_count: usize,
    duration: Option<f64>,
    has_audio: bool,
    /// Settings in effect (from bg-removal-preset.json next to the video, if found).
    settings: Settings,
    preset_path: Option<String>,
    keep_mask_path: Option<String>,
    default_export: String,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn beside(video: &Path, name: &str) -> Option<PathBuf> {
    let p = video.parent()?.join(name);
    p.is_file().then_some(p)
}

fn find_model(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join("models").join(MODEL_FILE));
    }
    // Development: the repository's models folder.
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../models")
            .join(MODEL_FILE),
    );
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        "The person model is missing. Run tools/fetch_model.sh and tools/convert_model.py.".into()
    })
}

#[tauri::command]
fn open_video(
    app: tauri::AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<VideoMeta, String> {
    let video = PathBuf::from(&path);
    let model = find_model(&app)?;
    let mut session = PreviewSession::open(&video, &model).map_err(err)?;
    let preset_path = beside(&video, "bg-removal-preset.json");
    if let Some(p) = &preset_path {
        if let Ok(s) = Settings::load_preset(p) {
            session.set_settings(s);
        }
    }
    let keep_mask_path = beside(&video, "keep_mask.png");
    if let Some(p) = &keep_mask_path {
        session.load_keep_mask(p).map_err(err)?;
    }
    // Decode + segment the first frame now, so errors show up here rather than in the viewer.
    session.raw(0).map_err(err)?;
    let meta = VideoMeta {
        name: video
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        width: session.info.width,
        height: session.info.height,
        preview_width: session.width,
        preview_height: session.height,
        fps: session.info.fps(),
        frame_count: session.frame_count,
        duration: session.info.duration,
        has_audio: session.info.has_audio,
        settings: session.settings(),
        preset_path: preset_path.map(|p| p.display().to_string()),
        keep_mask_path: keep_mask_path.map(|p| p.display().to_string()),
        default_export: render::default_output(&video).display().to_string(),
    };
    *state.0.lock().map_err(err)? = Some(session);
    Ok(meta)
}

fn with_session<T>(
    state: &State<AppState>,
    f: impl FnOnce(&mut PreviewSession) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = state.0.lock().map_err(err)?;
    let session = guard.as_mut().ok_or("No video is open")?;
    f(session)
}

#[tauri::command]
fn set_settings(state: State<AppState>, settings: Settings) -> Result<(), String> {
    with_session(&state, |s| {
        s.set_settings(settings);
        Ok(())
    })
}

#[tauri::command]
fn load_keep_mask(state: State<AppState>, path: String) -> Result<(), String> {
    with_session(&state, |s| s.load_keep_mask(Path::new(&path)).map_err(err))
}

#[tauri::command]
fn clear_keep_mask(state: State<AppState>) -> Result<(), String> {
    with_session(&state, |s| {
        s.set_keep_mask(None);
        Ok(())
    })
}

#[tauri::command]
fn load_preset(path: String) -> Result<Settings, String> {
    Settings::load_preset(Path::new(&path)).map_err(err)
}

#[tauri::command]
fn save_preset(state: State<AppState>, path: String, settings: Settings) -> Result<(), String> {
    let size = state
        .0
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| (s.info.width, s.info.height)));
    std::fs::write(&path, settings.to_preset_json(size)).map_err(err)
}

/// Keep mask from the UI's paint canvas. Raw body: width (u32 LE), height (u32 LE), then
/// width×height gray bytes (white = keep). Width 0 clears the mask.
#[tauri::command]
fn set_keep_mask(state: State<AppState>, request: Request) -> Result<(), String> {
    let InvokeBody::Raw(body) = request.body() else {
        return Err("expected raw bytes".into());
    };
    if body.len() < 8 {
        return Err("keep mask: short body".into());
    }
    let w = u32::from_le_bytes(body[0..4].try_into().unwrap()) as usize;
    let h = u32::from_le_bytes(body[4..8].try_into().unwrap()) as usize;
    let mask = if w == 0 {
        None
    } else {
        if body.len() != 8 + w * h {
            return Err(format!(
                "keep mask: expected {} bytes, got {}",
                8 + w * h,
                body.len()
            ));
        }
        Some(Matte::from_u8(w, h, &body[8..]))
    };
    with_session(&state, |s| {
        s.set_keep_mask(mask);
        Ok(())
    })
}

/// The current keep mask in the same raw layout as `set_keep_mask` (empty if none), scaled to
/// the video size so the UI can keep editing it.
#[tauri::command]
fn get_keep_mask(state: State<AppState>) -> Result<tauri::ipc::Response, String> {
    with_session(&state, |s| {
        let (w, h) = (s.info.width as usize, s.info.height as usize);
        let Some(m) = s.keep_mask() else {
            return Ok(tauri::ipc::Response::new(Vec::new()));
        };
        let m = bgr_engine::matte::resize(m, w, h);
        let mut out = Vec::with_capacity(8 + w * h);
        out.extend_from_slice(&(w as u32).to_le_bytes());
        out.extend_from_slice(&(h as u32).to_le_bytes());
        out.extend_from_slice(&m.to_u8());
        Ok(tauri::ipc::Response::new(out))
    })
}

#[tauri::command]
fn save_keep_mask(state: State<AppState>, path: String) -> Result<(), String> {
    with_session(&state, |s| {
        let m = s.keep_mask().ok_or("There is no keep mask to save")?;
        keep::save(m, Path::new(&path)).map_err(err)
    })
}

/// Start exporting frames `start..=end` (whole clip when both are null) to `path`.
/// Emits `export-progress`, then `export-done` or `export-error`.
#[tauri::command]
fn start_export(
    app: tauri::AppHandle,
    state: State<AppState>,
    export: State<ExportState>,
    path: String,
    start: Option<usize>,
    end: Option<usize>,
) -> Result<(), String> {
    let mut running = export.running.lock().map_err(err)?;
    if *running {
        return Err("An export is already running".into());
    }
    let model = find_model(&app)?;
    let opts = with_session(&state, |s| {
        let fps = s.info.fps();
        let range = match (start, end) {
            (None, None) => Range::default(),
            (a, b) => {
                let a = a.unwrap_or(0);
                let b = b.unwrap_or(s.frame_count.saturating_sub(1)).max(a);
                Range {
                    start: Some(a as f64 / fps),
                    duration: Some((b - a + 1) as f64 / fps),
                }
            }
        };
        Ok(RenderOptions {
            video: s.video().to_path_buf(),
            output: PathBuf::from(&path),
            keep_mask: None,
            keep_matte: s.keep_mask().cloned(),
            settings: s.settings(),
            model,
            range,
        })
    })?;
    *running = true;
    export.cancel.store(false, Ordering::Relaxed);
    let cancel = export.cancel.clone();
    let app2 = app.clone();
    std::thread::spawn(move || {
        let mut last = std::time::Instant::now();
        let result = render::render(&opts, &cancel, |p| {
            if last.elapsed().as_millis() >= 100 || Some(p.frames) == p.total {
                last = std::time::Instant::now();
                let _ = app2.emit(
                    "export-progress",
                    ExportProgress {
                        frames: p.frames,
                        total: p.total,
                        fps: p.fps,
                    },
                );
            }
        });
        let state = app2.state::<ExportState>();
        if let Ok(mut r) = state.running.lock() {
            *r = false;
        }
        match result {
            Ok(s) => {
                let _ = app2.emit(
                    "export-done",
                    ExportDone {
                        output: s.output.display().to_string(),
                        frames: s.frames,
                        seconds: s.seconds,
                    },
                );
            }
            Err(bgr_engine::Error::Cancelled) => {
                let _ = app2.emit("export-error", "Export cancelled".to_string());
            }
            Err(e) => {
                let _ = app2.emit("export-error", e.to_string());
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn cancel_export(export: State<ExportState>) {
    export.cancel.store(true, Ordering::Relaxed);
}

/// Frame count may be corrected once the decoder reaches the real end of the video.
#[tauri::command]
fn frame_count(state: State<AppState>) -> Result<usize, String> {
    with_session(&state, |s| Ok(s.frame_count))
}

/// `bgr://localhost/frame/<n>` → RGBA bytes of frame n.
fn frame_response(state: &AppState, path: &str) -> Response<Vec<u8>> {
    let reply = |status: StatusCode, body: Vec<u8>, ctype: &str| {
        Response::builder()
            .status(status)
            .header("Content-Type", ctype)
            .header("Access-Control-Allow-Origin", "*")
            .header(
                "Access-Control-Expose-Headers",
                "X-Width, X-Height, X-Frame-Count",
            )
            .header("Cache-Control", "no-store")
            .body(body)
            .expect("response")
    };
    let n = path
        .trim_start_matches('/')
        .strip_prefix("frame/")
        .and_then(|n| n.parse::<usize>().ok());
    let Some(n) = n else {
        return reply(
            StatusCode::NOT_FOUND,
            b"unknown path".to_vec(),
            "text/plain",
        );
    };
    let Ok(mut guard) = state.0.lock() else {
        return reply(
            StatusCode::INTERNAL_SERVER_ERROR,
            b"state lock".to_vec(),
            "text/plain",
        );
    };
    let Some(session) = guard.as_mut() else {
        return reply(
            StatusCode::NOT_FOUND,
            b"no video open".to_vec(),
            "text/plain",
        );
    };
    match session.rgba(n) {
        Ok(rgba) => {
            let (w, h, c) = (session.width, session.height, session.frame_count);
            let mut r = reply(StatusCode::OK, rgba, "application/octet-stream");
            let hs = r.headers_mut();
            hs.insert("X-Width", w.into());
            hs.insert("X-Height", h.into());
            hs.insert("X-Frame-Count", c.into());
            r
        }
        Err(e) => reply(
            StatusCode::NOT_FOUND,
            e.to_string().into_bytes(),
            "text/plain",
        ),
    }
}

/// GUI apps on macOS do not inherit the shell's PATH; make Homebrew's ffmpeg findable until
/// ffmpeg ships inside the app (M5).
fn extend_path() {
    if cfg!(target_os = "macos") {
        let cur = std::env::var("PATH").unwrap_or_default();
        let extra = ["/opt/homebrew/bin", "/usr/local/bin"];
        let add: Vec<&str> = extra
            .iter()
            .copied()
            .filter(|p| !cur.split(':').any(|c| c == *p))
            .collect();
        if !add.is_empty() {
            std::env::set_var("PATH", format!("{cur}:{}", add.join(":")));
        }
    }
}

fn main() {
    extend_path();
    let state = AppState::default();
    let proto_state = state.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .manage(ExportState::default())
        .register_asynchronous_uri_scheme_protocol("bgr", move |_ctx, request, responder| {
            let state = proto_state.clone();
            let path = request.uri().path().to_string();
            std::thread::spawn(move || responder.respond(frame_response(&state, &path)));
        })
        .invoke_handler(tauri::generate_handler![
            open_video,
            set_settings,
            load_keep_mask,
            clear_keep_mask,
            load_preset,
            save_preset,
            set_keep_mask,
            get_keep_mask,
            save_keep_mask,
            start_export,
            cancel_export,
            frame_count
        ])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}
