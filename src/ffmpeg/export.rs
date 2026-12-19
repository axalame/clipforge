use super::{get_output_path, push_x264_yuv420p, round_ms, unique_temp_file};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

pub(crate) fn build_compress(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let codec = params["codec"].as_str().unwrap_or("libx264");
    let preset = params["preset"].as_str().unwrap_or("medium");
    let target_size_mb = params["target_size_mb"].as_f64().unwrap_or(0.0);
    let is_x264 = codec == "libx264";

    if target_size_mb > 0.0 {
        let mut duration = params["duration"].as_f64().unwrap_or(0.0);
        if duration <= 1.0 {
            duration = 60.0;
        }
        let total_bits = target_size_mb * 8.0 * 1024.0 * 1024.0 * 0.95;
        let audio_kbps = 128.0;
        let video_kbps = (((total_bits / duration) - (audio_kbps * 1000.0)) / 1000.0).max(100.0);

        let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
            get_output_path(
                input_path,
                &format!("fit_{}mb", target_size_mb as i64),
                out_dir,
                None,
            )
        });

        cmd.extend(vec![
            "-i".to_string(),
            input_path.to_string(),
            "-c:v".to_string(),
            codec.to_string(),
        ]);
        if is_x264 {
            cmd.extend(vec!["-pix_fmt".to_string(), "yuv420p".to_string()]);
        }
        cmd.extend(vec![
            "-preset".to_string(),
            preset.to_string(),
            "-b:v".to_string(),
            format!("{}k", video_kbps as i64),
            "-maxrate".to_string(),
            format!("{}k", (video_kbps * 1.5) as i64),
            "-bufsize".to_string(),
            format!("{}k", (video_kbps * 2.0) as i64),
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            target_out.clone(),
        ]);
        Ok(target_out)
    } else {
        let crf = params["crf"].as_i64().unwrap_or(23);
        let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
            get_output_path(input_path, &format!("compressed_{}", preset), out_dir, None)
        });

        cmd.extend(vec![
            "-i".to_string(),
            input_path.to_string(),
            "-c:v".to_string(),
            codec.to_string(),
        ]);
        if is_x264 {
            cmd.extend(vec!["-pix_fmt".to_string(), "yuv420p".to_string()]);
        }

        if codec.contains("nvenc") {
            cmd.extend(vec![
                "-cq".to_string(),
                crf.to_string(),
                "-preset".to_string(),
                preset.to_string(),
            ]);
        } else {
            cmd.extend(vec![
                "-crf".to_string(),
                crf.to_string(),
                "-preset".to_string(),
                preset.to_string(),
            ]);
        }

        cmd.extend(vec![
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            target_out.clone(),
        ]);
        Ok(target_out)
    }
}

pub(crate) fn build_convert(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let fmt = params["target_format"]
        .as_str()
        .or_else(|| params["format"].as_str())
        .unwrap_or("mp4")
        .to_lowercase()
        .replace('.', "");
    let fast = params["fast"].as_bool().unwrap_or(true);
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "converted", out_dir, Some(&fmt)));

    cmd.extend(vec!["-i".to_string(), input_path.to_string()]);

    if fast && (fmt == "mp4" || fmt == "mkv" || fmt == "mov") {
        cmd.extend(vec!["-c".to_string(), "copy".to_string()]);
    } else {
        push_x264_yuv420p(cmd);
        cmd.extend(vec!["-c:a".to_string(), "aac".to_string()]);
    }

    cmd.push(target_out.clone());
    Ok(target_out)
}

pub(crate) fn build_create_gif(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let start = round_ms(params["start"].as_f64().unwrap_or(0.0).max(0.0));
    let duration = round_ms(params["duration"].as_f64().unwrap_or(5.0).max(0.1));
    let quality = params["quality"].as_str().unwrap_or("480p");
    let fps = params["fps"]
        .as_i64()
        .or_else(|| params["fps"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(15);
    let format = params["format"].as_str().unwrap_or("gif").to_lowercase();

    let w = match quality {
        "320p" => 480,
        "480p" => 640,
        "720p" => 960,
        _ => 640,
    };

    if format == "webp" {
        let target_out = output_path
            .map(|s| s.to_string())
            .unwrap_or_else(|| get_output_path(input_path, "anim", out_dir, Some("webp")));

        let filter_str = format!("fps={},scale={}:-2:flags=lanczos", fps, w);

        cmd.extend(vec![
            "-ss".to_string(),
            start.to_string(),
            "-t".to_string(),
            duration.to_string(),
            "-i".to_string(),
            input_path.to_string(),
            "-vf".to_string(),
            filter_str,
            "-an".to_string(),
            "-c:v".to_string(),
            "libwebp".to_string(),
            "-lossless".to_string(),
            "0".to_string(),
            "-q:v".to_string(),
            "75".to_string(),
            "-loop".to_string(),
            "0".to_string(),
            target_out.clone(),
        ]);
        Ok(target_out)
    } else {
        let target_out = output_path
            .map(|s| s.to_string())
            .unwrap_or_else(|| get_output_path(input_path, "anim", out_dir, Some("gif")));

        let filter_str = format!(
            "fps={},scale={}:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse",
            fps, w
        );

        cmd.extend(vec![
            "-ss".to_string(),
            start.to_string(),
            "-t".to_string(),
            duration.to_string(),
            "-i".to_string(),
            input_path.to_string(),
            "-vf".to_string(),
            filter_str,
            "-loop".to_string(),
            "0".to_string(),
            target_out.clone(),
        ]);
        Ok(target_out)
    }
}

pub(crate) fn build_apply_metadata(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "meta", out_dir, None));

    cmd.extend(vec!["-i".to_string(), input_path.to_string()]);

    for key in ["title", "artist", "comment"] {
        if let Some(val) = params[key].as_str() {
            if !val.is_empty() {
                cmd.extend(vec!["-metadata".to_string(), format!("{}={}", key, val)]);
            }
        }
    }

    cmd.extend(vec![
        "-c".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_merge_videos(
    cmd: &mut Vec<String>,
    temp_files: &mut Vec<PathBuf>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let files = params["files"]
        .as_array()
        .ok_or_else(|| "Список файлов для объединения пуст".to_string())?;

    if files.is_empty() {
        return Err("Для объединения требуется минимум 1 файл".to_string());
    }

    let first_file = files[0].as_str().unwrap_or(input_path);
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(first_file, "merged", out_dir, None));

    let list_file = unique_temp_file("concat_list", "txt");
    let mut content = String::new();
    for f in files {
        if let Some(p) = f.as_str() {
            let sanitized = p.replace('\\', "/").replace('\'', "'\\''");
            content.push_str(&format!("file '{}'\n", sanitized));
        }
    }
    fs::write(&list_file, content).map_err(|e| format!("Не удалось создать concat list: {}", e))?;
    temp_files.push(list_file.clone());

    cmd.extend(vec![
        "-f".to_string(),
        "concat".to_string(),
        "-safe".to_string(),
        "0".to_string(),
        "-i".to_string(),
        list_file.to_string_lossy().to_string(),
        "-c".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}
