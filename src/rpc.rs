use crate::ffmpeg::{build_compress_two_pass, detect_black_bars, detect_encoders, FFmpegBuilder};
use crate::media_info::get_media_info;
use crate::media_server::get_media_server_url;
use crate::process_runner::ProcessCallbacks;
use crate::state::AppState;
use crate::tools_installer;
use crate::updater;
use crate::win::silent_cmd;
use crate::ytdlp_runner::{analyze_url, build_ytdlp_command, detect_platform};
use rfd::FileDialog;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use tao::event_loop::EventLoopProxy;

#[derive(Debug)]
pub enum UserEvent {
    EvalJs(String),
    TrayIconEvent(tray_icon::TrayIconEvent),
    MenuEvent(tray_icon::menu::MenuEvent),
    RestoreWindow,
}

pub struct ApiCallbacks {
    proxy: EventLoopProxy<UserEvent>,
    state: AppState,
}

impl ApiCallbacks {
    pub fn new(proxy: EventLoopProxy<UserEvent>, state: AppState) -> Self {
        Self { proxy, state }
    }

    fn eval_js(&self, js: String) {
        let _ = self.proxy.send_event(UserEvent::EvalJs(js));
    }
}

impl ProcessCallbacks for ApiCallbacks {
    fn on_progress(&self, data: Value) {
        let payload = serde_json::to_string(&data).unwrap_or_else(|_| "{}".to_string());
        self.eval_js(format!(
            "if (window.onTaskProgress) window.onTaskProgress({});",
            payload
        ));
    }

    fn on_log(&self, line: &str) {
        let payload = serde_json::to_string(line).unwrap_or_default();
        self.eval_js(format!(
            "if (window.onTaskLog) window.onTaskLog({});",
            payload
        ));
    }

    fn on_success(&self, output_file: &str, message: &str) {
        if Path::new(output_file).is_file() {
            self.state.allow_path(output_file);
        }
        let payload = serde_json::to_string(&json!({
            "output": output_file,
            "message": message
        }))
        .unwrap_or_default();
        self.eval_js(format!(
            "if (window.onTaskComplete) window.onTaskComplete({});",
            payload
        ));
    }

    fn on_error(&self, error: &str) {
        let payload = serde_json::to_string(&json!({ "error": error })).unwrap_or_default();
        self.eval_js(format!(
            "if (window.onTaskError) window.onTaskError({});",
            payload
        ));
    }

    fn on_cancel(&self) {
        self.eval_js("if (window.onTaskCancelled) window.onTaskCancelled();".to_string());
    }
}

pub struct Api {
    state: AppState,
    proxy: EventLoopProxy<UserEvent>,
}

impl Api {
    pub fn new(state: AppState, proxy: EventLoopProxy<UserEvent>) -> Self {
        Self { state, proxy }
    }

    pub fn cancel(&self) -> Value {
        self.state.runner.cancel();
        json!({ "ok": true, "message": "Процесс отменяется..." })
    }

