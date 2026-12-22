use super::{
    build_atempo_filter, format_ffmpeg_time, format_trim_tag, get_output_path, push_x264_yuv420p,
    round_ms,
};
use serde_json::Value;
use std::path::Path;

pub(crate) fn build_trim(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let start = round_ms(params["start"].as_f64().unwrap_or(0.0).max(0.0));
    let end = round_ms(params["end"].as_f64().unwrap_or(10.0).max(0.0));
    let duration = round_ms((end - start).max(0.1));
    let accurate = params["accurate"].as_bool().unwrap_or(false);
    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(
            input_path,
            &format!("trim_{}_{}", format_trim_tag(start), format_trim_tag(end)),
            out_dir,
            None,
        )
    });

    cmd.extend(vec![
        "-ss".to_string(),
        format_ffmpeg_time(start),
        "-i".to_string(),
        input_path.to_string(),
        "-t".to_string(),
        format_ffmpeg_time(duration),
    ]);

    if accurate {
        push_x264_yuv420p(cmd);
        cmd.extend(vec![
            "-preset".to_string(),
            "fast".to_string(),
            "-crf".to_string(),
            "18".to_string(),
            "-c:a".to_string(),
            "aac".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
        ]);
    } else {
        cmd.extend(vec!["-c".to_string(), "copy".to_string()]);
    }

    cmd.push(target_out.clone());
    Ok(target_out)
}

/// Normalizes and merges overlapping intervals, returning sorted non-empty `(start, end)` spans.
pub(crate) fn normalize_intervals(raw: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut items: Vec<(f64, f64)> = raw
        .iter()
        .copied()
        .filter(|(s, e)| *e > *s && *e > 0.0)
        .map(|(s, e)| (round_ms(s.max(0.0)), round_ms(e)))
        .collect();
    items.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (s, e) in items {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

pub(crate) fn invert_intervals(cuts: &[(f64, f64)], total_duration: f64) -> Vec<(f64, f64)> {
    let merged = normalize_intervals(cuts);
    let mut keeps = Vec::new();
    let mut cursor = 0.0_f64;
    for (s, e) in merged {
        if s - cursor >= 0.05 {
            keeps.push((round_ms(cursor), round_ms(s)));
        }
        cursor = cursor.max(e.min(total_duration));
    }
    if total_duration - cursor >= 0.05 {
        keeps.push((round_ms(cursor), round_ms(total_duration)));
    }
    keeps
}

/// Multi-segment trim (`mode: "keep"`) or middle cutout (`mode: "cut"`) in a single FFmpeg pass.
pub(crate) fn build_multi_trim(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let mode = params["mode"].as_str().unwrap_or("keep");
    let has_audio = params["has_audio"].as_bool().unwrap_or(true);
    let total_dur = params["duration"].as_f64().unwrap_or(0.0);

    let seg_arr = params["segments"]
        .as_array()
        .ok_or_else(|| "Список отрезков не указан".to_string())?;
    let mut parsed: Vec<(f64, f64)> = Vec::new();
    for item in seg_arr {
        let s = item["start"].as_f64().unwrap_or(0.0);
        let e = item["end"].as_f64().unwrap_or(0.0);
        if e > s {
            parsed.push((s, e));
        }
    }
    if parsed.is_empty() {
        return Err("Укажите хотя бы один корректный отрезок (Конец > Начало)".to_string());
    }

    let keeps = if mode == "cut" {
        if total_dur <= 0.0 {
            return Err("Не удалось определить длительность видео для вырезания".to_string());
        }
        let k = invert_intervals(&parsed, total_dur);
        if k.is_empty() {
            return Err("Не осталось ни одного фрагмента после вырезания".to_string());
        }
        k
    } else {
        let m = normalize_intervals(&parsed);
        if m.is_empty() {
            return Err("Нет корректных отрезков для сохранения".to_string());
        }
        m
    };

    let mut parts = Vec::new();
    let mut concat_inputs = String::new();
    for (idx, &(start, end)) in keeps.iter().enumerate() {
        parts.push(format!(
            "[0:v]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[v{}]",
            start, end, idx
        ));
        if has_audio {
            parts.push(format!(
                "[0:a]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[a{}]",
                start, end, idx
            ));
            concat_inputs.push_str(&format!("[v{}][a{}]", idx, idx));
        } else {
            concat_inputs.push_str(&format!("[v{}]", idx));
        }
    }

    if has_audio {
        parts.push(format!(
            "{}concat=n={}:v=1:a=1[outv][outa]",
            concat_inputs,
            keeps.len()
        ));
    } else {
        parts.push(format!(
            "{}concat=n={}:v=1:a=0[outv]",
            concat_inputs,
            keeps.len()
        ));
    }

    let suffix = if mode == "cut" { "cutout" } else { "multitrim" };
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, suffix, out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-filter_complex".to_string(),
        parts.join(";"),
        "-map".to_string(),
        "[outv]".to_string(),
    ]);
    if has_audio {
        cmd.extend(vec!["-map".to_string(), "[outa]".to_string()]);
    }
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-preset".to_string(),
        "fast".to_string(),
        "-crf".to_string(),
        "20".to_string(),
    ]);
    if has_audio {
        cmd.extend(vec![
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "192k".to_string(),
        ]);
    } else {
        cmd.push("-an".to_string());
    }
    cmd.extend(vec![
        "-movflags".to_string(),
        "+faststart".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

/// Reverse playback or boomerang (forward + reverse) with optional audio reversal.
pub(crate) fn build_reverse(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let mode = params["mode"].as_str().unwrap_or("reverse");
    let mute = params["mute"].as_bool().unwrap_or(false);
    let has_audio = params["has_audio"].as_bool().unwrap_or(true) && !mute;

    let (fc, suffix) = if mode == "boomerang" {
        let fc = if has_audio {
            "[0:v]split[v1][v2];[v2]reverse[vr];[0:a]asplit[a1][a2];[a2]areverse[ar];[v1][a1][vr][ar]concat=n=2:v=1:a=1[outv][outa]"
        } else {
            "[0:v]split[v1][v2];[v2]reverse[vr];[v1][vr]concat=n=2:v=1:a=0[outv]"
        };
        (fc.to_string(), "boomerang")
    } else {
        let fc = if has_audio {
            "[0:v]reverse[outv];[0:a]areverse[outa]"
        } else {
            "[0:v]reverse[outv]"
        };
        (fc.to_string(), "reversed")
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, suffix, out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-filter_complex".to_string(),
        fc,
        "-map".to_string(),
        "[outv]".to_string(),
    ]);
    if has_audio {
        cmd.extend(vec!["-map".to_string(), "[outa]".to_string()]);
    }
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-preset".to_string(),
        "fast".to_string(),
        "-crf".to_string(),
        "20".to_string(),
    ]);
    if has_audio {
        cmd.extend(vec![
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "192k".to_string(),
        ]);
    } else {
        cmd.push("-an".to_string());
    }
    cmd.extend(vec![
        "-movflags".to_string(),
        "+faststart".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_split(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
) -> Result<String, String> {
    let chunk_sec = params["chunk_duration"].as_i64().unwrap_or(30).max(1);
    let p = Path::new(input_path);
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p.extension().unwrap_or_default().to_string_lossy();
    let pattern = Path::new(out_dir)
        .join(format!("{}_part_%03d.{}", stem, ext))
        .to_string_lossy()
        .to_string();

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-f".to_string(),
        "segment".to_string(),
        "-segment_time".to_string(),
        chunk_sec.to_string(),
        "-reset_timestamps".to_string(),
        "1".to_string(),
        pattern,
    ]);
    Ok(out_dir.to_string())
}

