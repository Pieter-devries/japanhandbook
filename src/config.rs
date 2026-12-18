use std::env;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Eq)]
pub struct RedactedSecret(Vec<u8>);

impl RedactedSecret {
    pub fn new(raw: impl Into<String>) -> Option<Self> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed.into_bytes()))
        }
    }

    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

impl Drop for RedactedSecret {
    fn drop(&mut self) {
        crate::crypto::zeroize_bytes(&mut self.0);
    }
}

impl std::fmt::Debug for RedactedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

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
    pub not_found_rate_limit_max: u32,
    pub trust_proxy: bool,
    pub trust_cf_connecting_ip: bool,
    pub trusted_proxy_cidrs: Vec<String>,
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
    pub public_base_url: String,
    pub resend_api_key: Option<RedactedSecret>,
    pub resend_api_base_url: String,
    pub email_from: String,
    pub email_reply_to: String,
    pub password_reset_ttl_minutes: u64,
    pub ops_port: Option<u16>,
    pub ops_bind_host: String,
    pub cloudflared_metrics_url: Option<String>,
    pub alert_email_to: Option<String>,
    pub alert_5xx_threshold: u64,
    pub alert_429_threshold: u64,
    pub alert_cooldown_secs: u64,
}

pub fn default_trusted_proxy_cidrs() -> Vec<String> {
    vec![
        "127.0.0.0/8".to_string(),
        "::1/128".to_string(),
        "10.0.0.0/8".to_string(),
        "172.16.0.0/12".to_string(),
        "192.168.0.0/16".to_string(),
        "fc00::/7".to_string(),
    ]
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
            not_found_rate_limit_max: 30,
            trust_proxy: false,
            trust_cf_connecting_ip: false,
            trusted_proxy_cidrs: default_trusted_proxy_cidrs(),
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
            public_base_url: "https://japanhandbook.jp".to_string(),
            resend_api_key: None,
            resend_api_base_url: "https://api.resend.com".to_string(),
            email_from: "JapanHandbook <noreply@japanhandbook.jp>".to_string(),
            email_reply_to: "support@japanhandbook.jp".to_string(),
            password_reset_ttl_minutes: 30,
            ops_port: None,
            ops_bind_host: "127.0.0.1".to_string(),
            cloudflared_metrics_url: None,
            alert_email_to: None,
            alert_5xx_threshold: 5,
            alert_429_threshold: 50,
            alert_cooldown_secs: 900,
        }
    }
}

fn parse_http_base_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    if rest.is_empty()
        || rest.contains(['@', '?', '#', '/'])
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return None;
    }
    Some(trimmed.to_string())
}

pub fn format_bind_addr(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.starts_with('[') {
        format!("{trimmed}:{port}")
    } else if let Ok(std::net::IpAddr::V6(v6)) = trimmed.parse::<std::net::IpAddr>() {
        format!("[{v6}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

fn is_valid_bind_host(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && !trimmed.contains('/')
        && !trimmed.contains('?')
        && !trimmed.contains('#')
        && !trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

fn extract_host_from_authority(authority: &str) -> Option<&str> {
    if authority.starts_with('[') {
        let end = authority.find(']')?;
        let host = &authority[1..end];
        let after = &authority[end + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return None;
        }
        if let Some(port_str) = after.strip_prefix(':') {
            if port_str.is_empty() || port_str.parse::<u16>().is_err() {
                return None;
            }
        }
        return (!host.is_empty()).then_some(host);
    }
    if let Some((host, port_str)) = authority.rsplit_once(':') {
        if port_str.is_empty() || port_str.parse::<u16>().is_err() {
            return None;
        }
        return (!host.is_empty() && !host.contains(':')).then_some(host);
    }
    (!authority.is_empty()).then_some(authority)
}

fn parse_http_endpoint_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host_port.is_empty()
        || host_port.contains('@')
        || trimmed.contains('#')
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return None;
    }
    let host = extract_host_from_authority(host_port)?;
    let lower = host.to_ascii_lowercase();
    if lower == "metadata.google.internal" || lower == "metadata" {
        return None;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                if v4.is_link_local() {
                    return None;
                }
            }
            std::net::IpAddr::V6(v6) => {
                if (v6.segments()[0] & 0xffc0) == 0xfe80 {
                    return None;
                }
            }
        }
    }
    Some(trimmed.to_string())
}

fn parse_alert_email(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 254
        || trimmed.contains(',')
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return None;
    }
    let (local, domain) = trimmed.split_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return None;
    }
    Some(trimmed.to_string())
}

