use crate::config::AppConfig;
use crate::process_runner::ProcessRunner;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Shared application state injected into RPC handlers and the local media server.
#[derive(Clone)]
pub struct AppState {
    config: Arc<RwLock<AppConfig>>,
    pub runner: ProcessRunner,
    allowed_paths: Arc<RwLock<HashSet<PathBuf>>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            config: Arc::new(RwLock::new(AppConfig::load())),
            runner: ProcessRunner::new(),
            allowed_paths: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub fn config(&self) -> AppConfig {
        self.config
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|_| AppConfig::load())
    }

    pub fn update_config<F>(&self, f: F) -> AppConfig
    where
        F: FnOnce(&mut AppConfig),
    {
        if let Ok(mut cfg) = self.config.write() {
            f(&mut cfg);
            cfg.save();
            return cfg.clone();
        }
        let mut cfg = AppConfig::load();
        f(&mut cfg);
        cfg.save();
        cfg
    }

    /// Registers a local file path so the embedded media server may stream it.
    pub fn allow_path(&self, path: impl AsRef<Path>) {
        let p = path.as_ref();
        if let Ok(canon) = p.canonicalize() {
            if let Ok(mut set) = self.allowed_paths.write() {
                set.insert(canon);
            }
        } else if p.is_absolute() {
            if let Ok(mut set) = self.allowed_paths.write() {
                set.insert(p.to_path_buf());
            }
        }
    }

    /// Checks whether a requested file path was explicitly opened or produced by this session.
    pub fn is_path_allowed(&self, path: impl AsRef<Path>) -> bool {
        let p = path.as_ref();
        let canon = match p.canonicalize() {
            Ok(c) => c,
            Err(_) => return false,
        };
        if let Ok(set) = self.allowed_paths.read() {
            if set.contains(&canon) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_allowlist_blocks_unknown_and_allows_registered() {
        let state = AppState::new();
        let tmp =
            std::env::temp_dir().join(format!("clipforge_allow_test_{}.mp4", std::process::id()));
        let _ = std::fs::write(&tmp, b"test");

        assert!(!state.is_path_allowed(&tmp));
        state.allow_path(&tmp);
        assert!(state.is_path_allowed(&tmp));

        let _ = std::fs::remove_file(&tmp);
    }
}
