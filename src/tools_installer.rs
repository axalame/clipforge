use crate::config::AppConfig;
use crate::state::AppState;
use crate::updater::{fetch_latest_github_tag, fetch_text, http_agent};
use crate::win::silent_cmd;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub type ProgressCallback<'a> = &'a dyn Fn(&str, &str, u32);

struct DownloadSpec<'a> {
    component: &'a str,
    url: &'a str,
    target_file: &'a Path,
    timeout_secs: u64,
    pct_start: u32,
    pct_end: u32,
    stage_desc: &'a str,
}

fn download_file_streaming(
    spec: DownloadSpec<'_>,
    on_progress: ProgressCallback<'_>,
) -> Result<(), String> {
    let DownloadSpec {
        component,
        url,
        target_file,
        timeout_secs,
        pct_start,
        pct_end,
        stage_desc,
    } = spec;
    let agent = http_agent(timeout_secs, 10);

    let mut resp = agent
        .get(url)
        .header("User-Agent", "ClipForge-App")
        .call()
        .map_err(|e| format!("Ошибка скачивания {}: {}", url, e))?;

    let total_bytes: Option<u64> = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0);

    let mut file =
        File::create(target_file).map_err(|e| format!("Не удалось создать файл: {}", e))?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    let mut last_pct = pct_start;

    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(target_file);
            format!("Ошибка при чтении потока: {}", e)
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(target_file);
            format!("Ошибка записи на диск: {}", e)
        })?;
        downloaded += n as u64;

        let mb_curr = downloaded as f64 / 1_048_576.0;
        if let Some(total) = total_bytes {
            let ratio = (downloaded as f64 / total as f64).clamp(0.0, 1.0);
            let pct = pct_start + (((pct_end - pct_start) as f64 * ratio) as u32);
            if pct > last_pct {
                last_pct = pct;
                let mb_total = total as f64 / 1_048_576.0;
                on_progress(
                    component,
                    &format!(
                        "{}: {:.1} / {:.1} MB ({}%)",
                        stage_desc, mb_curr, mb_total, pct
                    ),
                    pct,
                );
            }
        } else if downloaded % (512 * 1024) < n as u64 {
            on_progress(
                component,
                &format!("{}: {:.1} MB", stage_desc, mb_curr),
                pct_start,
            );
        }
    }

    drop(file);
    if downloaded == 0 {
        let _ = fs::remove_file(target_file);
        return Err("Файл не был загружен или имеет нулевой размер".to_string());
    }
    Ok(())
}

/// Pure-Rust ZIP extraction protected against Zip Slip path traversal.
pub fn extract_zip_safe(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Не удалось создать папку распаковки: {}", e))?;
    let file = File::open(zip_path).map_err(|e| format!("Не удалось открыть архив: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Некорректный zip-архив: {}", e))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Ошибка чтения записи zip: {}", e))?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue; // skip unsafe paths containing `..` or absolute roots
        };
        let out_path = dest_dir.join(rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Ошибка создания директории: {}", e))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Ошибка создания директории: {}", e))?;
            }
            let mut out_file = File::create(&out_path)
                .map_err(|e| format!("Ошибка создания файла при распаковке: {}", e))?;
            std::io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Ошибка записи файла при распаковке: {}", e))?;
        }
    }

    Ok(())
}

fn find_file_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file_recursive(&path, target_name) {
                return Some(found);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(target_name))
            .unwrap_or(false)
        {
            return Some(path);
        }
    }
    None
}

fn replace_executable(temp_path: &Path, target_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let backup_path = target_path.with_extension("backup.exe");
        let _ = fs::remove_file(&backup_path);
        if target_path.exists() {
            let _ = fs::rename(target_path, &backup_path);
        }
        if let Err(e) = fs::rename(temp_path, target_path) {
            if let Err(copy_err) = fs::copy(temp_path, target_path) {
                if backup_path.exists() {
                    let _ = fs::rename(&backup_path, target_path);
                }
                return Err(format!(
                    "Не удалось заменить исполняемый файл: {} (copy: {})",
                    e, copy_err
                ));
            }
            let _ = fs::remove_file(temp_path);
        }
        let _ = fs::remove_file(backup_path);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(temp_path, target_path)
            .map_err(|e| format!("Не удалось заменить исполняемый файл: {}", e))
    }
}