pub(crate) fn build_change_speed(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let speed = params["speed"].as_f64().unwrap_or(1.5).clamp(0.25, 10.0);
    let audio_mode = params["audio_mode"].as_str().unwrap_or("sync");
    let keep_pitch = params["keep_pitch"].as_bool().unwrap_or(true);
    let sample_rate = params["audio_sample_rate"]
        .as_i64()
        .filter(|&sr| (8000..=192000).contains(&sr))
        .unwrap_or(48000);
    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(input_path, &format!("speed_{}x", speed), out_dir, None)
    });

    let pts = 1.0 / speed;
    let v_filter = format!("[0:v]setpts={:.4}*PTS[v]", pts);

    match audio_mode {
        "mute" => {
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-filter_complex".to_string(),
                v_filter,
                "-map".to_string(),
                "[v]".to_string(),
                "-an".to_string(),
            ]);
            push_x264_yuv420p(cmd);
            cmd.push(target_out.clone());
        }
        "keep_original" => {
            let a_filter = "[0:a]anull[a]";
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-filter_complex".to_string(),
                format!("{};{}", v_filter, a_filter),
                "-map".to_string(),
                "[v]".to_string(),
                "-map".to_string(),
                "[a]".to_string(),
            ]);
            push_x264_yuv420p(cmd);
            cmd.extend(vec![
                "-c:a".to_string(),
                "aac".to_string(),
                "-shortest".to_string(),
                target_out.clone(),
            ]);
        }
        "custom" => {
            let audio_speed = params["audio_speed"]
                .as_f64()
                .unwrap_or(1.0)
                .clamp(0.25, 10.0);
            let a_filter = if keep_pitch {
                build_atempo_filter(audio_speed)
            } else {
                format!(
                    "[0:a]asetrate={}*{:.2},aresample={}[a]",
                    sample_rate, audio_speed, sample_rate
                )
            };
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-filter_complex".to_string(),
                format!("{};{}", v_filter, a_filter),
                "-map".to_string(),
                "[v]".to_string(),
                "-map".to_string(),
                "[a]".to_string(),
            ]);
            push_x264_yuv420p(cmd);
            cmd.extend(vec![
                "-c:a".to_string(),
                "aac".to_string(),
                "-shortest".to_string(),
                target_out.clone(),
            ]);
        }
        _ => {
            let a_filter = if keep_pitch {
                build_atempo_filter(speed)
            } else {
                format!(
                    "[0:a]asetrate={}*{:.2},aresample={}[a]",
                    sample_rate, speed, sample_rate
                )
            };
            cmd.extend(vec![
                "-i".to_string(),
                input_path.to_string(),
                "-filter_complex".to_string(),
                format!("{};{}", v_filter, a_filter),
                "-map".to_string(),
                "[v]".to_string(),
                "-map".to_string(),
                "[a]".to_string(),
            ]);
            push_x264_yuv420p(cmd);
            cmd.extend(vec![
                "-c:a".to_string(),
                "aac".to_string(),
                target_out.clone(),
            ]);
        }
    }
    Ok(target_out)
}
