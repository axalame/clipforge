use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use url::Url;

const APP_REPO: &str = "axalame/clipforge";

pub fn http_agent(timeout_secs: u64, max_redirects: u32) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .max_redirects(max_redirects)
        .http_status_as_error(max_redirects > 0)
        .build();
    config.into()
}

pub fn fetch_latest_github_tag(repo: &str) -> Option<String> {
    let url = format!("https://github.com/{}/releases/latest", repo);
    let agent = http_agent(10, 0);

    let resp = agent
        .head(&url)
        .header("User-Agent", "ClipForge-App")
        .call()
        .ok()?;
    let location = resp.headers().get("location")?.to_str().ok()?;
    let (_, tag) = location.trim().rsplit_once("/tag/")?;
    let clean = tag.trim().trim_start_matches('v').to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn fetch_text(url: &str, timeout_secs: u64) -> Result<String, String> {
    let agent = http_agent(timeout_secs, 10);
    let mut resp = agent
        .get(url)
        .header("User-Agent", "ClipForge-App")
        .header("Cache-Control", "no-cache")
        .call()
        .map_err(|e| format!("Ошибка HTTP запроса: {}", e))?;
    resp.body_mut()
        .read_to_string()
        .map_err(|e| format!("Ошибка чтения ответа: {}", e))
}

/// Validates that an app-update installer URL strictly belongs to this project's GitHub releases over HTTPS.
pub fn validate_update_url(raw_url: &str) -> Result<Url, String> {
    let parsed =
        Url::parse(raw_url.trim()).map_err(|_| "Некорректная ссылка на обновление".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Обновление разрешено только по протоколу HTTPS".to_string());
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path();

    let is_github_release =
        host == "github.com" && path.starts_with(&format!("/{}/releases/download/", APP_REPO));
    let is_github_asset =
        host == "release-assets.githubusercontent.com" || host == "objects.githubusercontent.com";

    if !is_github_release && !is_github_asset {
        return Err(format!("Недопустимый источник обновления: {}", host));
    }
    if !path.to_ascii_lowercase().ends_with(".exe") {
        return Err("Ожидался исполняемый файл установщика (.exe)".to_string());
    }
    Ok(parsed)
}

pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Не удалось открыть файл: {}", e))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Ошибка чтения файла: {}", e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    Ok(hex)
}

pub fn check_app_update() -> Value {
    let url = format!("https://api.github.com/repos/{}/releases/latest", APP_REPO);
    let body_str = match fetch_text(&url, 12) {
        Ok(s) => s,
        Err(_) => {
            return json!({
                "ok": false,
                "msg": "Не удалось связаться с сервером обновлений GitHub"
            });
        }
    };

    let release: Value = match serde_json::from_str(&body_str) {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "ok": false,
                "msg": "Некорректный ответ от GitHub Releases"
            });
        }
    };

    let tag_name = release["tag_name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches('v');
    let current_version = env!("CARGO_PKG_VERSION");

    let parse_ver = |v: &str| -> Vec<u32> {
        v.split('.')
            .filter_map(|s| {
                s.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .ok()
            })
            .collect()
    };

    let has_update = parse_ver(tag_name) > parse_ver(current_version);
    let mut download_url = String::new();
    let mut asset_size = 0u64;
    let mut sha256_digest = String::new();

    if let Some(assets) = release["assets"].as_array() {
        for asset in assets {
            let name = asset["name"].as_str().unwrap_or("");
            if name.ends_with("-setup.exe") || name.ends_with(".exe") {
                download_url = asset["browser_download_url"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                asset_size = asset["size"].as_u64().unwrap_or(0);
                if let Some(d) = asset["digest"].as_str() {
                    sha256_digest = d
                        .strip_prefix("sha256:")
                        .unwrap_or(d)
                        .trim()
                        .to_ascii_lowercase();
                }
                break;
            }
        }
    }

    let msg = if has_update {
        format!("Доступна новая версия v{}!", tag_name)
    } else {
        format!(
            "У вас установлена самая последняя версия (v{})",
            current_version
        )
    };

    json!({
        "ok": true,
        "has_update": has_update,
        "current_version": current_version,
        "latest_version": tag_name,
        "release_name": release["name"].as_str().unwrap_or(""),
        "release_notes": release["body"].as_str().unwrap_or(""),
        "download_url": download_url,
        "sha256": sha256_digest,
        "size": asset_size,
        "msg": msg
    })
}

pub fn install_app_update(download_url: &str, expected_sha256: Option<&str>) -> Value {
    if download_url.trim().is_empty() {
        return json!({ "ok": false, "msg": "Ссылка на скачивание не указана" });
    }

    let validated = match validate_update_url(download_url) {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "msg": e }),
    };

    // Look up the official latest release digest when not supplied
    let expected_hash = match expected_sha256
        .map(|s| {
            s.trim()
                .strip_prefix("sha256:")
                .unwrap_or(s.trim())
                .to_ascii_lowercase()
        })
        .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
    {
        Some(h) => Some(h),
        None => {
            let meta = check_app_update();
            meta["sha256"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit()))
        }
    };

    let installer_path = std::env::temp_dir().join("clipforge-update-setup.exe");
    let _ = std::fs::remove_file(&installer_path);

    let agent = http_agent(180, 10);
    let mut resp = match agent
        .get(validated.as_str())
        .header("User-Agent", "ClipForge-App")
        .call()
    {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "msg": format!("Ошибка загрузки: {}", e) }),
    };

    let mut file = match File::create(&installer_path) {
        Ok(f) => f,
        Err(e) => return json!({ "ok": false, "msg": format!("Ошибка создания файла: {}", e) }),
    };

    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Err(e) = file.write_all(&buf[..n]) {
                    let _ = std::fs::remove_file(&installer_path);
                    return json!({ "ok": false, "msg": format!("Ошибка записи установщика: {}", e) });
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(&installer_path);
                return json!({ "ok": false, "msg": format!("Сбой загрузки: {}", e) });
            }
        }
    }
    drop(file);

    // Verify SHA-256 checksum against GitHub Releases metadata when present
    if let Some(expected) = expected_hash {
        match compute_file_sha256(&installer_path) {
            Ok(actual) if actual == expected => {}
            Ok(actual) => {
                let _ = std::fs::remove_file(&installer_path);
                return json!({
                    "ok": false,
                    "msg": format!(
                        "Ошибка проверки контрольной суммы SHA-256 (ожидалось {}, получено {})",
                        &expected[..12],
                        &actual[..12]
                    )
                });
            }
            Err(e) => {
                let _ = std::fs::remove_file(&installer_path);
                return json!({ "ok": false, "msg": e });
            }
        }
    }

    #[cfg(windows)]
    {
        let _ = Command::new(&installer_path)
            .args(["/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
            .spawn();

        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(600));
            std::process::exit(0);
        });
    }

    json!({ "ok": true, "msg": "Установщик запущен. Приложение обновляется..." })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_update_url_accepts_official_release() {
        let ok = validate_update_url(
            "https://github.com/axalame/clipforge/releases/download/v0.4.5/clipforge-setup.exe",
        );
        assert!(ok.is_ok());
    }

    #[test]
    fn test_validate_update_url_rejects_untrusted_sources() {
        assert!(validate_update_url(
            "http://github.com/axalame/clipforge/releases/download/v1/a.exe"
        )
        .is_err());
        assert!(validate_update_url("https://evil.com/clipforge-setup.exe").is_err());
        assert!(
            validate_update_url("https://github.com/other/repo/releases/download/v1/a.exe")
                .is_err()
        );
        assert!(validate_update_url(
            "https://github.com/axalame/clipforge/releases/download/v1/a.zip"
        )
        .is_err());
    }

    #[test]
    fn test_compute_file_sha256() {
        let p = std::env::temp_dir().join(format!("clipforge_sha_test_{}.bin", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        let hash = compute_file_sha256(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
