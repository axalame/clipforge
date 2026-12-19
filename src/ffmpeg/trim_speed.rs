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