fn verify_executable(path: &Path, version_arg: &str) -> Result<String, String> {
    match silent_cmd(path).arg(version_arg).output() {
        Ok(out) if out.status.success() && !out.stdout.is_empty() => {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if !err.is_empty() {
                err
            } else {
                format!("exit_code: {:?}", out.status.code())
            })
        }
        Err(e) => Err(format!("Не удалось запустить файл: {}", e)),
    }
}

fn ytdlp_repo(channel: &str) -> &'static str {
    match channel.trim().to_lowercase().as_str() {
        "nightly" => "yt-dlp/yt-dlp-nightly-builds",
        "master" => "yt-dlp/yt-dlp-master-builds",
        _ => "yt-dlp/yt-dlp",
    }
}

pub fn update_ytdlp(state: &AppState, on_progress: ProgressCallback<'_>) -> Value {
    let cfg = state.config();
    let tools = cfg.validate_tools();
    let local_ver = tools["ytdlp"]["version"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let repo = ytdlp_repo(&cfg.ytdlp_channel);

    if let Some(remote_ver) = fetch_latest_github_tag(repo) {
        if !local_ver.is_empty() && local_ver == remote_ver {
            return json!({
                "ok": true,
                "is_latest": true,
                "updated": false,
                "version": local_ver,
                "msg": format!("Установлена актуальная версия yt-dlp ({})", local_ver)
            });
        }

        on_progress(
            "ytdlp",
            &format!("Найдена новая версия yt-dlp {}, скачивание...", remote_ver),
            5,
        );
        let bin_dir = AppConfig::get_tools_dir();
        let _ = fs::create_dir_all(&bin_dir);

        return match install_ytdlp(state, &bin_dir, on_progress) {
            Ok(mut val) => {
                val["is_latest"] = json!(false);
                val["updated"] = json!(true);
                val["remote_version"] = json!(remote_ver);
                val
            }
            Err(e) => {
                on_progress("ytdlp", &format!("Ошибка: {}", e), 0);
                json!({ "ok": false, "msg": format!("Не удалось обновить yt-dlp: {}", e) })
            }
        };
    }

    // Fallback to yt-dlp self-update
    let exe = cfg.ytdlp_exe();
    let update_target = match cfg.ytdlp_channel.trim().to_lowercase().as_str() {
        "nightly" => "nightly",
        "master" => "master",
        _ => "stable",
    };

    match silent_cmd(&exe)
        .args(["--update-to", update_target])
        .output()
    {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let msg = if !stdout.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                stderr.trim().to_string()
            };
            let is_latest = msg.contains("is up to date");
            json!({
                "ok": out.status.success(),
                "is_latest": is_latest,
                "updated": !is_latest && out.status.success(),
                "msg": msg
            })
        }
        Err(e) => json!({ "ok": false, "msg": format!("Не удалось запустить обновление: {}", e) }),
    }
}

