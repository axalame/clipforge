use super::{get_output_path, push_x264_yuv420p};
use serde_json::Value;

pub(crate) fn build_rotate(
    cmd: &mut Vec<String>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let angle = params["angle"].as_i64().unwrap_or(90);
    let target_out = output_path.map(|s| s.to_string()).unwrap_or_else(|| {
        get_output_path(input_path, &format!("rotate_{}", angle), out_dir, None)
    });

    let vf = match angle {
        90 => "transpose=1",
        180 => "transpose=1,transpose=1",
        270 => "transpose=2",
        _ => "null",
    };

    cmd.extend(vec![
        "-i".to_string(),
        input_path.to_string(),
        "-vf".to_string(),
        vf.to_string(),
    ]);
    push_x264_yuv420p(cmd);
    cmd.extend(vec![
        "-c:a".to_string(),
        "copy".to_string(),
        target_out.clone(),
    ]);
    Ok(target_out)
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
