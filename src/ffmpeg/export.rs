use super::{get_output_path, push_x264_yuv420p, round_ms, unique_temp_file};
use crate::config::AppConfig;
use crate::win::silent_cmd;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

const CANDIDATE_ENCODERS: &[(&str, &str, &str)] = &[
    ("libx264", "H.264 (CPU x264)", "cpu"),
    ("libx265", "H.265 / HEVC (CPU x265)", "cpu"),
    ("h264_nvenc", "H.264 (NVIDIA NVENC)", "nvenc"),
    ("hevc_nvenc", "H.265 / HEVC (NVIDIA NVENC)", "nvenc"),
    ("av1_nvenc", "AV1 (NVIDIA NVENC)", "nvenc"),
    ("h264_qsv", "H.264 (Intel QuickSync)", "qsv"),
    ("hevc_qsv", "H.265 / HEVC (Intel QuickSync)", "qsv"),
    ("h264_amf", "H.264 (AMD AMF)", "amf"),
    ("hevc_amf", "H.265 / HEVC (AMD AMF)", "amf"),
    ("libvpx-vp9", "VP9 (CPU)", "cpu"),
    ("libsvtav1", "AV1 (CPU SVT-AV1)", "cpu"),
];

pub fn parse_available_encoders(stdout: &str) -> Vec<Value> {
    let mut found = Vec::new();
    for &(id, label, backend) in CANDIDATE_ENCODERS {
        let needle = format!(" {} ", id);
        if stdout.lines().any(|line| line.contains(&needle)) {
            found.push(json!({
                "value": id,
                "label": label,
                "backend": backend,
                "hardware": backend != "cpu"
            }));
        }
    }
    if found.is_empty() {
        found.push(json!({
            "value": "libx264",
            "label": "H.264 (CPU x264)",
            "backend": "cpu",
            "hardware": false
        }));
    }
    found
}

pub fn detect_encoders(cfg: &AppConfig) -> Value {
    let ffmpeg = cfg.ffmpeg_exe();
    match silent_cmd(&ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
    {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            json!({
                "ok": true,
                "encoders": parse_available_encoders(&stdout)
            })
        }
        Ok(_) | Err(_) => json!({
            "ok": false,
            "encoders": parse_available_encoders("")
        }),
    }
}

pub(crate) fn compute_fit_video_kbps(
    target_size_mb: f64,
    duration_sec: f64,
    audio_kbps: f64,
) -> i64 {
    let duration = if duration_sec <= 1.0 {
        60.0
    } else {
        duration_sec
    };
    let total_bits = target_size_mb * 8.0 * 1024.0 * 1024.0 * 0.95;
    let video_kbps = (((total_bits / duration) - (audio_kbps * 1000.0)) / 1000.0).max(100.0);
    video_kbps as i64
}

pub(crate) fn map_hw_preset(codec: &str, preset: &str) -> String {
    if codec.contains("nvenc") {
        match preset {
            "ultrafast" => "p1",
            "fast" => "p3",
            "medium" => "p4",
            "slow" => "p6",
            "veryslow" => "p7",
            other => other,
        }
        .to_string()
    } else if codec.contains("amf") {
        match preset {
            "ultrafast" | "fast" => "speed",
            "slow" | "veryslow" => "quality",
            _ => "balanced",
        }
        .to_string()
    } else {
        preset.to_string()
    }
}

pub(crate) fn supports_software_two_pass(codec: &str) -> bool {
    matches!(codec, "libx264" | "libx265" | "libvpx-vp9")
}

pub type TwoPassPlan = (Vec<String>, Vec<String>, String, Vec<PathBuf>);

/// Builds a true 2-pass command pair `(pass1, pass2, target_out, temp_files)` for Fit-to-Size.
pub fn build_compress_two_pass(
    cfg: &AppConfig,
    input_path: &str,
    params: &Value,
    output_path: Option<&str>,
) -> Result<TwoPassPlan, String> {
    let codec = params["codec"].as_str().unwrap_or("libx264");
    if !supports_software_two_pass(codec) {
        return Err("2-Pass поддерживается для libx264, libx265 и libvpx-vp9".to_string());
    }
    let preset = params["preset"].as_str().unwrap_or("medium");
    let target_size_mb = params["target_size_mb"].as_f64().unwrap_or(0.0);
    if target_size_mb <= 0.0 {
        return Err("Укажите целевой размер в МБ для 2-Pass сжатия".to_string());
    }
    let duration = params["duration"].as_f64().unwrap_or(60.0);
    let video_kbps = compute_fit_video_kbps(target_size_mb, duration, 128.0);
    let out_dir = params["output_dir"]
        .as_str()
        .unwrap_or(&cfg.output_dir)
        .to_string();

    let ext_override = if codec == "libvpx-vp9" {
        Some("webm")
    } else {
        None
    };
    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(
            input_path,
            &format!("fit_{}mb_2p", target_size_mb as i64),
            &out_dir,
            ext_override,
        )
    });

    let passlog = unique_temp_file("ff2pass", "log");
    let passlog_prefix = passlog.to_string_lossy().to_string();
    let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };

    let ffmpeg = cfg.ffmpeg_exe();
    let mut pass1 = vec![
        ffmpeg.clone(),
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-i".to_string(),
        input_path.to_string(),
        "-c:v".to_string(),
        codec.to_string(),
    ];
    if codec == "libx264" || codec == "libx265" {
        pass1.extend(vec!["-pix_fmt".to_string(), "yuv420p".to_string()]);
    }
    pass1.extend(vec![
        "-preset".to_string(),
        preset.to_string(),
        "-b:v".to_string(),
        format!("{}k", video_kbps),
        "-pass".to_string(),
        "1".to_string(),
        "-passlogfile".to_string(),
        passlog_prefix.clone(),
        "-an".to_string(),
        "-f".to_string(),
        if codec == "libvpx-vp9" {
            "webm".to_string()
        } else {
            "mp4".to_string()
        },
        null_sink.to_string(),
    ]);

    let mut pass2 = vec![
        ffmpeg,
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-i".to_string(),
        input_path.to_string(),
        "-c:v".to_string(),
        codec.to_string(),
    ];
    if codec == "libx264" || codec == "libx265" {
        pass2.extend(vec!["-pix_fmt".to_string(), "yuv420p".to_string()]);
    }
    pass2.extend(vec![
        "-preset".to_string(),
        preset.to_string(),
        "-b:v".to_string(),
        format!("{}k", video_kbps),
        "-pass".to_string(),
        "2".to_string(),
        "-passlogfile".to_string(),
        passlog_prefix.clone(),
    ]);
    if codec == "libvpx-vp9" {
        pass2.extend(vec![
            "-c:a".to_string(),
            "libopus".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
        ]);
    } else {
        pass2.extend(vec![
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
        ]);
    }
    pass2.push(target_out.clone());

    let temp_files = vec![
        PathBuf::from(format!("{}-0.log", passlog_prefix)),
        PathBuf::from(format!("{}-0.log.mbtree", passlog_prefix)),
        PathBuf::from(format!("{}-0.log.temp", passlog_prefix)),
        PathBuf::from(format!("{}-0.log.mbtree.temp", passlog_prefix)),
        passlog,
    ];

    Ok((pass1, pass2, target_out, temp_files))
}

