use super::export::{compute_fit_video_kbps, push_video_codec_args};
use super::trim_speed::{invert_intervals, normalize_intervals};
use super::{
    format_ffmpeg_time, get_font_option, get_output_path, position_coords, position_text_coords,
    round_ms, unique_temp_file,
};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

/// Converts the legacy flat boolean payload into an ordered `steps[]` array.
fn legacy_params_to_steps(params: &Value) -> Vec<Value> {
    let mut steps = Vec::new();
    if params["enable_trim"].as_bool().unwrap_or(false) {
        steps.push(json!({
            "type": "trim",
            "enabled": true,
            "params": {
                "start": params["trim_start"].as_f64().unwrap_or(0.0),
                "end": params["trim_end"].as_f64().unwrap_or(0.0),
            }
        }));
    }
    let angle = params["rotate_angle"].as_i64().unwrap_or(0);
    let hflip = params["hflip"].as_bool().unwrap_or(false);
    let vflip = params["vflip"].as_bool().unwrap_or(false);
    if angle != 0 || hflip || vflip {
        steps.push(json!({
            "type": "rotate",
            "enabled": true,
            "params": { "angle": angle, "hflip": hflip, "vflip": vflip }
        }));
    }
    if params["enable_shorts"].as_bool().unwrap_or(false) {
        steps.push(json!({
            "type": "smart_blur_9_16",
            "enabled": true,
            "params": {
                "width": params["shorts_width"].as_i64().unwrap_or(1080),
                "height": params["shorts_height"].as_i64().unwrap_or(1920),
                "blur": params["shorts_blur"].as_i64().unwrap_or(20),
            }
        }));
    }
    if params["enable_watermark"].as_bool().unwrap_or(false) {
        if let Some(wm) = params["watermark_file"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            steps.push(json!({
                "type": "add_watermark",
                "enabled": true,
                "params": {
                    "watermark_file": wm,
                    "opacity": params["wm_opacity"].as_f64().unwrap_or(80.0),
                    "size": params["wm_size"].as_f64().unwrap_or(20.0),
                    "x_pct": params["wm_x_pct"].as_f64().unwrap_or(92.0),
                    "y_pct": params["wm_y_pct"].as_f64().unwrap_or(92.0),
                }
            }));
        }
    }
    if params["enable_text"].as_bool().unwrap_or(false) {
        if let Some(txt) = params["text"].as_str().filter(|s| !s.trim().is_empty()) {
            steps.push(json!({
                "type": "add_text_overlay",
                "enabled": true,
                "params": {
                    "text": txt,
                    "fontsize": params["text_fontsize"].as_i64().unwrap_or(32),
                    "color": params["text_color"].as_str().unwrap_or("white"),
                    "use_box": params["text_use_box"].as_bool().unwrap_or(true),
                    "x_pct": params["text_x_pct"].as_f64().unwrap_or(50.0),
                    "y_pct": params["text_y_pct"].as_f64().unwrap_or(10.0),
                }
            }));
        }
    }
    match params["audio_mode"].as_str().unwrap_or("copy") {
        "mute" => steps.push(json!({ "type": "mute_video", "enabled": true, "params": {} })),
        "normalize" => steps.push(json!({
            "type": "normalize_audio",
            "enabled": true,
            "params": {
                "i": params["lufs"].as_f64().unwrap_or(-14.0),
                "tp": -1.5,
                "lra": 11.0,
            }
        })),
        _ => {}
    }
    steps
}