pub fn check_deno_update(state: &AppState, on_progress: ProgressCallback<'_>) -> Value {
    let cfg = state.config();
    let tools = cfg.validate_tools();
    let local_ver_raw = tools["deno"]["version"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let local_ver = local_ver_raw
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_start_matches('v')
        .to_string();

    if let Some(remote_ver) = fetch_latest_github_tag("denoland/deno") {
        if !local_ver.is_empty() && local_ver == remote_ver {
            return json!({
                "ok": true,
                "is_latest": true,
                "updated": false,
                "version": local_ver,
                "msg": format!("Установлена актуальная версия Deno JS ({})", local_ver)
            });
        }

        on_progress(
            "deno",
            &format!(
                "Найдена новая версия Deno JS v{}, скачивание...",
                remote_ver
            ),
            5,
        );
        let bin_dir = AppConfig::get_tools_dir();
        let temp_dir = std::env::temp_dir().join("clipforge_component_downloads");
        let _ = fs::create_dir_all(&bin_dir);
        let _ = fs::create_dir_all(&temp_dir);

        return match install_deno(state, &bin_dir, &temp_dir, on_progress) {
            Ok(mut val) => {
                val["is_latest"] = json!(false);
                val["updated"] = json!(true);
                val["remote_version"] = json!(remote_ver);
                val
            }
            Err(e) => {
                on_progress("deno", &format!("Ошибка: {}", e), 0);
                json!({ "ok": false, "msg": format!("Не удалось обновить Deno JS: {}", e) })
            }
        };
    }

    let exe = cfg.deno_exe();
    match silent_cmd(&exe).arg("upgrade").output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let full = format!("{}\n{}", stdout, stderr).trim().to_string();
            let is_latest =
                full.contains("is the most recent release") || full.contains("up to date");
            let clean_msg = full
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.starts_with("Looking up"))
                .collect::<Vec<_>>()
                .join(". ");
            json!({
                "ok": out.status.success(),
                "is_latest": is_latest,
                "updated": !is_latest && out.status.success(),
                "msg": clean_msg
            })
        }
        Err(e) => {
            json!({ "ok": false, "msg": format!("Не удалось проверить обновления Deno: {}", e) })
        }
    }
}

pub fn check_ffmpeg_update(state: &AppState, on_progress: ProgressCallback<'_>) -> Value {
    let cfg = state.config();
    let tools = cfg.validate_tools();
    let local_ver = tools["ffmpeg"]["version"]
        .as_str()
        .unwrap_or("")
        .to_string();

    let remote_ver = match fetch_text("https://www.gyan.dev/ffmpeg/builds/release-version", 10) {
        Ok(s) => s.trim().to_string(),
        Err(_) => {
            return json!({ "ok": false, "msg": "Сервер обновлений FFmpeg временно недоступен" });
        }
    };

    if remote_ver.is_empty() {
        return json!({ "ok": false, "msg": "Не удалось получить версию с сервера" });
    }
    if !local_ver.is_empty() && local_ver.starts_with(&remote_ver) {
        return json!({
            "ok": true,
            "is_latest": true,
            "updated": false,
            "remote_version": remote_ver,
            "local_version": local_ver,
            "msg": format!("Установлена актуальная версия FFmpeg ({})", remote_ver)
        });
    }

    on_progress(
        "ffmpeg",
        &format!(
            "Найдена новая версия FFmpeg {}, начинаю загрузку...",
            remote_ver
        ),
        5,
    );
    let bin_dir = AppConfig::get_tools_dir();
    let temp_dir = std::env::temp_dir().join("clipforge_component_downloads");
    let _ = fs::create_dir_all(&bin_dir);
    let _ = fs::create_dir_all(&temp_dir);

    match install_ffmpeg(state, &bin_dir, &temp_dir, on_progress) {
        Ok(mut val) => {
            val["is_latest"] = json!(false);
            val["updated"] = json!(true);
            val["remote_version"] = json!(remote_ver);
            val["local_version"] = json!(local_ver);
            val
        }
        Err(e) => {
            on_progress("ffmpeg", &format!("Ошибка: {}", e), 0);
            json!({
                "ok": false,
                "is_latest": false,
                "remote_version": remote_ver,
                "local_version": local_ver,
                "msg": format!("Найдена версия FFmpeg {}, но не удалось установить: {}", remote_ver, e)
            })
        }
    }
}

