use super::{
    get_font_option, get_output_path, position_coords, position_text_coords, push_x264_yuv420p,
    unique_temp_file,
};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

pub(crate) fn build_watermark(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let wm_file = params["watermark_file"]
        .as_str()
        .ok_or_else(|| "Файл водяного знака не указан".to_string())?;
    let opacity = (params["opacity"].as_f64().unwrap_or(80.0) / 100.0).clamp(0.05, 1.0);
    let size_pct = (params["size"].as_f64().unwrap_or(20.0) / 100.0).clamp(0.05, 0.95);
    let pos = params["position"].as_str().unwrap_or("bottom-right");

    let (x_pos, y_pos) = if params.get("x_pct").is_some() && params.get("y_pct").is_some() {
        let xp = params["x_pct"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
        let yp = params["y_pct"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
        (
            format!("(main_w-overlay_w)*{:.3}", xp),
            format!("(main_h-overlay_h)*{:.3}", yp),
        )
    } else {
        position_coords(pos, 20)
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "watermarked", out_dir, None));

    // Uses modern `scale=w=rw*...:h=-2` with a reference input (replacing deprecated `scale2ref`)
    let filter_str = format!(
        "[0:v]split[base][ref];[1:v]format=rgba,colorchannelmixer=aa={:.2}[wm_a];[wm_a][ref]scale=w=rw*{:.2}:h=-2[wm];[base][wm]overlay={}:{}[v]",
        opacity, size_pct, x_pos, y_pos
    );

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-i".to_string(),
        wm_file.to_string(),
        "-filter_complex".to_string(),
        filter_str,
        "-map".to_string(),
        "[v]".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-preset".to_string(),
        "fast".to_string(),
        "-crf".to_string(),
        "22".to_string(),
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_text_overlay(
    cmd: &mut Vec<String>,
    temp_files: &mut Vec<PathBuf>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let text = params["text"].as_str().unwrap_or("Title");
    let pos = params["position"].as_str().unwrap_or("center");
    let size = params["fontsize"].as_i64().unwrap_or(32).max(10);
    let color = params["color"].as_str().unwrap_or("white");
    let use_box = params["use_box"].as_bool().unwrap_or(false);

    let (x_pos, y_pos) = if params.get("x_pct").is_some() && params.get("y_pct").is_some() {
        let xp = params["x_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        let yp = params["y_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
        (
            format!("(w-text_w)*{:.3}", xp),
            format!("(h-text_h)*{:.3}", yp),
        )
    } else {
        position_text_coords(pos, 25)
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "text_overlay", out_dir, None));

    let font_arg = get_font_option();
    let box_arg = if use_box {
        ":box=1:boxcolor=black@0.6:boxborderw=8"
    } else {
        ":borderw=2:bordercolor=black@0.8"
    };

    let text_file = unique_temp_file("drawtext_overlay", "txt");
    let text_source = if fs::write(&text_file, text.as_bytes()).is_ok() {
        temp_files.push(text_file.clone());
        let p_str = text_file
            .to_string_lossy()
            .replace('\\', "/")
            .replace(':', "\\:");
        format!("textfile='{}'", p_str)
    } else {
        let sanitized = text
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
            .replace(':', "\\:");
        format!("text='{}'", sanitized)
    };

    let vf = format!(
        "drawtext={}{}:fontsize={}:fontcolor={}:x={}:y={}{}",
        font_arg, text_source, size, color, x_pos, y_pos, box_arg
    );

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

pub(crate) fn build_timestamp(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let fmt = params["format"].as_str().unwrap_or("%Y-%m-%d %H:%M:%S");
    let pos = params["position"].as_str().unwrap_or("top-right");
    let size = params["fontsize"].as_i64().unwrap_or(24).max(10);
    let color = params["color"].as_str().unwrap_or("white");
    let use_box = params["use_box"].as_bool().unwrap_or(false);

    let (x_pos, y_pos) = if params.get("x_pct").is_some() && params.get("y_pct").is_some() {
        let xp = params["x_pct"].as_f64().unwrap_or(85.0).clamp(0.0, 100.0) / 100.0;
        let yp = params["y_pct"].as_f64().unwrap_or(10.0).clamp(0.0, 100.0) / 100.0;
        (
            format!("(w-text_w)*{:.3}", xp),
            format!("(h-text_h)*{:.3}", yp),
        )
    } else {
        position_text_coords(pos, 25)
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "timestamped", out_dir, None));

    let font_arg = get_font_option();
    let box_arg = if use_box {
        ":box=1:boxcolor=black@0.6:boxborderw=6"
    } else {
        ":borderw=2:bordercolor=black@0.8"
    };

    let time_mode = params["time_mode"].as_str().unwrap_or("auto");
    let start_ts = params["start_timestamp"].as_i64();

    let time_expr = if fmt.contains("pts") || fmt.contains("hms") {
        "%{pts\\:hms}".to_string()
    } else {
        let safe_fmt = fmt
            .replace("%H:%M:%S", "%X")
            .replace("%T", "%X")
            .replace(':', "\\\\\\:");

        if time_mode == "manual" {
            let ts = start_ts.unwrap_or(0);
            if safe_fmt.trim().is_empty() {
                format!("%{{pts\\:localtime\\:{}}}", ts)
            } else {
                format!("%{{pts\\:localtime\\:{}\\:{}}}", ts, safe_fmt)
            }
        } else if safe_fmt.trim().is_empty() {
            "%{localtime}".to_string()
        } else {
            format!("%{{localtime\\:{}}}", safe_fmt)
        }
    };

    let vf = format!(
        "drawtext={}text='{}':fontsize={}:fontcolor={}:x={}:y={}{}",
        font_arg, time_expr, size, color, x_pos, y_pos, box_arg
    );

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

pub(crate) fn build_blur(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let effect = params["effect"].as_str().unwrap_or("blur");
    let intensity = params["intensity"].as_i64().unwrap_or(50).clamp(5, 100);
    let x = params["x"].as_i64().unwrap_or(100).max(0);
    let y = params["y"].as_i64().unwrap_or(100).max(0);
    let mut w = params["w"].as_i64().unwrap_or(300).max(16);
    let mut h = params["h"].as_i64().unwrap_or(200).max(16);
    w -= w % 2;
    h -= h % 2;

    let fx = if effect == "pixelate" {
        let factor = (intensity / 3).max(4);
        format!(
            "scale=iw/{}:ih/{},scale=iw*{}:ih*{}:flags=neighbor",
            factor, factor, factor, factor
        )
    } else {
        let radius = (intensity / 4).max(2);
        format!("boxblur=luma_radius={}:luma_power=2", radius)
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, &format!("{}ed", effect), out_dir, None));

    let filter_str = format!(
        "[0:v]split[base][crop_src];[crop_src]crop={}:{}:{}:{},{}[fx_crop];[base][fx_crop]overlay={}:{}[v]",
        w, h, x, y, fx, x, y
    );

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-filter_complex".to_string(),
        filter_str,
        "-map".to_string(),
        "[v]".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}

pub(crate) fn build_pip(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let pip_file = params["pip_file"]
        .as_str()
        .ok_or_else(|| "Файл для PIP не указан".to_string())?;
    let scale = (params["scale"].as_f64().unwrap_or(30.0) / 100.0).clamp(0.1, 0.9);
    let pos = params["position"].as_str().unwrap_or("bottom-right");

    let (x_pos, y_pos) = if params.get("x_pct").is_some() && params.get("y_pct").is_some() {
        let xp = params["x_pct"].as_f64().unwrap_or(80.0).clamp(0.0, 100.0) / 100.0;
        let yp = params["y_pct"].as_f64().unwrap_or(80.0).clamp(0.0, 100.0) / 100.0;
        (
            format!("(main_w-overlay_w)*{:.3}", xp),
            format!("(main_h-overlay_h)*{:.3}", yp),
        )
    } else {
        position_coords(pos, 20)
    };

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, "pip_overlay", out_dir, None));

    let filter_str = format!(
        "[1:v]scale=iw*{:.2}:-2[pip];[0:v][pip]overlay={}:{}[v]",
        scale, x_pos, y_pos
    );

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-i".to_string(),
        pip_file.to_string(),
        "-filter_complex".to_string(),
        filter_str,
        "-map".to_string(),
        "[v]".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
}
