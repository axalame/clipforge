use super::{get_output_path, push_x264_yuv420p};
use crate::config::AppConfig;
use crate::win::silent_cmd;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::LazyLock;

static RE_CROPDETECT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"crop=(\d+):(\d+):(\d+):(\d+)").unwrap());

pub(crate) fn build_rotate(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let angle = params["angle"].as_i64().unwrap_or(90);
    let hflip = params["hflip"].as_bool().unwrap_or(false);
    let vflip = params["vflip"].as_bool().unwrap_or(false);

    let mut filters: Vec<&str> = Vec::new();
    match angle {
        90 => filters.push("transpose=1"),
        180 => {
            filters.push("transpose=1");
            filters.push("transpose=1");
        }
        270 => filters.push("transpose=2"),
        _ => {}
    }
    if hflip {
        filters.push("hflip");
    }
    if vflip {
        filters.push("vflip");
    }
    if filters.is_empty() {
        filters.push("null");
    }

    let suffix = match (angle, hflip, vflip) {
        (0, true, false) => "hflip".to_string(),
        (0, false, true) => "vflip".to_string(),
        (0, true, true) => "hvflip".to_string(),
        (a, h, v) if h || v => format!(
            "rot{}_{}{}",
            a,
            if h { "h" } else { "" },
            if v { "v" } else { "" }
        ),
        (a, _, _) => format!("rotate_{}", a),
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, &suffix, out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-vf".to_string(),
        filters.join(","),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_flip(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let mut patched = if params.is_object() {
        params.clone()
    } else {
        json!({})
    };
    patched["angle"] = json!(0);
    if patched.get("hflip").is_none() && patched.get("vflip").is_none() {
        patched["hflip"] = json!(true);
    }
    build_rotate(cmd, input_path, &patched, out_dir, output_path)
}

pub(crate) fn parse_cropdetect_output(stderr: &str) -> Option<(i64, i64, i64, i64)> {
    let mut counts: HashMap<(i64, i64, i64, i64), usize> = HashMap::new();
    for caps in RE_CROPDETECT.captures_iter(stderr) {
        let w = caps[1].parse::<i64>().unwrap_or(0);
        let h = caps[2].parse::<i64>().unwrap_or(0);
        let x = caps[3].parse::<i64>().unwrap_or(0);
        let y = caps[4].parse::<i64>().unwrap_or(0);
        if w >= 16 && h >= 16 {
            *counts.entry((w, h, x, y)).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(rect, _)| rect)
}

pub fn detect_black_bars(cfg: &AppConfig, input_path: &str) -> Result<Value, String> {
    let ffmpeg = cfg.ffmpeg_exe();
    let output = silent_cmd(&ffmpeg)
        .args([
            "-hide_banner",
            "-ss",
            "1",
            "-t",
            "6",
            "-i",
            input_path,
            "-vf",
            "cropdetect=24:2:0",
            "-f",
            "null",
            "-",
        ])
        .output()
        .map_err(|e| format!("Не удалось запустить ffmpeg cropdetect: {}", e))?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    match parse_cropdetect_output(&stderr) {
        Some((w, h, x, y)) => {
            let even_w = (w - (w % 2)).max(16);
            let even_h = (h - (h % 2)).max(16);
            Ok(json!({
                "ok": true,
                "width": even_w,
                "height": even_h,
                "x": x.max(0),
                "y": y.max(0)
            }))
        }
        None => Err("Не удалось определить чёрные полосы".to_string()),
    }
}

pub(crate) fn build_crop(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let mut w = params["width"].as_i64().unwrap_or(1280).max(16);
    let mut h = params["height"].as_i64().unwrap_or(720).max(16);
    w -= w % 2;
    h -= h % 2;

    let vf = if params.get("x").is_some() && params.get("y").is_some() {
        let x = params["x"].as_i64().unwrap_or(0).max(0);
        let y = params["y"].as_i64().unwrap_or(0).max(0);
        format!("crop={}:{}:{}:{}", w, h, x, y)
    } else {
        let xp = params["x_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        let yp = params["y_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        format!(
            "crop={}:{}:(in_w-out_w)*{:.3}:(in_h-out_h)*{:.3}",
            w, h, xp, yp
        )
    };

    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(input_path, &format!("cropped_{}x{}", w, h), out_dir, None)
    });

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-vf".to_string(),
        vf,
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_resize(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let w = params["width"].as_i64().unwrap_or(1280);
    let h = params["height"].as_i64().unwrap_or(720);
    let keep_aspect = params["keep_aspect"].as_bool().unwrap_or(true);
    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(input_path, &format!("resized_{}x{}", w, h), out_dir, None)
    });

    let vf = if keep_aspect {
        format!(
            "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2",
            w, h, w, h
        )
    } else {
        format!("scale={}:{}", w, h)
    };

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-vf".to_string(),
        vf,
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_change_fps(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let fps = params["fps"].as_i64().unwrap_or(30).clamp(1, 120);
    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, &format!("fps_{}", fps), out_dir, None));

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-vf".to_string(),
        format!("fps={}", fps),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_smart_blur_9_16(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let raw_w = params["target_width"]
        .as_i64()
        .or_else(|| params["width"].as_i64())
        .unwrap_or(1080);
    let raw_h = params["target_height"]
        .as_i64()
        .or_else(|| params["height"].as_i64())
        .unwrap_or(1920);
    let w = ((raw_w / 2) * 2).max(2);
    let h = ((raw_h / 2) * 2).max(2);
    let blur = params["blur"]
        .as_i64()
        .or_else(|| params["blur"].as_f64().map(|v| v.round() as i64))
        .unwrap_or(20)
        .clamp(5, 60);

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "shorts_9_16", out_dir, None));

    let filter_str = format!(
        "[0:v]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},boxblur={}:5[bg];[0:v]scale={}:{}:force_original_aspect_ratio=decrease[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2[outv]",
        w, h, w, h, blur, w, h
    );

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-filter_complex".to_string(),
        filter_str,
        "-map".to_string(),
        "[outv]".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-preset".to_string(),
        "medium".to_string(),
        "-crf".to_string(),
        "20".to_string(),
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}