fn install_ytdlp(
    state: &AppState,
    bin_dir: &Path,
    on_progress: ProgressCallback<'_>,
) -> Result<Value, String> {
    let cfg = state.config();
    let repo = ytdlp_repo(&cfg.ytdlp_channel);
    let ytdlp_url = format!(
        "https://github.com/{}/releases/latest/download/yt-dlp.exe",
        repo
    );
    let target_exe = bin_dir.join("yt-dlp.exe");
    let temp_exe = bin_dir.join("yt-dlp.download.exe");

    let _ = fs::remove_file(&temp_exe);
    download_file_streaming(
        DownloadSpec {
            component: "ytdlp",
            url: &ytdlp_url,
            target_file: &temp_exe,
            timeout_secs: 180,
            pct_start: 0,
            pct_end: 90,
            stage_desc: "Скачивание yt-dlp.exe",
        },
        on_progress,
    )?;

    on_progress("ytdlp", "Проверка версии yt-dlp...", 95);
    let ver = verify_executable(&temp_exe, "--version").map_err(|e| {
        let _ = fs::remove_file(&temp_exe);
        format!("Ошибка проверки yt-dlp: {}", e)
    })?;

    on_progress("ytdlp", "Сохранение yt-dlp.exe...", 98);
    replace_executable(&temp_exe, &target_exe)?;

    let updated = state.update_config(|c| {
        c.ytdlp_path = target_exe.to_string_lossy().to_string();
    });

    on_progress("ytdlp", "yt-dlp успешно установлен!", 100);
    Ok(json!({
        "ok": true,
        "version": ver,
        "path": updated.ytdlp_path,
        "msg": format!("yt-dlp v{} успешно установлен!", ver)
    }))
}

fn install_deno(
    state: &AppState,
    bin_dir: &Path,
    temp_dir: &Path,
    on_progress: ProgressCallback<'_>,
) -> Result<Value, String> {
    let deno_url =
        "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
    let target_exe = bin_dir.join("deno.exe");
    let temp_zip = bin_dir.join("deno.download.zip");
    let temp_exe = bin_dir.join("deno.download.exe");
    let extract_dir = temp_dir.join("deno_extract");

    let _ = fs::remove_file(&temp_zip);
    let _ = fs::remove_file(&temp_exe);
    let _ = fs::remove_dir_all(&extract_dir);

    download_file_streaming(
        DownloadSpec {
            component: "deno",
            url: deno_url,
            target_file: &temp_zip,
            timeout_secs: 180,
            pct_start: 0,
            pct_end: 80,
            stage_desc: "Скачивание Deno JS",
        },
        on_progress,
    )?;

    on_progress("deno", "Распаковка Deno JS...", 85);
    extract_zip_safe(&temp_zip, &extract_dir)?;

    let found_deno = extract_dir.join("deno.exe");
    if !found_deno.exists() {
        let _ = fs::remove_file(&temp_zip);
        let _ = fs::remove_dir_all(&extract_dir);
        return Err("Исполняемый файл deno.exe не найден внутри загруженного архива".to_string());
    }

    let _ = fs::copy(&found_deno, &temp_exe);
    let _ = fs::remove_file(&temp_zip);
    let _ = fs::remove_dir_all(&extract_dir);

    on_progress("deno", "Проверка Deno JS...", 95);
    let ver_raw = verify_executable(&temp_exe, "--version").map_err(|e| {
        let _ = fs::remove_file(&temp_exe);
        format!("Ошибка проверки Deno JS: {}", e)
    })?;
    let ver = ver_raw
        .lines()
        .next()
        .unwrap_or("")
        .replace("deno ", "")
        .trim()
        .to_string();

    on_progress("deno", "Сохранение Deno JS...", 98);
    replace_executable(&temp_exe, &target_exe)?;

    let updated = state.update_config(|c| {
        c.deno_path = target_exe.to_string_lossy().to_string();
    });

    on_progress("deno", "Deno JS успешно установлен!", 100);
    Ok(json!({
        "ok": true,
        "version": ver,
        "path": updated.deno_path,
        "msg": format!("Deno JS v{} успешно установлен!", ver)
    }))
}

