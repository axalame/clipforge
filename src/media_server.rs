use crate::state::AppState;
use crate::win::silent_cmd;
use axum::{
    body::Body,
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use rust_embed::RustEmbed;
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
#[cfg(debug_assertions)]
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use tokio::sync::Semaphore;

static SERVER_PORT: AtomicU16 = AtomicU16::new(0);

const MAX_FRAME_CACHE_ENTRIES: usize = 64;
const MAX_WAVEFORM_CACHE_ENTRIES: usize = 32;
const MAX_CONCURRENT_FRAMES: usize = 2;
const MAX_RANGE_SLICE: u64 = 2 * 1024 * 1024;

const ALLOWED_IMAGES: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "svg", "bmp", "ico"];
const ALLOWED_MEDIA: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "ts", "m4v", "mp3", "wav", "ogg", "m4a",
    "flac", "aac", "opus",
];

#[derive(RustEmbed)]
#[folder = "frontend/dist/"]
struct Asset;

struct FrameCache {
    map: HashMap<(String, String), Vec<u8>>,
    order: VecDeque<(String, String)>,
}

impl FrameCache {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &(String, String)) -> Option<Vec<u8>> {
        let val = self.map.get(key).cloned()?;
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
        Some(val)
    }

    fn insert(&mut self, key: (String, String), data: Vec<u8>) {
        if self.map.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        } else if self.order.len() >= MAX_FRAME_CACHE_ENTRIES {
            if let Some(evicted) = self.order.pop_front() {
                self.map.remove(&evicted);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, data);
    }
}

type WaveformCache = HashMap<(String, usize), Vec<f32>>;

#[derive(Clone)]
struct ServerState {
    app: AppState,
    frame_semaphore: Arc<Semaphore>,
    frame_cache: Arc<Mutex<FrameCache>>,
    waveform_cache: Arc<Mutex<WaveformCache>>,
}

pub fn start_media_server(app_state: AppState) -> String {
    let current = SERVER_PORT.load(Ordering::SeqCst);
    if current != 0 {
        return format!("http://127.0.0.1:{}", current);
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<u16>(1);
    let state = ServerState {
        app: app_state,
        frame_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_FRAMES)),
        frame_cache: Arc::new(Mutex::new(FrameCache::new())),
        waveform_cache: Arc::new(Mutex::new(HashMap::new())),
    };

    thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("Failed to initialize media server runtime");

        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("Critical: Failed to bind local media server");
            let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
            SERVER_PORT.store(port, Ordering::SeqCst);
            let _ = tx.send(port);

            let router = Router::new()
                .route("/health", get(health_handler))
                .route("/frame", get(frame_handler))
                .route("/compare-frame", get(compare_frame_handler))
                .route("/waveform", get(waveform_handler))
                .route("/image", get(image_handler))
                .route("/video", get(video_handler))
                .fallback(static_handler)
                .with_state(state);

            let _ = axum::serve(listener, router).await;
        });
    });

    let port = rx.recv().unwrap_or(0);
    format!("http://127.0.0.1:{}", port)
}

pub fn get_media_server_url() -> String {
    let port = SERVER_PORT.load(Ordering::SeqCst);
    if port == 0 {
        String::new()
    } else {
        format!("http://127.0.0.1:{}", port)
    }
}

fn is_safe_allowed_file(state: &AppState, path_str: &str, allowed_exts: &[&str]) -> bool {
    if path_str.trim().is_empty() || path_str.contains('\0') {
        return false;
    }
    if path_str.starts_with(r"\\") || path_str.starts_with("//") {
        return false;
    }
    let p = Path::new(path_str);
    if !p.is_file() {
        return false;
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !allowed_exts.contains(&ext.as_str()) {
        return false;
    }
    state.is_path_allowed(p)
}

async fn health_handler() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        "{\"status\":\"ok\"}",
    )
        .into_response()
}

