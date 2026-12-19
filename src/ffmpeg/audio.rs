use super::{get_output_path, push_x264_yuv420p};
use crate::config::AppConfig;
use crate::media_info::get_media_info;
use crate::win::silent_cmd;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static RE_SILENCE_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"silence_start:\s*([\d\.]+)").unwrap());
static RE_SILENCE_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"silence_end:\s*([\d\.]+)").unwrap());

pub(crate) fn build_normalize_audio(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let i = params["i"].as_f64().unwrap_or(-16.0).clamp(-70.0, -5.0);
    let tp = params["tp"].as_f64().unwrap_or(-1.5).clamp(-9.0, 0.0);
    let lra = params["lra"].as_f64().unwrap_or(11.0).clamp(1.0, 50.0);

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "loudnorm", out_dir, None));

    let af = format!("loudnorm=I={:.1}:TP={:.1}:LRA={:.1}", i, tp, lra);

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-af".to_string(),
        af,
        "-c:v".to_string(),
        "copy".to_string(),
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        "192k".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn parse_silencedetect_output(stderr: &str, total_duration: f64) -> Vec<(f64, f64)> {
    let mut intervals = Vec::new();
    let mut open_start: Option<f64> = None;

    for line in stderr.lines() {
        if let Some(caps) = RE_SILENCE_START.captures(line) {
            if let Ok(s) = caps[1].parse::<f64>() {
                open_start = Some(s.max(0.0));
            }
        } else if let Some(caps) = RE_SILENCE_END.captures(line) {
            if let (Some(start), Ok(end)) = (open_start.take(), caps[1].parse::<f64>()) {
                if end > start {
                    intervals.push((start, end.min(total_duration.max(end))));
                }
            }
        }
    }

    if let Some(start) = open_start {
        if total_duration > start {
            intervals.push((start, total_duration));
        }
    }

    intervals
}

pub(crate) fn compute_keep_segments(
    silences: &[(f64, f64)],
    total_duration: f64,
) -> Vec<(f64, f64)> {
    let min_keep = 0.05;
    let mut keeps = Vec::new();
    let mut cursor = 0.0_f64;

    for &(s_start, s_end) in silences {
        if s_start - cursor >= min_keep {
            keeps.push((cursor, s_start));
        }
        cursor = cursor.max(s_end);
    }

    if total_duration - cursor >= min_keep {
        keeps.push((cursor, total_duration));
    }
    keeps
}

pub(crate) fn build_keep_concat_filter(keeps: &[(f64, f64)]) -> String {
    let mut parts = Vec::new();
    let mut inputs = String::new();

    for (idx, &(start, end)) in keeps.iter().enumerate() {
        parts.push(format!(
            "[0:v]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[v{}]",
            start, end, idx
        ));
        parts.push(format!(
            "[0:a]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[a{}]",
            start, end, idx
        ));
        inputs.push_str(&format!("[v{}][a{}]", idx, idx));
    }

    parts.push(format!(
        "{}concat=n={}:v=1:a=1[outv][outa]",
        inputs,
        keeps.len()
    ));
    parts.join(";")
}

/// True A/V-synchronized silence removal: detects silence spans via `silencedetect`,
/// computes non-silent keep intervals, and trims both video and audio together via `concat`.
pub(crate) fn build_remove_silence(
    cfg: &AppConfig,
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let db = params["threshold_db"]
        .as_i64()
        .unwrap_or(-30)
        .clamp(-80, -1);
    let dur = params["min_duration"].as_f64().unwrap_or(1.5).max(0.1);
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "silence_removed", out_dir, None));

    let info = get_media_info(input_path, cfg);
    let total_dur = params["duration"]
        .as_f64()
        .or_else(|| info["duration"].as_f64())
        .unwrap_or(0.0);

    let ffmpeg = cfg.ffmpeg_exe();
    let detect_out = silent_cmd(&ffmpeg)
        .args([
            "-hide_banner",
            "-i",
            input_path,
            "-af",
            &format!("silencedetect=noise={}dB:d={:.2}", db, dur),
            "-f",
            "null",
            "-",
        ])
        .output();

    if let Ok(out) = detect_out {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if total_dur > 0.0 {
            let silences = parse_silencedetect_output(&stderr, total_dur);
            let keeps = compute_keep_segments(&silences, total_dur);
            if !silences.is_empty() && keeps.is_empty() {
                return Err("Весь ролик распознан как тишина — уменьшите порог dB".to_string());
            }
            if !keeps.is_empty() && keeps.len() <= 200 {
                let fc = build_keep_concat_filter(&keeps);
                cmd.extend(vec![
                    "-i".to_string(),
                    input_path.to_string(),
                    "-filter_complex".to_string(),
                    fc,
                    "-map".to_string(),
                    "[outv]".to_string(),
                    "-map".to_string(),
                    "[outa]".to_string(),
                ]);
                push_x264_yuv420p(cmd);
                cmd.extend(vec![
                    "-c:a".to_string(),
                    "aac".to_string(),
                    "-movflags".to_string(),
                    "+faststart".to_string(),
                    target_out.clone(),
                ]);
                return Ok(target_out);
            }
        }
    }

    // No silence detected (or audio-only/unknown duration): safe stream copy without A/V drift
    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-c".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_replace_audio(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let audio_file = params["audio_file"]
        .as_str()
        .ok_or_else(|| "Аудиофайл не указан".to_string())?;
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "replaced_audio", out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-i".to_string(),
        audio_file.to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
        "-c:a".to_string(),
        "aac".to_string(),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "1:a:0".to_string(),
        "-shortest".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_extract_audio(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let format = params["format"].as_str().unwrap_or("mp3").to_lowercase();
    let bitrate = params["bitrate"].as_str().unwrap_or("320k");

    match format.as_str() {
        "wav" => {
            let target_out = output_path
                .map(|s| s.to_string())
                .unwrap_or_else(|| get_output_path(input_path, "audio", out_dir, Some("wav")));
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-vn".to_string(),
                "-c:a".to_string(),
                "pcm_s16le".to_string(),
                target_out.clone(),
            ]);
            Ok(target_out)
        }
        "copy" => {
            let ext = params["ext"].as_str().unwrap_or("m4a");
            let target_out = output_path
                .map(|s| s.to_string())
                .unwrap_or_else(|| get_output_path(input_path, "audio", out_dir, Some(ext)));
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-vn".to_string(),
                "-c:a".to_string(),
                "copy".to_string(),
                target_out.clone(),
            ]);
            Ok(target_out)
        }
        _ => {
            let target_out = output_path
                .map(|s| s.to_string())
                .unwrap_or_else(|| get_output_path(input_path, "audio", out_dir, Some("mp3")));
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-vn".to_string(),
                "-c:a".to_string(),
                "libmp3lame".to_string(),
                "-b:a".to_string(),
                bitrate.to_string(),
                target_out.clone(),
            ]);
            Ok(target_out)
        }
    }
}

pub(crate) fn build_mute_video(
    cmd: &mut Vec<String>,
    input_path: &str,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "muted", out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-an".to_string(),
        "-c:v".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}