fn install_ffmpeg(
    state: &AppState,
    bin_dir: &Path,
    temp_dir: &Path,
    on_progress: ProgressCallback<'_>,
) -> Result<Value, String> {
    let ffmpeg_bin_dir = bin_dir.join("ffmpeg");
    let _ = fs::create_dir_all(&ffmpeg_bin_dir);

    let target_ffmpeg = ffmpeg_bin_dir.join("ffmpeg.exe");
    let target_ffprobe = ffmpeg_bin_dir.join("ffprobe.exe");
    let temp_ffmpeg = ffmpeg_bin_dir.join("ffmpeg.download.exe");
    let temp_ffprobe = ffmpeg_bin_dir.join("ffprobe.download.exe");

    let _ = fs::remove_file(&temp_ffmpeg);
    let _ = fs::remove_file(&temp_ffprobe);

    let gyan_url = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
    let temp_zip = temp_dir.join("ffmpeg_gyan.download.zip");
    let extract_dir = temp_dir.join("ffmpeg_gyan_extract");

    let _ = fs::remove_file(&temp_zip);
    let _ = fs::remove_dir_all(&extract_dir);

    let primary_res: Result<(), String> = (|| {
        download_file_streaming(
            DownloadSpec {
                component: "ffmpeg",
                url: gyan_url,
                target_file: &temp_zip,
                timeout_secs: 600,
                pct_start: 5,
                pct_end: 80,
                stage_desc: "Скачивание FFmpeg + FFprobe",
            },
            on_progress,
        )?;

        on_progress("ffmpeg", "Распаковка архива FFmpeg...", 84);
        extract_zip_safe(&temp_zip, &extract_dir)?;

        let src_ffmpeg = find_file_recursive(&extract_dir, "ffmpeg.exe")
            .ok_or_else(|| "ffmpeg.exe не найден внутри архива".to_string())?;
        let src_ffprobe = find_file_recursive(&extract_dir, "ffprobe.exe")
            .ok_or_else(|| "ffprobe.exe не найден внутри архива".to_string())?;

        on_progress("ffmpeg", "Копирование и проверка FFmpeg...", 92);
        fs::copy(&src_ffmpeg, &temp_ffmpeg)
            .map_err(|e| format!("Ошибка копирования ffmpeg.exe: {}", e))?;
        fs::copy(&src_ffprobe, &temp_ffprobe)
            .map_err(|e| format!("Ошибка копирования ffprobe.exe: {}", e))?;

        let _ = fs::remove_file(&temp_zip);
        let _ = fs::remove_dir_all(&extract_dir);

        verify_executable(&temp_ffmpeg, "-version")
            .map_err(|e| format!("FFmpeg поврежден или не запускается: {}", e))?;
        verify_executable(&temp_ffprobe, "-version")
            .map_err(|e| format!("FFprobe поврежден или не запускается: {}", e))?;

        on_progress("ffmpeg", "Сохранение FFmpeg & FFprobe...", 97);
        replace_executable(&temp_ffmpeg, &target_ffmpeg)?;
        replace_executable(&temp_ffprobe, &target_ffprobe)?;
        Ok(())
    })();

    if primary_res.is_err() {
        let _ = fs::remove_file(&temp_zip);
        let _ = fs::remove_dir_all(&extract_dir);
        let _ = fs::remove_file(&temp_ffmpeg);
        let _ = fs::remove_file(&temp_ffprobe);

        on_progress("ffmpeg", "Резервная загрузка FFmpeg...", 10);
        let ffmpeg_url =
            "https://github.com/eugeneware/ffmpeg-static/releases/latest/download/ffmpeg-win32-x64";
        let ffprobe_url =
            "https://github.com/eugeneware/ffmpeg-static/releases/latest/download/ffprobe-win32-x64";

        download_file_streaming(
            DownloadSpec {
                component: "ffmpeg",
                url: ffmpeg_url,
                target_file: &temp_ffmpeg,
                timeout_secs: 300,
                pct_start: 10,
                pct_end: 50,
                stage_desc: "[Резерв 1/2] Скачивание FFmpeg",
            },
            on_progress,
        )?;
        verify_executable(&temp_ffmpeg, "-version")
            .map_err(|e| format!("FFmpeg поврежден или не запускается: {}", e))?;

        download_file_streaming(
            DownloadSpec {
                component: "ffmpeg",
                url: ffprobe_url,
                target_file: &temp_ffprobe,
                timeout_secs: 300,
                pct_start: 50,
                pct_end: 95,
                stage_desc: "[Резерв 2/2] Скачивание FFprobe",
            },
            on_progress,
        )?;
        verify_executable(&temp_ffprobe, "-version")
            .map_err(|e| format!("FFprobe поврежден или не запускается: {}", e))?;

        replace_executable(&temp_ffmpeg, &target_ffmpeg)?;
        replace_executable(&temp_ffprobe, &target_ffprobe)?;
    }

    on_progress("ffmpeg", "Проверка установленных FFmpeg & FFprobe...", 99);
    let ver = match verify_executable(&target_ffmpeg, "-version") {
        Ok(s) => s
            .replace("ffmpeg version ", "")
            .split_whitespace()
            .next()
            .unwrap_or("Ready")
            .to_string(),
        _ => "Ready".to_string(),
    };

    let updated = state.update_config(|c| {
        c.ffmpeg_dir = ffmpeg_bin_dir.to_string_lossy().to_string();
    });

    on_progress("ffmpeg", "FFmpeg & FFprobe успешно установлены!", 100);
    Ok(json!({
        "ok": true,
        "version": ver,
        "path": updated.ffmpeg_dir,
        "msg": format!("FFmpeg & FFprobe v{} успешно установлены!", ver)
    }))
}