    fn emit_component_progress(&self, component: &str, msg: &str, percent: u32) {
        let payload = json!({
            "component": component,
            "message": msg,
            "percent": percent
        })
        .to_string();
        let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
            "if (window.onComponentProgress) window.onComponentProgress({});",
            payload
        )));
    }

    pub fn handle_rpc(&self, method: &str, args: &Value) -> Value {
        let progress =
            |comp: &str, msg: &str, pct: u32| self.emit_component_progress(comp, msg, pct);

        match method {
            "get_config" => self.get_config(),
            "save_config" => self.save_config(args.get(0).unwrap_or(&Value::Null)),
            "select_files" => self.select_files(),
            "select_watermark_file" => self.select_watermark_file(),
            "select_audio_file" => self.select_audio_file(),
            "select_cookies_file" => self.select_cookies_file(),
            "select_folder" => self.select_folder(),
            "get_media_info" => {
                let path = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                if Path::new(path).is_file() {
                    self.state.allow_path(path);
                }
                get_media_info(path, &self.state.config())
            }
            "preview_file" => {
                let path = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                self.preview_file(path)
            }
            "start_operation" => {
                let op = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                let file = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
                let params = args.get(2).unwrap_or(&Value::Null);
                self.start_operation(op, file, params)
            }
            "start_batch" => {
                let op = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                let files = args.get(1).cloned().unwrap_or_else(|| json!([]));
                let params = args.get(2).cloned().unwrap_or_else(|| json!({}));
                self.start_batch(op, files, params)
            }
            "start_download" => self.start_download(args.get(0).unwrap_or(&Value::Null)),
            "start_download_queue" => {
                let urls = args.get(0).cloned().unwrap_or_else(|| json!([]));
                let params = args.get(1).cloned().unwrap_or_else(|| json!({}));
                self.start_download_queue(urls, params)
            }
            "detect_encoders" => detect_encoders(&self.state.config()),
            "detect_crop" => {
                let path = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                match detect_black_bars(&self.state.config(), path) {
                    Ok(val) => val,
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            "analyze_url" => {
                match analyze_url(args.get(0).unwrap_or(&Value::Null), &self.state.config()) {
                    Ok(val) => val,
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            "open_in_explorer" => {
                let path = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                self.open_in_explorer(path)
            }
            "delete_file" => {
                let path = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                self.delete_file(path)
            }
            "update_ytdlp" => tools_installer::update_ytdlp(&self.state, &progress),
            "check_deno_update" => tools_installer::check_deno_update(&self.state, &progress),
            "check_ffmpeg_update" => tools_installer::check_ffmpeg_update(&self.state, &progress),
            "download_tool" => {
                let name = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                tools_installer::download_tool(&self.state, name, &progress)
            }
            "check_app_update" => updater::check_app_update(),
            "install_app_update" => {
                let url = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                let sha256 = args.get(1).and_then(|v| v.as_str());
                updater::install_app_update(url, sha256)
            }
            "cancel" => self.cancel(),
            _ => json!({ "error": format!("Неизвестный RPC метод: {}", method) }),
        }
    }

    fn get_config(&self) -> Value {
        let cfg = self.state.config();
        let tools = cfg.validate_tools();
        json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "ffmpeg_dir": cfg.ffmpeg_dir,
            "ytdlp_path": cfg.ytdlp_path,
            "deno_path": cfg.deno_path,
            "ytdlp_channel": cfg.ytdlp_channel,
            "cookie_source": cfg.cookie_source,
            "cookie_file": cfg.cookie_file,
            "output_dir": cfg.output_dir,
            "tools": tools,
            "media_server_url": get_media_server_url()
        })
    }

    fn save_config(&self, data: &Value) -> Value {
        self.state.update_config(|cfg| {
            if let Some(d) = data["ffmpeg_dir"].as_str() {
                cfg.ffmpeg_dir = d.to_string();
            }
            if let Some(y) = data["ytdlp_path"].as_str() {
                cfg.ytdlp_path = y.to_string();
            }
            if let Some(dp) = data["deno_path"].as_str() {
                cfg.deno_path = dp.to_string();
            }
            if let Some(ch) = data["ytdlp_channel"].as_str() {
                cfg.ytdlp_channel = ch.to_string();
            }
            if let Some(cs) = data["cookie_source"].as_str() {
                cfg.cookie_source = cs.to_string();
            }
            if let Some(cf) = data["cookie_file"].as_str() {
                cfg.cookie_file = cf.to_string();
            }
            if let Some(od) = data["output_dir"].as_str() {
                cfg.output_dir = od.to_string();
            }
        });
        self.get_config()
    }

    fn select_files(&self) -> Value {
        let files = FileDialog::new()
            .add_filter("Видеофайлы", &["mp4", "mkv", "avi", "webm", "mov", "flv"])
            .add_filter("Все файлы", &["*"])
            .pick_files();

        match files {
            Some(paths) => {
                let list: Vec<String> = paths
                    .into_iter()
                    .map(|p| {
                        self.state.allow_path(&p);
                        p.to_string_lossy().to_string()
                    })
                    .collect();
                json!(list)
            }
            None => json!([]),
        }
    }

    fn select_watermark_file(&self) -> Value {
        let file = FileDialog::new()
            .add_filter("Изображения", &["png", "jpg", "jpeg", "webp"])
            .add_filter("Все файлы", &["*"])
            .pick_file();

        match file {
            Some(p) => {
                self.state.allow_path(&p);
                json!(p.to_string_lossy().to_string())
            }
            None => Value::Null,
        }
    }

    fn select_audio_file(&self) -> Value {
        let file = FileDialog::new()
            .add_filter("Аудиофайлы", &["mp3", "wav", "aac", "m4a", "ogg", "flac"])
            .add_filter("Все файлы", &["*"])
            .pick_file();

        match file {
            Some(p) => {
                self.state.allow_path(&p);
                json!(p.to_string_lossy().to_string())
            }
            None => Value::Null,
        }
    }

    fn select_cookies_file(&self) -> Value {
        let file = FileDialog::new()
            .add_filter("Файлы Cookies", &["txt"])
            .add_filter("Все файлы", &["*"])
            .pick_file();

        match file {
            Some(p) => json!(p.to_string_lossy().to_string()),
            None => Value::Null,
        }
    }

    fn select_folder(&self) -> Value {
        match FileDialog::new().pick_folder() {
            Some(p) => json!(p.to_string_lossy().to_string()),
            None => Value::Null,
        }
    }

    fn preview_file(&self, filepath: &str) -> Value {
        if Path::new(filepath).exists() {
            #[cfg(windows)]
            {
                let _ = silent_cmd("explorer").arg(filepath).spawn();
            }
            json!({ "ok": true })
        } else {
            json!({ "ok": false, "error": "Файл не существует" })
        }
    }

    fn open_in_explorer(&self, filepath: &str) -> Value {
        let p = Path::new(filepath);
        #[cfg(windows)]
        {
            let mut cmd = silent_cmd("explorer");
            if p.is_file() {
                cmd.args(["/select,", filepath]);
            } else if p.is_dir() {
                cmd.arg(filepath);
            } else if let Some(parent) = p.parent().filter(|par| par.exists()) {
                cmd.arg(parent.to_string_lossy().as_ref());
            } else {
                return json!({ "ok": false, "error": "Путь не найден" });
            }
            let _ = cmd.spawn();
        }
        json!({ "ok": true })
    }

    /// Safely deletes only the exact requested media file (or exact bare filename inside `output_dir`).
    /// Fuzzy stem matching across unrelated extensions is intentionally prohibited.
    fn delete_file(&self, filepath: &str) -> Value {
        let trimmed = filepath.trim();
        if trimmed.is_empty() || trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
            return json!({ "ok": false, "error": "Недопустимый путь к файлу" });
        }

        let cfg = self.state.config();
        let mut p = PathBuf::from(trimmed);

        if p.is_dir() {
            return json!({ "ok": false, "error": "Указанный путь является папкой, удаление папок запрещено" });
        }

        if !p.exists() && !p.is_absolute() && Path::new(trimmed).components().count() == 1 {
            let alt = Path::new(&cfg.output_dir).join(trimmed);
            if alt.is_dir() {
                return json!({ "ok": false, "error": "Указанный путь является папкой, удаление папок запрещено" });
            }
            if alt.exists() {
                p = alt;
            }
        }

        if !p.exists() {
            return json!({ "ok": true, "message": "Файл уже отсутствует на диске" });
        }
        if !p.is_file() {
            return json!({ "ok": false, "error": "Указанный путь не является файлом" });
        }

        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let is_media_ext = matches!(
            ext.as_str(),
            "mp4"
                | "mkv"
                | "webm"
                | "mov"
                | "avi"
                | "flv"
                | "wmv"
                | "ts"
                | "m4v"
                | "mp3"
                | "wav"
                | "ogg"
                | "m4a"
                | "flac"
                | "aac"
                | "opus"
                | "jpg"
                | "jpeg"
                | "png"
                | "webp"
                | "gif"
                | "part"
                | "ytdl"
        );
        if !is_media_ext {
            return json!({ "ok": false, "error": "Удаление файлов данного типа запрещено в целях безопасности" });
        }

        let deleted_name = p.to_string_lossy().to_string();
        match std::fs::remove_file(&p) {
            Ok(_) => {
                // Clean up download sidecars belonging strictly to this exact filename stem
                if let (Some(parent), Some(stem)) =
                    (p.parent(), p.file_stem().and_then(|s| s.to_str()))
                {
                    if let Ok(entries) = std::fs::read_dir(parent) {
                        for entry in entries.flatten() {
                            let side = entry.path();
                            if side != p && side.is_file() {
                                let s_name =
                                    side.file_name().and_then(|n| n.to_str()).unwrap_or("");
                                let s_ext = side
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("")
                                    .to_lowercase();
                                let is_sidecar = s_name.starts_with(&format!("{}.", stem))
                                    && matches!(
                                        s_ext.as_str(),
                                        "part" | "ytdl" | "temp" | "vtt" | "srt"
                                    );
                                if is_sidecar {
                                    let _ = std::fs::remove_file(&side);
                                }
                            }
                        }
                    }
                }
                json!({ "ok": true, "deleted": deleted_name })
            }
            Err(e) => json!({ "ok": false, "error": format!("Не удалось удалить файл: {}", e) }),
        }
    }

    fn enrich_params_with_media_info(
        &self,
        input_file: &str,
        params: &Value,
    ) -> (Value, Option<f64>) {
        let cfg = self.state.config();
        let info = get_media_info(input_file, &cfg);
        let dur = info["duration"].as_f64();
        let mut enriched = if params.is_object() {
            params.clone()
        } else {
            json!({})
        };

        if let Some(d) = dur.filter(|&d| d > 0.0) {
            if enriched
                .get("duration")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                <= 0.0
            {
                enriched["duration"] = json!(d);
            }
        }
        if let Some(sr) = info["audio"]["sample_rate"].as_i64().filter(|&s| s > 0) {
            enriched["audio_sample_rate"] = json!(sr);
        }
        if enriched.get("has_audio").is_none() {
            enriched["has_audio"] = json!(!info["audio"].is_null());
        }
        (enriched, dur)
    }

    fn start_operation(&self, operation: &str, input_file: &str, params: &Value) -> Value {
        if self.state.runner.is_running() {
            return json!({ "error": "Другая операция уже выполняется" });
        }

        let (enriched, duration) = self.enrich_params_with_media_info(input_file, params);
        let cfg = self.state.config();

        // True 2-Pass Fit-to-Size for libx264 / libx265 / libvpx-vp9
        if operation == "compress"
            && enriched["two_pass"].as_bool().unwrap_or(false)
            && enriched["target_size_mb"].as_f64().unwrap_or(0.0) > 0.0
        {
            if let Ok((pass1, pass2, target_out, temp_files)) =
                build_compress_two_pass(&cfg, input_file, &enriched, None)
            {
                let start_payload = json!({
                    "operation": "compress (2-pass)",
                    "cmd": format!("PASS 1: {}\nPASS 2: {}", pass1.join(" "), pass2.join(" "))
                })
                .to_string();
                let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
                    "if (window.onTaskStarted) window.onTaskStarted({});",
                    start_payload
                )));

                let proxy = self.proxy.clone();
                let state = self.state.clone();
                let target_clone = target_out.clone();
                thread::spawn(move || {
                    struct Pass1Callbacks {
                        proxy: EventLoopProxy<UserEvent>,
                    }
                    impl ProcessCallbacks for Pass1Callbacks {
                        fn on_progress(&self, data: Value) {
                            let pct = data["percent"].as_f64().unwrap_or(0.0) * 0.5;
                            let payload = serde_json::to_string(&json!({
                                "percent": (pct * 10.0).round() / 10.0,
                                "speed": data["speed"].as_str().unwrap_or("")
                            }))
                            .unwrap_or_else(|_| "{}".to_string());
                            let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
                                "if (window.onTaskProgress) window.onTaskProgress({});",
                                payload
                            )));
                        }
                        fn on_log(&self, line: &str) {
                            let payload = serde_json::to_string(line).unwrap_or_default();
                            let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
                                "if (window.onTaskLog) window.onTaskLog({});",
                                payload
                            )));
                        }
                        fn on_success(&self, _out: &str, _msg: &str) {
                            let payload = serde_json::to_string(
                                "[2-PASS] Проход 1 завершён, запускаю проход 2...",
                            )
                            .unwrap_or_default();
                            let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
                                "if (window.onTaskLog) window.onTaskLog({});",
                                payload
                            )));
                        }
                        fn on_error(&self, error: &str) {
                            let payload = serde_json::to_string(&json!({ "error": error }))
                                .unwrap_or_default();
                            let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
                                "if (window.onTaskError) window.onTaskError({});",
                                payload
                            )));
                        }
                        fn on_cancel(&self) {
                            let _ = self.proxy.send_event(UserEvent::EvalJs(
                                "if (window.onTaskCancelled) window.onTaskCancelled();".to_string(),
                            ));
                        }
                    }

                    struct Pass2Callbacks {
                        inner: ApiCallbacks,
                    }
                    impl ProcessCallbacks for Pass2Callbacks {
                        fn on_progress(&self, data: Value) {
                            let pct = 50.0 + data["percent"].as_f64().unwrap_or(0.0) * 0.5;
                            let mut patched = data;
                            patched["percent"] = json!((pct * 10.0).round() / 10.0);
                            self.inner.on_progress(patched);
                        }
                        fn on_log(&self, line: &str) {
                            self.inner.on_log(line);
                        }
                        fn on_success(&self, output_file: &str, message: &str) {
                            self.inner.on_success(output_file, message);
                        }
                        fn on_error(&self, error: &str) {
                            self.inner.on_error(error);
                        }
                        fn on_cancel(&self) {
                            self.inner.on_cancel();
                        }
                    }

                    let p1_ok = state
                        .runner
                        .run_command(
                            &pass1,
                            &target_clone,
                            duration,
                            Vec::new(),
                            Arc::new(Pass1Callbacks {
                                proxy: proxy.clone(),
                            }),
                        )
                        .and_then(|h| h.join().ok())
                        .unwrap_or(false);

                    if p1_ok && !state.runner.is_cancelled() {
                        let cb2 = Arc::new(Pass2Callbacks {
                            inner: ApiCallbacks::new(proxy, state.clone()),
                        });
                        if let Some(h2) = state.runner.run_command(
                            &pass2,
                            &target_clone,
                            duration,
                            temp_files,
                            cb2,
                        ) {
                            let _ = h2.join();
                        }
                    } else {
                        crate::process_runner::cleanup_temp_files(&temp_files);
                    }
                });

                return json!({ "status": "started", "output": target_out, "two_pass": true });
            }
        }

        let builder = FFmpegBuilder::new(cfg);
        let ff_cmd = match builder.build_command(operation, input_file, &enriched, None) {
            Ok(res) => res,
            Err(e) => return json!({ "error": e }),
        };

        let start_payload = json!({
            "operation": operation,
            "cmd": ff_cmd.args.join(" ")
        })
        .to_string();
        let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
            "if (window.onTaskStarted) window.onTaskStarted({});",
            start_payload
        )));

        let cb = Arc::new(ApiCallbacks::new(self.proxy.clone(), self.state.clone()));
        self.state.runner.run_command(
            &ff_cmd.args,
            &ff_cmd.target_out,
            duration,
            ff_cmd.temp_files,
            cb,
        );

        json!({ "status": "started", "output": ff_cmd.target_out })
    }

    fn start_download_queue(&self, urls_val: Value, params_val: Value) -> Value {
        if self.state.runner.is_running() {
            return json!({ "error": "Другая операция уже выполняется" });
        }
        let urls: Vec<String> = urls_val
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        if urls.is_empty() {
            return json!({ "error": "Список ссылок пуст" });
        }

        let proxy = self.proxy.clone();
        let state = self.state.clone();

        let start_payload = json!({
            "operation": format!("Очередь загрузок ({})", urls.len()),
            "cmd": format!("{} URL", urls.len())
        })
        .to_string();
        let _ = proxy.send_event(UserEvent::EvalJs(format!(
            "if (window.onTaskStarted) window.onTaskStarted({});",
            start_payload
        )));

        thread::spawn(move || {
            let total = urls.len();
            let mut processed = 0;
            state.runner.reset_cancelled();

            for (idx, url) in urls.iter().enumerate() {
                if state.runner.is_cancelled() {
                    break;
                }
                let platform = detect_platform(url);
                let payload = json!({
                    "index": idx + 1,
                    "total": total,
                    "name": format!("{} — {}", platform, url)
                })
                .to_string();
                let _ = proxy.send_event(UserEvent::EvalJs(format!(
                    "if (window.onBatchFileStart) window.onBatchFileStart({});",
                    payload
                )));

                let mut item_params = if params_val.is_object() {
                    params_val.clone()
                } else {
                    json!({})
                };
                item_params["url"] = json!(url);

                let (cmd, out_dir) = match build_ytdlp_command(&item_params, &state.config()) {
                    Ok(c) => c,
                    Err(e) => {
                        let err_msg = format!("[ОШИБКА] {}: {}", url, e);
                        let err_json = serde_json::to_string(&err_msg).unwrap_or_default();
                        let _ = proxy.send_event(UserEvent::EvalJs(format!(
                            "if (window.onTaskLog) window.onTaskLog({});",
                            err_json
                        )));
                        continue;
                    }
                };

                let cb = Arc::new(ApiCallbacks::new(proxy.clone(), state.clone()));
                if let Some(handle) = state
                    .runner
                    .run_command(&cmd, &out_dir, None, Vec::new(), cb)
                {
                    let _ = handle.join();
                }

                if state.runner.is_cancelled() {
                    break;
                }
                processed += 1;
            }

            let batch_res = json!({ "processed": processed, "total": total }).to_string();
            let _ = proxy.send_event(UserEvent::EvalJs(format!(
                "if (window.onBatchComplete) window.onBatchComplete({});",
                batch_res
            )));
        });

        json!({ "status": "started", "batch": true })
    }

    fn start_batch(&self, operation: &str, files_val: Value, params_val: Value) -> Value {
        if self.state.runner.is_running() {
            return json!({ "error": "Другая операция уже выполняется" });
        }

        let files = match files_val.as_array() {
            Some(arr) if !arr.is_empty() => arr.clone(),
            _ => return json!({ "error": "Список файлов пуст" }),
        };

        let proxy = self.proxy.clone();
        let state = self.state.clone();
        let op = operation.to_string();

        let start_payload = json!({
            "operation": format!("Пакетная обработка: {}", op),
            "cmd": format!("{} файлов", files.len())
        })
        .to_string();
        let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
            "if (window.onTaskStarted) window.onTaskStarted({});",
            start_payload
        )));

        thread::spawn(move || {
            let total = files.len();
            let mut processed = 0;

            state.runner.reset_cancelled();
            for (idx, file_val) in files.iter().enumerate() {
                if state.runner.is_cancelled() {
                    break;
                }

                let Some(file_path) = file_val.as_str() else {
                    continue;
                };

                let filename = Path::new(file_path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();

                let payload = json!({
                    "index": idx + 1,
                    "total": total,
                    "name": filename
                })
                .to_string();
                let _ = proxy.send_event(UserEvent::EvalJs(format!(
                    "if (window.onBatchFileStart) window.onBatchFileStart({});",
                    payload
                )));

                let cfg = state.config();
                let info = get_media_info(file_path, &cfg);
                let dur = info["duration"].as_f64();

                let mut file_params = params_val.clone();
                if op == "compress" && file_params["target_size_mb"].as_f64().unwrap_or(0.0) > 0.0 {
                    if let Some(d) = dur.filter(|&d| d > 0.0) {
                        file_params["duration"] = json!(d);
                    }
                }
                if let Some(sr) = info["audio"]["sample_rate"].as_i64().filter(|&s| s > 0) {
                    file_params["audio_sample_rate"] = json!(sr);
                }

                let builder = FFmpegBuilder::new(cfg);
                let ff_cmd = match builder.build_command(&op, file_path, &file_params, None) {
                    Ok(c) => c,
                    Err(e) => {
                        let err_msg = format!("[ОШИБКА] {}: {}", filename, e);
                        let err_json = serde_json::to_string(&err_msg).unwrap_or_default();
                        let _ = proxy.send_event(UserEvent::EvalJs(format!(
                            "if (window.onTaskLog) window.onTaskLog({});",
                            err_json
                        )));
                        continue;
                    }
                };

                let cb = Arc::new(ApiCallbacks::new(proxy.clone(), state.clone()));
                if let Some(handle) = state.runner.run_command(
                    &ff_cmd.args,
                    &ff_cmd.target_out,
                    dur,
                    ff_cmd.temp_files,
                    cb,
                ) {
                    // Wait synchronously on the subprocess handle instead of busy-polling
                    let _ = handle.join();
                }

                if state.runner.is_cancelled() {
                    break;
                }

                processed += 1;
            }

            let batch_res = json!({
                "processed": processed,
                "total": total
            })
            .to_string();
            let _ = proxy.send_event(UserEvent::EvalJs(format!(
                "if (window.onBatchComplete) window.onBatchComplete({});",
                batch_res
            )));
        });

        json!({ "status": "started", "batch": true })
    }

    fn start_download(&self, params: &Value) -> Value {
        if self.state.runner.is_running() {
            return json!({ "error": "Другая операция уже выполняется" });
        }

        let (cmd, out_dir) = match build_ytdlp_command(params, &self.state.config()) {
            Ok(c) => c,
            Err(e) => return json!({ "error": e }),
        };

        let url_str = params.get("url").and_then(|u| u.as_str()).unwrap_or("");
        let platform = detect_platform(url_str);
        let operation_name = format!("Загрузка с {}", platform);

        let start_payload = json!({
            "operation": operation_name,
            "platform": platform,
            "cmd": cmd.join(" ")
        })
        .to_string();
        let _ = self.proxy.send_event(UserEvent::EvalJs(format!(
            "if (window.onTaskStarted) window.onTaskStarted({});",
            start_payload
        )));

        let cb = Arc::new(ApiCallbacks::new(self.proxy.clone(), self.state.clone()));
        self.state
            .runner
            .run_command(&cmd, &out_dir, None, Vec::new(), cb);

        json!({ "status": "started", "output": out_dir })
    }
}
