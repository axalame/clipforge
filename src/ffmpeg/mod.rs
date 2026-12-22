mod audio;
mod export;
mod geometry;
mod overlays;
mod pipeline;
mod trim_speed;

pub use export::{build_compress_two_pass, detect_encoders};
pub use geometry::detect_black_bars;

use crate::config::AppConfig;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct FFmpegCommand {
    pub args: Vec<String>,
    pub target_out: String,
    pub temp_files: Vec<PathBuf>,
}

pub struct FFmpegBuilder {
    pub(crate) cfg: AppConfig,
}

impl FFmpegBuilder {
    pub fn new(cfg: AppConfig) -> Self {
        Self { cfg }
    }

    pub fn build_command(
        &self,
        operation: &str,
        input_path: &str,
        params: &Value,
        output_path: Option<&str>,
    ) -> Result<FFmpegCommand, String> {
        let ffmpeg = self.cfg.ffmpeg_exe();
        let mut cmd = vec![ffmpeg, "-y".to_string(), "-hide_banner".to_string()];
        let mut temp_files = Vec::new();

        let out_dir = params["output_dir"]
            .as_str()
            .unwrap_or(&self.cfg.output_dir)
            .to_string();

        let target_out = match operation {
            "trim" => trim_speed::build_trim(&mut cmd, input_path, params, &out_dir, output_path)?,
            "multi_trim" => {
                trim_speed::build_multi_trim(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "reverse" => {
                trim_speed::build_reverse(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "split" => trim_speed::build_split(&mut cmd, input_path, params, &out_dir)?,
            "change_speed" => {
                trim_speed::build_change_speed(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "add_watermark" => {
                overlays::build_watermark(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "add_text_overlay" => overlays::build_text_overlay(
                &mut cmd,
                &mut temp_files,
                input_path,
                params,
                &out_dir,
                output_path,
            )?,
            "add_timestamp" => {
                overlays::build_timestamp(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "blur_video" => {
                overlays::build_blur(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "overlay" => overlays::build_pip(&mut cmd, input_path, params, &out_dir, output_path)?,
            "rotate" => {
                geometry::build_rotate(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "flip" => geometry::build_flip(&mut cmd, input_path, params, &out_dir, output_path)?,
            "crop" => geometry::build_crop(&mut cmd, input_path, params, &out_dir, output_path)?,
            "resize" => {
                geometry::build_resize(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "change_fps" => {
                geometry::build_change_fps(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "smart_blur_9_16" => geometry::build_smart_blur_9_16(
                &mut cmd,
                input_path,
                params,
                &out_dir,
                output_path,
            )?,
            "normalize_audio" => {
                audio::build_normalize_audio(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "remove_silence" => audio::build_remove_silence(
                &self.cfg,
                &mut cmd,
                input_path,
                params,
                &out_dir,
                output_path,
            )?,
            "replace_audio" => {
                audio::build_replace_audio(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "extract_audio" => {
                audio::build_extract_audio(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "mute_video" | "remove_audio" => {
                audio::build_mute_video(&mut cmd, input_path, &out_dir, output_path)?
            }
            "compress" => {
                export::build_compress(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "convert" => {
                export::build_convert(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "create_gif" => {
                export::build_create_gif(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "apply_metadata" => {
                export::build_apply_metadata(&mut cmd, input_path, params, &out_dir, output_path)?
            }
            "merge_videos" => export::build_merge_videos(
                &mut cmd,
                &mut temp_files,
                input_path,
                params,
                &out_dir,
                output_path,
            )?,
            "pipeline" => pipeline::build_pipeline(
                &mut cmd,
                &mut temp_files,
                input_path,
                params,
                &out_dir,
                output_path,
            )?,
            _ => return Err(format!("Неизвестная операция FFmpeg: {}", operation)),
        };

        Ok(FFmpegCommand {
            args: cmd,
            target_out,
            temp_files,
        })
    }
}

pub(crate) fn unique_temp_file(prefix: &str, ext: &str) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "{}_{}_{}_{}.{}",
        prefix,
        std::process::id(),
        ts,
        seq,
        ext
    ))
}

pub(crate) fn get_output_path(
    input_path: &str,
    suffix: &str,
    out_dir: &str,
    ext_override: Option<&str>,
) -> String {
    let p = Path::new(input_path);
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext =
        ext_override.unwrap_or_else(|| p.extension().unwrap_or_default().to_str().unwrap_or("mp4"));

    let target_dir = if !out_dir.is_empty() {
        let d = Path::new(out_dir);
        let _ = fs::create_dir_all(d);
        d.to_path_buf()
    } else {
        p.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
    };

    let filename = format!("{}_{}.{}", stem, suffix, ext);
    target_dir.join(filename).to_string_lossy().to_string()
}

pub(crate) fn round_ms(val: f64) -> f64 {
    (val * 1000.0).round() / 1000.0
}

pub(crate) fn format_ffmpeg_time(secs: f64) -> String {
    round_ms(secs.max(0.0)).to_string()
}

/// Formats a timestamp tag cleanly for filenames (`2.0` -> `"2"`, `1.25` -> `"1.25"`).
pub(crate) fn format_trim_tag(secs: f64) -> String {
    let r = round_ms(secs.max(0.0));
    if (r.fract()).abs() < f64::EPSILON {
        format!("{}", r as i64)
    } else {
        format!("{}", r)
    }
}

pub(crate) fn push_x264_yuv420p(cmd: &mut Vec<String>) {
    cmd.extend(vec![
        "-c:v".to_string(),
        "libx264".to_string(),
        "-pix_fmt".to_string(),
        "yuv420p".to_string(),
    ]);
}

pub(crate) fn build_atempo_filter(speed: f64) -> String {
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
    format!("[0:a]{}[a]", filters.join(","))
}

pub(crate) fn position_coords(pos: &str, margin: i64) -> (String, String) {
    match pos {
        "top-left" => (margin.to_string(), margin.to_string()),
        "top-center" => ("(main_w-overlay_w)/2".to_string(), margin.to_string()),
        "top-right" => (format!("main_w-overlay_w-{}", margin), margin.to_string()),
        "center-left" => (margin.to_string(), "(main_h-overlay_h)/2".to_string()),
        "center" => (
            "(main_w-overlay_w)/2".to_string(),
            "(main_h-overlay_h)/2".to_string(),
        ),
        "center-right" => (
            format!("main_w-overlay_w-{}", margin),
            "(main_h-overlay_h)/2".to_string(),
        ),
        "bottom-left" => (margin.to_string(), format!("main_h-overlay_h-{}", margin)),
        "bottom-center" => (
            "(main_w-overlay_w)/2".to_string(),
            format!("main_h-overlay_h-{}", margin),
        ),
        "bottom-right" => (
            format!("main_w-overlay_w-{}", margin),
            format!("main_h-overlay_h-{}", margin),
        ),
        _ => (
            "(main_w-overlay_w)/2".to_string(),
            "(main_h-overlay_h)/2".to_string(),
        ),
    }
}

pub(crate) fn position_text_coords(pos: &str, margin: i64) -> (String, String) {
    match pos {
        "top-left" => (margin.to_string(), margin.to_string()),
        "top-center" => ("(w-text_w)/2".to_string(), margin.to_string()),
        "top-right" => (format!("w-text_w-{}", margin), margin.to_string()),
        "center-left" => (margin.to_string(), "(h-text_h)/2".to_string()),
        "center" => ("(w-text_w)/2".to_string(), "(h-text_h)/2".to_string()),
        "center-right" => (format!("w-text_w-{}", margin), "(h-text_h)/2".to_string()),
        "bottom-left" => (margin.to_string(), format!("h-text_h-{}", margin)),
        "bottom-center" => ("(w-text_w)/2".to_string(), format!("h-text_h-{}", margin)),
        "bottom-right" => (
            format!("w-text_w-{}", margin),
            format!("h-text_h-{}", margin),
        ),
        _ => ("(w-text_w)/2".to_string(), "(h-text_h)/2".to_string()),
    }
}

pub(crate) fn get_font_option() -> &'static str {
    #[cfg(windows)]
    {
        if Path::new(r"C:\Windows\Fonts\arial.ttf").exists() {
            return "fontfile='C\\:/Windows/Fonts/arial.ttf':";
        }
        if Path::new(r"C:\Windows\Fonts\segoeui.ttf").exists() {
            return "fontfile='C\\:/Windows/Fonts/segoeui.ttf':";
        }
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn builder() -> FFmpegBuilder {
        FFmpegBuilder::new(AppConfig::default())
    }

    #[test]
    fn test_trim_command_and_ms_filename() {
        let b = builder();
        let res = b
            .build_command(
                "trim",
                "video.mp4",
                &json!({ "start": 2.0, "end": 10.0 }),
                None,
            )
            .unwrap();
        assert!(res.args.contains(&"-ss".to_string()));
        assert!(res.args.contains(&"2".to_string()));
        assert!(res.args.contains(&"copy".to_string()));
        assert!(res.target_out.contains("trim_2_10"));

        let res_frac = b
            .build_command(
                "trim",
                "video.mp4",
                &json!({ "start": 1.2, "end": 1.8, "accurate": true }),
                None,
            )
            .unwrap();
        assert!(res_frac.target_out.contains("trim_1.2_1.8"));
        assert!(res_frac.args.contains(&"yuv420p".to_string()));
        let t_idx = res_frac.args.iter().position(|s| s == "-t").unwrap();
        assert_eq!(res_frac.args[t_idx + 1], "0.6");
    }

    #[test]
    fn test_watermark_uses_scale_rw_instead_of_scale2ref() {
        let b = builder();
        let res = b
            .build_command(
                "add_watermark",
                "video.mp4",
                &json!({
                    "watermark_file": "logo.png",
                    "size": 25,
                    "x_pct": 90,
                    "y_pct": 90,
                    "opacity": 80
                }),
                None,
            )
            .unwrap();
        let filter = res.args.iter().find(|s| s.contains("overlay=")).unwrap();
        assert!(
            !filter.contains("scale2ref"),
            "scale2ref is deprecated in FFmpeg 7.1+/8.0+"
        );
        assert!(filter.contains("scale=w=rw*0.25:h=-2"));
        assert!(filter.contains("[0:v]split[base][ref]"));
        assert!(res.args.contains(&"yuv420p".to_string()));
    }

    #[test]
    fn test_change_speed_respects_audio_sample_rate() {
        let b = builder();
        let res = b
            .build_command(
                "change_speed",
                "video.mp4",
                &json!({
                    "speed": 2.0,
                    "audio_mode": "sync",
                    "keep_pitch": false,
                    "audio_sample_rate": 48000
                }),
                None,
            )
            .unwrap();
        let filter = res.args.iter().find(|s| s.contains("asetrate=")).unwrap();
        assert!(filter.contains("asetrate=48000*2.00,aresample=48000"));
        assert!(res.args.contains(&"yuv420p".to_string()));
    }

    #[test]
    fn test_change_speed_keep_audio_original() {
        let b = builder();
        let res = b
            .build_command(
                "change_speed",
                "video.mp4",
                &json!({ "speed": 2.0, "audio_mode": "keep_original" }),
                None,
            )
            .unwrap();
        let filter = res.args.iter().find(|s| s.contains("setpts")).unwrap();
        assert!(filter.contains("setpts=0.5000*PTS[v]"));
        assert!(filter.contains("[0:a]anull[a]"));
        assert!(res.args.contains(&"-shortest".to_string()));
    }

    #[test]
    fn test_add_text_overlay_creates_unique_temp_file() {
        let b = builder();
        let res1 = b
            .build_command(
                "add_text_overlay",
                "video.mp4",
                &json!({ "text": "Тест 1" }),
                None,
            )
            .unwrap();
        let res2 = b
            .build_command(
                "add_text_overlay",
                "video.mp4",
                &json!({ "text": "Тест 2" }),
                None,
            )
            .unwrap();
        assert_eq!(res1.temp_files.len(), 1);
        assert_eq!(res2.temp_files.len(), 1);
        assert_ne!(res1.temp_files[0], res2.temp_files[0]);
        crate::process_runner::cleanup_temp_files(&res1.temp_files);
        crate::process_runner::cleanup_temp_files(&res2.temp_files);
    }

    #[test]
    fn test_add_timestamp_manual_and_auto() {
        let b = builder();
        let res_manual = b
            .build_command(
                "add_timestamp",
                "video.mp4",
                &json!({ "format": "%Y-%m-%d %H:%M:%S", "time_mode": "manual", "start_timestamp": 1700000000 }),
                None,
            )
            .unwrap();
        let vf_manual = res_manual
            .args
            .iter()
            .find(|s| s.contains("drawtext="))
            .unwrap();
        assert!(vf_manual.contains("%{pts\\:localtime\\:1700000000\\:%Y-%m-%d %X}"));

        let res_auto = b
            .build_command(
                "add_timestamp",
                "video.mp4",
                &json!({ "format": "%Y-%m-%d %H:%M:%S", "time_mode": "auto" }),
                None,
            )
            .unwrap();
        let vf_auto = res_auto
            .args
            .iter()
            .find(|s| s.contains("drawtext="))
            .unwrap();
        assert!(vf_auto.contains("%{localtime\\:%Y-%m-%d %X}"));
    }

    #[test]
    fn test_crop_even_dims_and_dynamic_pct() {
        let b = builder();
        let res = b
            .build_command(
                "crop",
                "video.mp4",
                &json!({ "width": 1281, "height": 721, "x": 10, "y": 10 }),
                None,
            )
            .unwrap();
        assert_eq!(
            res.args.iter().find(|s| s.starts_with("crop=")).unwrap(),
            "crop=1280:720:10:10"
        );

        let res_pct = b
            .build_command(
                "crop",
                "video.mp4",
                &json!({ "width": 1080, "height": 1920, "x_pct": 50, "y_pct": 50 }),
                None,
            )
            .unwrap();
        let vf = res_pct
            .args
            .iter()
            .find(|s| s.starts_with("crop="))
            .unwrap();
        assert!(vf.contains("(in_w-out_w)*0.500"));
        assert!(vf.contains("(in_h-out_h)*0.500"));
    }

    #[test]
    fn test_normalize_extract_mute_rotate_smart_blur_compress_webp() {
        let b = builder();

        let norm = b
            .build_command(
                "normalize_audio",
                "v.mp4",
                &json!({ "i": -14.0, "tp": -1.0, "lra": 9.5 }),
                None,
            )
            .unwrap();
        assert!(norm
            .args
            .contains(&"loudnorm=I=-14.0:TP=-1.0:LRA=9.5".to_string()));

        let mp3 = b
            .build_command(
                "extract_audio",
                "v.mp4",
                &json!({ "format": "mp3", "bitrate": "256k" }),
                None,
            )
            .unwrap();
        assert!(mp3.target_out.ends_with("v_audio.mp3"));
        assert!(mp3.args.contains(&"libmp3lame".to_string()));

        let wav = b
            .build_command("extract_audio", "v.mp4", &json!({ "format": "wav" }), None)
            .unwrap();
        assert!(wav.target_out.ends_with("v_audio.wav"));
        assert!(wav.args.contains(&"pcm_s16le".to_string()));

        let copy = b
            .build_command(
                "extract_audio",
                "v.mp4",
                &json!({ "format": "copy", "ext": "opus" }),
                None,
            )
            .unwrap();
        assert!(copy.target_out.ends_with("v_audio.opus"));

        let mute = b
            .build_command("mute_video", "v.mp4", &json!({}), None)
            .unwrap();
        assert!(mute.args.contains(&"-an".to_string()));
        assert!(mute.target_out.ends_with("v_muted.mp4"));

        let rot = b
            .build_command("rotate", "v.mp4", &json!({ "angle": 90 }), None)
            .unwrap();
        assert!(rot.args.contains(&"transpose=1".to_string()));

        let blur = b
            .build_command(
                "smart_blur_9_16",
                "v.mp4",
                &json!({ "blur": 25, "width": 1080, "height": 1920 }),
                None,
            )
            .unwrap();
        assert!(blur.target_out.contains("shorts_9_16"));
        assert!(blur.args.iter().any(|s| s.contains("boxblur=25:5")));

        let fit = b
            .build_command(
                "compress",
                "v.mp4",
                &json!({ "target_size_mb": 25.0, "duration": 60.0 }),
                None,
            )
            .unwrap();
        assert!(fit.args.contains(&"3192k".to_string()));
        assert!(fit.args.contains(&"yuv420p".to_string()));

        let webp = b
            .build_command(
                "create_gif",
                "v.mp4",
                &json!({ "format": "webp", "start": 2.0, "duration": 4.0, "fps": 24 }),
                None,
            )
            .unwrap();
        assert!(webp.target_out.ends_with(".webp"));
        assert!(webp.args.contains(&"libwebp".to_string()));
    }

    #[test]
    fn test_atempo_chaining() {
        assert!(build_atempo_filter(4.0).contains("atempo=2.0,atempo=2.0"));
        assert!(build_atempo_filter(0.25).contains("atempo=0.5,atempo=0.5"));
    }

    #[test]
    fn test_silence_interval_parser_and_keep_segments() {
        let log = "\
[silencedetect @ 0x1] silence_start: 2.0
[silencedetect @ 0x1] silence_end: 5.0 | silence_duration: 3.0
[silencedetect @ 0x1] silence_start: 8.5
[silencedetect @ 0x1] silence_end: 10.0 | silence_duration: 1.5
";
        let silences = audio::parse_silencedetect_output(log, 12.0);
        assert_eq!(silences, vec![(2.0, 5.0), (8.5, 10.0)]);
        let keeps = audio::compute_keep_segments(&silences, 12.0);
        assert_eq!(keeps, vec![(0.0, 2.0), (5.0, 8.5), (10.0, 12.0)]);
        let fc = audio::build_keep_concat_filter(&keeps);
        assert!(fc.contains("trim=start=0.000:end=2.000"));
        assert!(fc.contains("atrim=start=5.000:end=8.500"));
        assert!(fc.contains("concat=n=3:v=1:a=1[outv][outa]"));
    }

    #[test]
    fn test_flip_and_rotate_combined() {
        let b = builder();
        let f = b
            .build_command(
                "flip",
                "v.mp4",
                &json!({ "hflip": true, "vflip": false }),
                None,
            )
            .unwrap();
        assert!(f.args.contains(&"hflip".to_string()));
        assert!(f.target_out.contains("hflip"));

        let both = b
            .build_command(
                "rotate",
                "v.mp4",
                &json!({ "angle": 90, "vflip": true }),
                None,
            )
            .unwrap();
        assert!(both.args.contains(&"transpose=1,vflip".to_string()));
    }

    #[test]
    fn test_cropdetect_parser_picks_mode() {
        let stderr = "\
[Parsed_cropdetect_0 @ 0x1] t:1.0 crop=1920:800:0:140
[Parsed_cropdetect_0 @ 0x1] t:2.0 crop=1920:800:0:140
[Parsed_cropdetect_0 @ 0x1] t:3.0 crop=1920:804:0:138
";
        assert_eq!(
            geometry::parse_cropdetect_output(stderr),
            Some((1920, 800, 0, 140))
        );
    }

    #[test]
    fn test_multi_trim_keep_and_cut() {
        let b = builder();
        let keep = b
            .build_command(
                "multi_trim",
                "v.mp4",
                &json!({
                    "mode": "keep",
                    "has_audio": true,
                    "segments": [{ "start": 1.0, "end": 4.0 }, { "start": 8.0, "end": 12.0 }]
                }),
                None,
            )
            .unwrap();
        let fc = keep.args.iter().find(|s| s.contains("concat=")).unwrap();
        assert!(fc.contains("concat=n=2:v=1:a=1[outv][outa]"));

        let cut = b
            .build_command(
                "multi_trim",
                "v.mp4",
                &json!({
                    "mode": "cut",
                    "duration": 20.0,
                    "has_audio": true,
                    "segments": [{ "start": 5.0, "end": 10.0 }]
                }),
                None,
            )
            .unwrap();
        let fc_cut = cut.args.iter().find(|s| s.contains("concat=")).unwrap();
        assert!(fc_cut.contains("trim=start=0.000:end=5.000"));
        assert!(fc_cut.contains("trim=start=10.000:end=20.000"));
        assert!(cut.target_out.contains("cutout"));
    }

    #[test]
    fn test_reverse_and_boomerang() {
        let b = builder();
        let rev = b
            .build_command(
                "reverse",
                "v.mp4",
                &json!({ "mode": "reverse", "has_audio": true }),
                None,
            )
            .unwrap();
        assert!(rev
            .args
            .iter()
            .any(|s| s.contains("reverse[outv];[0:a]areverse[outa]")));

        let boom = b
            .build_command(
                "reverse",
                "v.mp4",
                &json!({ "mode": "boomerang", "has_audio": false }),
                None,
            )
            .unwrap();
        assert!(boom
            .args
            .iter()
            .any(|s| s.contains("concat=n=2:v=1:a=0[outv]")));
        assert!(boom.target_out.contains("boomerang"));
    }

    #[test]
    fn test_detect_encoders_and_two_pass() {
        let sample = "\
 V..... libx264              libx264 H.264
 V....D h264_nvenc           NVIDIA NVENC H.264
 V....D h264_qsv             Intel QSV
 V....D h264_amf             AMD AMF
";
        let list = export::parse_available_encoders(sample);
        let vals: Vec<&str> = list.iter().filter_map(|v| v["value"].as_str()).collect();
        assert!(vals.contains(&"libx264"));
        assert!(vals.contains(&"h264_nvenc"));
        assert!(vals.contains(&"h264_qsv"));
        assert!(vals.contains(&"h264_amf"));

        let (p1, p2, out, temps) = export::build_compress_two_pass(
            &AppConfig::default(),
            "v.mp4",
            &json!({ "codec": "libx264", "target_size_mb": 25.0, "duration": 60.0 }),
            None,
        )
        .unwrap();
        assert!(p1.contains(&"-pass".to_string()) && p1.contains(&"1".to_string()));
        assert!(p2.contains(&"-pass".to_string()) && p2.contains(&"2".to_string()));
        assert!(out.contains("fit_25mb_2p"));
        assert!(!temps.is_empty());
    }

    #[test]
    fn test_pipeline_single_pass_composes_all_stages() {
        let b = builder();
        let res = b
            .build_command(
                "pipeline",
                "v.mp4",
                &json!({
                    "preset_name": "telegram_50mb",
                    "enable_trim": true,
                    "trim_start": 2.0,
                    "trim_end": 32.0,
                    "hflip": true,
                    "enable_shorts": true,
                    "shorts_blur": 20,
                    "enable_watermark": true,
                    "watermark_file": "logo.png",
                    "enable_text": true,
                    "text": "ClipForge",
                    "audio_mode": "normalize",
                    "lufs": -14.0,
                    "target_size_mb": 50.0,
                    "codec": "libx264"
                }),
                None,
            )
            .unwrap();
        let fc = res.args.iter().find(|s| s.contains("loudnorm=")).unwrap();
        assert!(fc.contains("hflip"));
        assert!(fc.contains("boxblur=20:5"));
        assert!(fc.contains("scale=w=rw*"));
        assert!(fc.contains("drawtext="));
        assert!(fc.contains("loudnorm=I=-14.0"));
        assert!(res.args.contains(&"-ss".to_string()));
        assert!(res.args.contains(&"-t".to_string()));
        assert!(res.target_out.contains("telegram_50mb"));
        crate::process_runner::cleanup_temp_files(&res.temp_files);
    }

    #[test]
    fn test_pipeline_ordered_steps_array() {
        let b = builder();
        let res = b
            .build_command(
                "pipeline",
                "v.mp4",
                &json!({
                    "preset_name": "custom_chain",
                    "duration": 60.0,
                    "has_audio": true,
                    "audio_sample_rate": 48000,
                    "steps": [
                        { "type": "trim", "enabled": true, "params": { "start": 5.0, "end": 35.0 } },
                        { "type": "change_speed", "enabled": true, "params": { "speed": 1.5, "audio_mode": "sync", "keep_pitch": true } },
                        { "type": "add_watermark", "enabled": true, "params": { "watermark_file": "logo.png", "opacity": 75, "size": 15, "x_pct": 90, "y_pct": 90 } },
                        { "type": "blur_video", "enabled": true, "params": { "effect": "pixelate", "x": 10, "y": 10, "w": 120, "h": 80, "intensity": 60 } },
                        { "type": "normalize_audio", "enabled": true, "params": { "i": -14.0, "tp": -1.0, "lra": 11.0 } },
                        { "type": "apply_metadata", "enabled": true, "params": { "title": "Demo" } },
                        { "type": "compress", "enabled": true, "params": { "codec": "libx264", "preset": "fast", "target_size_mb": 20.0 } }
                    ]
                }),
                None,
            )
            .unwrap();
        // Fast input-side seek because trim is first
        assert!(res.args.contains(&"-ss".to_string()));
        assert!(res.args.contains(&"5".to_string()));
        assert!(res.args.contains(&"30".to_string()));
        // Single filter_complex linking all stages
        let fc = res.args.iter().find(|s| s.contains("setpts=")).unwrap();
        assert!(fc.contains("atempo="));
        assert!(fc.contains("[1:v]format=rgba"));
        assert!(fc.contains("flags=neighbor"));
        assert!(fc.contains("loudnorm=I=-14.0"));
        assert!(res.args.contains(&"-metadata".to_string()));
        assert!(res.args.contains(&"title=Demo".to_string()));
        assert!(res.target_out.contains("custom_chain"));
    }

    #[test]
    fn test_pipeline_disabled_steps_and_trim_after_speed() {
        let b = builder();
        let res = b
            .build_command(
                "pipeline",
                "v.mp4",
                &json!({
                    "duration": 40.0,
                    "has_audio": false,
                    "steps": [
                        { "type": "change_speed", "enabled": true, "params": { "speed": 2.0, "audio_mode": "sync" } },
                        { "type": "trim", "enabled": true, "params": { "start": 2.0, "end": 12.0 } },
                        { "type": "add_text_overlay", "enabled": false, "params": { "text": "Ignored" } }
                    ]
                }),
                None,
            )
            .unwrap();
        // Should NOT use input-side -ss when trim follows speed
        assert!(!res.args.contains(&"-ss".to_string()));
        let fc = res.args.iter().find(|s| s.contains("trim=start=")).unwrap();
        assert!(fc.contains("setpts=0.5000*PTS"));
        assert!(fc.contains("trim=start=2.000:end=12.000"));
        assert!(!fc.contains("drawtext="));
        assert!(res.args.contains(&"-an".to_string()));
        assert!(res.temp_files.is_empty());
    }
}