pub(crate) fn push_video_codec_args(
    cmd: &mut Vec<String>,
    codec: &str,
    preset: &str,
    crf: Option<i64>,
    bitrate_kbps: Option<i64>,
) {
    let mapped_preset = map_hw_preset(codec, preset);
    cmd.extend(vec!["-c:v".to_string(), codec.to_string()]);

    if matches!(codec, "libx264" | "libx265") {
        cmd.extend(vec!["-pix_fmt".to_string(), "yuv420p".to_string()]);
    }

    if let Some(kbps) = bitrate_kbps {
        if codec.contains("nvenc") {
            cmd.extend(vec![
                "-preset".to_string(),
                mapped_preset,
                "-rc".to_string(),
                "vbr".to_string(),
                "-multipass".to_string(),
                "fullres".to_string(),
                "-b:v".to_string(),
                format!("{}k", kbps),
                "-maxrate".to_string(),
                format!("{}k", (kbps as f64 * 1.5) as i64),
                "-bufsize".to_string(),
                format!("{}k", kbps * 2),
            ]);
        } else if codec.contains("amf") {
            cmd.extend(vec![
                "-quality".to_string(),
                mapped_preset,
                "-b:v".to_string(),
                format!("{}k", kbps),
                "-maxrate".to_string(),
                format!("{}k", (kbps as f64 * 1.5) as i64),
                "-bufsize".to_string(),
                format!("{}k", kbps * 2),
            ]);
        } else {
            cmd.extend(vec![
                "-preset".to_string(),
                mapped_preset,
                "-b:v".to_string(),
                format!("{}k", kbps),
                "-maxrate".to_string(),
                format!("{}k", (kbps as f64 * 1.5) as i64),
                "-bufsize".to_string(),
                format!("{}k", kbps * 2),
            ]);
        }
    } else {
        let q = crf.unwrap_or(23);
        if codec.contains("nvenc") {
            cmd.extend(vec![
                "-rc".to_string(),
                "vbr".to_string(),
                "-cq".to_string(),
                q.to_string(),
                "-b:v".to_string(),
                "0".to_string(),
                "-preset".to_string(),
                mapped_preset,
            ]);
        } else if codec.contains("qsv") {
            cmd.extend(vec![
                "-global_quality".to_string(),
                q.to_string(),
                "-preset".to_string(),
                mapped_preset,
            ]);
        } else if codec.contains("amf") {
            cmd.extend(vec![
                "-quality".to_string(),
                mapped_preset,
                "-rc".to_string(),
                "cqp".to_string(),
                "-qp_i".to_string(),
                q.to_string(),
                "-qp_p".to_string(),
                q.to_string(),
            ]);
        } else {
            cmd.extend(vec![
                "-crf".to_string(),
                q.to_string(),
                "-preset".to_string(),
                mapped_preset,
            ]);
        }
    }
}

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

    if target_size_mb > 0.0 {
        let duration = params["duration"].as_f64().unwrap_or(60.0);
        let video_kbps = compute_fit_video_kbps(target_size_mb, duration, 128.0);
        let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
            get_output_path(
                input_path,
                &format!("fit_{}mb", target_size_mb as i64),
                out_dir,
                None,
            )
        });

        cmd.extend(vec!["-i".to_string(), input_path.to_string()]);
        push_video_codec_args(cmd, codec, preset, None, Some(video_kbps));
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
    } else {
        let crf = params["crf"].as_i64().unwrap_or(23);
        let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
            get_output_path(input_path, &format!("compressed_{}", preset), out_dir, None)
        });

        cmd.extend(vec!["-i".to_string(), input_path.to_string()]);
        push_video_codec_args(cmd, codec, preset, Some(crf), None);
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
