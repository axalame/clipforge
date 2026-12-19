use crate::win::silent_cmd;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const CONFIG_FILE: &str = "video_processor_config.json";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppConfig {
    #[serde(default)]
    pub ffmpeg_dir: String,
    #[serde(default)]
    pub ytdlp_path: String,
    #[serde(default)]
    pub deno_path: String,
    #[serde(default = "default_ytdlp_channel")]
    pub ytdlp_channel: String,
    #[serde(default = "default_cookie_source")]
    pub cookie_source: String,
    #[serde(default)]
    pub cookie_file: String,
    #[serde(default = "default_output_dir")]
    pub output_dir: String,
}

fn default_ytdlp_channel() -> String {
    "Stable".to_string()
}

fn default_cookie_source() -> String {
    "file".to_string()
}

fn default_output_dir() -> String {
    if let Ok(user_profile) = std::env::var("USERPROFILE") {
        let downloads = PathBuf::from(user_profile).join("Downloads");
        if downloads.exists() {
            return downloads.to_string_lossy().to_string();
        }
    }
    "downloads".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut cfg = Self {
            ffmpeg_dir: String::new(),
            ytdlp_path: String::new(),
            deno_path: String::new(),
            ytdlp_channel: default_ytdlp_channel(),
            cookie_source: default_cookie_source(),
            cookie_file: String::new(),
            output_dir: default_output_dir(),
        };
        cfg.autodetect_tools();
        cfg
    }
}

impl AppConfig {
    pub fn get_config_path() -> PathBuf {
        let local = Path::new(CONFIG_FILE);
        if local.exists() {
            return local.to_path_buf();
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            let clipforge_dir = PathBuf::from(&appdata).join("ClipForge");
            let clipforge_config = clipforge_dir.join(CONFIG_FILE);
            if clipforge_config.exists() {
                return clipforge_config;
            }
            let _ = fs::create_dir_all(&clipforge_dir);
            return clipforge_config;
        }
        PathBuf::from(CONFIG_FILE)
    }

