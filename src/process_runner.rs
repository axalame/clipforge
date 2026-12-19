use crate::win::silent_cmd;
use regex::Regex;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;

static RE_FFMPEG_TIME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"time=(\d+):(\d+):(\d+\.\d+)").unwrap());
static RE_FFMPEG_SPEED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"speed=\s*([\d\.]+)x").unwrap());
static RE_FFMPEG_FPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"fps=\s*([\d\.]+)").unwrap());
static RE_FFMPEG_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"frame=\s*(\d+)").unwrap());
static RE_YTDLP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\[download\]\s+([\d\.]+)%\s+of\s+~?([\d\.]+\w+)\s+at\s+([\d\.]+\w+/s)\s+ETA\s+(\S+)",
    )
    .unwrap()
});
static RE_ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1B\[[0-?]*[ -/]*[@-~]").unwrap());

pub trait ProcessCallbacks: Send + Sync + 'static {
    fn on_progress(&self, data: Value);
    fn on_log(&self, line: &str);
    fn on_success(&self, output_file: &str, message: &str);
    fn on_error(&self, error: &str);
    fn on_cancel(&self);
}

#[derive(Debug, PartialEq)]
pub struct FfmpegProgress {
    pub percent: f64,
    pub speed: String,
    pub time: String,
    pub fps: f64,
    pub frame: i64,
}

pub fn parse_ffmpeg_progress_line(
    line: &str,
    total_dur: f64,
    fallback_pct: f64,
) -> Option<FfmpegProgress> {
    let mut pct = fallback_pct;
    let mut speed = String::new();
    let mut time = String::new();
    let mut fps = 0.0;
    let mut frame = 0;

    if let Some(caps) = RE_FFMPEG_TIME.captures(line) {
        let h: f64 = caps[1].parse().unwrap_or(0.0);
        let m: f64 = caps[2].parse().unwrap_or(0.0);
        let s: f64 = caps[3].parse().unwrap_or(0.0);
        let current_sec = h * 3600.0 + m * 60.0 + s;
        time = format!("{:02}:{:02}:{:02}", h as i64, m as i64, s as i64);

        if total_dur > 0.0 {
            pct = ((current_sec / total_dur) * 100.0).clamp(0.0, 99.0);
        }
    }

    if let Some(caps) = RE_FFMPEG_SPEED.captures(line) {
        speed = format!("{}x", &caps[1]);
    }
    if let Some(caps) = RE_FFMPEG_FPS.captures(line) {
        fps = caps[1].parse().unwrap_or(0.0);
    }
    if let Some(caps) = RE_FFMPEG_FRAME.captures(line) {
        frame = caps[1].parse().unwrap_or(0);
    }

    if time.is_empty() && speed.is_empty() {
        return None;
    }

    Some(FfmpegProgress {
        percent: (pct * 10.0).round() / 10.0,
        speed,
        time,
        fps,
        frame,
    })
}