impl Config {
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = env::var("HOST") {
            if is_valid_bind_host(&v) {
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
        if let Ok(v) = env::var("NOT_FOUND_RATE_LIMIT_MAX") {
            if let Ok(n) = v.trim().parse::<u32>() {
                if n >= 1 {
                    cfg.not_found_rate_limit_max = n;
                }
            }
        }
        if let Ok(v) = env::var("TRUST_PROXY") {
            cfg.trust_proxy = matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes");
        }
        if let Ok(v) = env::var("TRUST_CF_CONNECTING_IP") {
            cfg.trust_cf_connecting_ip =
                matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes");
        }
        if let Ok(v) = env::var("TRUSTED_PROXY_CIDRS") {
            let parsed: Vec<String> = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !parsed.is_empty() {
                cfg.trusted_proxy_cidrs = parsed;
            }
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
        if let Ok(v) = env::var("PUBLIC_BASE_URL").or_else(|_| env::var("JAPANHANDBOOK_URL")) {
            if let Some(u) = parse_http_base_url(&v) {
                cfg.public_base_url = u;
            }
        }
        if let Ok(v) = env::var("RESEND_API_KEY") {
            cfg.resend_api_key = RedactedSecret::new(v);
        }
        if let Ok(v) = env::var("RESEND_API_BASE_URL") {
            if let Some(u) = parse_http_base_url(&v) {
                cfg.resend_api_base_url = u;
            }
        }
        if let Ok(v) = env::var("EMAIL_FROM") {
            let trimmed = v.trim();
            if !trimmed.is_empty() && trimmed.len() <= 254 {
                cfg.email_from = trimmed.to_string();
            }
        }
        if let Ok(v) = env::var("EMAIL_REPLY_TO") {
            let trimmed = v.trim();
            if !trimmed.is_empty() && trimmed.len() <= 254 {
                cfg.email_reply_to = trimmed.to_string();
            }
        }
        if let Ok(v) = env::var("PASSWORD_RESET_TTL_MINUTES") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if (5..=1440).contains(&n) {
                    cfg.password_reset_ttl_minutes = n;
                }
            }
        }
        if let Ok(v) = env::var("OPS_PORT") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                if let Ok(p) = trimmed.parse::<u16>() {
                    cfg.ops_port = Some(p);
                }
            }
        }
        if let Ok(v) = env::var("OPS_BIND_HOST") {
            if is_valid_bind_host(&v) {
                cfg.ops_bind_host = v.trim().to_string();
            }
        }
        if let Ok(v) = env::var("CLOUDFLARED_METRICS_URL") {
            if let Some(u) = parse_http_endpoint_url(&v) {
                cfg.cloudflared_metrics_url = Some(u);
            }
        }
        if let Ok(v) = env::var("ALERT_EMAIL_TO") {
            if let Some(e) = parse_alert_email(&v) {
                cfg.alert_email_to = Some(e);
            }
        }
        if let Ok(v) = env::var("ALERT_5XX_THRESHOLD") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n >= 1 {
                    cfg.alert_5xx_threshold = n;
                }
            }
        }
        if let Ok(v) = env::var("ALERT_429_THRESHOLD") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n >= 1 {
                    cfg.alert_429_threshold = n;
                }
            }
        }
        if let Ok(v) = env::var("ALERT_COOLDOWN_SECS") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n >= 1 {
                    cfg.alert_cooldown_secs = n.max(60);
                }
            }
        }
        cfg
    }

    pub fn email_enabled(&self) -> bool {
        self.resend_api_key.is_some()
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
    use super::{
        format_bind_addr, parse_alert_email, parse_http_base_url, parse_http_endpoint_url,
        Config, RedactedSecret,
    };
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

    #[test]
    fn redacted_secret_never_leaks_in_debug_and_url_helper_trims_slash() {
        assert!(RedactedSecret::new("   ").is_none());
        let sec = RedactedSecret::new("  re_secret_test_value_12345  ").unwrap();
        assert_eq!(sec.expose(), "re_secret_test_value_12345");
        let cfg = Config {
            resend_api_key: Some(sec.clone()),
            ..Default::default()
        };
        assert!(cfg.email_enabled());
        let dbg_str = format!("{cfg:?}");
        assert!(!dbg_str.contains("re_secret_test_value_12345"));
        assert!(dbg_str.contains("[REDACTED]"));

        assert_eq!(
            parse_http_base_url("https://japanhandbook.jp///").as_deref(),
            Some("https://japanhandbook.jp")
        );
        assert!(parse_http_base_url("javascript:alert(1)").is_none());
        assert!(parse_http_base_url("https://user@japanhandbook.jp").is_none());
        assert!(parse_http_base_url("https://japanhandbook.jp/sub").is_none());
        assert!(parse_http_base_url("https://japanhandbook.jp?x=1").is_none());
        assert!(parse_http_base_url("https://japanhandbook.jp evil").is_none());

        assert_eq!(
            parse_http_endpoint_url("http://cloudflared:20241/metrics").as_deref(),
            Some("http://cloudflared:20241/metrics")
        );
        assert!(parse_http_endpoint_url("ftp://cloudflared/metrics").is_none());
        assert!(parse_http_endpoint_url("http://user@cloudflared/metrics").is_none());
        assert!(parse_http_endpoint_url("http://cloudflared/metrics#frag").is_none());

        assert_eq!(
            parse_alert_email("  ops@japanhandbook.jp ").as_deref(),
            Some("ops@japanhandbook.jp")
        );
        assert!(parse_alert_email("no-at-sign").is_none());
        assert!(parse_alert_email("bad email@japanhandbook.jp").is_none());
    }

    #[test]
    fn from_env_parses_trust_cf_and_not_found_limit() {
        static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let saved = [
            "TRUST_CF_CONNECTING_IP",
            "NOT_FOUND_RATE_LIMIT_MAX",
            "TRUST_PROXY",
            "OPS_PORT",
            "OPS_BIND_HOST",
            "CLOUDFLARED_METRICS_URL",
            "ALERT_EMAIL_TO",
            "ALERT_5XX_THRESHOLD",
            "ALERT_429_THRESHOLD",
            "ALERT_COOLDOWN_SECS",
        ]
        .into_iter()
        .map(|k| (k, std::env::var(k).ok()))
        .collect::<Vec<_>>();

        for (k, _) in &saved {
            std::env::remove_var(k);
        }
        let defaults = Config::from_env();
        assert!(!defaults.trust_proxy);
        assert!(!defaults.trust_cf_connecting_ip);
        assert_eq!(defaults.not_found_rate_limit_max, 30);
        assert_eq!(defaults.ops_port, None);
        assert_eq!(defaults.ops_bind_host, "127.0.0.1");
        assert_eq!(defaults.cloudflared_metrics_url, None);
        assert_eq!(defaults.alert_email_to, None);
        assert_eq!(defaults.alert_5xx_threshold, 5);
        assert_eq!(defaults.alert_429_threshold, 50);
        assert_eq!(defaults.alert_cooldown_secs, 900);

        std::env::set_var("TRUST_PROXY", "true");
        std::env::set_var("TRUST_CF_CONNECTING_IP", "yes");
        std::env::set_var("NOT_FOUND_RATE_LIMIT_MAX", "45");
        std::env::set_var("OPS_PORT", "3001");
        std::env::set_var("OPS_BIND_HOST", "0.0.0.0");
        std::env::set_var("CLOUDFLARED_METRICS_URL", "http://cloudflared:20241/metrics");
        std::env::set_var("ALERT_EMAIL_TO", "support@japanhandbook.jp");
        std::env::set_var("ALERT_5XX_THRESHOLD", "3");
        std::env::set_var("ALERT_429_THRESHOLD", "25");
        std::env::set_var("ALERT_COOLDOWN_SECS", "10");
        let parsed = Config::from_env();
        assert!(parsed.trust_proxy);
        assert!(parsed.trust_cf_connecting_ip);
        assert_eq!(parsed.not_found_rate_limit_max, 45);
        assert_eq!(parsed.ops_port, Some(3001));
        assert_eq!(parsed.ops_bind_host, "0.0.0.0");
        assert_eq!(
            parsed.cloudflared_metrics_url.as_deref(),
            Some("http://cloudflared:20241/metrics")
        );
        assert_eq!(
            parsed.alert_email_to.as_deref(),
            Some("support@japanhandbook.jp")
        );
        assert_eq!(parsed.alert_5xx_threshold, 3);
        assert_eq!(parsed.alert_429_threshold, 25);
        assert_eq!(parsed.alert_cooldown_secs, 60);

        std::env::set_var("TRUST_CF_CONNECTING_IP", "0");
        std::env::set_var("NOT_FOUND_RATE_LIMIT_MAX", "0");
        std::env::set_var("OPS_PORT", "0");
        std::env::set_var("CLOUDFLARED_METRICS_URL", "ftp://bad");
        std::env::set_var("ALERT_EMAIL_TO", "invalid");
        std::env::set_var("ALERT_5XX_THRESHOLD", "0");
        std::env::set_var("ALERT_429_THRESHOLD", "0");
        std::env::set_var("ALERT_COOLDOWN_SECS", "0");
        let zero_clamped = Config::from_env();
        assert!(!zero_clamped.trust_cf_connecting_ip);
        assert_eq!(zero_clamped.not_found_rate_limit_max, 30);
        assert_eq!(zero_clamped.ops_port, Some(0));
        assert_eq!(zero_clamped.cloudflared_metrics_url, None);
        assert_eq!(zero_clamped.alert_email_to, None);
        assert_eq!(zero_clamped.alert_5xx_threshold, 5);
        assert_eq!(zero_clamped.alert_429_threshold, 50);
        assert_eq!(zero_clamped.alert_cooldown_secs, 900);

        assert!(parse_http_endpoint_url("http://169.254.169.254/latest/meta-data").is_none());
        assert!(parse_http_endpoint_url("http://metadata.google.internal/computeMetadata/v1").is_none());
        assert!(parse_http_endpoint_url("http://[fe80::1]:20241/metrics").is_none());
        assert!(parse_http_endpoint_url("http://127.0.0.1:20241/metrics").is_some());
        assert!(parse_alert_email("a@b.jp,c@d.jp").is_none());
        assert!(parse_alert_email("@invalid.jp").is_none());
        assert!(parse_alert_email("ops@localhost").is_none());
        assert_eq!(format_bind_addr("::1", 3001), "[::1]:3001");
        assert_eq!(format_bind_addr("127.0.0.1", 3001), "127.0.0.1:3001");

        for (k, val) in saved {
            match val {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}
