use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::Config;
use crate::crypto::now_iso8601;
use crate::db::Db;
use crate::http_client::http_get_with_timeout_allow_plain_http;
use crate::rate_limit::RateLimiter;

const MINUTE_SLOTS: usize = 60;
const LATENCY_SAMPLES_CAP: usize = 512;
const TOP_PATHS_CAP: usize = 200;
const TOP_PATHS_RETURN: usize = 15;
const RECENT_ERRORS_CAP: usize = 30;
const RECENT_ALERTS_CAP: usize = 20;
const CLOUDFLARED_SCRAPE_TIMEOUT: Duration = Duration::from_secs(2);
const CLOUDFLARED_MAX_METRICS_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitBucketKind {
    Public,
    Auth,
    NotFound,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct WindowTotals {
    pub requests: u64,
    pub s2xx: u64,
    pub s3xx: u64,
    pub s4xx: u64,
    pub s404: u64,
    pub s429: u64,
    pub s5xx: u64,
    pub rl_public_429: u64,
    pub rl_auth_429: u64,
    pub rl_not_found_429: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct MinuteBucket {
    epoch_min: u64,
    totals: WindowTotals,
}

#[derive(Debug, Clone, Serialize)]
pub struct LifetimeStats {
    pub total_requests: u64,
    pub s2xx: u64,
    pub s3xx: u64,
    pub s4xx: u64,
    pub s404: u64,
    pub s429: u64,
    pub s5xx: u64,
    pub my_number_blocks: u64,
    pub rl_public_429: u64,
    pub rl_auth_429: u64,
    pub rl_not_found_429: u64,
    pub server_busy_503: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MinutePoint {
    pub minute_utc: String,
    pub epoch_min: u64,
    pub requests: u64,
    pub s4xx: u64,
    pub s429: u64,
    pub s5xx: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LatencyStats {
    pub sample_count: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub avg_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Default)]
struct PathAccum {
    requests: u64,
    s4xx: u64,
    s5xx: u64,
    total_ms: f64,
    max_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PathStatsView {
    pub path: String,
    pub requests: u64,
    pub s4xx: u64,
    pub s5xx: u64,
    pub avg_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecentError {
    pub ts: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub duration_ms: f64,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlertEvent {
    pub ts: String,
    pub kind: String,
    pub sent: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LimiterSnapshot {
    pub active_buckets: usize,
    pub max_entries: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RateLimitersSnapshot {
    pub public: LimiterSnapshot,
    pub auth: LimiterSnapshot,
    pub not_found: LimiterSnapshot,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessResources {
    pub rss_bytes: Option<u64>,
    pub cgroup_memory_limit_bytes: Option<u64>,
    pub threads: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbStats {
    pub db_bytes: u64,
    pub wal_bytes: u64,
    pub guides: i64,
    pub users: i64,
    pub active_sessions: i64,
    pub proposals: i64,
    pub info_requests: i64,
    pub active_password_resets: i64,
    pub vault_items: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CloudflaredMetrics {
    pub ha_connections: Option<u64>,
    pub total_requests: Option<u64>,
    pub request_errors: Option<u64>,
    pub concurrent_requests: Option<u64>,
    pub quic_rtt_avg_ms: Option<f64>,
    pub quic_rtt_max_ms: Option<f64>,
    pub quic_lost_packets: Option<u64>,
    pub rss_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CloudflaredSnapshot {
    pub configured: bool,
    pub reachable: bool,
    pub error: Option<String>,
    pub metrics: Option<CloudflaredMetrics>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlertsConfigSnapshot {
    pub email_enabled: bool,
    pub alert_email_to: Option<String>,
    pub threshold_5xx_5m: u64,
    pub threshold_429_5m: u64,
    pub cooldown_secs: u64,
    pub consecutive_tunnel_failures: u32,
    pub recent_alerts: Vec<AlertEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetrySnapshot {
    pub checked_at: String,
    pub started_at: String,
    pub uptime_secs: u64,
    pub status: String,
    pub lifetime: LifetimeStats,
    pub window_5m: WindowTotals,
    pub window_60m: WindowTotals,
    pub minute_history: Vec<MinutePoint>,
    pub latency: LatencyStats,
    pub top_paths: Vec<PathStatsView>,
    pub recent_errors: Vec<RecentError>,
    pub rate_limiters: RateLimitersSnapshot,
    pub process: ProcessResources,
    pub db: DbStats,
    pub cloudflared: CloudflaredSnapshot,
    pub alerts: AlertsConfigSnapshot,
}

struct TelemetryInner {
    total_requests: u64,
    s2xx: u64,
    s3xx: u64,
    s4xx: u64,
    s404: u64,
    s429: u64,
    s5xx: u64,
    my_number_blocks: u64,
    rl_public_429: u64,
    rl_auth_429: u64,
    rl_not_found_429: u64,
    server_busy_503: u64,
    minutes: [MinuteBucket; MINUTE_SLOTS],
    latencies: [f64; LATENCY_SAMPLES_CAP],
    lat_pos: usize,
    lat_len: usize,
    paths: HashMap<String, PathAccum>,
    recent_errors: VecDeque<RecentError>,
    last_alert_epoch_s: HashMap<String, u64>,
    consecutive_tunnel_failures: u32,
    recent_alerts: VecDeque<AlertEvent>,
}

impl TelemetryInner {
    fn new() -> Self {
        Self {
            total_requests: 0,
            s2xx: 0,
            s3xx: 0,
            s4xx: 0,
            s404: 0,
            s429: 0,
            s5xx: 0,
            my_number_blocks: 0,
            rl_public_429: 0,
            rl_auth_429: 0,
            rl_not_found_429: 0,
            server_busy_503: 0,
            minutes: [MinuteBucket {
                epoch_min: 0,
                totals: WindowTotals::default(),
            }; MINUTE_SLOTS],
            latencies: [0.0; LATENCY_SAMPLES_CAP],
            lat_pos: 0,
            lat_len: 0,
            paths: HashMap::new(),
            recent_errors: VecDeque::with_capacity(RECENT_ERRORS_CAP),
            last_alert_epoch_s: HashMap::new(),
            consecutive_tunnel_failures: 0,
            recent_alerts: VecDeque::with_capacity(RECENT_ALERTS_CAP),
        }
    }

    fn window_totals(&self, cur_epoch_min: u64, window_mins: u64) -> WindowTotals {
        let mut out = WindowTotals::default();
        if window_mins == 0 || cur_epoch_min == 0 {
            return out;
        }
        for slot in &self.minutes {
            if slot.epoch_min > 0
                && cur_epoch_min >= slot.epoch_min
                && (cur_epoch_min - slot.epoch_min) < window_mins
            {
                out.requests += slot.totals.requests;
                out.s2xx += slot.totals.s2xx;
                out.s3xx += slot.totals.s3xx;
                out.s4xx += slot.totals.s4xx;
                out.s404 += slot.totals.s404;
                out.s429 += slot.totals.s429;
                out.s5xx += slot.totals.s5xx;
                out.rl_public_429 += slot.totals.rl_public_429;
                out.rl_auth_429 += slot.totals.rl_auth_429;
                out.rl_not_found_429 += slot.totals.rl_not_found_429;
            }
        }
        out
    }

    fn latency_stats(&self) -> LatencyStats {
        if self.lat_len == 0 {
            return LatencyStats {
                sample_count: 0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                avg_ms: 0.0,
                max_ms: 0.0,
            };
        }
        let mut samples: Vec<f64> = self.latencies[..self.lat_len]
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .collect();
        if samples.is_empty() {
            return LatencyStats {
                sample_count: 0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                avg_ms: 0.0,
                max_ms: 0.0,
            };
        }
        samples.sort_by(f64::total_cmp);
        let n = samples.len();
        let sum: f64 = samples.iter().sum();
        let pick = |pct: f64| -> f64 {
            let idx = (((n - 1) as f64) * pct).round() as usize;
            round2(samples[idx.min(n - 1)])
        };
        LatencyStats {
            sample_count: n,
            p50_ms: pick(0.50),
            p95_ms: pick(0.95),
            p99_ms: pick(0.99),
            avg_ms: round2(sum / (n as f64)),
            max_ms: round2(samples[n - 1]),
        }
    }
}

pub struct TelemetryCollector {
    started_at: Instant,
    started_at_iso: String,
    inner: Mutex<TelemetryInner>,
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryCollector {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            started_at_iso: now_iso8601(),
            inner: Mutex::new(TelemetryInner::new()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_request(
        &self,
        method: &str,
        path: &str,
        status: u16,
        duration_ms: f64,
        error_code: Option<&str>,
        unmatched: bool,
        rl_bucket: Option<RateLimitBucketKind>,
    ) {
        let now_secs = current_epoch_secs();
        let epoch_min = (now_secs / 60).max(1);
        self.record_request_at(
            epoch_min,
            now_iso8601(),
            method,
            path,
            status,
            duration_ms,
            error_code,
            unmatched,
            rl_bucket,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn record_request_at(
        &self,
        epoch_min: u64,
        ts_iso: String,
        method: &str,
        path: &str,
        status: u16,
        duration_ms: f64,
        error_code: Option<&str>,
        unmatched: bool,
        rl_bucket: Option<RateLimitBucketKind>,
    ) {
        let safe_path = normalize_safe_path(path, status, error_code, unmatched);
        let safe_dur = if duration_ms.is_finite() && duration_ms >= 0.0 {
            duration_ms
        } else {
            0.0
        };

        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.total_requests += 1;

        let idx = (epoch_min % (MINUTE_SLOTS as u64)) as usize;
        if g.minutes[idx].epoch_min != epoch_min {
            g.minutes[idx] = MinuteBucket {
                epoch_min,
                totals: WindowTotals::default(),
            };
        }
        g.minutes[idx].totals.requests += 1;

        if (200..300).contains(&status) {
            g.s2xx += 1;
            g.minutes[idx].totals.s2xx += 1;
        } else if (300..400).contains(&status) {
            g.s3xx += 1;
            g.minutes[idx].totals.s3xx += 1;
        } else if (400..500).contains(&status) {
            g.s4xx += 1;
            g.minutes[idx].totals.s4xx += 1;
            if status == 404 {
                g.s404 += 1;
                g.minutes[idx].totals.s404 += 1;
            }
            if status == 429 {
                g.s429 += 1;
                g.minutes[idx].totals.s429 += 1;
                match rl_bucket {
                    Some(RateLimitBucketKind::Public) => {
                        g.rl_public_429 += 1;
                        g.minutes[idx].totals.rl_public_429 += 1;
                    }
                    Some(RateLimitBucketKind::Auth) => {
                        g.rl_auth_429 += 1;
                        g.minutes[idx].totals.rl_auth_429 += 1;
                    }
                    Some(RateLimitBucketKind::NotFound) => {
                        g.rl_not_found_429 += 1;
                        g.minutes[idx].totals.rl_not_found_429 += 1;
                    }
                    None => {}
                }
            }
        } else if status >= 500 {
            g.s5xx += 1;
            g.minutes[idx].totals.s5xx += 1;
        }

        if error_code == Some("MY_NUMBER_PROHIBITED") || safe_path == "[REDACTED_MY_NUMBER_POLICY]"
        {
            g.my_number_blocks += 1;
        }

        let lat_slot = g.lat_pos;
        g.latencies[lat_slot] = safe_dur;
        g.lat_pos = (g.lat_pos + 1) % LATENCY_SAMPLES_CAP;
        if g.lat_len < LATENCY_SAMPLES_CAP {
            g.lat_len += 1;
        }

        let bucket_key = if g.paths.contains_key(&safe_path) || g.paths.len() < TOP_PATHS_CAP {
            safe_path.clone()
        } else {
            "<other>".to_string()
        };
        let p_acc = g.paths.entry(bucket_key).or_default();
        p_acc.requests += 1;
        if (400..500).contains(&status) {
            p_acc.s4xx += 1;
        } else if status >= 500 {
            p_acc.s5xx += 1;
        }
        p_acc.total_ms += safe_dur;
        if safe_dur > p_acc.max_ms {
            p_acc.max_ms = safe_dur;
        }

        if status >= 400 {
            if g.recent_errors.len() >= RECENT_ERRORS_CAP {
                g.recent_errors.pop_front();
            }
            g.recent_errors.push_back(RecentError {
                ts: ts_iso,
                method: method.chars().take(12).collect(),
                path: safe_path,
                status,
                duration_ms: round2(safe_dur),
                error_code: error_code.map(|s| s.chars().take(64).collect()),
            });
        }
    }

    pub fn record_server_busy_503(&self) {
        let now_secs = current_epoch_secs();
        let epoch_min = (now_secs / 60).max(1);
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.server_busy_503 += 1;
        g.total_requests += 1;
        g.s5xx += 1;
        let idx = (epoch_min % (MINUTE_SLOTS as u64)) as usize;
        if g.minutes[idx].epoch_min != epoch_min {
            g.minutes[idx] = MinuteBucket {
                epoch_min,
                totals: WindowTotals::default(),
            };
        }
        g.minutes[idx].totals.requests += 1;
        g.minutes[idx].totals.s5xx += 1;
    }

    pub fn window_5m_totals(&self) -> WindowTotals {
        let cur_epoch_min = (current_epoch_secs() / 60).max(1);
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.window_totals(cur_epoch_min, 5)
    }

    pub fn update_tunnel_health(&self, healthy: bool) -> u32 {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if healthy {
            g.consecutive_tunnel_failures = 0;
        } else {
            g.consecutive_tunnel_failures = g.consecutive_tunnel_failures.saturating_add(1);
        }
        g.consecutive_tunnel_failures
    }

    pub fn should_fire_alert(&self, kind: &str, now_epoch_s: u64, cooldown_secs: u64) -> bool {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match g.last_alert_epoch_s.get(kind) {
            Some(prev) => now_epoch_s.saturating_sub(*prev) >= cooldown_secs,
            None => true,
        }
    }

    pub fn record_alert_result(
        &self,
        kind: &str,
        now_epoch_s: u64,
        cooldown_secs: u64,
        ts_iso: String,
        sent: bool,
        detail: String,
    ) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let stamped_epoch = if sent {
            now_epoch_s
        } else {
            let retry_after = cooldown_secs.min(60);
            now_epoch_s.saturating_sub(cooldown_secs.saturating_sub(retry_after))
        };
        g.last_alert_epoch_s.insert(kind.to_string(), stamped_epoch);
        if g.recent_alerts.len() >= RECENT_ALERTS_CAP {
            g.recent_alerts.pop_front();
        }
        g.recent_alerts.push_back(AlertEvent {
            ts: ts_iso,
            kind: kind.to_string(),
            sent,
            detail,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn snapshot(
        &self,
        config: &Config,
        db: &Db,
        public_limiter: &RateLimiter,
        auth_limiter: &RateLimiter,
        not_found_limiter: &RateLimiter,
        scrape_tunnel: bool,
    ) -> TelemetrySnapshot {
        let now_secs = current_epoch_secs();
        let cur_epoch_min = (now_secs / 60).max(1);

        let cloudflared = if scrape_tunnel {
            match config.cloudflared_metrics_url.as_deref() {
                Some(url) => scrape_cloudflared_metrics(url),
                None => CloudflaredSnapshot {
                    configured: false,
                    reachable: false,
                    error: None,
                    metrics: None,
                },
            }
        } else {
            CloudflaredSnapshot {
                configured: config.cloudflared_metrics_url.is_some(),
                reachable: false,
                error: None,
                metrics: None,
            }
        };

        let db_stats = read_db_stats(db, &config.db_path());
        let process = read_process_resources();
        let (pub_active, pub_cap) = public_limiter.active_bucket_stats();
        let (auth_active, auth_cap) = auth_limiter.active_bucket_stats();
        let (nf_active, nf_cap) = not_found_limiter.active_bucket_stats();

        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let lifetime = LifetimeStats {
            total_requests: g.total_requests,
            s2xx: g.s2xx,
            s3xx: g.s3xx,
            s4xx: g.s4xx,
            s404: g.s404,
            s429: g.s429,
            s5xx: g.s5xx,
            my_number_blocks: g.my_number_blocks,
            rl_public_429: g.rl_public_429,
            rl_auth_429: g.rl_auth_429,
            rl_not_found_429: g.rl_not_found_429,
            server_busy_503: g.server_busy_503,
        };
        let window_5m = g.window_totals(cur_epoch_min, 5);
        let window_60m = g.window_totals(cur_epoch_min, 60);

        let mut minute_history = Vec::with_capacity(15);
        for offset in (0u64..15).rev() {
            let m = cur_epoch_min.saturating_sub(offset);
            let idx = (m % (MINUTE_SLOTS as u64)) as usize;
            let slot = g.minutes[idx];
            let (requests, s4xx, s429, s5xx) = if m > 0 && slot.epoch_min == m {
                (
                    slot.totals.requests,
                    slot.totals.s4xx,
                    slot.totals.s429,
                    slot.totals.s5xx,
                )
            } else {
                (0, 0, 0, 0)
            };
            minute_history.push(MinutePoint {
                minute_utc: format_minute_utc(m),
                epoch_min: m,
                requests,
                s4xx,
                s429,
                s5xx,
            });
        }

        let latency = g.latency_stats();
        let mut top_paths: Vec<PathStatsView> = g
            .paths
            .iter()
            .map(|(p, acc)| PathStatsView {
                path: p.clone(),
                requests: acc.requests,
                s4xx: acc.s4xx,
                s5xx: acc.s5xx,
                avg_ms: if acc.requests > 0 {
                    round2(acc.total_ms / (acc.requests as f64))
                } else {
                    0.0
                },
                max_ms: round2(acc.max_ms),
            })
            .collect();
        top_paths.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.path.cmp(&b.path)));
        top_paths.truncate(TOP_PATHS_RETURN);

        let recent_errors: Vec<RecentError> = g.recent_errors.iter().rev().cloned().collect();
        let recent_alerts: Vec<AlertEvent> = g.recent_alerts.iter().rev().cloned().collect();
        let consecutive_tunnel_failures = g.consecutive_tunnel_failures;
        drop(g);

        let tunnel_degraded = cloudflared.configured
            && scrape_tunnel
            && (!cloudflared.reachable
                || cloudflared
                    .metrics
                    .as_ref()
                    .and_then(|m| m.ha_connections)
                    .is_none_or(|n| n == 0));
        let status = if tunnel_degraded || window_5m.s5xx >= config.alert_5xx_threshold {
            "degraded".to_string()
        } else {
            "healthy".to_string()
        };

        TelemetrySnapshot {
            checked_at: now_iso8601(),
            started_at: self.started_at_iso.clone(),
            uptime_secs: self.started_at.elapsed().as_secs(),
            status,
            lifetime,
            window_5m,
            window_60m,
            minute_history,
            latency,
            top_paths,
            recent_errors,
            rate_limiters: RateLimitersSnapshot {
                public: LimiterSnapshot {
                    active_buckets: pub_active,
                    max_entries: pub_cap,
                },
                auth: LimiterSnapshot {
                    active_buckets: auth_active,
                    max_entries: auth_cap,
                },
                not_found: LimiterSnapshot {
                    active_buckets: nf_active,
                    max_entries: nf_cap,
                },
            },
            process,
            db: db_stats,
            cloudflared,
            alerts: AlertsConfigSnapshot {
                email_enabled: config.email_enabled() && config.alert_email_to.is_some(),
                alert_email_to: config.alert_email_to.clone(),
                threshold_5xx_5m: config.alert_5xx_threshold,
                threshold_429_5m: config.alert_429_threshold,
                cooldown_secs: config.alert_cooldown_secs,
                consecutive_tunnel_failures,
                recent_alerts,
            },
        }
    }
}

pub fn normalize_safe_path(
    path: &str,
    status: u16,
    error_code: Option<&str>,
    unmatched: bool,
) -> String {
    if error_code == Some("MY_NUMBER_PROHIBITED")
        || crate::my_number_guard::assert_no_my_number(path, &[], None, None).is_err()
    {
        return "[REDACTED_MY_NUMBER_POLICY]".to_string();
    }
    if status == 404 || unmatched {
        return "/<not-found>".to_string();
    }
    let no_query = path.split('?').next().unwrap_or("");
    let trimmed = if no_query.len() > 1 {
        no_query.trim_end_matches('/')
    } else {
        no_query
    };
    let collapsed = if trimmed.is_empty() {
        "/"
    } else if matches!(
        trimmed,
        "/areas/compare" | "/api/v1/areas/compare" | "/api/v1/guides/stats"
    ) {
        trimmed
    } else if trimmed.starts_with("/api/v1/vault/items/") {
        "/api/v1/vault/items/:id"
    } else if trimmed.starts_with("/api/v1/vault/documents/") {
        "/api/v1/vault/documents/:id"
    } else if trimmed.starts_with("/api/v1/proposals/") {
        "/api/v1/proposals/:id"
    } else if trimmed.starts_with("/api/v1/requests/") {
        if trimmed.ends_with("/vote") {
            "/api/v1/requests/:id/vote"
        } else if trimmed.ends_with("/triage") {
            "/api/v1/requests/:id/triage"
        } else {
            "/api/v1/requests/:id"
        }
    } else if trimmed.starts_with("/api/v1/auth/api-keys/") {
        "/api/v1/auth/api-keys/:id"
    } else if trimmed.starts_with("/api/v1/api-keys/") {
        "/api/v1/api-keys/:id"
    } else if trimmed.starts_with("/api/v1/guides/") {
        if trimmed.ends_with("/revisions") {
            "/api/v1/guides/:slug/revisions"
        } else if trimmed.ends_with(".md") {
            "/api/v1/guides/:slug.md"
        } else {
            "/api/v1/guides/:slug"
        }
    } else if trimmed.starts_with("/api/v1/areas/") {
        if trimmed.ends_with(".md") {
            "/api/v1/areas/:slug.md"
        } else {
            "/api/v1/areas/:slug"
        }
    } else if trimmed.starts_with("/api/v1/packets/") {
        if trimmed.ends_with(".md") {
            "/api/v1/packets/:slug.md"
        } else {
            "/api/v1/packets/:slug"
        }
    } else if trimmed.starts_with("/guides/") {
        "/guides/:slug"
    } else if trimmed.starts_with("/topics/") {
        "/topics/:category"
    } else if trimmed.starts_with("/journeys/") {
        "/journeys/:slug"
    } else if trimmed.starts_with("/areas/") {
        "/areas/:slug"
    } else if trimmed.starts_with("/packets/") {
        "/packets/:slug"
    } else if trimmed.starts_with("/counter/") {
        "/counter/:slug/:idx"
    } else if trimmed.starts_with("/calendar/event/") {
        "/calendar/event/:id"
    } else if trimmed.starts_with("/requests/") && trimmed.ends_with("/vote") {
        "/requests/:id/vote"
    } else if trimmed.starts_with("/review/") {
        "/review/:id"
    } else if trimmed.starts_with("/reset-password") {
        "/reset-password"
    } else {
        trimmed
    };
    collapsed.chars().take(128).collect()
}

pub fn read_process_resources() -> ProcessResources {
    let mut rss_bytes = None;
    let mut threads = None;
    if let Ok(status_text) = fs::read_to_string("/proc/self/status") {
        for line in status_text.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kib) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    rss_bytes = Some(kib.saturating_mul(1024));
                }
            } else if let Some(rest) = line.strip_prefix("Threads:") {
                if let Some(n) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    threads = Some(n);
                }
            }
        }
    }

    let cgroup_memory_limit_bytes = fs::read_to_string("/sys/fs/cgroup/memory.max")
        .or_else(|_| fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|n| *n > 0 && *n <= 1_000_000_000_000_000);

    ProcessResources {
        rss_bytes,
        cgroup_memory_limit_bytes,
        threads,
    }
}

pub fn read_db_stats(db: &Db, db_path: &Path) -> DbStats {
    let db_bytes = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let mut wal_os: OsString = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_bytes = fs::metadata(Path::new(&wal_os)).map(|m| m.len()).unwrap_or(0);

    let now = now_iso8601();
    let conn = db.lock();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) };
    let count_with_now = |sql: &str| -> i64 {
        conn.query_row(sql, rusqlite::params![now], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
    };

    DbStats {
        db_bytes,
        wal_bytes,
        guides: count("SELECT COUNT(*) FROM guides"),
        users: count(
            "SELECT COUNT(*) FROM users WHERE lower(email) NOT IN ('community-guest@japanhandbook.local', 'community-guest@japanpass.local')",
        ),
        active_sessions: count_with_now(
            "SELECT COUNT(*) FROM sessions WHERE revoked_at IS NULL AND expires_at > ?1",
        ),
        proposals: count("SELECT COUNT(*) FROM change_proposals"),
        info_requests: count("SELECT COUNT(*) FROM info_requests"),
        active_password_resets: count_with_now(
            "SELECT COUNT(*) FROM password_reset_tokens WHERE used_at IS NULL AND expires_at > ?1",
        ),
        vault_items: count("SELECT COUNT(*) FROM vault_items"),
    }
}

pub fn scrape_cloudflared_metrics(url: &str) -> CloudflaredSnapshot {
    match http_get_with_timeout_allow_plain_http(
        url,
        CLOUDFLARED_SCRAPE_TIMEOUT,
        CLOUDFLARED_MAX_METRICS_BYTES,
    ) {
        Ok(resp) if (200..300).contains(&resp.status) => {
            let text = String::from_utf8_lossy(&resp.body);
            let metrics = parse_cloudflared_prometheus(&text);
            CloudflaredSnapshot {
                configured: true,
                reachable: true,
                error: None,
                metrics: Some(metrics),
            }
        }
        Ok(resp) => CloudflaredSnapshot {
            configured: true,
            reachable: false,
            error: Some(format!("HTTP {}", resp.status)),
            metrics: None,
        },
        Err(err) => CloudflaredSnapshot {
            configured: true,
            reachable: false,
            error: Some(err.chars().take(180).collect()),
            metrics: None,
        },
    }
}

fn parse_prom_sample(line: &str) -> Option<(&str, f64)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (name, rest) = if let Some(brace_open) = trimmed.find('{') {
        let name = trimmed[..brace_open].trim();
        let bytes = trimmed.as_bytes();
        let mut i = brace_open + 1;
        let mut in_quotes = false;
        let mut escaped = false;
        let mut brace_close = None;
        while i < bytes.len() {
            let b = bytes[i];
            if in_quotes {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_quotes = false;
                }
            } else if b == b'"' {
                in_quotes = true;
            } else if b == b'}' {
                brace_close = Some(i);
                break;
            }
            i += 1;
        }
        let close_idx = brace_close?;
        (name, trimmed[close_idx + 1..].trim())
    } else {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let name = parts.next()?.trim();
        let rest = parts.next()?.trim();
        (name, rest)
    };
    if name.is_empty() {
        return None;
    }
    let val_tok = rest.split_whitespace().next()?;
    let val = val_tok.parse::<f64>().ok()?;
    if !val.is_finite() {
        return None;
    }
    Some((name, val))
}

pub fn parse_cloudflared_prometheus(body: &str) -> CloudflaredMetrics {
    let mut out = CloudflaredMetrics::default();
    let mut total_reqs_sum = 0.0f64;
    let mut seen_total_reqs = false;
    let mut req_errs_sum = 0.0f64;
    let mut seen_req_errs = false;
    let mut lost_sum = 0.0f64;
    let mut seen_lost = false;
    let mut rtt_sum = 0.0f64;
    let mut rtt_count = 0u64;
    let mut rtt_max = 0.0f64;

    for line in body.lines() {
        let Some((name, val)) = parse_prom_sample(line) else {
            continue;
        };
        match name {
            "cloudflared_tunnel_ha_connections" => {
                if val >= 0.0 {
                    out.ha_connections = Some(val.round() as u64);
                }
            }
            "cloudflared_tunnel_total_requests" => {
                if val >= 0.0 {
                    total_reqs_sum += val;
                    seen_total_reqs = true;
                }
            }
            "cloudflared_tunnel_request_errors" => {
                if val >= 0.0 {
                    req_errs_sum += val;
                    seen_req_errs = true;
                }
            }
            "cloudflared_tunnel_concurrent_requests_per_tunnel" => {
                if val >= 0.0 {
                    out.concurrent_requests = Some(val.round() as u64);
                }
            }
            "quic_client_smoothed_rtt" => {
                if val >= 0.0 {
                    rtt_sum += val;
                    rtt_count += 1;
                    if val > rtt_max {
                        rtt_max = val;
                    }
                }
            }
            "quic_client_lost_packets" => {
                if val >= 0.0 {
                    lost_sum += val;
                    seen_lost = true;
                }
            }
            "process_resident_memory_bytes" if val >= 0.0 => {
                out.rss_bytes = Some(val.round() as u64);
            }
            _ => {}
        }
    }

    if seen_total_reqs {
        out.total_requests = Some(total_reqs_sum.round() as u64);
    }
    if seen_req_errs {
        out.request_errors = Some(req_errs_sum.round() as u64);
    }
    if seen_lost {
        out.quic_lost_packets = Some(lost_sum.round() as u64);
    }
    if rtt_count > 0 {
        out.quic_rtt_avg_ms = Some(round2(rtt_sum / (rtt_count as f64)));
        out.quic_rtt_max_ms = Some(round2(rtt_max));
    }

    out
}

pub fn render_prometheus(snap: &TelemetrySnapshot) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(2048);

    let up_val = if snap.status == "healthy" { 1 } else { 0 };
    let _ = writeln!(s, "# HELP japanhandbook_up Origin health status (1=healthy, 0=degraded)");
    let _ = writeln!(s, "# TYPE japanhandbook_up gauge");
    let _ = writeln!(s, "japanhandbook_up {up_val}");

    let _ = writeln!(s, "# HELP japanhandbook_uptime_seconds Process uptime in seconds");
    let _ = writeln!(s, "# TYPE japanhandbook_uptime_seconds gauge");
    let _ = writeln!(s, "japanhandbook_uptime_seconds {}", snap.uptime_secs);

    let _ = writeln!(s, "# HELP japanhandbook_http_requests_total Total HTTP requests handled");
    let _ = writeln!(s, "# TYPE japanhandbook_http_requests_total counter");
    let _ = writeln!(
        s,
        "japanhandbook_http_requests_total {}",
        snap.lifetime.total_requests
    );

    let _ = writeln!(
        s,
        "# HELP japanhandbook_http_responses_total Total HTTP responses by status bucket"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_http_responses_total counter");
    for (cls, cnt) in [
        ("2xx", snap.lifetime.s2xx),
        ("3xx", snap.lifetime.s3xx),
        ("4xx", snap.lifetime.s4xx),
        ("404", snap.lifetime.s404),
        ("429", snap.lifetime.s429),
        ("5xx", snap.lifetime.s5xx),
    ] {
        let _ = writeln!(
            s,
            "japanhandbook_http_responses_total{{status=\"{cls}\"}} {cnt}"
        );
    }

    let _ = writeln!(
        s,
        "# HELP japanhandbook_rate_limit_429_total Total 429 rejections by limiter bucket"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_rate_limit_429_total counter");
    for (bucket, cnt) in [
        ("public", snap.lifetime.rl_public_429),
        ("auth", snap.lifetime.rl_auth_429),
        ("not_found", snap.lifetime.rl_not_found_429),
    ] {
        let _ = writeln!(
            s,
            "japanhandbook_rate_limit_429_total{{bucket=\"{bucket}\"}} {cnt}"
        );
    }

    let _ = writeln!(
        s,
        "# HELP japanhandbook_my_number_blocks_total Total requests rejected by My Number guard"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_my_number_blocks_total counter");
    let _ = writeln!(
        s,
        "japanhandbook_my_number_blocks_total {}",
        snap.lifetime.my_number_blocks
    );

    let _ = writeln!(
        s,
        "# HELP japanhandbook_server_busy_503_total Requests shed by bounded worker queue"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_server_busy_503_total counter");
    let _ = writeln!(
        s,
        "japanhandbook_server_busy_503_total {}",
        snap.lifetime.server_busy_503
    );

    let _ = writeln!(s, "# HELP japanhandbook_http_requests_5m Requests in rolling 5-minute window");
    let _ = writeln!(s, "# TYPE japanhandbook_http_requests_5m gauge");
    let _ = writeln!(s, "japanhandbook_http_requests_5m {}", snap.window_5m.requests);

    let _ = writeln!(s, "# HELP japanhandbook_http_5xx_5m 5xx responses in rolling 5-minute window");
    let _ = writeln!(s, "# TYPE japanhandbook_http_5xx_5m gauge");
    let _ = writeln!(s, "japanhandbook_http_5xx_5m {}", snap.window_5m.s5xx);

    let _ = writeln!(s, "# HELP japanhandbook_http_429_5m 429 responses in rolling 5-minute window");
    let _ = writeln!(s, "# TYPE japanhandbook_http_429_5m gauge");
    let _ = writeln!(s, "japanhandbook_http_429_5m {}", snap.window_5m.s429);

    let _ = writeln!(
        s,
        "# HELP japanhandbook_http_duration_ms Request duration quantiles over recent samples"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_http_duration_ms gauge");
    let _ = writeln!(
        s,
        "japanhandbook_http_duration_ms{{quantile=\"0.5\"}} {:.2}",
        snap.latency.p50_ms
    );
    let _ = writeln!(
        s,
        "japanhandbook_http_duration_ms{{quantile=\"0.95\"}} {:.2}",
        snap.latency.p95_ms
    );
    let _ = writeln!(
        s,
        "japanhandbook_http_duration_ms{{quantile=\"0.99\"}} {:.2}",
        snap.latency.p99_ms
    );

    if let Some(rss) = snap.process.rss_bytes {
        let _ = writeln!(
            s,
            "# HELP japanhandbook_process_resident_memory_bytes Process resident memory bytes"
        );
        let _ = writeln!(s, "# TYPE japanhandbook_process_resident_memory_bytes gauge");
        let _ = writeln!(s, "japanhandbook_process_resident_memory_bytes {rss}");
    }

    let _ = writeln!(
        s,
        "# HELP japanhandbook_db_size_bytes SQLite main + WAL file size in bytes"
    );
    let _ = writeln!(s, "# TYPE japanhandbook_db_size_bytes gauge");
    let _ = writeln!(
        s,
        "japanhandbook_db_size_bytes {}",
        snap.db.db_bytes.saturating_add(snap.db.wal_bytes)
    );

    let cf_up = if snap.cloudflared.reachable { 1 } else { 0 };
    let _ = writeln!(s, "# HELP japanhandbook_cloudflared_up Tunnel metrics reachability");
    let _ = writeln!(s, "# TYPE japanhandbook_cloudflared_up gauge");
    let _ = writeln!(s, "japanhandbook_cloudflared_up {cf_up}");

    if let Some(m) = &snap.cloudflared.metrics {
        if let Some(ha) = m.ha_connections {
            let _ = writeln!(
                s,
                "# HELP japanhandbook_cloudflared_ha_connections Active cloudflared HA connections"
            );
            let _ = writeln!(s, "# TYPE japanhandbook_cloudflared_ha_connections gauge");
            let _ = writeln!(s, "japanhandbook_cloudflared_ha_connections {ha}");
        }
        if let Some(rtt) = m.quic_rtt_avg_ms {
            let _ = writeln!(
                s,
                "# HELP japanhandbook_cloudflared_quic_rtt_ms Average cloudflared QUIC RTT in ms"
            );
            let _ = writeln!(s, "# TYPE japanhandbook_cloudflared_quic_rtt_ms gauge");
            let _ = writeln!(s, "japanhandbook_cloudflared_quic_rtt_ms {rtt:.2}");
        }
    }

    s
}

pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn format_minute_utc(epoch_min: u64) -> String {
    let mins_in_day = epoch_min % 1440;
    let hh = mins_in_day / 60;
    let mm = mins_in_day % 60;
    format!("{hh:02}:{mm:02}")
}

fn round2(v: f64) -> f64 {
    let scaled = v * 100.0;
    if v.is_finite() && scaled.is_finite() {
        scaled.round() / 100.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_safe_path_redacts_404_my_number_and_ids() {
        assert_eq!(
            normalize_safe_path("/api/v1/vault/items/123456789012", 422, Some("MY_NUMBER_PROHIBITED"), false),
            "[REDACTED_MY_NUMBER_POLICY]"
        );
        assert_eq!(
            normalize_safe_path("/api/v1/guides/123456789012", 429, Some("RATE_LIMIT_EXCEEDED"), false),
            "[REDACTED_MY_NUMBER_POLICY]"
        );
        assert_eq!(
            normalize_safe_path("/guides/1234-5678-9012", 400, Some("BAD_REQUEST"), false),
            "[REDACTED_MY_NUMBER_POLICY]"
        );
        assert_eq!(
            normalize_safe_path("/random-scanner.php", 404, None, true),
            "/<not-found>"
        );
        assert_eq!(
            normalize_safe_path("/random-scanner", 429, Some("RATE_LIMITED"), true),
            "/<not-found>"
        );
        assert_eq!(
            normalize_safe_path("/api/v1/vault/items/abc-123?secret=1", 200, None, false),
            "/api/v1/vault/items/:id"
        );
        assert_eq!(
            normalize_safe_path("/api/v1/vault/documents/doc-99/blob", 200, None, false),
            "/api/v1/vault/documents/:id"
        );
        assert_eq!(
            normalize_safe_path("/guides/visa-renewal", 200, None, false),
            "/guides/:slug"
        );
        assert_eq!(
            normalize_safe_path("/api/v1/guides/visa-renewal/revisions", 200, None, false),
            "/api/v1/guides/:slug/revisions"
        );
        assert_eq!(
            normalize_safe_path("/areas/compare", 200, None, false),
            "/areas/compare"
        );
        assert_eq!(
            normalize_safe_path("/areas/shibuya-tokyo", 200, None, false),
            "/areas/:slug"
        );
        assert_eq!(
            normalize_safe_path("/reset-password?token=abc", 200, None, false),
            "/reset-password"
        );
        assert_eq!(
            normalize_safe_path("/guides/?q=visa&lang=ja", 200, None, false),
            "/guides"
        );
        assert_eq!(round2(1e307), 0.0);
        assert_eq!(round2(f64::NAN), 0.0);
    }

    #[test]
    fn minute_ring_buffer_latency_and_top_paths_cap_behave_accurately() {
        let collector = TelemetryCollector::new();
        let base_min = 29_960_000u64;

        collector.record_request_at(
            base_min - 10,
            "2026-12-17T00:00:00Z".into(),
            "GET",
            "/old-60m",
            200,
            10.0,
            None,
            false,
            None,
        );
        collector.record_request_at(
            base_min - 2,
            "2026-12-17T00:08:00Z".into(),
            "GET",
            "/guides",
            200,
            20.0,
            None,
            false,
            None,
        );
        collector.record_request_at(
            base_min,
            "2026-12-17T00:10:00Z".into(),
            "POST",
            "/api/v1/auth/login",
            429,
            100.0,
            Some("RATE_LIMITED"),
            false,
            Some(RateLimitBucketKind::Auth),
        );
        collector.record_request_at(
            base_min,
            "2026-12-17T00:10:01Z".into(),
            "GET",
            "/api/v1/tools/take-home",
            500,
            50.0,
            Some("INTERNAL"),
            false,
            None,
        );
        {
            let g = collector.inner.lock().unwrap();
            let w60_before = g.window_totals(base_min, 60);
            assert_eq!(w60_before.requests, 4);
            assert_eq!(w60_before.rl_auth_429, 1);
            assert_eq!(w60_before.s5xx, 1);
        }

        // Old slot recycled after 60 minutes overwrites earlier data cleanly
        collector.record_request_at(
            base_min + 60,
            "2026-12-17T01:10:00Z".into(),
            "GET",
            "/guides",
            200,
            30.0,
            None,
            false,
            None,
        );

        let g = collector.inner.lock().unwrap();
        let w5 = g.window_totals(base_min + 60, 5);
        assert_eq!(w5.requests, 1);
        assert_eq!(w5.s2xx, 1);
        assert_eq!(w5.s429, 0);

        let w60_after = g.window_totals(base_min + 60, 60);
        assert_eq!(w60_after.requests, 1);
        let w60_stale = g.window_totals(base_min, 60);
        assert_eq!(w60_stale.requests, 2);
        assert_eq!(w60_stale.rl_auth_429, 0);
        assert_eq!(w60_stale.s5xx, 0);

        let lat = g.latency_stats();
        assert_eq!(lat.sample_count, 5);
        assert_eq!(lat.max_ms, 100.0);
        assert!(lat.p95_ms >= 50.0);
        drop(g);

        // Top paths cap at 200 distinct paths
        for i in 0..220 {
            collector.record_request_at(
                base_min + 60,
                "2026-12-17T01:10:00Z".into(),
                "GET",
                &format!("/path-{i}"),
                200,
                5.0,
                None,
                false,
                None,
            );
        }
        let g2 = collector.inner.lock().unwrap();
        assert!(g2.paths.contains_key("<other>"));
        assert!(g2.paths.len() <= TOP_PATHS_CAP + 1);
    }

    #[test]
    fn parse_cloudflared_prometheus_extracts_tunnel_and_quic_metrics() {
        let sample = r#"
# HELP cloudflared_tunnel_ha_connections Count of active HA connections
# TYPE cloudflared_tunnel_ha_connections gauge
cloudflared_tunnel_ha_connections 4
cloudflared_tunnel_total_requests{tunnel_id="abc"} 1520
cloudflared_tunnel_request_errors{tunnel_id="abc"} 3
cloudflared_tunnel_concurrent_requests_per_tunnel 2
quic_client_smoothed_rtt{conn_index="0"} 12.4
quic_client_smoothed_rtt{conn_index="1"} 16.6
quic_client_lost_packets{conn_index="0"} 1
quic_client_lost_packets{conn_index="1"} 4
process_resident_memory_bytes 4.194304e+07
"#;
        let m = parse_cloudflared_prometheus(sample);
        assert_eq!(m.ha_connections, Some(4));
        assert_eq!(m.total_requests, Some(1520));
        assert_eq!(m.request_errors, Some(3));
        assert_eq!(m.concurrent_requests, Some(2));
        assert_eq!(m.quic_rtt_avg_ms, Some(14.5));
        assert_eq!(m.quic_rtt_max_ms, Some(16.6));
        assert_eq!(m.quic_lost_packets, Some(5));
        assert_eq!(m.rss_bytes, Some(41_943_040));
    }

    #[test]
    fn alert_cooldown_enforces_minimum_interval() {
        let collector = TelemetryCollector::new();
        assert!(collector.should_fire_alert("5xx_spike", 1000, 900));
        collector.record_alert_result(
            "5xx_spike",
            1000,
            900,
            "2026-12-17T00:00:00Z".into(),
            true,
            "5 errors".into(),
        );
        assert!(!collector.should_fire_alert("5xx_spike", 1500, 900));
        assert!(collector.should_fire_alert("5xx_spike", 1900, 900));
        assert!(collector.should_fire_alert("tunnel_down", 1500, 900));

        // Delivery failure should only suppress retries for min(cooldown, 60)s
        collector.record_alert_result(
            "tunnel_down",
            2000,
            900,
            "2026-12-17T00:15:00Z".into(),
            false,
            "Resend 503".into(),
        );
        assert!(!collector.should_fire_alert("tunnel_down", 2030, 900));
        assert!(collector.should_fire_alert("tunnel_down", 2060, 900));
    }
}
