use std::env;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub content_dir: PathBuf,
    pub rate_limit_window_ms: u64,
    pub rate_limit_max: u32,
    pub auth_rate_limit_max: u32,
    pub trust_proxy: bool,
    pub secure_cookies: bool,
    pub session_ttl_hours: u64,
    pub log_level: String,
    pub max_json_body_bytes: usize,
    pub max_proposal_body_bytes: usize,
    pub max_vault_item_body_bytes: usize,
    pub max_vault_doc_body_bytes: usize,
    pub max_vault_blob_bytes: usize,
    pub worker_threads: usize,
    pub seed: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 3000,
            data_dir: PathBuf::from("./data"),
            web_dir: PathBuf::from("./web"),
            content_dir: crate::content::content_root().to_path_buf(),
            rate_limit_window_ms: 60_000,
            rate_limit_max: 60,
            auth_rate_limit_max: 20,
            trust_proxy: false,
            secure_cookies: false,
            session_ttl_hours: 168,
            log_level: "info".to_string(),
            max_json_body_bytes: 65_536,
            max_proposal_body_bytes: 1_048_576,
            max_vault_item_body_bytes: 1_048_576,
            max_vault_doc_body_bytes: 15_728_640, // ~15 MB JSON wrapper for up to 10 MB binary
            max_vault_blob_bytes: 10_485_760,     // 10 MB decoded ciphertext blob
            worker_threads: 8,
            seed: true,
        }
    }
}

impl Config {
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = env::var("HOST") {
            if !v.trim().is_empty() {
                cfg.host = v.trim().to_string();
            }
        }
        if let Ok(v) = env::var("PORT") {
            if let Ok(p) = v.trim().parse::<u16>() {
                cfg.port = p;
            }
        }
        if let Ok(v) = env::var("DATA_DIR") {
            if !v.trim().is_empty() {
                cfg.data_dir = PathBuf::from(v.trim());
            }
        }
        if let Ok(v) = env::var("WEB_DIR") {
            if !v.trim().is_empty() {
                cfg.web_dir = PathBuf::from(v.trim());
            }
        }
        if let Ok(v) = env::var("CONTENT_DIR") {
            if !v.trim().is_empty() {
                cfg.content_dir = PathBuf::from(v.trim());
            }
        }
        if let Ok(v) = env::var("RATE_LIMIT_WINDOW_MS") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n >= 100 {
                    cfg.rate_limit_window_ms = n;
                }
            }
        }
        if let Ok(v) = env::var("RATE_LIMIT_MAX_REQUESTS") {
            if let Ok(n) = v.trim().parse::<u32>() {
                if n >= 1 {
                    cfg.rate_limit_max = n;
                }
            }
        }
        if let Ok(v) = env::var("AUTH_RATE_LIMIT_MAX") {
            if let Ok(n) = v.trim().parse::<u32>() {
                if n >= 1 {
                    cfg.auth_rate_limit_max = n;
                }
            }
        }
        if let Ok(v) = env::var("TRUST_PROXY") {
            cfg.trust_proxy = matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes");
        }
        if let Ok(v) = env::var("SECURE_COOKIES") {
            cfg.secure_cookies = matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes");
        }
        if let Ok(v) = env::var("SESSION_TTL_HOURS") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n >= 1 {
                    cfg.session_ttl_hours = n;
                }
            }
        }
        if let Ok(v) = env::var("LOG_LEVEL") {
            let lv = v.trim().to_lowercase();
            if matches!(lv.as_str(), "debug" | "info" | "warn" | "error" | "silent") {
                cfg.log_level = lv;
            }
        }
        if let Ok(v) = env::var("WORKER_THREADS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if (1..=128).contains(&n) {
                    cfg.worker_threads = n;
                }
            }
        }
        cfg
    }

    pub fn db_path(&self) -> PathBuf {
        let preferred = self.data_dir.join("japanhandbook.db");
        if preferred.exists() {
            return preferred;
        }
        let legacy = self.data_dir.join("jlg.db");
        if legacy.exists() {
            return legacy;
        }
        preferred
    }

    pub fn vault_blobs_dir(&self) -> PathBuf {
        self.data_dir.join("vault_blobs")
    }
}

#[cfg(test)]
mod tests {
    use super::Config;
    use crate::crypto::uuid_v4;
    use std::fs;

    #[test]
    fn db_path_prefers_japanhandbook_and_falls_back_to_legacy_jlg_db() {
        let dir = std::env::temp_dir().join(format!("jh-cfg-test-{}", uuid_v4()));
        fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            data_dir: dir.clone(),
            ..Default::default()
        };

        assert_eq!(cfg.db_path(), dir.join("japanhandbook.db"));

        fs::write(dir.join("jlg.db"), b"legacy").unwrap();
        assert_eq!(cfg.db_path(), dir.join("jlg.db"));

        fs::write(dir.join("japanhandbook.db"), b"new").unwrap();
        assert_eq!(cfg.db_path(), dir.join("japanhandbook.db"));

        let _ = fs::remove_dir_all(&dir);
    }
}