async fn frame_handler(
    State(state): State<ServerState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(file_path) = params.get("path") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_safe_allowed_file(&state.app, file_path, ALLOWED_MEDIA) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let t_raw = params.get("t").map(String::as_str).unwrap_or("0.5");
    let t_sec = t_raw.parse::<f64>().unwrap_or(0.5).clamp(0.0, 86_400.0);
    let t_bucket = format!("{:.2}", t_sec);
    let cache_key = (file_path.clone(), t_bucket.clone());

    if let Ok(mut cache) = state.frame_cache.lock() {
        if let Some(bytes) = cache.get(&cache_key) {
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/jpeg")
                .header(header::CACHE_CONTROL, "private, max-age=300")
                .body(Body::from(bytes))
                .unwrap();
        }
    }

    let Ok(_permit) = state.frame_semaphore.clone().acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    let ffmpeg = state.app.config().ffmpeg_exe();
    let fp = file_path.clone();
    let ts = t_bucket.clone();

    let result = tokio::task::spawn_blocking(move || {
        silent_cmd(ffmpeg)
            .args([
                "-y",
                "-ss",
                &ts,
                "-i",
                &fp,
                "-vframes",
                "1",
                "-f",
                "image2pipe",
                "-vcodec",
                "mjpeg",
                "-q:v",
                "3",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
    })
    .await;

    if let Ok(Ok(out)) = result {
        if out.status.success() && !out.stdout.is_empty() {
            if let Ok(mut cache) = state.frame_cache.lock() {
                cache.insert(cache_key, out.stdout.clone());
            }
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/jpeg")
                .header(header::CACHE_CONTROL, "private, max-age=300")
                .body(Body::from(out.stdout))
                .unwrap();
        }
    }

    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

fn compute_waveform_peaks(pcm_le_bytes: &[u8], buckets: usize) -> Vec<f32> {
    let target = buckets.clamp(32, 1024);
    let total_samples = pcm_le_bytes.len() / 2;
    if total_samples == 0 {
        return vec![0.0; target];
    }
    let chunk_size = (total_samples / target).max(1);
    let mut peaks = Vec::with_capacity(target);
    let mut max_peak = 0.0_f32;

    for i in 0..target {
        let start = i * chunk_size;
        if start >= total_samples {
            peaks.push(0.0);
            continue;
        }
        let end = (start + chunk_size).min(total_samples);
        let mut local_max = 0_i32;
        for s_idx in start..end {
            let b0 = pcm_le_bytes[s_idx * 2];
            let b1 = pcm_le_bytes[s_idx * 2 + 1];
            let sample = i16::from_le_bytes([b0, b1]) as i32;
            let amp = sample.abs();
            if amp > local_max {
                local_max = amp;
            }
        }
        let val = local_max as f32 / 32768.0;
        if val > max_peak {
            max_peak = val;
        }
        peaks.push(val);
    }

    if max_peak > 0.001 {
        for p in &mut peaks {
            *p = ((*p / max_peak) * 1000.0).round() / 1000.0;
        }
    }
    peaks
}

async fn waveform_handler(
    State(state): State<ServerState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(file_path) = params.get("path") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_safe_allowed_file(&state.app, file_path, ALLOWED_MEDIA) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let samples: usize = params
        .get("samples")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(240)
        .clamp(32, 1024);
    let cache_key = (file_path.clone(), samples);

    if let Ok(cache) = state.waveform_cache.lock() {
        if let Some(peaks) = cache.get(&cache_key) {
            let body = serde_json::json!({ "ok": true, "peaks": peaks }).to_string();
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CACHE_CONTROL, "private, max-age=600")
                .body(Body::from(body))
                .unwrap();
        }
    }

    let Ok(_permit) = state.frame_semaphore.clone().acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    let ffmpeg = state.app.config().ffmpeg_exe();
    let fp = file_path.clone();

    let result = tokio::task::spawn_blocking(move || {
        silent_cmd(ffmpeg)
            .args([
                "-v", "error", "-i", &fp, "-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
    })
    .await;

    if let Ok(Ok(out)) = result {
        if out.status.success() {
            let peaks = compute_waveform_peaks(&out.stdout, samples);
            if let Ok(mut cache) = state.waveform_cache.lock() {
                if cache.len() >= MAX_WAVEFORM_CACHE_ENTRIES {
                    cache.clear();
                }
                cache.insert(cache_key, peaks.clone());
            }
            let body = serde_json::json!({ "ok": true, "peaks": peaks }).to_string();
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CACHE_CONTROL, "private, max-age=600")
                .body(Body::from(body))
                .unwrap();
        }
    }

    let body = serde_json::json!({ "ok": false, "peaks": [] }).to_string();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap()
}

/// Renders a single filtered frame at timestamp `t` for live Before/After comparison slider.
async fn compare_frame_handler(
    State(state): State<ServerState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(file_path) = params.get("path") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_safe_allowed_file(&state.app, file_path, ALLOWED_MEDIA) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let t_sec = params
        .get("t")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.5)
        .clamp(0.0, 86_400.0);
    let ts = format!("{:.2}", t_sec);
    let mode = params.get("mode").map(String::as_str).unwrap_or("original");
    let val = params
        .get("val")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(23.0);

    let Ok(_permit) = state.frame_semaphore.clone().acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };

    let ffmpeg = state.app.config().ffmpeg_exe();
    let fp = file_path.clone();
    let mode_owned = mode.to_string();

    let result = tokio::task::spawn_blocking(move || {
        let mut cmd = silent_cmd(ffmpeg);
        cmd.args(["-y", "-ss", &ts, "-i", &fp, "-vframes", "1"]);

        match mode_owned.as_str() {
            "compress" => {
                // Map CRF (14..45) roughly to MJPEG qscale (2..31) for instant visual preview
                let q = ((val - 14.0) * 0.9 + 2.0).round().clamp(2.0, 31.0) as i64;
                cmd.args(["-vf", "scale=min(960\\,iw):-2", "-q:v", &q.to_string()]);
            }
            "blur" => {
                let r = (val / 4.0).round().clamp(2.0, 25.0) as i64;
                cmd.args([
                    "-vf",
                    &format!("scale=min(960\\,iw):-2,boxblur=luma_radius={}:luma_power=2", r),
                    "-q:v",
                    "3",
                ]);
            }
            "shorts" => {
                let r = val.round().clamp(5.0, 50.0) as i64;
                cmd.args([
                    "-filter_complex",
                    &format!(
                        "[0:v]scale=540:960:force_original_aspect_ratio=increase,crop=540:960,boxblur={}:3[bg];[0:v]scale=540:960:force_original_aspect_ratio=decrease[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2",
                        r
                    ),
                    "-q:v",
                    "3",
                ]);
            }
            "hflip" => {
                cmd.args(["-vf", "scale=min(960\\,iw):-2,hflip", "-q:v", "3"]);
            }
            "vflip" => {
                cmd.args(["-vf", "scale=min(960\\,iw):-2,vflip", "-q:v", "3"]);
            }
            _ => {
                cmd.args(["-vf", "scale=min(960\\,iw):-2", "-q:v", "2"]);
            }
        }

        cmd.args(["-f", "image2pipe", "-vcodec", "mjpeg", "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
    })
    .await;

    if let Ok(Ok(out)) = result {
        if out.status.success() && !out.stdout.is_empty() {
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/jpeg")
                .header(header::CACHE_CONTROL, "no-store")
                .body(Body::from(out.stdout))
                .unwrap();
        }
    }

    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

async fn image_handler(
    State(state): State<ServerState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(file_path) = params.get("path") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_safe_allowed_file(&state.app, file_path, ALLOWED_IMAGES) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let mime = match Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        _ => "image/png",
    };

    match tokio::fs::read(file_path).await {
        Ok(data) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, max-age=3600")
            .body(Body::from(data))
            .unwrap(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn parse_byte_range(range_header: &str, file_size: u64) -> Option<Result<(u64, u64), ()>> {
    let range_val = range_header.strip_prefix("bytes=")?;
    let (start_str, end_str) = range_val.split_once('-')?;

    if file_size == 0 {
        return Some(Err(()));
    }

    // Suffix range: bytes=-N
    if start_str.is_empty() {
        let suffix: u64 = end_str.trim().parse().ok()?;
        if suffix == 0 {
            return Some(Err(()));
        }
        let start = file_size.saturating_sub(suffix);
        return Some(Ok((start, file_size - 1)));
    }

    let start: u64 = start_str.trim().parse().ok()?;
    if start >= file_size {
        return Some(Err(()));
    }

    let end: u64 = if end_str.trim().is_empty() {
        file_size - 1
    } else {
        end_str.trim().parse().ok()?
    };

    if end < start {
        return Some(Err(()));
    }

    let clamped_end = end.min(start + MAX_RANGE_SLICE - 1).min(file_size - 1);
    Some(Ok((start, clamped_end)))
}

async fn video_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let Some(file_path) = params.get("path") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_safe_allowed_file(&state.app, file_path, ALLOWED_MEDIA) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let file_size = match std::fs::metadata(file_path) {
        Ok(m) => m.len(),
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };

    let mime = match Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        _ => "video/mp4",
    };

    if let Some(range_str) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        match parse_byte_range(range_str, file_size) {
            Some(Err(())) => {
                return Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{}", file_size))
                    .body(Body::empty())
                    .unwrap();
            }
            Some(Ok((start, end))) => {
                let fp = file_path.clone();
                let length = (end - start + 1) as usize;
                let buf = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<u8>> {
                    let mut f = File::open(&fp)?;
                    f.seek(SeekFrom::Start(start))?;
                    let mut buf = Vec::with_capacity(length);
                    f.take(length as u64).read_to_end(&mut buf)?;
                    Ok(buf)
                })
                .await;

                if let Ok(Ok(data)) = buf {
                    if !data.is_empty() {
                        let actual_len = data.len() as u64;
                        let actual_end = start + actual_len - 1;
                        return Response::builder()
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CONTENT_TYPE, mime)
                            .header(header::ACCEPT_RANGES, "bytes")
                            .header(
                                header::CONTENT_RANGE,
                                format!("bytes {}-{}/{}", start, actual_end, file_size),
                            )
                            .header(header::CONTENT_LENGTH, actual_len.to_string())
                            .body(Body::from(data))
                            .unwrap();
                    }
                }
            }
            None => {}
        }
    }

    match tokio::fs::read(file_path).await {
        Ok(data) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, data.len().to_string())
            .body(Body::from(data))
            .unwrap(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(debug_assertions)]
fn get_frontend_dist_dir() -> Option<PathBuf> {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(parent) = exe_path.parent() {
            let p = parent.join("frontend").join("dist");
            if p.is_dir() {
                if let Ok(can) = p.canonicalize() {
                    return Some(can);
                }
            }
        }
    }
    let p = Path::new("frontend/dist");
    if p.is_dir() {
        if let Ok(can) = p.canonicalize() {
            return Some(can);
        }
    }
    None
}

async fn static_handler(uri: Uri) -> Response {
    let raw_rel = uri.path().trim_start_matches('/');
    let rel_path = if raw_rel.is_empty() {
        "index.html"
    } else {
        raw_rel
    };

    // Only allow disk override in debug builds so release binaries always serve verified embedded assets
    #[cfg(debug_assertions)]
    if let Some(dist_dir) = get_frontend_dist_dir() {
        let candidate = dist_dir.join(rel_path);
        if let Ok(canonical) = candidate.canonicalize() {
            if canonical.starts_with(&dist_dir) && canonical.is_file() {
                if let Ok(data) = std::fs::read(&canonical) {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, get_mime_type(rel_path))
                        .body(Body::from(data))
                        .unwrap();
                }
            }
        }
        if !rel_path.contains('.') {
            let disk_index = dist_dir.join("index.html");
            if disk_index.is_file() {
                if let Ok(data) = std::fs::read(&disk_index) {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                        .body(Body::from(data))
                        .unwrap();
                }
            }
        }
    }

    if let Some(file) = Asset::get(rel_path) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, get_mime_type(rel_path))
            .body(Body::from(file.data.into_owned()))
            .unwrap();
    }

    if let Some(file) = Asset::get("index.html") {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(Body::from(file.data.into_owned()))
            .unwrap();
    }

    StatusCode::NOT_FOUND.into_response()
}