pub fn download_tool(state: &AppState, name: &str, on_progress: ProgressCallback<'_>) -> Value {
    let bin_dir = AppConfig::get_tools_dir();
    let _ = fs::create_dir_all(&bin_dir);

    let temp_dir = std::env::temp_dir().join("clipforge_component_downloads");
    let _ = fs::create_dir_all(&temp_dir);

    match name {
        "ytdlp" => {
            on_progress("ytdlp", "Загрузка yt-dlp.exe...", 10);
            match install_ytdlp(state, &bin_dir, on_progress) {
                Ok(val) => val,
                Err(e) => {
                    on_progress("ytdlp", &format!("Ошибка: {}", e), 0);
                    json!({ "ok": false, "msg": e })
                }
            }
        }
        "deno" => {
            on_progress("deno", "Загрузка Deno JS Runtime...", 10);
            match install_deno(state, &bin_dir, &temp_dir, on_progress) {
                Ok(val) => val,
                Err(e) => {
                    on_progress("deno", &format!("Ошибка: {}", e), 0);
                    json!({ "ok": false, "msg": e })
                }
            }
        }
        "ffmpeg" => {
            on_progress("ffmpeg", "Загрузка FFmpeg & FFprobe...", 10);
            match install_ffmpeg(state, &bin_dir, &temp_dir, on_progress) {
                Ok(val) => val,
                Err(e) => {
                    on_progress("ffmpeg", &format!("Ошибка: {}", e), 0);
                    json!({ "ok": false, "msg": e })
                }
            }
        }
        "all" => {
            let mut results = serde_json::Map::new();

            on_progress("all", "[1/3] Загрузка yt-dlp...", 15);
            let yt_res = install_ytdlp(state, &bin_dir, on_progress);
            results.insert(
                "ytdlp".to_string(),
                match &yt_res {
                    Ok(v) => v.clone(),
                    Err(e) => json!({ "ok": false, "msg": e }),
                },
            );

            on_progress("all", "[2/3] Загрузка Deno JS...", 50);
            let deno_res = install_deno(state, &bin_dir, &temp_dir, on_progress);
            results.insert(
                "deno".to_string(),
                match &deno_res {
                    Ok(v) => v.clone(),
                    Err(e) => json!({ "ok": false, "msg": e }),
                },
            );

            on_progress("all", "[3/3] Загрузка FFmpeg + FFprobe...", 80);
            let ff_res = install_ffmpeg(state, &bin_dir, &temp_dir, on_progress);
            results.insert(
                "ffmpeg".to_string(),
                match &ff_res {
                    Ok(v) => v.clone(),
                    Err(e) => json!({ "ok": false, "msg": e }),
                },
            );

            let all_ok = yt_res.is_ok() && deno_res.is_ok() && ff_res.is_ok();
            on_progress(
                "all",
                if all_ok {
                    "Все компоненты успешно установлены!"
                } else {
                    "Установка завершена с замечаниями"
                },
                100,
            );

            json!({
                "ok": all_ok,
                "results": results,
                "tools": state.config().validate_tools()
            })
        }
        _ => json!({ "ok": false, "msg": format!("Неизвестный компонент: {}", name) }),
    }
}