fn push_atempo_chain(speed: f64) -> String {
    let mut filters = Vec::new();
    let mut s = speed;
    while s > 2.0 {
        filters.push("atempo=2.0".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        filters.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    filters.push(format!("atempo={:.3}", s));
    filters.join(",")
}

/// Composes an ordered list of studio steps (`steps[]`) into a SINGLE FFmpeg `-filter_complex` pass.
/// Falls back to legacy flat flags if `steps` is absent.
pub(crate) fn build_pipeline(
    cmd: &mut Vec<String>,
    temp_files: &mut Vec<PathBuf>,
    input_path: &str,
    params: &Value,
    out_dir: &str,
    output_path: Option<&str>,
) -> Result<String, String> {
    let preset_name = params["preset_name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("pipeline");

    let owned_steps;
    let steps: &[Value] = if let Some(arr) = params["steps"].as_array() {
        arr.as_slice()
    } else {
        owned_steps = legacy_params_to_steps(params);
        &owned_steps
    };

    let enabled_steps: Vec<(&str, &Value)> = steps
        .iter()
        .filter(|s| s["enabled"].as_bool().unwrap_or(true))
        .filter_map(|s| {
            let kind = s["type"].as_str()?;
            Some((kind, &s["params"]))
        })
        .collect();

    let total_dur = params["duration"].as_f64().unwrap_or(60.0).max(0.0);
    let source_has_audio = params["has_audio"].as_bool().unwrap_or(true);
    let sample_rate = params["audio_sample_rate"].as_i64().unwrap_or(44100).max(8000);

    // Optimize fast input-side seek when `trim` is the very first step
    let mut input_seek_args: Vec<String> = Vec::new();
    let mut effective_dur = if total_dur > 0.0 { total_dur } else { 60.0 };
    let mut consumed_first_trim = false;

    if let Some(&(first_type, first_p)) = enabled_steps.first() {
        if first_type == "trim" {
            let start = round_ms(first_p["start"].as_f64().unwrap_or(0.0).max(0.0));
            let end = round_ms(first_p["end"].as_f64().unwrap_or(0.0).max(0.0));
            if end > start {
                let d = round_ms(end - start);
                effective_dur = d;
                input_seek_args.extend(vec![
                    "-ss".to_string(),
                    format_ffmpeg_time(start),
                    "-t".to_string(),
                    format_ffmpeg_time(d),
                ]);
                consumed_first_trim = true;
            }
        }
    }

    let mut extra_inputs: Vec<String> = Vec::new();
    let mut next_input_idx = 1usize;

    let mut graph_parts: Vec<String> = Vec::new();
    let mut v_label = "0:v".to_string();
    let mut a_label: Option<String> = if source_has_audio {
        Some("0:a".to_string())
    } else {
        None
    };
    let mut audio_filtered = false;
    let mut audio_muted = !source_has_audio;
    let mut audio_replaced = false;
    let mut metadata_args: Vec<String> = Vec::new();

    let mut output_ext = "mp4".to_string();
    let mut codec = params["codec"].as_str().unwrap_or("libx264").to_string();
    let mut preset = params["preset"].as_str().unwrap_or("medium").to_string();
    let mut crf = params["crf"].as_i64().unwrap_or(22);
    let mut target_size_mb = params["target_size_mb"].as_f64().unwrap_or(0.0);

    let mut stage_idx = 0usize;
    let next_v = |idx: &mut usize| -> String {
        *idx += 1;
        format!("vp{}", *idx)
    };
    let next_a = |idx: &mut usize| -> String {
        *idx += 1;
        format!("ap{}", *idx)
    };

    for (idx, &(kind, p)) in enabled_steps.iter().enumerate() {
        if idx == 0 && consumed_first_trim {
            continue;
        }

        match kind {
            "trim" => {
                let start = round_ms(p["start"].as_f64().unwrap_or(0.0).max(0.0));
                let end = round_ms(p["end"].as_f64().unwrap_or(0.0).max(0.0));
                if end > start {
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!(
                        "[{}]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[{}]",
                        v_label, start, end, out_v
                    ));
                    v_label = out_v;
                    if let Some(ref cur_a) = a_label {
                        if !audio_muted {
                            let out_a = next_a(&mut stage_idx);
                            graph_parts.push(format!(
                                "[{}]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[{}]",
                                cur_a, start, end, out_a
                            ));
                            a_label = Some(out_a);
                            audio_filtered = true;
                        }
                    }
                    effective_dur = round_ms((end - start).max(0.1));
                }
            }
            "multi_trim" => {
                let mode = p["mode"].as_str().unwrap_or("keep");
                if let Some(seg_arr) = p["segments"].as_array() {
                    let parsed: Vec<(f64, f64)> = seg_arr
                        .iter()
                        .filter_map(|item| {
                            let s = item["start"].as_f64()?;
                            let e = item["end"].as_f64()?;
                            if e > s {
                                Some((s, e))
                            } else {
                                None
                            }
                        })
                        .collect();
                    let keep_segs = if mode == "cut" {
                        let ref_dur = p["duration"]
                            .as_f64()
                            .filter(|&d| d > 0.0)
                            .unwrap_or(effective_dur);
                        invert_intervals(&parsed, ref_dur)
                    } else {
                        normalize_intervals(&parsed)
                    };
                    if !keep_segs.is_empty() {
                        let use_audio = a_label.is_some() && !audio_muted;
                        let v_src = v_label.clone();
                        let a_src = a_label.clone();
                        let n = keep_segs.len();
                        let mut concat_in = String::new();
                        let mut new_dur = 0.0;

                        if n > 1 {
                            let split_id = stage_idx;
                            stage_idx += 1;
                            let v_splits: Vec<String> =
                                (0..n).map(|i| format!("mtv_{}_{}", split_id, i)).collect();
                            let v_split_lbls = v_splits
                                .iter()
                                .map(|s| format!("[{}]", s))
                                .collect::<String>();
                            graph_parts.push(format!(
                                "[{}]split={}{}",
                                v_src, n, v_split_lbls
                            ));
                            let a_splits = if use_audio {
                                let arr: Vec<String> =
                                    (0..n).map(|i| format!("mta_{}_{}", split_id, i)).collect();
                                let lbls =
                                    arr.iter().map(|s| format!("[{}]", s)).collect::<String>();
                                if let Some(ref a_s) = a_src {
                                    graph_parts
                                        .push(format!("[{}]asplit={}{}", a_s, n, lbls));
                                }
                                Some(arr)
                            } else {
                                None
                            };

                            for (i, &(s, e)) in keep_segs.iter().enumerate() {
                                new_dur += e - s;
                                let ov = next_v(&mut stage_idx);
                                graph_parts.push(format!(
                                    "[{}]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[{}]",
                                    v_splits[i], s, e, ov
                                ));
                                concat_in.push_str(&format!("[{}]", ov));
                                if let Some(ref a_sp) = a_splits {
                                    let oa = next_a(&mut stage_idx);
                                    graph_parts.push(format!(
                                        "[{}]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[{}]",
                                        a_sp[i], s, e, oa
                                    ));
                                    concat_in.push_str(&format!("[{}]", oa));
                                }
                            }
                            let out_v = next_v(&mut stage_idx);
                            if use_audio {
                                let out_a = next_a(&mut stage_idx);
                                graph_parts.push(format!(
                                    "{}concat=n={}:v=1:a=1[{}][{}]",
                                    concat_in, n, out_v, out_a
                                ));
                                a_label = Some(out_a);
                                audio_filtered = true;
                            } else {
                                graph_parts.push(format!(
                                    "{}concat=n={}:v=1:a=0[{}]",
                                    concat_in, n, out_v
                                ));
                            }
                            v_label = out_v;
                        } else {
                            let (s, e) = keep_segs[0];
                            new_dur = e - s;
                            let ov = next_v(&mut stage_idx);
                            graph_parts.push(format!(
                                "[{}]trim=start={:.3}:end={:.3},setpts=PTS-STARTPTS[{}]",
                                v_src, s, e, ov
                            ));
                            v_label = ov;
                            if use_audio {
                                if let Some(ref a_s) = a_src {
                                    let oa = next_a(&mut stage_idx);
                                    graph_parts.push(format!(
                                        "[{}]atrim=start={:.3}:end={:.3},asetpts=PTS-STARTPTS[{}]",
                                        a_s, s, e, oa
                                    ));
                                    a_label = Some(oa);
                                    audio_filtered = true;
                                }
                            }
                        }
                        effective_dur = round_ms(new_dur.max(0.1));
                    }
                }
            }
            "reverse" => {
                let mode = p["mode"].as_str().unwrap_or("reverse");
                let step_mute = p["mute"].as_bool().unwrap_or(false);
                if step_mute {
                    audio_muted = true;
                    a_label = None;
                }
                let use_audio = a_label.is_some() && !audio_muted;

                if mode == "boomerang" {
                    let f_v = next_v(&mut stage_idx);
                    let r_src = next_v(&mut stage_idx);
                    let r_v = next_v(&mut stage_idx);
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!(
                        "[{}]split[{}][{}];[{}]reverse[{}]",
                        v_label, f_v, r_src, r_src, r_v
                    ));
                    if use_audio {
                        if let Some(ref cur_a) = a_label {
                            let f_a = next_a(&mut stage_idx);
                            let ra_src = next_a(&mut stage_idx);
                            let r_a = next_a(&mut stage_idx);
                            let out_a = next_a(&mut stage_idx);
                            graph_parts.push(format!(
                                "[{}]asplit[{}][{}];[{}]areverse[{}];[{}][{}][{}][{}]concat=n=2:v=1:a=1[{}][{}]",
                                cur_a, f_a, ra_src, ra_src, r_a, f_v, f_a, r_v, r_a, out_v, out_a
                            ));
                            a_label = Some(out_a);
                            audio_filtered = true;
                        }
                    } else {
                        graph_parts.push(format!(
                            "[{}][{}]concat=n=2:v=1:a=0[{}]",
                            f_v, r_v, out_v
                        ));
                    }
                    v_label = out_v;
                    effective_dur = round_ms(effective_dur * 2.0);
                } else {
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!("[{}]reverse[{}]", v_label, out_v));
                    v_label = out_v;
                    if use_audio {
                        if let Some(ref cur_a) = a_label {
                            let out_a = next_a(&mut stage_idx);
                            graph_parts.push(format!("[{}]areverse[{}]", cur_a, out_a));
                            a_label = Some(out_a);
                            audio_filtered = true;
                        }
                    }
                }
            }
            "change_speed" => {
                let speed = p["speed"].as_f64().unwrap_or(1.0).clamp(0.1, 10.0);
                let a_mode = p["audio_mode"].as_str().unwrap_or("sync");
                let keep_pitch = p["keep_pitch"].as_bool().unwrap_or(true);
                let a_speed = if a_mode == "custom" {
                    p["audio_speed"].as_f64().unwrap_or(speed).clamp(0.1, 10.0)
                } else {
                    speed
                };

                if (speed - 1.0).abs() > 0.001 {
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!("[{}]setpts={:.4}*PTS[{}]", v_label, 1.0 / speed, out_v));
                    v_label = out_v;
                    effective_dur = round_ms((effective_dur / speed).max(0.1));
                }

                if a_mode == "mute" {
                    audio_muted = true;
                    a_label = None;
                } else if !audio_muted && a_mode != "keep_original" {
                    if let Some(ref cur_a) = a_label {
                        if (a_speed - 1.0).abs() > 0.001 {
                            let out_a = next_a(&mut stage_idx);
                            if keep_pitch {
                                let chain = push_atempo_chain(a_speed);
                                graph_parts.push(format!("[{}]{}[{}]", cur_a, chain, out_a));
                            } else {
                                graph_parts.push(format!(
                                    "[{}]asetrate={}*{:.2},aresample={}[{}]",
                                    cur_a, sample_rate, a_speed, sample_rate, out_a
                                ));
                            }
                            a_label = Some(out_a);
                            audio_filtered = true;
                        }
                    }
                }
            }
            "crop" => {
                let mut w = p["width"].as_i64().unwrap_or(1280).max(16);
                let mut h = p["height"].as_i64().unwrap_or(720).max(16);
                w -= w % 2;
                h -= h % 2;
                let expr = if p.get("x").is_some() && p.get("y").is_some() {
                    let x = p["x"].as_i64().unwrap_or(0).max(0);
                    let y = p["y"].as_i64().unwrap_or(0).max(0);
                    format!("crop={}:{}:{}:{}", w, h, x, y)
                } else {
                    let xp = p["x_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
                    let yp = p["y_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
                    format!(
                        "crop={}:{}:(in_w-out_w)*{:.3}:(in_h-out_h)*{:.3}",
                        w, h, xp, yp
                    )
                };
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!("[{}]{}[{}]", v_label, expr, out_v));
                v_label = out_v;
            }
            "resize" => {
                let mut w = p["width"].as_i64().unwrap_or(1280).max(16);
                let mut h = p["height"].as_i64().unwrap_or(720).max(16);
                w -= w % 2;
                h -= h % 2;
                let keep_aspect = p["keep_aspect"].as_bool().unwrap_or(true);
                let expr = if keep_aspect {
                    format!(
                        "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2",
                        w, h, w, h
                    )
                } else {
                    format!("scale={}:{}", w, h)
                };
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!("[{}]{}[{}]", v_label, expr, out_v));
                v_label = out_v;
            }
            "rotate" | "flip" => {
                let angle = if kind == "flip" {
                    0
                } else {
                    p["angle"].as_i64().unwrap_or(0)
                };
                let hflip = p["hflip"].as_bool().unwrap_or(false);
                let vflip = p["vflip"].as_bool().unwrap_or(false);
                let mut geom_filters: Vec<&str> = Vec::new();
                match angle {
                    90 => geom_filters.push("transpose=1"),
                    180 => {
                        geom_filters.push("transpose=1");
                        geom_filters.push("transpose=1");
                    }
                    270 => geom_filters.push("transpose=2"),
                    _ => {}
                }
                if hflip {
                    geom_filters.push("hflip");
                }
                if vflip {
                    geom_filters.push("vflip");
                }
                if !geom_filters.is_empty() {
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!("[{}]{}[{}]", v_label, geom_filters.join(","), out_v));
                    v_label = out_v;
                }
            }
            "change_fps" => {
                let fps = p["fps"].as_i64().unwrap_or(30).clamp(1, 240);
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!("[{}]fps={}[{}]", v_label, fps, out_v));
                v_label = out_v;
            }
            "smart_blur_9_16" => {
                let w = ((p["width"].as_i64().unwrap_or(1080) / 2) * 2).max(2);
                let h = ((p["height"].as_i64().unwrap_or(1920) / 2) * 2).max(2);
                let blur = p["blur"].as_i64().unwrap_or(20).clamp(5, 60);
                let sb1 = next_v(&mut stage_idx);
                let sb2 = next_v(&mut stage_idx);
                let bg = next_v(&mut stage_idx);
                let fg = next_v(&mut stage_idx);
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!(
                    "[{}]split[{}][{}];[{}]scale={}:{}:force_original_aspect_ratio=increase,crop={}:{},boxblur={}:5[{}];[{}]scale={}:{}:force_original_aspect_ratio=decrease[{}];[{}][{}]overlay=(W-w)/2:(H-h)/2[{}]",
                    v_label, sb1, sb2, sb1, w, h, w, h, blur, bg, sb2, w, h, fg, bg, fg, out_v
                ));
                v_label = out_v;
            }
            "add_watermark" => {
                if let Some(wm) = p["watermark_file"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                {
                    let in_idx = next_input_idx;
                    next_input_idx += 1;
                    extra_inputs.extend(vec!["-i".to_string(), wm.to_string()]);

                    let opacity = (p["opacity"].as_f64().unwrap_or(80.0) / 100.0).clamp(0.05, 1.0);
                    let size_pct = (p["size"].as_f64().unwrap_or(20.0) / 100.0).clamp(0.05, 0.95);
                    let (x_pos, y_pos) = if p.get("x_pct").is_some() && p.get("y_pct").is_some() {
                        let xp = p["x_pct"].as_f64().unwrap_or(92.0).clamp(0.0, 100.0) / 100.0;
                        let yp = p["y_pct"].as_f64().unwrap_or(92.0).clamp(0.0, 100.0) / 100.0;
                        (
                            format!("(main_w-overlay_w)*{:.3}", xp),
                            format!("(main_h-overlay_h)*{:.3}", yp),
                        )
                    } else {
                        position_coords(p["position"].as_str().unwrap_or("bottom-right"), 20)
                    };

                    let base_lbl = next_v(&mut stage_idx);
                    let ref_lbl = next_v(&mut stage_idx);
                    let wm_a_lbl = next_v(&mut stage_idx);
                    let wm_lbl = next_v(&mut stage_idx);
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!(
                        "[{}]split[{}][{}];[{}:v]format=rgba,colorchannelmixer=aa={:.2}[{}];[{}][{}]scale=w=rw*{:.2}:h=-2[{}];[{}][{}]overlay={}:{}[{}]",
                        v_label, base_lbl, ref_lbl, in_idx, opacity, wm_a_lbl, wm_a_lbl, ref_lbl, size_pct, wm_lbl, base_lbl, wm_lbl, x_pos, y_pos, out_v
                    ));
                    v_label = out_v;
                }
            }
            "add_text_overlay" => {
                let text = p["text"].as_str().unwrap_or("").trim();
                if !text.is_empty() {
                    let size = p["fontsize"].as_i64().unwrap_or(32).max(10);
                    let color = p["color"].as_str().unwrap_or("white");
                    let use_box = p["use_box"].as_bool().unwrap_or(true);
                    let (x_pos, y_pos) = if p.get("x_pct").is_some() && p.get("y_pct").is_some() {
                        let xp = p["x_pct"].as_f64().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
                        let yp = p["y_pct"].as_f64().unwrap_or(10.0).clamp(0.0, 100.0) / 100.0;
                        (
                            format!("(w-text_w)*{:.3}", xp),
                            format!("(h-text_h)*{:.3}", yp),
                        )
                    } else {
                        position_text_coords(p["position"].as_str().unwrap_or("bottom-center"), 25)
                    };
                    let font_arg = get_font_option();
                    let box_arg = if use_box {
                        ":box=1:boxcolor=black@0.6:boxborderw=8"
                    } else {
                        ":borderw=2:bordercolor=black@0.8"
                    };
                    let text_file = unique_temp_file("pipeline_text", "txt");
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
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!(
                        "[{}]drawtext={}{}:fontsize={}:fontcolor={}:x={}:y={}{}[{}]",
                        v_label, font_arg, text_source, size, color, x_pos, y_pos, box_arg, out_v
                    ));
                    v_label = out_v;
                }
            }
            "add_timestamp" => {
                let fmt = p["format"].as_str().unwrap_or("%Y-%m-%d %H:%M:%S");
                let size = p["fontsize"].as_i64().unwrap_or(28).max(10);
                let color = p["color"].as_str().unwrap_or("white");
                let use_box = p["use_box"].as_bool().unwrap_or(true);
                let (x_pos, y_pos) = if p.get("x_pct").is_some() && p.get("y_pct").is_some() {
                    let xp = p["x_pct"].as_f64().unwrap_or(95.0).clamp(0.0, 100.0) / 100.0;
                    let yp = p["y_pct"].as_f64().unwrap_or(95.0).clamp(0.0, 100.0) / 100.0;
                    (
                        format!("(w-text_w)*{:.3}", xp),
                        format!("(h-text_h)*{:.3}", yp),
                    )
                } else {
                    position_text_coords(p["position"].as_str().unwrap_or("bottom-right"), 25)
                };
                let font_arg = get_font_option();
                let box_arg = if use_box {
                    ":box=1:boxcolor=black@0.6:boxborderw=6"
                } else {
                    ":borderw=2:bordercolor=black@0.8"
                };
                let time_mode = p["time_mode"].as_str().unwrap_or("auto");
                let start_ts = p["start_timestamp"].as_i64().unwrap_or(0);
                let time_expr = if fmt.contains("pts") || fmt.contains("hms") {
                    "%{pts\\:hms}".to_string()
                } else {
                    let safe_fmt = fmt
                        .replace("%H:%M:%S", "%X")
                        .replace("%T", "%X")
                        .replace(':', "\\\\\\:");
                    if time_mode == "manual" {
                        if safe_fmt.trim().is_empty() {
                            format!("%{{pts\\:localtime\\:{}}}", start_ts)
                        } else {
                            format!("%{{pts\\:localtime\\:{}\\:{}}}", start_ts, safe_fmt)
                        }
                    } else if safe_fmt.trim().is_empty() {
                        "%{localtime}".to_string()
                    } else {
                        format!("%{{localtime\\:{}}}", safe_fmt)
                    }
                };
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!(
                    "[{}]drawtext={}text='{}':fontsize={}:fontcolor={}:x={}:y={}{}[{}]",
                    v_label, font_arg, time_expr, size, color, x_pos, y_pos, box_arg, out_v
                ));
                v_label = out_v;
            }
            "blur_video" => {
                let effect = p["effect"].as_str().unwrap_or("blur");
                let intensity = p["intensity"].as_i64().unwrap_or(50).clamp(5, 100);
                let x = p["x"].as_i64().unwrap_or(100).max(0);
                let y = p["y"].as_i64().unwrap_or(100).max(0);
                let mut w = p["w"].as_i64().unwrap_or(200).max(16);
                let mut h = p["h"].as_i64().unwrap_or(200).max(16);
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
                let base_lbl = next_v(&mut stage_idx);
                let crop_src = next_v(&mut stage_idx);
                let fx_lbl = next_v(&mut stage_idx);
                let out_v = next_v(&mut stage_idx);
                graph_parts.push(format!(
                    "[{}]split[{}][{}];[{}]crop={}:{}:{}:{},{}[{}];[{}][{}]overlay={}:{}[{}]",
                    v_label, base_lbl, crop_src, crop_src, w, h, x, y, fx, fx_lbl, base_lbl, fx_lbl, x, y, out_v
                ));
                v_label = out_v;
            }
            "overlay" => {
                if let Some(pip) = p["pip_file"].as_str().filter(|s| !s.trim().is_empty()) {
                    let in_idx = next_input_idx;
                    next_input_idx += 1;
                    extra_inputs.extend(vec!["-i".to_string(), pip.to_string()]);

                    let scale = (p["scale"].as_f64().unwrap_or(30.0) / 100.0).clamp(0.1, 0.9);
                    let (x_pos, y_pos) = if p.get("x_pct").is_some() && p.get("y_pct").is_some() {
                        let xp = p["x_pct"].as_f64().unwrap_or(85.0).clamp(0.0, 100.0) / 100.0;
                        let yp = p["y_pct"].as_f64().unwrap_or(15.0).clamp(0.0, 100.0) / 100.0;
                        (
                            format!("(main_w-overlay_w)*{:.3}", xp),
                            format!("(main_h-overlay_h)*{:.3}", yp),
                        )
                    } else {
                        position_coords(p["position"].as_str().unwrap_or("top-right"), 20)
                    };
                    let pip_lbl = next_v(&mut stage_idx);
                    let out_v = next_v(&mut stage_idx);
                    graph_parts.push(format!(
                        "[{}:v]scale=iw*{:.2}:-2[{}];[{}][{}]overlay={}:{}[{}]",
                        in_idx, scale, pip_lbl, v_label, pip_lbl, x_pos, y_pos, out_v
                    ));
                    v_label = out_v;
                }
            }
            "normalize_audio" => {
                if let Some(ref cur_a) = a_label {
                    if !audio_muted {
                        let i = p["i"].as_f64().unwrap_or(-14.0).clamp(-70.0, -5.0);
                        let tp = p["tp"].as_f64().unwrap_or(-1.5).clamp(-9.0, 0.0);
                        let lra = p["lra"].as_f64().unwrap_or(11.0).clamp(1.0, 50.0);
                        let out_a = next_a(&mut stage_idx);
                        graph_parts.push(format!(
                            "[{}]loudnorm=I={:.1}:TP={:.1}:LRA={:.1}[{}]",
                            cur_a, i, tp, lra, out_a
                        ));
                        a_label = Some(out_a);
                        audio_filtered = true;
                    }
                }
            }
            "mute_video" => {
                audio_muted = true;
                a_label = None;
            }
            "replace_audio" => {
                if let Some(af) = p["audio_file"].as_str().filter(|s| !s.trim().is_empty()) {
                    let in_idx = next_input_idx;
                    next_input_idx += 1;
                    extra_inputs.extend(vec!["-i".to_string(), af.to_string()]);
                    a_label = Some(format!("{}:a", in_idx));
                    audio_muted = false;
                    audio_filtered = true;
                    audio_replaced = true;
                }
            }
            "apply_metadata" => {
                for key in ["title", "artist", "comment"] {
                    if let Some(val) = p[key].as_str().filter(|s| !s.trim().is_empty()) {
                        metadata_args.extend(vec!["-metadata".to_string(), format!("{}={}", key, val)]);
                    }
                }
            }
            "convert" => {
                let fmt = p["format"]
                    .as_str()
                    .unwrap_or("mp4")
                    .to_lowercase()
                    .replace('.', "");
                if matches!(fmt.as_str(), "mp4" | "mkv" | "webm") {
                    output_ext = fmt;
                }
            }
            "compress" => {
                if let Some(c) = p["codec"].as_str().filter(|s| !s.is_empty()) {
                    codec = c.to_string();
                }
                if let Some(pr) = p["preset"].as_str().filter(|s| !s.is_empty()) {
                    preset = pr.to_string();
                }
                if let Some(mb) = p["target_size_mb"].as_f64() {
                    target_size_mb = mb.max(0.0);
                }
                if let Some(c_val) = p["crf"].as_i64() {
                    crf = c_val;
                }
            }
            _ => {}
        }
    }

    let target_out = output_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| get_output_path(input_path, preset_name, out_dir, Some(&output_ext)));

    cmd.extend(input_seek_args);
    cmd.extend(vec!["-i".to_string(), input_path.to_string()]);
    cmd.extend(extra_inputs);

    if !graph_parts.is_empty() {
        cmd.extend(vec![
            "-filter_complex".to_string(),
            graph_parts.join(";"),
            "-map".to_string(),
            if v_label == "0:v" {
                "0:v:0".to_string()
            } else {
                format!("[{}]", v_label)
            },
        ]);
    } else {
        cmd.extend(vec!["-map".to_string(), "0:v:0".to_string()]);
    }

    if !audio_muted {
        if let Some(ref cur_a) = a_label {
            let map_lbl = if cur_a.contains(':') {
                if cur_a == "0:a" {
                    "0:a?".to_string()
                } else {
                    cur_a.clone()
                }
            } else {
                format!("[{}]", cur_a)
            };
            cmd.extend(vec!["-map".to_string(), map_lbl]);
        }
    }

    let has_video_filters = v_label != "0:v";
    let needs_video_reencode = has_video_filters
        || target_size_mb > 0.0
        || params["force_reencode"].as_bool().unwrap_or(true);

    if needs_video_reencode {
        if target_size_mb > 0.0 {
            let audio_kbps = if audio_muted || a_label.is_none() {
                0.0
            } else {
                128.0
            };
            let video_kbps = compute_fit_video_kbps(target_size_mb, effective_dur, audio_kbps);
            push_video_codec_args(cmd, &codec, &preset, None, Some(video_kbps));
        } else {
            push_video_codec_args(cmd, &codec, &preset, Some(crf), None);
        }
    } else {
        cmd.extend(vec!["-c:v".to_string(), "copy".to_string()]);
    }

    if audio_muted || a_label.is_none() {
        cmd.push("-an".to_string());
    } else if audio_filtered || target_size_mb > 0.0 {
        cmd.extend(vec![
            "-c:a".to_string(),
            "aac".to_string(),
            "-b:a".to_string(),
            "128k".to_string(),
        ]);
    } else {
        cmd.extend(vec!["-c:a".to_string(), "copy".to_string()]);
    }

    if audio_replaced {
        cmd.push("-shortest".to_string());
    }

    cmd.extend(metadata_args);

    if output_ext == "mp4" {
        cmd.extend(vec!["-movflags".to_string(), "+faststart".to_string()]);
    }
    cmd.push(target_out.clone());
    Ok(target_out)
}