fn get_mime_type(file_path: &str) -> &'static str {
    let ext = Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mime_types() {
        assert_eq!(get_mime_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            get_mime_type("assets/app.js"),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(get_mime_type("assets/style.css"), "text/css; charset=utf-8");
        assert_eq!(get_mime_type("logo.svg"), "image/svg+xml");
    }

    #[test]
    fn test_parse_byte_range() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some(Ok((0, 99))));
        assert_eq!(parse_byte_range("bytes=-100", 1000), Some(Ok((900, 999))));
        assert_eq!(parse_byte_range("bytes=2000-", 1000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=500-100", 1000), Some(Err(())));
    }

    #[test]
    fn test_frame_cache_eviction() {
        let mut cache = FrameCache::new();
        for i in 0..(MAX_FRAME_CACHE_ENTRIES + 5) {
            cache.insert((format!("f{}.mp4", i), "0.50".to_string()), vec![i as u8]);
        }
        assert_eq!(cache.order.len(), MAX_FRAME_CACHE_ENTRIES);
        assert!(cache
            .get(&("f0.mp4".to_string(), "0.50".to_string()))
            .is_none());
        assert!(cache
            .get(&("f68.mp4".to_string(), "0.50".to_string()))
            .is_some());
    }

    #[test]
    fn test_asset_embedded() {
        let files: Vec<String> = Asset::iter().map(|f| f.to_string()).collect();
        assert!(
            Asset::get("index.html").is_some(),
            "index.html must be embedded"
        );
        assert!(
            files.iter().any(|f| f.starts_with("assets/index")),
            "assets must be embedded"
        );
    }

    #[test]
    fn test_compute_waveform_peaks_normalizes() {
        let mut pcm = Vec::new();
        for i in 0..64i16 {
            let sample: i16 = if i < 32 { 16384 } else { 8192 };
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        let peaks = compute_waveform_peaks(&pcm, 32);
        assert_eq!(peaks.len(), 32);
        assert_eq!(peaks[0], 1.0);
        assert!((peaks[31] - 0.5).abs() < 0.01);
    }
}