#[derive(Clone)]
pub struct ProcessRunner {
    current_child: Arc<Mutex<Option<Child>>>,
    is_running: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl ProcessRunner {
    pub fn new() -> Self {
        Self {
            current_child: Arc::new(Mutex::new(None)),
            is_running: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.is_running.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub fn reset_cancelled(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }

    pub fn cancel(&self) {
        if self.is_running.load(Ordering::SeqCst) {
            self.cancelled.store(true, Ordering::SeqCst);
            if let Ok(mut lock) = self.current_child.lock() {
                if let Some(mut child) = lock.take() {
                    let pid = child.id();
                    #[cfg(windows)]
                    {
                        let _ = silent_cmd("taskkill")
                            .args(["/F", "/T", "/PID", &pid.to_string()])
                            .output();
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = child.kill();
                    }
                    let _ = child.wait();
                }
            }
        }
    }

    /// Spawns a subprocess on a background thread and returns its JoinHandle
    /// so batch callers can wait without busy-polling.
    pub fn run_command<C: ProcessCallbacks>(
        &self,
        cmd_args: &[String],
        target_output: &str,
        total_duration: Option<f64>,
        temp_files: Vec<PathBuf>,
        callbacks: Arc<C>,
    ) -> Option<thread::JoinHandle<bool>> {
        if cmd_args.is_empty() {
            cleanup_temp_files(&temp_files);
            callbacks.on_error("Команда запуска пуста");
            return None;
        }

        if self
            .is_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            cleanup_temp_files(&temp_files);
            callbacks.on_error("Другая операция уже выполняется");
            return None;
        }

        self.cancelled.store(false, Ordering::SeqCst);

        let mut cmd = silent_cmd(&cmd_args[0]);
        if cmd_args.len() > 1 {
            cmd.args(&cmd_args[1..]);
        }
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.is_running.store(false, Ordering::SeqCst);
                cleanup_temp_files(&temp_files);
                callbacks.on_error(&format!("Не удалось запустить процесс: {}", e));
                return None;
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        if let Ok(mut lock) = self.current_child.lock() {
            *lock = Some(child);
        }

        let is_ytdlp = cmd_args[0].to_lowercase().contains("yt-dlp");
        let total_dur = total_duration.unwrap_or(0.0);

        let cancelled = self.cancelled.clone();
        let is_running = self.is_running.clone();
        let current_child = self.current_child.clone();
        let target_out = target_output.to_string();

        let handle = thread::spawn(move || {
            let cb_log = callbacks.clone();
            let cb_prog = callbacks.clone();

            // Handle stderr (used by FFmpeg for progress)
            let err_handle = thread::spawn(move || {
                if let Some(err_stream) = stderr {
                    let reader = BufReader::new(err_stream);
                    let mut log_batch: Vec<String> = Vec::new();
                    let mut last_log_time = std::time::Instant::now();
                    let mut last_prog_time = std::time::Instant::now();
                    let mut last_emitted_pct = 0.0_f64;

                    for line in reader.lines().map_while(Result::ok) {
                        log_batch.push(line.clone());
                        if log_batch.len() >= 25 || last_log_time.elapsed().as_millis() >= 100 {
                            cb_log.on_log(&log_batch.join("\n"));
                            log_batch.clear();
                            last_log_time = std::time::Instant::now();
                        }

                        if !is_ytdlp {
                            if let Some(prog) =
                                parse_ffmpeg_progress_line(&line, total_dur, last_emitted_pct)
                            {
                                let pct_delta = (prog.percent - last_emitted_pct).abs();
                                if last_prog_time.elapsed().as_millis() >= 70 || pct_delta >= 1.0 {
                                    last_emitted_pct = prog.percent;
                                    cb_prog.on_progress(json!({
                                        "percent": prog.percent,
                                        "speed": prog.speed,
                                        "time": prog.time,
                                        "fps": prog.fps,
                                        "frame": prog.frame
                                    }));
                                    last_prog_time = std::time::Instant::now();
                                }
                            }
                        }
                    }
                    if !log_batch.is_empty() {
                        cb_log.on_log(&log_batch.join("\n"));
                    }
                }
            });

            let mut detected_out_file = String::new();

            // Handle stdout (used by yt-dlp for progress)
            if let Some(out_stream) = stdout {
                let reader = BufReader::new(out_stream);
                let mut log_batch: Vec<String> = Vec::new();
                let mut last_log_time = std::time::Instant::now();
                let mut last_prog_time = std::time::Instant::now();

                for line in reader.lines().map_while(Result::ok) {
                    log_batch.push(line.clone());
                    if log_batch.len() >= 25 || last_log_time.elapsed().as_millis() >= 100 {
                        callbacks.on_log(&log_batch.join("\n"));
                        log_batch.clear();
                        last_log_time = std::time::Instant::now();
                    }

                    if is_ytdlp {
                        let clean = RE_ANSI.replace_all(&line, "");
                        let trimmed = clean.trim();
                        if let Some(dest) = extract_ytdlp_destination(trimmed) {
                            detected_out_file = dest;
                        }

                        if let Some(caps) = RE_YTDLP.captures(&clean) {
                            let pct: f64 = caps[1].parse().unwrap_or(0.0);
                            let size = &caps[2];
                            let speed = &caps[3];
                            let eta = &caps[4];

                            if last_prog_time.elapsed().as_millis() >= 70 {
                                callbacks.on_progress(json!({
                                    "percent": pct,
                                    "speed": speed,
                                    "eta": eta,
                                    "size": size,
                                    "total_size": size
                                }));
                                last_prog_time = std::time::Instant::now();
                            }
                        }
                    }
                }
                if !log_batch.is_empty() {
                    callbacks.on_log(&log_batch.join("\n"));
                }
            }

            let _ = err_handle.join();

            let status = if let Ok(mut lock) = current_child.lock() {
                lock.take().and_then(|mut child| child.wait().ok())
            } else {
                None
            };

            cleanup_temp_files(&temp_files);
            is_running.store(false, Ordering::SeqCst);

            if cancelled.load(Ordering::SeqCst) {
                callbacks.on_cancel();
                return false;
            }

            match status {
                Some(st) if st.success() => {
                    callbacks.on_progress(json!({ "percent": 100.0 }));

                    if is_ytdlp
                        && (detected_out_file.is_empty() || Path::new(&detected_out_file).is_dir())
                        && Path::new(&target_out).is_dir()
                    {
                        if let Some(newest) = find_newest_media_file(Path::new(&target_out)) {
                            detected_out_file = newest.to_string_lossy().to_string();
                        }
                    }

                    let final_out = if !detected_out_file.is_empty() {
                        let p = Path::new(&detected_out_file);
                        if p.is_absolute() {
                            detected_out_file
                        } else {
                            std::env::current_dir()
                                .map(|cwd| {
                                    cwd.join(&detected_out_file).to_string_lossy().to_string()
                                })
                                .unwrap_or(detected_out_file)
                        }
                    } else {
                        target_out
                    };
                    callbacks.on_success(&final_out, "Операция успешно завершена!");
                    true
                }
                Some(st) => {
                    let code = st.code().unwrap_or(-1);
                    callbacks.on_error(&format!("Процесс завершился с кодом ошибки: {}", code));
                    false
                }
                None => {
                    callbacks.on_error("Процесс был прерван");
                    false
                }
            }
        });

        Some(handle)
    }
}

fn extract_ytdlp_destination(trimmed: &str) -> Option<String> {
    if let Some(dest) = trimmed.split("__FINAL_OUT__:").nth(1) {
        let clean = dest.trim().trim_matches('"').trim_matches('\'');
        if !clean.is_empty() {
            return Some(clean.to_string());
        }
    }
    for prefix in [
        "[download] Destination:",
        "[Merger] Merging formats into",
        "[ffmpeg] Merging formats into",
        "[ExtractAudio] Destination:",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let clean = rest.trim().trim_matches('"').trim_matches('\'');
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    if trimmed.starts_with("[VideoRemuxer] Remuxing video from") {
        if let Some(dest) = trimmed.split("to ").nth(1) {
            let clean = dest.trim().trim_matches('"').trim_matches('\'');
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    if trimmed.starts_with("[download]") && trimmed.ends_with("has already been downloaded") {
        let clean = trimmed
            .trim_start_matches("[download]")
            .trim_end_matches("has already been downloaded")
            .trim()
            .trim_matches('"')
            .trim_matches('\'');
        if !clean.is_empty() {
            return Some(clean.to_string());
        }
    }
    None
}

fn find_newest_media_file(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut newest: Option<(PathBuf, std::time::SystemTime)> = None;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                let p = entry.path();
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if matches!(
                    ext.as_str(),
                    "mp4"
                        | "mkv"
                        | "webm"
                        | "mov"
                        | "mp3"
                        | "m4a"
                        | "flac"
                        | "wav"
                        | "aac"
                        | "opus"
                ) {
                    if let Ok(mtime) = meta.modified() {
                        if newest.as_ref().map(|(_, t)| mtime > *t).unwrap_or(true) {
                            newest = Some((p, mtime));
                        }
                    }
                }
            }
        }
    }
    newest.map(|(p, _)| p)
}

pub fn cleanup_temp_files(files: &[PathBuf]) {
    for path in files {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_process_runner_initial_state() {
        let runner = ProcessRunner::new();
        assert!(!runner.is_running());
        assert!(!runner.is_cancelled());
    }

    #[test]
    fn test_process_runner_cancel_and_reset() {
        let runner = ProcessRunner::new();
        runner.cancelled.store(true, Ordering::SeqCst);
        assert!(runner.is_cancelled());
        runner.reset_cancelled();
        assert!(!runner.is_cancelled());
    }

    #[test]
    fn test_parse_ffmpeg_progress_line_computes_delta() {
        let line = "frame=  150 fps= 60.5 q=23.0 size=   1024kB time=00:00:05.00 bitrate=1677.7kbits/s speed=2.01x";
        let prog = parse_ffmpeg_progress_line(line, 20.0, 0.0).unwrap();
        assert_eq!(prog.percent, 25.0);
        assert_eq!(prog.speed, "2.01x");
        assert_eq!(prog.time, "00:00:05");
        assert_eq!(prog.fps, 60.5);
        assert_eq!(prog.frame, 150);
    }

    #[test]
    fn test_parse_ffmpeg_progress_line_ignores_non_progress() {
        assert!(parse_ffmpeg_progress_line("Input #0, mov,mp4,m4a", 10.0, 5.0).is_none());
    }

    #[test]
    fn test_cleanup_temp_files_removes_existing() {
        let p =
            std::env::temp_dir().join(format!("clipforge_tmp_cleanup_{}.txt", std::process::id()));
        std::fs::write(&p, b"tmp").unwrap();
        assert!(p.exists());
        cleanup_temp_files(std::slice::from_ref(&p));
        assert!(!p.exists());
    }
}