    pub fn load() -> Self {
        let path = Self::get_config_path();
        if path.exists() {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&content) {
                    if cfg.ffmpeg_dir.is_empty()
                        || cfg.ytdlp_path.is_empty()
                        || cfg.deno_path.is_empty()
                    {
                        cfg.autodetect_tools();
                    }
                    return cfg;
                }
            }
        }
        let cfg = Self::default();
        cfg.save();
        cfg
    }

    pub fn save(&self) {
        let path = Self::get_config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn get_tools_dir() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = PathBuf::from(&appdata).join("ClipForge").join("bin");
            let _ = fs::create_dir_all(&p);
            return p;
        }
        let p = PathBuf::from("bin");
        let _ = fs::create_dir_all(&p);
        p
    }

    pub fn autodetect_tools(&mut self) {
        // 1. Check ClipForge native bin directory (%APPDATA%\ClipForge\bin)
        let tools_dir = Self::get_tools_dir();
        let appdata_ffmpeg = tools_dir.join("ffmpeg");
        if self.ffmpeg_dir.is_empty() {
            if appdata_ffmpeg.join("ffmpeg.exe").exists() {
                self.ffmpeg_dir = appdata_ffmpeg.to_string_lossy().to_string();
            } else if tools_dir.join("ffmpeg.exe").exists() {
                self.ffmpeg_dir = tools_dir.to_string_lossy().to_string();
            }
        }

        let appdata_ytdlp = tools_dir.join("yt-dlp.exe");
        if appdata_ytdlp.exists() && self.ytdlp_path.is_empty() {
            self.ytdlp_path = appdata_ytdlp.to_string_lossy().to_string();
        }

        let appdata_deno = tools_dir.join("deno.exe");
        if appdata_deno.exists() && self.deno_path.is_empty() {
            self.deno_path = appdata_deno.to_string_lossy().to_string();
        }

        // 2. Fallback to system PATH
        if self.ffmpeg_dir.is_empty() && is_command_available("ffmpeg") {
            self.ffmpeg_dir = "PATH".to_string();
        }
        if self.ytdlp_path.is_empty() && is_command_available("yt-dlp") {
            self.ytdlp_path = "yt-dlp".to_string();
        }
        if self.deno_path.is_empty() && is_command_available("deno") {
            self.deno_path = "deno".to_string();
        }
    }

    pub fn ffmpeg_exe(&self) -> String {
        if !self.ffmpeg_dir.is_empty() && self.ffmpeg_dir != "PATH" {
            let p = Path::new(&self.ffmpeg_dir).join("ffmpeg.exe");
            if p.exists() {
                return p.to_string_lossy().to_string();
            }
        }
        let native = Self::get_tools_dir().join("ffmpeg").join("ffmpeg.exe");
        if native.exists() {
            return native.to_string_lossy().to_string();
        }
        let native_root = Self::get_tools_dir().join("ffmpeg.exe");
        if native_root.exists() {
            return native_root.to_string_lossy().to_string();
        }
        "ffmpeg".to_string()
    }

    pub fn ffprobe_exe(&self) -> String {
        if !self.ffmpeg_dir.is_empty() && self.ffmpeg_dir != "PATH" {
            let p = Path::new(&self.ffmpeg_dir).join("ffprobe.exe");
            if p.exists() {
                return p.to_string_lossy().to_string();
            }
        }
        let native = Self::get_tools_dir().join("ffmpeg").join("ffprobe.exe");
        if native.exists() {
            return native.to_string_lossy().to_string();
        }
        let native_root = Self::get_tools_dir().join("ffprobe.exe");
        if native_root.exists() {
            return native_root.to_string_lossy().to_string();
        }
        "ffprobe".to_string()
    }

    pub fn ytdlp_exe(&self) -> String {
        if !self.ytdlp_path.is_empty() && Path::new(&self.ytdlp_path).exists() {
            return self.ytdlp_path.clone();
        }
        let native = Self::get_tools_dir().join("yt-dlp.exe");
        if native.exists() {
            return native.to_string_lossy().to_string();
        }
        "yt-dlp".to_string()
    }

    pub fn deno_exe(&self) -> String {
        if !self.deno_path.is_empty() && Path::new(&self.deno_path).exists() {
            return self.deno_path.clone();
        }
        let native = Self::get_tools_dir().join("deno.exe");
        if native.exists() {
            return native.to_string_lossy().to_string();
        }
        "deno".to_string()
    }

    pub fn validate_tools(&self) -> serde_json::Value {
        let ffmpeg_full_path = self.ffmpeg_exe();
        let ffprobe_full_path = self.ffprobe_exe();
        let ytdlp_full_path = self.ytdlp_exe();
        let deno_full_path = self.deno_exe();

        let (ff_ok, ff_msg) = test_tool(&ffmpeg_full_path, &["-version"]);
        let (probe_ok, probe_msg) = test_tool(&ffprobe_full_path, &["-version"]);
        let (yt_ok, yt_msg) = test_tool(&ytdlp_full_path, &["--version"]);
        let (deno_ok, deno_msg) = test_tool(&deno_full_path, &["--version"]);

        let cookie_ok = !self.cookie_file.is_empty() && Path::new(&self.cookie_file).exists();

        let ff_ver = if ff_ok {
            ff_msg
                .replace("ffmpeg version ", "")
                .split_whitespace()
                .next()
                .unwrap_or(&ff_msg)
                .to_string()
        } else {
            ff_msg.clone()
        };

        let deno_ver = if deno_ok {
            deno_msg
                .lines()
                .next()
                .unwrap_or(&deno_msg)
                .replace("deno ", "")
                .trim()
                .to_string()
        } else {
            deno_msg.clone()
        };

        let ytdlp_ver = if yt_ok {
            yt_msg.lines().next().unwrap_or(&yt_msg).trim().to_string()
        } else {
            yt_msg.clone()
        };

        serde_json::json!({
            "ytdlp": {
                "ok": yt_ok,
                "version": ytdlp_ver,
                "path": ytdlp_full_path,
                "channel": self.ytdlp_channel,
                "msg": yt_msg
            },
            "deno": {
                "ok": deno_ok,
                "version": deno_ver,
                "path": deno_full_path,
                "msg": deno_msg
            },
            "ffmpeg": {
                "ok": ff_ok,
                "version": ff_ver,
                "path": ffmpeg_full_path,
                "msg": ff_msg
            },
            "ffprobe": {
                "ok": probe_ok,
                "version": probe_msg.trim(),
                "msg": probe_msg
            },
            "cookie": {
                "ok": cookie_ok,
                "path": self.cookie_file
            },
            "output_dir": {
                "ok": true,
                "path": self.output_dir
            }
        })
    }
}

fn is_command_available(cmd: &str) -> bool {
    silent_cmd(cmd).arg("-version").output().is_ok()
}

fn test_tool(exe: &str, args: &[&str]) -> (bool, String) {
    match silent_cmd(exe).args(args).output() {
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout);
            let first_line = s.lines().next().unwrap_or("Ready").trim().to_string();
            (true, first_line)
        }
        Ok(out) => {
            let s = String::from_utf8_lossy(&out.stderr);
            (
                false,
                s.lines().next().unwrap_or("Failed").trim().to_string(),
            )
        }
        Err(e) => (false, e.to_string()),
    }
}
