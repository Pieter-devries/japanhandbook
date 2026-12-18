use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::areas;
use crate::config::Config;
use crate::crypto::{constant_time_eq, now_iso8601, sha256_hex, uuid_v4};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::logger::Logger;
use crate::models::AuthContext;
use crate::my_number_guard::{
    assert_form_pairs_no_my_number, assert_form_pairs_with_prose_fields, assert_no_my_number,
    assert_raw_json_no_my_number, assert_request_headers_no_my_number,
};
use crate::packets;
use crate::rate_limit::RateLimiter;
use crate::services::{
    auth, calendar, checklist, email as email_service, form_helper, furusato, guides,
    mail_decoder, medicine_checker, movein_cost, phrases, proposals, requests, salary_tax,
    scam_check, search, tools, vault,
};
use crate::telemetry::{
    current_epoch_secs, render_prometheus, scrape_cloudflared_metrics, RateLimitBucketKind,
    TelemetryCollector,
};
use crate::web_ui::{self, ViewerSession, STRICT_ZERO_JS_CSP};
use crate::web_ui_extras;
use crate::web_ui_ops;

const EMBED_TOKENS_CSS: &str = include_str!("../web/tokens.css");
const EMBED_HANDBOOK_CSS: &str = include_str!("../web/handbook.css");
const EMBED_FAVICON_SVG: &[u8] = include_bytes!("../web/favicon.svg");
const EMBED_FAVICON_ICO: &[u8] = include_bytes!("../web/favicon.ico");
const EMBED_OG_CARD_PNG: &[u8] = include_bytes!("../web/og-card.png");

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_LINE_BYTES: usize = 8 * 1024;
const HEADER_DEADLINE: Duration = Duration::from_secs(5);
const KEEP_ALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_KEEP_ALIVE_REQUESTS: usize = 64;
const BODY_DEADLINE: Duration = Duration::from_secs(15);
const LARGE_BODY_DEADLINE: Duration = Duration::from_secs(30);
const MAX_JSON_DEPTH: usize = 64;
const MAX_JSON_ELEMENTS: usize = 65_536;
const LARGE_UPLOAD_THRESHOLD: usize = 262_144;
const MAX_CONCURRENT_LARGE_UPLOADS: usize = 2;
const FORBIDDEN_JSON_KEYS: &[&str] = &["__proto__", "constructor", "prototype"];

struct CachedCss {
    mtime: Option<SystemTime>,
    bytes: Arc<Vec<u8>>,
    gzip_bytes: Arc<Vec<u8>>,
    etag: String,
    short_hash: String,
}

struct CachedLlmsTxt {
    guides_weak: std::sync::Weak<Vec<crate::models::Guide>>,
    raw: Arc<Vec<u8>>,
    gzip: Arc<Vec<u8>>,
    etag: String,
}

pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub logger: Logger,
    pub public_limiter: RateLimiter,
    pub auth_limiter: RateLimiter,
    pub not_found_limiter: RateLimiter,
    pub account_login_limiter: auth::AccountLoginLimiter,
    pub active_workers: AtomicUsize,
    large_upload_inflight: AtomicUsize,
    pub telemetry: Arc<TelemetryCollector>,
    css_cache: Mutex<HashMap<String, CachedCss>>,
    llms_cache: Mutex<Option<CachedLlmsTxt>>,
    email_tx: Mutex<Option<mpsc::SyncSender<auth::PasswordResetDispatch>>>,
    alert_wake: Arc<(Mutex<bool>, Condvar)>,
}

impl AppState {
    pub fn new(config: Config, db: Db, logger: Logger) -> Self {
        let public_limiter = RateLimiter::new(
            config.rate_limit_window_ms,
            config.rate_limit_max,
            config.trust_proxy,
        )
        .with_trust_cf_connecting_ip(config.trust_cf_connecting_ip)
        .with_trusted_proxy_cidrs(&config.trusted_proxy_cidrs);
        let auth_limiter = RateLimiter::new(
            config.rate_limit_window_ms,
            config.auth_rate_limit_max,
            config.trust_proxy,
        )
        .with_trust_cf_connecting_ip(config.trust_cf_connecting_ip)
        .with_trusted_proxy_cidrs(&config.trusted_proxy_cidrs);
        let not_found_limiter = RateLimiter::new(
            config.rate_limit_window_ms,
            config.not_found_rate_limit_max,
            config.trust_proxy,
        )
        .with_trust_cf_connecting_ip(config.trust_cf_connecting_ip)
        .with_trusted_proxy_cidrs(&config.trusted_proxy_cidrs);
        Self {
            config,
            db,
            logger,
            public_limiter,
            auth_limiter,
            not_found_limiter,
            account_login_limiter: auth::AccountLoginLimiter::new(),
            active_workers: AtomicUsize::new(0),
            large_upload_inflight: AtomicUsize::new(0),
            telemetry: Arc::new(TelemetryCollector::new()),
            css_cache: Mutex::new(HashMap::new()),
            llms_cache: Mutex::new(None),
            email_tx: Mutex::new(None),
            alert_wake: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    pub fn notify_alert_monitor(&self) {
        let (lock, cvar) = &*self.alert_wake;
        if let Ok(mut pending) = lock.lock() {
            *pending = true;
            cvar.notify_all();
        }
    }
}

pub struct RunningServer {
    pub addr: SocketAddr,
    pub base_url: String,
    pub ops_addr: Option<SocketAddr>,
    pub ops_base_url: Option<String>,
    pub state: Arc<AppState>,
    shutdown_flag: Arc<AtomicBool>,
    accept_handle: Option<thread::JoinHandle<()>>,
    worker_handles: Vec<thread::JoinHandle<()>>,
    email_worker: Option<thread::JoinHandle<()>>,
    ops_accept_handle: Option<thread::JoinHandle<()>>,
    ops_worker_handles: Vec<thread::JoinHandle<()>>,
    alert_monitor_handle: Option<thread::JoinHandle<()>>,
}

impl RunningServer {
    pub fn is_accept_finished(&self) -> bool {
        self.accept_handle
            .as_ref()
            .is_some_and(thread::JoinHandle::is_finished)
    }

    pub fn shutdown(&mut self) {
        if self.shutdown_flag.swap(true, Ordering::SeqCst) {
            return;
        }
        self.state.notify_alert_monitor();
        // Wake up the blocking accept loop with a loopback connection (handles 0.0.0.0 / ::)
        let wake_ip = match self.addr.ip() {
            IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
            other => other,
        };
        let wake_addr = SocketAddr::new(wake_ip, self.addr.port());
        let _ = TcpStream::connect_timeout(&wake_addr, Duration::from_millis(200));
        if let Some(ops_addr) = self.ops_addr {
            let ops_wake_ip = match ops_addr.ip() {
                IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
                other => other,
            };
            let _ = TcpStream::connect_timeout(
                &SocketAddr::new(ops_wake_ip, ops_addr.port()),
                Duration::from_millis(200),
            );
        }
        if let Some(h) = self.accept_handle.take() {
            let _ = h.join();
        }
        if let Some(h) = self.ops_accept_handle.take() {
            let _ = h.join();
        }
        for h in self.worker_handles.drain(..) {
            let _ = h.join();
        }
        for h in self.ops_worker_handles.drain(..) {
            let _ = h.join();
        }
        // Close background email queue after HTTP workers exit so all accepted jobs drain cleanly.
        if let Ok(mut slot) = self.state.email_tx.lock() {
            slot.take();
        }
        if let Some(h) = self.email_worker.take() {
            let _ = h.join();
        }
        if let Some(h) = self.alert_monitor_handle.take() {
            let _ = h.join();
        }
        self.state.logger.log_server_stopped();
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn start_server(state: Arc<AppState>) -> Result<RunningServer, String> {
    if let Some(ops_port) = state.config.ops_port {
        if ops_port != 0 && state.config.port != 0 && ops_port == state.config.port {
            return Err(format!(
                "OPS_PORT ({ops_port}) must differ from public PORT ({})",
                state.config.port
            ));
        }
    }

    let bind_addr = crate::config::format_bind_addr(&state.config.host, state.config.port);
    let listener =
        TcpListener::bind(&bind_addr).map_err(|e| format!("Failed to bind {bind_addr}: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("Failed to inspect local_addr: {e}"))?;

    let host_for_url = if addr.is_ipv6() {
        format!("[{}]", addr.ip())
    } else {
        addr.ip().to_string()
    };
    let base_url = format!("http://{host_for_url}:{}", addr.port());

    let ops_bound = if let Some(ops_port) = state.config.ops_port {
        let ops_bind_addr = crate::config::format_bind_addr(&state.config.ops_bind_host, ops_port);
        let ops_listener = TcpListener::bind(&ops_bind_addr)
            .map_err(|e| format!("Failed to bind ops listener {ops_bind_addr}: {e}"))?;
        let ops_addr = ops_listener
            .local_addr()
            .map_err(|e| format!("Failed to inspect ops local_addr: {e}"))?;
        if ops_addr.port() == addr.port() {
            return Err(format!(
                "OPS_PORT resolved to same port ({}) as public listener",
                addr.port()
            ));
        }
        let ops_host_url = if ops_addr.is_ipv6() {
            format!("[{}]", ops_addr.ip())
        } else {
            ops_addr.ip().to_string()
        };
        let ops_url = format!("http://{ops_host_url}:{}", ops_addr.port());
        Some((ops_listener, ops_addr, ops_url))
    } else {
        None
    };

    let shutdown_flag = Arc::new(AtomicBool::new(false));
    let num_workers = state.config.worker_threads.max(2);
    let queue_capacity = (num_workers * 8).max(32);
    let (tx, rx) = mpsc::sync_channel::<Option<TcpStream>>(queue_capacity);
    let rx = Arc::new(Mutex::new(rx));

    let mut worker_handles = Vec::with_capacity(num_workers);

    for _ in 0..num_workers {
        let rx_clone = Arc::clone(&rx);
        let state_clone = Arc::clone(&state);
        let handle = thread::spawn(move || loop {
            let msg = {
                let guard = rx_clone.lock().unwrap_or_else(|e| e.into_inner());
                guard.recv()
            };
            match msg {
                Ok(Some(stream)) => {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        handle_connection(stream, &state_clone);
                    }))
                    .is_err()
                    {
                        state_clone.logger.log_worker_panic("http_worker");
                    }
                }
                Ok(None) | Err(_) => break,
            }
        });
        worker_handles.push(handle);
    }

    let (email_tx, email_rx) = mpsc::sync_channel::<auth::PasswordResetDispatch>(64);
    if let Ok(mut slot) = state.email_tx.lock() {
        *slot = Some(email_tx);
    }
    let email_state = Arc::downgrade(&state);
    let email_worker = thread::spawn(move || {
        while let Ok(job) = email_rx.recv() {
            let Some(app_state) = email_state.upgrade() else {
                break;
            };
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                auth::dispatch_password_reset_email(
                    &app_state.db,
                    &app_state.config,
                    &app_state.logger,
                    &job,
                );
            }))
            .is_err()
            {
                app_state.logger.log_worker_panic("email_worker");
            }
        }
    });

    let accept_shutdown = Arc::clone(&shutdown_flag);
    let accept_state = Arc::clone(&state);
    let tx_clone = tx.clone();
    let accept_handle = thread::spawn(move || {
        for incoming in listener.incoming() {
            if accept_shutdown.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(stream) = incoming {
                match tx_clone.try_send(Some(stream)) {
                    Ok(()) => {}
                    Err(mpsc::TrySendError::Full(Some(mut rejected))) => {
                        accept_state.telemetry.record_server_busy_503();
                        accept_state.notify_alert_monitor();
                        let _ = rejected.set_write_timeout(Some(Duration::from_millis(50)));
                        let _ = rejected.write_all(
                            b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: 49\r\nConnection: close\r\n\r\n{\"error\":{\"code\":\"SERVER_BUSY\",\"message\":\"Busy\"}}",
                        );
                    }
                    Err(mpsc::TrySendError::Full(None)) => {}
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                }
            }
        }
        for _ in 0..num_workers {
            let _ = tx_clone.send(None);
        }
    });

    let (ops_addr, ops_base_url, ops_accept_handle, ops_worker_handles) = match ops_bound {
        Some((ops_listener, o_addr, o_url)) => {
            state
                .logger
                .log_ops_server_started(&o_addr.ip().to_string(), o_addr.port());
            const OPS_WORKERS: usize = 2;
            let (ops_tx, ops_rx) = mpsc::sync_channel::<Option<TcpStream>>(8);
            let ops_rx = Arc::new(Mutex::new(ops_rx));
            let mut o_workers = Vec::with_capacity(OPS_WORKERS);
            for _ in 0..OPS_WORKERS {
                let rx_clone = Arc::clone(&ops_rx);
                let state_clone = Arc::clone(&state);
                o_workers.push(thread::spawn(move || loop {
                    let msg = {
                        let guard = rx_clone.lock().unwrap_or_else(|e| e.into_inner());
                        guard.recv()
                    };
                    match msg {
                        Ok(Some(stream)) => {
                            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                handle_ops_connection(stream, &state_clone);
                            }))
                            .is_err()
                            {
                                state_clone.logger.log_worker_panic("ops_worker");
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }));
            }
            let ops_shutdown = Arc::clone(&shutdown_flag);
            let ops_tx_clone = ops_tx.clone();
            let handle = thread::spawn(move || {
                for incoming in ops_listener.incoming() {
                    if ops_shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = incoming {
                        match ops_tx_clone.try_send(Some(stream)) {
                            Ok(()) => {}
                            Err(mpsc::TrySendError::Full(Some(mut rejected))) => {
                                let _ = rejected.set_write_timeout(Some(Duration::from_millis(50)));
                                let _ = rejected.write_all(
                                    b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nX-Robots-Tag: noindex, nofollow\r\nContent-Length: 49\r\nConnection: close\r\n\r\n{\"error\":{\"code\":\"SERVER_BUSY\",\"message\":\"Busy\"}}",
                                );
                            }
                            Err(mpsc::TrySendError::Full(None)) => {}
                            Err(mpsc::TrySendError::Disconnected(_)) => break,
                        }
                    }
                }
                for _ in 0..OPS_WORKERS {
                    let _ = ops_tx_clone.send(None);
                }
            });
            (Some(o_addr), Some(o_url), Some(handle), o_workers)
        }
        None => (None, None, None, Vec::new()),
    };

    let alert_monitor_handle = if state.config.alert_email_to.is_some() && state.config.email_enabled() {
        let alert_shutdown = Arc::clone(&shutdown_flag);
        let alert_state = Arc::clone(&state);
        Some(thread::spawn(move || {
            let mut last_tunnel_scrape: Option<Instant> = None;
            loop {
                if alert_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let do_tunnel =
                    last_tunnel_scrape.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
                if do_tunnel {
                    last_tunnel_scrape = Some(Instant::now());
                }
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    evaluate_origin_alerts(&alert_state, do_tunnel);
                }))
                .is_err()
                {
                    alert_state.logger.log_worker_panic("alert_monitor");
                }
                if alert_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let (lock, cvar) = &*alert_state.alert_wake;
                if let Ok(mut pending) = lock.lock() {
                    if !*pending {
                        let res = cvar.wait_timeout(pending, Duration::from_secs(30));
                        if let Ok((mut p, _)) = res {
                            *p = false;
                        }
                    } else {
                        *pending = false;
                    }
                }
            }
        }))
    } else {
        None
    };

    state
        .logger
        .log_server_started(&addr.ip().to_string(), addr.port());

    Ok(RunningServer {
        addr,
        base_url,
        ops_addr,
        ops_base_url,
        state,
        shutdown_flag,
        accept_handle: Some(accept_handle),
        worker_handles,
        email_worker: Some(email_worker),
        ops_accept_handle,
        ops_worker_handles,
        alert_monitor_handle,
    })
}

fn try_send_origin_alert(
    state: &AppState,
    kind: &str,
    subject: &str,
    title: &str,
    details: &[(String, String)],
) {
    let Some(ref to_email) = state.config.alert_email_to else {
        return;
    };
    let now_s = current_epoch_secs();
    let cooldown = state.config.alert_cooldown_secs.max(60);
    if !state.telemetry.should_fire_alert(kind, now_s, cooldown) {
        return;
    }
    let idemp = format!("ops-alert/{kind}/{}", now_s / cooldown);
    match email_service::send_ops_alert_email(
        &state.config,
        to_email,
        subject,
        title,
        details,
        &idemp,
    ) {
        Ok(email_id) => {
            state.telemetry.record_alert_result(
                kind,
                now_s,
                cooldown,
                now_iso8601(),
                true,
                subject.to_string(),
            );
            state.logger.log_ops_alert_sent(kind, &email_id);
        }
        Err(err) => {
            state.telemetry.record_alert_result(
                kind,
                now_s,
                cooldown,
                now_iso8601(),
                false,
                err.clone(),
            );
            state.logger.log_ops_alert_failed(kind, &err);
        }
    }
}

fn evaluate_origin_alerts(state: &AppState, scrape_tunnel: bool) {
    let w5 = state.telemetry.window_5m_totals();
    if w5.s5xx >= state.config.alert_5xx_threshold {
        let subject = format!(
            "[JapanHandbook Alert] {} server 5xx errors in 5m",
            w5.s5xx
        );
        let details = vec![
            ("alert_kind".into(), "origin_5xx_spike".into()),
            ("window_5m_5xx".into(), w5.s5xx.to_string()),
            ("threshold_5xx_5m".into(), state.config.alert_5xx_threshold.to_string()),
            ("window_5m_requests".into(), w5.requests.to_string()),
        ];
        try_send_origin_alert(
            state,
            "origin_5xx_spike",
            &subject,
            "Origin 5xx Error Threshold Exceeded",
            &details,
        );
    }

    if w5.s429 >= state.config.alert_429_threshold {
        let subject = format!(
            "[JapanHandbook Alert] {} rate-limit 429 responses in 5m",
            w5.s429
        );
        let details = vec![
            ("alert_kind".into(), "rate_limit_429_burst".into()),
            ("window_5m_429".into(), w5.s429.to_string()),
            ("rl_public_429_5m".into(), w5.rl_public_429.to_string()),
            ("rl_auth_429_5m".into(), w5.rl_auth_429.to_string()),
            ("rl_not_found_429_5m".into(), w5.rl_not_found_429.to_string()),
            ("threshold_429_5m".into(), state.config.alert_429_threshold.to_string()),
        ];
        try_send_origin_alert(
            state,
            "rate_limit_429_burst",
            &subject,
            "Rate-Limit 429 Burst Detected",
            &details,
        );
    }

    if scrape_tunnel {
        if let Some(ref metrics_url) = state.config.cloudflared_metrics_url {
            let cf = scrape_cloudflared_metrics(metrics_url);
            let ha_conn = cf.metrics.as_ref().and_then(|m| m.ha_connections);
            let healthy = cf.reachable && ha_conn.is_some_and(|n| n > 0);
            let consecutive = state.telemetry.update_tunnel_health(healthy);
            if !healthy && consecutive >= 2 {
                let details = vec![
                    ("alert_kind".into(), "cloudflared_tunnel_unhealthy".into()),
                    ("consecutive_failures".into(), consecutive.to_string()),
                    ("reachable".into(), cf.reachable.to_string()),
                    (
                        "ha_connections".into(),
                        ha_conn.map(|v| v.to_string()).unwrap_or_else(|| "none".into()),
                    ),
                    (
                        "error".into(),
                        cf.error.unwrap_or_else(|| "zero HA connections".into()),
                    ),
                ];
                try_send_origin_alert(
                    state,
                    "cloudflared_tunnel_unhealthy",
                    "[JapanHandbook Alert] cloudflared tunnel health degraded",
                    "Cloudflare Tunnel Metrics Degraded",
                    &details,
                );
            }
        }
    }
}

fn serve_static_css_asset(
    state: &AppState,
    filename: &str,
    query: &[(String, String)],
    headers: &HashMap<String, String>,
) -> ApiResult<HttpResponse> {
    let fallback = match filename {
        "tokens.css" => EMBED_TOKENS_CSS,
        "handbook.css" => EMBED_HANDBOOK_CSS,
        _ => return Err(ApiError::not_found("Asset not found")),
    };
    let disk_path = state.config.web_dir.join(filename);
    let disk_mtime = std::fs::metadata(&disk_path)
        .ok()
        .and_then(|m| m.modified().ok());
    let (bytes, gzip_bytes, tag, short_hash) = {
        let mut cache = state.css_cache.lock().unwrap_or_else(|e| e.into_inner());
        let hit = cache.get(filename).filter(|entry| entry.mtime == disk_mtime);
        if let Some(entry) = hit {
            (
                Arc::clone(&entry.bytes),
                Arc::clone(&entry.gzip_bytes),
                entry.etag.clone(),
                entry.short_hash.clone(),
            )
        } else {
            let raw =
                std::fs::read_to_string(&disk_path).unwrap_or_else(|_| fallback.to_string());
            let minified = crate::wire_opt::minify_css(&raw);
            let gz = crate::wire_opt::gzip_compress(&minified);
            let digest = sha256_hex(&minified);
            let short_hash = digest[..10].to_string();
            let tag = format!("W/\"{}\"", &digest[..24]);
            let arc_bytes = Arc::new(minified);
            let arc_gz = Arc::new(gz);
            cache.insert(
                filename.to_string(),
                CachedCss {
                    mtime: disk_mtime,
                    bytes: Arc::clone(&arc_bytes),
                    gzip_bytes: Arc::clone(&arc_gz),
                    etag: tag.clone(),
                    short_hash: short_hash.clone(),
                },
            );
            (arc_bytes, arc_gz, tag, short_hash)
        }
    };
    let immutable = query_get(query, "v") == Some(short_hash.as_str());
    let cc = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=300, stale-while-revalidate=3600"
    };
    if let Some(inm_val) = headers.get("if-none-match").map(String::as_str) {
        let strong_tag = tag.strip_prefix("W/").unwrap_or(&tag);
        let matches = inm_val
            .split(',')
            .map(str::trim)
            .any(|cand| cand == tag || cand == strong_tag || cand == "*");
        if matches {
            return Ok(HttpResponse::not_modified(
                &tag,
                cc,
                vec![
                    ("Vary".to_string(), "Accept-Encoding".to_string()),
                    (
                        "Cross-Origin-Resource-Policy".to_string(),
                        "cross-origin".to_string(),
                    ),
                ],
            ));
        }
    }
    let use_gz = client_accepts_gzip(headers) && gzip_bytes.len() + 24 < bytes.len();
    let mut resp = HttpResponse {
        status: 200,
        content_type: Some("text/css; charset=utf-8".to_string()),
        body: if use_gz {
            gzip_bytes.as_ref().clone()
        } else {
            bytes.as_ref().clone()
        },
        headers: Vec::new(),
    };
    resp.headers.push(("ETag".to_string(), tag));
    resp.headers.push(("Cache-Control".to_string(), cc.to_string()));
    resp.headers
        .push(("Vary".to_string(), "Accept-Encoding".to_string()));
    resp.headers.push((
        "Cross-Origin-Resource-Policy".to_string(),
        "cross-origin".to_string(),
    ));
    if use_gz {
        resp.headers
            .push(("Content-Encoding".to_string(), "gzip".to_string()));
    }
    Ok(resp)
}

fn write_ops_error(stream: &mut TcpStream, err: &ApiError, request_id: &str, is_head: bool) {
    let mut hdrs = vec![
        ("Cache-Control".to_string(), "no-store".to_string()),
        ("X-Robots-Tag".to_string(), "noindex, nofollow".to_string()),
        (
            "Content-Security-Policy".to_string(),
            STRICT_ZERO_JS_CSP.to_string(),
        ),
    ];
    if err.status == 405
        && !err
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("allow"))
    {
        hdrs.push(("Allow".to_string(), "GET, HEAD".to_string()));
    }
    let _ = write_error(stream, err, request_id, &hdrs, is_head);
}

fn handle_ops_connection(mut stream: TcpStream, state: &AppState) {
    const OPS_MAX_HEADER_BYTES: usize = 8 * 1024;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let request_id = uuid_v4();

    let request_line = match read_bounded_line(&mut reader, &stream, deadline, MAX_LINE_BYTES) {
        Ok(Some(line)) => line,
        _ => return,
    };

    let req_parts: Vec<&str> = request_line
        .trim_end_matches(['\r', '\n'])
        .split_whitespace()
        .collect();
    if req_parts.len() != 3 || !req_parts[2].starts_with("HTTP/1.") {
        let err = ApiError::bad_request("Malformed HTTP request line");
        write_ops_error(&mut stream, &err, &request_id, false);
        return;
    }
    let method = req_parts[0].to_ascii_uppercase();
    let raw_target = req_parts[1];
    let is_head = method == "HEAD";

    let mut headers: HashMap<String, String> = HashMap::new();
    let mut header_bytes = request_line.len();
    for header_idx in 0..=64usize {
        if header_idx == 64 {
            let err = ApiError::bad_request("Too many HTTP headers");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        }
        let line = match read_bounded_line(&mut reader, &stream, deadline, MAX_LINE_BYTES) {
            Ok(Some(l)) => l,
            _ => return,
        };
        header_bytes += line.len();
        if header_bytes > OPS_MAX_HEADER_BYTES {
            let err = ApiError::bad_request("Ops headers exceed 8 KiB limit");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if trimmed.starts_with([' ', '\t']) {
            let err = ApiError::bad_request("Obsolete header line folding is not permitted");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        }
        let Some((raw_name, raw_val)) = trimmed.split_once(':') else {
            let err = ApiError::bad_request("Malformed HTTP header");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        };
        if raw_name.is_empty()
            || raw_name
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            let err = ApiError::bad_request("Invalid HTTP header name");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        }
        let name = raw_name.to_ascii_lowercase();
        let val = raw_val.trim();
        if name == "transfer-encoding" {
            let err = ApiError::bad_request("Transfer-Encoding is not permitted on ops listener");
            write_ops_error(&mut stream, &err, &request_id, is_head);
            return;
        }
        if let Some(prev) = headers.get_mut(&name) {
            if matches!(
                name.as_str(),
                "content-length" | "host" | "authorization" | "content-type" | "content-encoding"
            ) {
                let err =
                    ApiError::bad_request(format!("Duplicate {name} header is not permitted"));
                write_ops_error(&mut stream, &err, &request_id, is_head);
                return;
            }
            if !prev.is_empty() && !val.is_empty() {
                prev.push_str(", ");
            }
            prev.push_str(val);
        } else {
            headers.insert(name, val.to_string());
        }
    }

    if let Some(cl_raw) = headers.get("content-length") {
        match cl_raw.trim().parse::<usize>() {
            Ok(0) => {}
            _ => {
                let err = ApiError::bad_request("Ops endpoints do not accept request bodies");
                write_ops_error(&mut stream, &err, &request_id, is_head);
                return;
            }
        }
    }

    let result: ApiResult<HttpResponse> = (|| {
        let (pathname, query_pairs) = parse_target(raw_target)?;
        assert_no_my_number(
            &pathname,
            &query_pairs,
            headers.get("x-filename").map(String::as_str),
            None,
        )?;
        assert_request_headers_no_my_number(&headers)?;
        if pathname == "/set-theme" {
            if method == "OPTIONS" {
                let mut resp = HttpResponse::no_content();
                resp.headers
                    .push(("Allow".to_string(), "GET, OPTIONS".to_string()));
                resp.headers
                    .push(("Cache-Control".to_string(), "private, no-store".to_string()));
                resp.headers.push((
                    "X-Robots-Tag".to_string(),
                    "noindex, nofollow".to_string(),
                ));
                return Ok(resp);
            }
            if method != "GET" {
                return Err(ApiError::new(
                    405,
                    "METHOD_NOT_ALLOWED",
                    "Ops /set-theme supports GET only",
                )
                .with_header("Allow", "GET, OPTIONS"));
            }
            verify_same_origin_browser_request(&headers)?;
            let next = sanitize_pref_redirect_next(query_get(&query_pairs, "next"));
            let theme_opt = query_get(&query_pairs, "theme")
                .map(str::trim)
                .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("clear"))
                .and_then(web_ui::ReaderTheme::from_code);
            let mut resp = HttpResponse::redirect_found(&next);
            resp.headers.push((
                "Set-Cookie".to_string(),
                build_theme_cookie(theme_opt, &headers, &state.config),
            ));
            resp.headers
                .push(("Cache-Control".to_string(), "private, no-store".to_string()));
            resp.headers.push((
                "X-Robots-Tag".to_string(),
                "noindex, nofollow".to_string(),
            ));
            return Ok(resp);
        }
        if !matches!(method.as_str(), "GET" | "HEAD") {
            return Err(ApiError::new(
                405,
                "METHOD_NOT_ALLOWED",
                "Ops endpoint supports GET and HEAD only",
            ));
        }
        match pathname.as_str() {
            "/" | "/ops" => {
                let refresh_secs = query_get(&query_pairs, "refresh").and_then(|v| {
                    match v.trim() {
                        "15" => Some(15),
                        "30" => Some(30),
                        "60" => Some(60),
                        _ => None,
                    }
                });
                let snap = state.telemetry.snapshot(
                    &state.config,
                    &state.db,
                    &state.public_limiter,
                    &state.auth_limiter,
                    &state.not_found_limiter,
                    true,
                );
                let ops_theme = resolve_request_theme(&query_pairs, &headers);
                let html = web_ui::with_reader_theme(ops_theme, || {
                    web_ui_ops::render_ops_dashboard(&snap, refresh_secs)
                });
                let mut resp = HttpResponse::text(200, "text/html; charset=utf-8", html);
                resp.headers.push((
                    "Content-Security-Policy".to_string(),
                    STRICT_ZERO_JS_CSP.to_string(),
                ));
                resp.headers.push((
                    "Cross-Origin-Opener-Policy".to_string(),
                    "same-origin".to_string(),
                ));
                resp.headers
                    .push(("Cache-Control".to_string(), "no-store".to_string()));
                resp.headers
                    .push(("Vary".to_string(), "Cookie".to_string()));
                resp.headers.push((
                    "X-Robots-Tag".to_string(),
                    "noindex, nofollow".to_string(),
                ));
                Ok(resp)
            }
            "/api/telemetry" => {
                let scrape = query_get(&query_pairs, "scrape") != Some("0");
                let snap = state.telemetry.snapshot(
                    &state.config,
                    &state.db,
                    &state.public_limiter,
                    &state.auth_limiter,
                    &state.not_found_limiter,
                    scrape,
                );
                let val = serde_json::to_value(&snap)
                    .map_err(|_| ApiError::internal("Failed to serialize telemetry snapshot"))?;
                let mut resp = HttpResponse::json(200, &val);
                resp.headers
                    .push(("Cache-Control".to_string(), "no-store".to_string()));
                resp.headers.push((
                    "X-Robots-Tag".to_string(),
                    "noindex, nofollow".to_string(),
                ));
                Ok(resp)
            }
            "/metrics" => {
                let scrape = query_get(&query_pairs, "scrape") != Some("0");
                let snap = state.telemetry.snapshot(
                    &state.config,
                    &state.db,
                    &state.public_limiter,
                    &state.auth_limiter,
                    &state.not_found_limiter,
                    scrape,
                );
                let body = render_prometheus(&snap);
                let mut resp = HttpResponse::text(
                    200,
                    "text/plain; version=0.0.4; charset=utf-8",
                    body,
                );
                resp.headers
                    .push(("Cache-Control".to_string(), "no-store".to_string()));
                resp.headers.push((
                    "X-Robots-Tag".to_string(),
                    "noindex, nofollow".to_string(),
                ));
                Ok(resp)
            }
            "/health" => {
                let mut resp = HttpResponse::json(
                    200,
                    &json!({ "status": "ok", "scope": "ops" }),
                );
                resp.headers
                    .push(("Cache-Control".to_string(), "no-store".to_string()));
                resp.headers.push((
                    "X-Robots-Tag".to_string(),
                    "noindex, nofollow".to_string(),
                ));
                Ok(resp)
            }
            "/static/tokens.css" | "/tokens.css" => {
                serve_static_css_asset(state, "tokens.css", &query_pairs, &headers)
            }
            "/static/handbook.css" | "/handbook.css" => {
                serve_static_css_asset(state, "handbook.css", &query_pairs, &headers)
            }
            _ => Err(ApiError::not_found("Ops route not found")),
        }
    })();

    match result {
        Ok(mut resp) => {
            if !resp
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-encoding"))
            {
                apply_gzip_if_accepted(&mut resp, &headers, is_head);
            }
            let _ = write_response(&mut stream, resp, &request_id, &[], is_head, false);
        }
        Err(err) => {
            write_ops_error(&mut stream, &err, &request_id, is_head);
        }
    }
}

fn enqueue_password_reset(
    state: &AppState,
    body: &Value,
    lang: crate::i18n::ReaderLang,
) -> ApiResult<()> {
    if !state.config.email_enabled() {
        return Err(ApiError::new(
            503,
            "EMAIL_NOT_CONFIGURED",
            format!(
                "Password reset email is not configured on this server. Contact {} for assistance.",
                state.config.email_reply_to
            ),
        ));
    }
    let email = auth::validate_email_input(body.get("email"))?;
    let Some(dispatch) = auth::prepare_password_reset(&state.db, &state.config, &email, lang)?
    else {
        return Ok(());
    };

    let tx_opt = state
        .email_tx
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    match tx_opt {
        Some(tx) => {
            if let Err(err) = tx.try_send(dispatch) {
                let returned = match err {
                    mpsc::TrySendError::Full(d) | mpsc::TrySendError::Disconnected(d) => d,
                };
                let _ = auth::revoke_password_reset_token(&state.db, &returned.token_id);
                state
                    .logger
                    .log_password_reset_failed(&returned.token_id, "email dispatch queue busy");
            }
        }
        None => {
            auth::dispatch_password_reset_email(&state.db, &state.config, &state.logger, &dispatch);
        }
    }
    Ok(())
}

struct HttpResponse {
    status: u16,
    content_type: Option<String>,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
}

impl HttpResponse {
    fn json(status: u16, val: &Value) -> Self {
        Self {
            status,
            content_type: Some("application/json; charset=utf-8".to_string()),
            body: serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec()),
            headers: Vec::new(),
        }
    }

    fn text(status: u16, content_type: &str, text: String) -> Self {
        Self {
            status,
            content_type: Some(content_type.to_string()),
            body: text.into_bytes(),
            headers: Vec::new(),
        }
    }

    fn binary(status: u16, bytes: Vec<u8>) -> Self {
        Self {
            status,
            content_type: Some("application/octet-stream".to_string()),
            body: bytes,
            headers: Vec::new(),
        }
    }

    fn no_content() -> Self {
        Self {
            status: 204,
            content_type: None,
            body: Vec::new(),
            headers: Vec::new(),
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 303,
            content_type: None,
            body: Vec::new(),
            headers: vec![("Location".to_string(), location.to_string())],
        }
    }

    fn redirect_found(location: &str) -> Self {
        Self {
            status: 302,
            content_type: None,
            body: Vec::new(),
            headers: vec![("Location".to_string(), location.to_string())],
        }
    }

    fn not_modified(etag: &str, cache_control: &str, preserved: Vec<(String, String)>) -> Self {
        let mut headers = preserved;
        headers.push(("ETag".to_string(), etag.to_string()));
        headers.push(("Cache-Control".to_string(), cache_control.to_string()));
        Self {
            status: 304,
            content_type: None,
            body: Vec::new(),
            headers,
        }
    }

    fn with_public_etag_cc(mut self, if_none_match: Option<&str>, cache_control: &str) -> Self {
        // Emit a weak ETag (RFC 9110) on public SSR HTML so reverse proxies and
        // CDNs like Cloudflare preserve it across on-the-fly Brotli/gzip compression.
        let strong = format!("\"{}\"", &sha256_hex(&self.body)[..24]);
        let weak = format!("W/{strong}");
        if let Some(inm) = if_none_match {
            let matches = inm
                .split(',')
                .map(str::trim)
                .any(|cand| cand == weak || cand == strong || cand == "*");
            if matches {
                let preserved: Vec<(String, String)> = self
                    .headers
                    .into_iter()
                    .filter(|(k, _)| {
                        k.eq_ignore_ascii_case("content-security-policy")
                            || k.eq_ignore_ascii_case("content-language")
                            || k.eq_ignore_ascii_case("vary")
                            || k.eq_ignore_ascii_case("cross-origin-opener-policy")
                            || k.eq_ignore_ascii_case("cross-origin-resource-policy")
                    })
                    .collect();
                return Self::not_modified(&weak, cache_control, preserved);
            }
        }
        self.headers.push(("ETag".to_string(), weak));
        self.headers
            .push(("Cache-Control".to_string(), cache_control.to_string()));
        self
    }

    fn with_public_etag(self, if_none_match: Option<&str>) -> Self {
        self.with_public_etag_cc(if_none_match, "public, max-age=60")
    }

    fn set_cache_control(&mut self, cache_control: &str) {
        for (k, v) in &mut self.headers {
            if k.eq_ignore_ascii_case("cache-control") {
                *v = cache_control.to_string();
                return;
            }
        }
        self.headers
            .push(("Cache-Control".to_string(), cache_control.to_string()));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RateBucket {
    None,
    Public,
    Auth,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthPolicy {
    None,
    Optional,
    Required,
    SessionOnly,
}

#[derive(Debug, Clone)]
enum RouteKind {
    StaticCss(&'static str),
    StaticAsset(&'static str),
    SpeculationRules,
    SecurityTxt,
    UiHome,
    UiGuidesIndex,
    UiTopicHub(String),
    UiJourney(String),
    UiGuide(String),
    UiAreasIndex,
    UiAreaCompare,
    UiAreaDetail(String),
    UiSetCity,
    UiSetLang,
    UiSetTheme,
    UiPacketsIndex,
    UiPacketDetail(String),
    UiToolsIndex,
    UiToolPrPointsGet,
    UiToolPrPointsPost,
    UiToolTaxResidencyGet,
    UiToolTaxResidencyPost,
    UiToolMoveoutCostGet,
    UiToolMoveoutCostPost,
    UiToolLoanFinderGet,
    UiToolLoanFinderPost,
    UiToolTakeHomeGet,
    UiToolTakeHomePost,
    UiToolFurusatoGet,
    UiToolFurusatoPost,
    UiToolMoveinCostGet,
    UiToolMoveinCostPost,
    UiToolMailDecoder,
    UiToolMedicineChecker,
    UiToolFormHelperGet,
    UiToolFormHelperPost,
    UiPhrases,
    UiCalendar,
    CalendarIcs,
    CalendarEventIcs(String),
    UiChecklist,
    UiCounter(String, usize),
    UiScamCheckGet,
    UiScamCheckPost,
    UiRequests,
    UiRequestsPost,
    UiRequestVotePost(String),
    UiVault,
    UiLoginGet,
    UiLoginPost,
    UiRegisterGet,
    UiRegisterPost,
    UiForgotPasswordGet,
    UiForgotPasswordPost,
    UiResetPasswordGet,
    UiResetPasswordPost,
    UiLogoutPost,
    UiAccountGet,
    UiAccountApiKeyCreate,
    UiAccountApiKeyRevoke,
    UiContributeGet,
    UiContributePost,
    UiReviewGet,
    UiReviewActionPost(String),
    UiAbout,
    UiDevelopers,
    Health,
    RobotsTxt,
    SitemapXml,
    LlmsTxt,
    LlmsFullTxt,
    OpenApi,
    AgentFactApi,
    PolicyMyNumber,
    MetaTaxonomy,
    SearchGuides,
    SearchSuggest,
    ScamCheckCategories,
    ScamCheckTemplates,
    ScamCheckAnalyze,
    AreasListApi,
    AreasCompareApi,
    AreaGetMd(String),
    AreaGetApi(String),
    PacketsListApi,
    PacketGetMd(String),
    PacketGetApi(String),
    ToolsListApi,
    ToolPrPointsApi,
    ToolTaxResidencyApi,
    ToolMoveoutCostApi,
    ToolLoanFinderApi,
    ToolTakeHomeApi,
    ToolFurusatoApi,
    ToolMoveinCostApi,
    ToolMailDecoderGetApi,
    ToolMailDecoderPostApi,
    ToolMedicineCheckerGetApi,
    ToolMedicineCheckerPostApi,
    ToolFormHelperGetApi,
    ToolFormHelperPostApi,
    PhrasesApi,
    CalendarApi,
    ChecklistGetApi,
    ChecklistPostApi,
    GuidesStats,
    GuidesList,
    GuideGetMd(String),
    GuideGet(String),
    GuideRevisions(String),
    AuthRegister,
    AuthLogin,
    AuthForgotPassword,
    AuthResetPassword,
    AuthLogout,
    AuthMe,
    ApiKeysCreate,
    ApiKeysList,
    ApiKeyRevoke(String),
    ProposalsCreate,
    ProposalsList,
    ProposalGet(String),
    ProposalUpdate(String),
    ProposalReview(String),
    RequestsCreate,
    RequestsList,
    RequestGet(String),
    RequestVote(String),
    RequestTriage(String),
    VaultItemsCreate,
    VaultItemsList,
    VaultItemGet(String),
    VaultItemUpdate(String),
    VaultItemDelete(String),
    VaultDocsCreate,
    VaultDocsList,
    VaultDocGet(String),
    VaultDocBlob(String),
    VaultDocDelete(String),
}

struct MatchedRoute {
    kind: RouteKind,
    bucket: RateBucket,
    auth: AuthPolicy,
    roles: &'static [&'static str],
    scopes: &'static [&'static str],
    max_body_bytes: usize,
    allow_empty_body: bool,
}

fn match_route(method: &str, pathname: &str, cfg: &Config) -> Option<MatchedRoute> {
    let segs: Vec<&str> = pathname.split('/').filter(|s| !s.is_empty()).collect();
    let effective_method = if method == "HEAD" { "GET" } else { method };

    match (effective_method, segs.as_slice()) {
        ("GET", []) => Some(MatchedRoute {
            kind: RouteKind::UiHome,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["guides"]) => Some(MatchedRoute {
            kind: RouteKind::UiGuidesIndex,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["topics", category]) => Some(MatchedRoute {
            kind: RouteKind::UiTopicHub((*category).to_string()),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["journeys", slug]) => Some(MatchedRoute {
            kind: RouteKind::UiJourney((*slug).to_string()),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["guides", slug]) => Some(MatchedRoute {
            kind: RouteKind::UiGuide((*slug).to_string()),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["areas"]) => Some(MatchedRoute {
            kind: RouteKind::UiAreasIndex,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["areas", "compare"]) => Some(MatchedRoute {
            kind: RouteKind::UiAreaCompare,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["areas", slug]) => Some(MatchedRoute {
            kind: RouteKind::UiAreaDetail((*slug).to_string()),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["set-city"]) if method == "GET" => Some(MatchedRoute {
            kind: RouteKind::UiSetCity,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["set-lang"]) if method == "GET" => Some(MatchedRoute {
            kind: RouteKind::UiSetLang,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["set-theme"]) if method == "GET" => Some(MatchedRoute {
            kind: RouteKind::UiSetTheme,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["packets"]) => Some(MatchedRoute {
            kind: RouteKind::UiPacketsIndex,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["packets", slug]) => Some(MatchedRoute {
            kind: RouteKind::UiPacketDetail((*slug).to_string()),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["tools"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolsIndex,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "pr-points"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolPrPointsGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "pr-points"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolPrPointsPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "tax-residency"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolTaxResidencyGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "tax-residency"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolTaxResidencyPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "moveout-cost"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMoveoutCostGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "moveout-cost"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMoveoutCostPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "loan-finder"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolLoanFinderGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "loan-finder"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolLoanFinderPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "take-home"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolTakeHomeGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "take-home"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolTakeHomePost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "furusato"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolFurusatoGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "furusato"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolFurusatoPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "movein-cost"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMoveinCostGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "movein-cost"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMoveinCostPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "mail-decoder"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMailDecoder,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "medicine-checker"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolMedicineChecker,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["tools", "form-helper"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolFormHelperGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["tools", "form-helper"]) => Some(MatchedRoute {
            kind: RouteKind::UiToolFormHelperPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["phrases"]) => Some(MatchedRoute {
            kind: RouteKind::UiPhrases,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["calendar"]) => Some(MatchedRoute {
            kind: RouteKind::UiCalendar,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["calendar.ics"]) => Some(MatchedRoute {
            kind: RouteKind::CalendarIcs,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["calendar", "event", id_ics]) => {
            let id = id_ics.strip_suffix(".ics").filter(|s| !s.is_empty())?;
            Some(MatchedRoute {
                kind: RouteKind::CalendarEventIcs(id.to_string()),
                bucket: RateBucket::Public,
                auth: AuthPolicy::None,
                roles: &[],
                scopes: &[],
                max_body_bytes: 0,
                allow_empty_body: true,
            })
        }
        ("GET", ["checklist"]) => Some(MatchedRoute {
            kind: RouteKind::UiChecklist,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["counter", slug, idx_str]) => {
            let idx = idx_str.parse::<usize>().ok()?;
            Some(MatchedRoute {
                kind: RouteKind::UiCounter((*slug).to_string(), idx),
                bucket: RateBucket::None,
                auth: AuthPolicy::None,
                roles: &[],
                scopes: &[],
                max_body_bytes: 0,
                allow_empty_body: true,
            })
        }
        ("GET", ["scam-check"]) => Some(MatchedRoute {
            kind: RouteKind::UiScamCheckGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["scam-check"]) => Some(MatchedRoute {
            kind: RouteKind::UiScamCheckPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["requests"]) => Some(MatchedRoute {
            kind: RouteKind::UiRequests,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["requests"]) => Some(MatchedRoute {
            kind: RouteKind::UiRequestsPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("POST", ["requests", id, "vote"]) => Some(MatchedRoute {
            kind: RouteKind::UiRequestVotePost((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("GET", ["vault"]) => Some(MatchedRoute {
            kind: RouteKind::UiVault,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["login"]) => Some(MatchedRoute {
            kind: RouteKind::UiLoginGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["login"]) => Some(MatchedRoute {
            kind: RouteKind::UiLoginPost,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("GET", ["register"]) => Some(MatchedRoute {
            kind: RouteKind::UiRegisterGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["register"]) => Some(MatchedRoute {
            kind: RouteKind::UiRegisterPost,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("GET", ["forgot-password"]) => Some(MatchedRoute {
            kind: RouteKind::UiForgotPasswordGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["forgot-password"]) => Some(MatchedRoute {
            kind: RouteKind::UiForgotPasswordPost,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("GET", ["reset-password"]) => Some(MatchedRoute {
            kind: RouteKind::UiResetPasswordGet,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["reset-password"]) => Some(MatchedRoute {
            kind: RouteKind::UiResetPasswordPost,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("POST", ["logout"]) => Some(MatchedRoute {
            kind: RouteKind::UiLogoutPost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 4096,
            allow_empty_body: true,
        }),
        ("GET", ["account"]) => Some(MatchedRoute {
            kind: RouteKind::UiAccountGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["account", "api-keys"]) => Some(MatchedRoute {
            kind: RouteKind::UiAccountApiKeyCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("POST", ["account", "api-keys", "revoke"]) => Some(MatchedRoute {
            kind: RouteKind::UiAccountApiKeyRevoke,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 4096,
            allow_empty_body: true,
        }),
        ("GET", ["contribute"]) => Some(MatchedRoute {
            kind: RouteKind::UiContributeGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["contribute"]) => Some(MatchedRoute {
            kind: RouteKind::UiContributePost,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_proposal_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["review"]) => Some(MatchedRoute {
            kind: RouteKind::UiReviewGet,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["review", id]) => Some(MatchedRoute {
            kind: RouteKind::UiReviewActionPost((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("GET", ["about"]) => Some(MatchedRoute {
            kind: RouteKind::UiAbout,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["developers"]) => Some(MatchedRoute {
            kind: RouteKind::UiDevelopers,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["tokens.css"]) => Some(MatchedRoute {
            kind: RouteKind::StaticCss("tokens.css"),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["handbook.css"]) => Some(MatchedRoute {
            kind: RouteKind::StaticCss("handbook.css"),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["favicon.svg"]) => Some(MatchedRoute {
            kind: RouteKind::StaticAsset("favicon.svg"),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["favicon.ico"]) => Some(MatchedRoute {
            kind: RouteKind::StaticAsset("favicon.ico"),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["og-card.png"]) => Some(MatchedRoute {
            kind: RouteKind::StaticAsset("og-card.png"),
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["speculation-rules.json"]) => Some(MatchedRoute {
            kind: RouteKind::SpeculationRules,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", [".well-known", "security.txt"]) => Some(MatchedRoute {
            kind: RouteKind::SecurityTxt,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["health"]) => Some(MatchedRoute {
            kind: RouteKind::Health,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["robots.txt"]) => Some(MatchedRoute {
            kind: RouteKind::RobotsTxt,
            bucket: RateBucket::None,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["sitemap.xml"]) => Some(MatchedRoute {
            kind: RouteKind::SitemapXml,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["llms.txt"]) => Some(MatchedRoute {
            kind: RouteKind::LlmsTxt,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["llms-full.txt"]) => Some(MatchedRoute {
            kind: RouteKind::LlmsFullTxt,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["openapi.json"]) => Some(MatchedRoute {
            kind: RouteKind::OpenApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "agent", "fact"]) => Some(MatchedRoute {
            kind: RouteKind::AgentFactApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "policy", "my-number"]) => Some(MatchedRoute {
            kind: RouteKind::PolicyMyNumber,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "meta", "taxonomy"]) => Some(MatchedRoute {
            kind: RouteKind::MetaTaxonomy,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "search"]) => Some(MatchedRoute {
            kind: RouteKind::SearchGuides,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "search", "suggest"]) => Some(MatchedRoute {
            kind: RouteKind::SearchSuggest,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "scam-check", "categories"]) => Some(MatchedRoute {
            kind: RouteKind::ScamCheckCategories,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "scam-check", "templates"]) => Some(MatchedRoute {
            kind: RouteKind::ScamCheckTemplates,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "scam-check", "analyze"]) => Some(MatchedRoute {
            kind: RouteKind::ScamCheckAnalyze,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "areas"]) => Some(MatchedRoute {
            kind: RouteKind::AreasListApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "areas", "compare"]) => Some(MatchedRoute {
            kind: RouteKind::AreasCompareApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "areas", slug]) if slug.ends_with(".md") => Some(MatchedRoute {
            kind: RouteKind::AreaGetMd(slug.trim_end_matches(".md").to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "areas", slug]) => Some(MatchedRoute {
            kind: RouteKind::AreaGetApi((*slug).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "packets"]) => Some(MatchedRoute {
            kind: RouteKind::PacketsListApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "packets", slug]) if slug.ends_with(".md") => Some(MatchedRoute {
            kind: RouteKind::PacketGetMd(slug.trim_end_matches(".md").to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "packets", slug]) => Some(MatchedRoute {
            kind: RouteKind::PacketGetApi((*slug).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "tools"]) => Some(MatchedRoute {
            kind: RouteKind::ToolsListApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "tools", "pr-points"]) => Some(MatchedRoute {
            kind: RouteKind::ToolPrPointsApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "tax-residency"]) => Some(MatchedRoute {
            kind: RouteKind::ToolTaxResidencyApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "moveout-cost"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMoveoutCostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "loan-finder"]) => Some(MatchedRoute {
            kind: RouteKind::ToolLoanFinderApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "take-home"]) => Some(MatchedRoute {
            kind: RouteKind::ToolTakeHomeApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "furusato"]) => Some(MatchedRoute {
            kind: RouteKind::ToolFurusatoApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "tools", "movein-cost"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMoveinCostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "tools", "mail-decoder"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMailDecoderGetApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "tools", "mail-decoder"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMailDecoderPostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "tools", "medicine-checker"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMedicineCheckerGetApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "tools", "medicine-checker"]) => Some(MatchedRoute {
            kind: RouteKind::ToolMedicineCheckerPostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "tools", "form-helper"]) => Some(MatchedRoute {
            kind: RouteKind::ToolFormHelperGetApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "tools", "form-helper"]) => Some(MatchedRoute {
            kind: RouteKind::ToolFormHelperPostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "phrases"]) => Some(MatchedRoute {
            kind: RouteKind::PhrasesApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "calendar"]) => Some(MatchedRoute {
            kind: RouteKind::CalendarApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "checklist"]) => Some(MatchedRoute {
            kind: RouteKind::ChecklistGetApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "checklist"]) => Some(MatchedRoute {
            kind: RouteKind::ChecklistPostApi,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "guides", "stats"]) => Some(MatchedRoute {
            kind: RouteKind::GuidesStats,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "guides"]) => Some(MatchedRoute {
            kind: RouteKind::GuidesList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "guides", slug_or_md]) => {
            if let Some(slug) = slug_or_md.strip_suffix(".md") {
                if !slug.is_empty() {
                    return Some(MatchedRoute {
                        kind: RouteKind::GuideGetMd(slug.to_string()),
                        bucket: RateBucket::Public,
                        auth: AuthPolicy::None,
                        roles: &[],
                        scopes: &[],
                        max_body_bytes: 0,
                        allow_empty_body: true,
                    });
                }
            }
            Some(MatchedRoute {
                kind: RouteKind::GuideGet((*slug_or_md).to_string()),
                bucket: RateBucket::Public,
                auth: AuthPolicy::None,
                roles: &[],
                scopes: &[],
                max_body_bytes: 0,
                allow_empty_body: true,
            })
        }
        ("GET", ["api", "v1", "guides", slug, "revisions"]) => Some(MatchedRoute {
            kind: RouteKind::GuideRevisions((*slug).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        // Auth routes
        ("POST", ["api", "v1", "auth", "register"]) => Some(MatchedRoute {
            kind: RouteKind::AuthRegister,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "auth", "login"]) => Some(MatchedRoute {
            kind: RouteKind::AuthLogin,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "auth", "forgot-password"]) => Some(MatchedRoute {
            kind: RouteKind::AuthForgotPassword,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "auth", "reset-password"]) => Some(MatchedRoute {
            kind: RouteKind::AuthResetPassword,
            bucket: RateBucket::Auth,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "auth", "logout"]) => Some(MatchedRoute {
            kind: RouteKind::AuthLogout,
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "auth", "me"]) => Some(MatchedRoute {
            kind: RouteKind::AuthMe,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        // Personal API keys
        ("POST", ["api", "v1", "api-keys"]) => Some(MatchedRoute {
            kind: RouteKind::ApiKeysCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &[],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "api-keys"]) => Some(MatchedRoute {
            kind: RouteKind::ApiKeysList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("DELETE", ["api", "v1", "api-keys", id]) => Some(MatchedRoute {
            kind: RouteKind::ApiKeyRevoke((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        // Proposals (PR workflow)
        ("POST", ["api", "v1", "proposals"]) => Some(MatchedRoute {
            kind: RouteKind::ProposalsCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["proposals:write"],
            max_body_bytes: cfg.max_proposal_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "proposals"]) => Some(MatchedRoute {
            kind: RouteKind::ProposalsList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Optional,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "proposals", id]) => Some(MatchedRoute {
            kind: RouteKind::ProposalGet((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::None,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("PATCH", ["api", "v1", "proposals", id]) => Some(MatchedRoute {
            kind: RouteKind::ProposalUpdate((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["proposals:write"],
            max_body_bytes: cfg.max_proposal_body_bytes,
            allow_empty_body: false,
        }),
        ("POST", ["api", "v1", "proposals", id, "review"]) => Some(MatchedRoute {
            kind: RouteKind::ProposalReview((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &["maintainer"],
            scopes: &[],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        // Info Requests Queue
        ("POST", ["api", "v1", "requests"]) => Some(MatchedRoute {
            kind: RouteKind::RequestsCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["proposals:write"],
            max_body_bytes: cfg.max_json_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "requests"]) => Some(MatchedRoute {
            kind: RouteKind::RequestsList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Optional,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "requests", id]) => Some(MatchedRoute {
            kind: RouteKind::RequestGet((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Optional,
            roles: &[],
            scopes: &[],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "requests", id, "vote"]) => Some(MatchedRoute {
            kind: RouteKind::RequestVote((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["proposals:write"],
            max_body_bytes: 8192,
            allow_empty_body: true,
        }),
        ("POST", ["api", "v1", "requests", id, "triage"]) => Some(MatchedRoute {
            kind: RouteKind::RequestTriage((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::SessionOnly,
            roles: &["maintainer"],
            scopes: &[],
            max_body_bytes: 16384,
            allow_empty_body: false,
        }),
        // Zero-Knowledge Vault Items
        ("POST", ["api", "v1", "vault", "items"]) => Some(MatchedRoute {
            kind: RouteKind::VaultItemsCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:write"],
            max_body_bytes: cfg.max_vault_item_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "vault", "items"]) => Some(MatchedRoute {
            kind: RouteKind::VaultItemsList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:read"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "vault", "items", id]) => Some(MatchedRoute {
            kind: RouteKind::VaultItemGet((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:read"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("PUT", ["api", "v1", "vault", "items", id]) => Some(MatchedRoute {
            kind: RouteKind::VaultItemUpdate((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:write"],
            max_body_bytes: cfg.max_vault_item_body_bytes,
            allow_empty_body: false,
        }),
        ("DELETE", ["api", "v1", "vault", "items", id]) => Some(MatchedRoute {
            kind: RouteKind::VaultItemDelete((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:write"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        // Zero-Knowledge Vault Documents
        ("POST", ["api", "v1", "vault", "documents"]) => Some(MatchedRoute {
            kind: RouteKind::VaultDocsCreate,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:write"],
            max_body_bytes: cfg.max_vault_doc_body_bytes,
            allow_empty_body: false,
        }),
        ("GET", ["api", "v1", "vault", "documents"]) => Some(MatchedRoute {
            kind: RouteKind::VaultDocsList,
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:read"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "vault", "documents", id]) => Some(MatchedRoute {
            kind: RouteKind::VaultDocGet((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:read"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("GET", ["api", "v1", "vault", "documents", id, "blob"]) => Some(MatchedRoute {
            kind: RouteKind::VaultDocBlob((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:read"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        ("DELETE", ["api", "v1", "vault", "documents", id]) => Some(MatchedRoute {
            kind: RouteKind::VaultDocDelete((*id).to_string()),
            bucket: RateBucket::Public,
            auth: AuthPolicy::Required,
            roles: &[],
            scopes: &["vault:write"],
            max_body_bytes: 0,
            allow_empty_body: true,
        }),
        _ => None,
    }
}

fn percent_decode(raw: &str, plus_as_space: bool) -> ApiResult<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(ApiError::bad_request("Malformed URL percent-encoding"));
            }
            let h1 = hex_val(bytes[i + 1])
                .ok_or_else(|| ApiError::bad_request("Malformed URL percent-encoding"))?;
            let h2 = hex_val(bytes[i + 2])
                .ok_or_else(|| ApiError::bad_request("Malformed URL percent-encoding"))?;
            out.push((h1 << 4) | h2);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ApiError::bad_request("Invalid UTF-8 in URL"))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_query_pairs(q: &str, stop_at_hash: bool) -> ApiResult<Vec<(String, String)>> {
    let slice = if stop_at_hash {
        q.split('#').next().unwrap_or(q)
    } else {
        q
    };
    let mut pairs = Vec::new();
    for part in slice.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k_raw, v_raw) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => (part, ""),
        };
        pairs.push((percent_decode(k_raw, true)?, percent_decode(v_raw, true)?));
    }
    Ok(pairs)
}

fn parse_target(target: &str) -> ApiResult<(String, Vec<(String, String)>)> {
    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    let decoded_path = percent_decode(raw_path, false)?;
    if decoded_path
        .bytes()
        .any(|b| matches!(b, b'\r' | b'\n' | 0))
    {
        return Err(ApiError::bad_request(
            "Request path contains invalid CRLF or NUL bytes",
        ));
    }
    let query_pairs = match raw_query {
        Some(q) => parse_query_pairs(q, true)?,
        None => Vec::new(),
    };
    Ok((decoded_path, query_pairs))
}

struct BoundedJsonSeed<'a> {
    depth: usize,
    remaining: &'a mut usize,
}

impl<'de, 'a> serde::de::DeserializeSeed<'de> for BoundedJsonSeed<'a> {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if self.depth > MAX_JSON_DEPTH {
            return Err(serde::de::Error::custom("JSON_DEPTH_EXCEEDED"));
        }
        if *self.remaining == 0 {
            return Err(serde::de::Error::custom("JSON_ELEMENT_LIMIT"));
        }
        *self.remaining -= 1;
        deserializer.deserialize_any(self)
    }
}

impl<'de, 'a> serde::de::Visitor<'de> for BoundedJsonSeed<'a> {
    type Value = Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| serde::de::Error::custom("Invalid non-finite number in JSON"))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Value::String(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(Value::String(v))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        let mut items = Vec::new();
        while let Some(elem) = seq.next_element_seed(BoundedJsonSeed {
            depth: self.depth + 1,
            remaining: self.remaining,
        })? {
            items.push(elem);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut obj = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if FORBIDDEN_JSON_KEYS.contains(&key.as_str()) {
                return Err(serde::de::Error::custom("JSON_FORBIDDEN_KEY"));
            }
            let val = map.next_value_seed(BoundedJsonSeed {
                depth: self.depth + 1,
                remaining: self.remaining,
            })?;
            obj.insert(key, val);
        }
        Ok(Value::Object(obj))
    }
}

fn parse_bounded_json_object(buf: &[u8]) -> ApiResult<Value> {
    use serde::de::DeserializeSeed;
    let mut remaining = MAX_JSON_ELEMENTS;
    let mut de = serde_json::Deserializer::from_slice(buf);
    let seed = BoundedJsonSeed {
        depth: 0,
        remaining: &mut remaining,
    };
    match seed.deserialize(&mut de) {
        Ok(val) => {
            de.end()
                .map_err(|_| ApiError::bad_request("Trailing characters after JSON payload"))?;
            if !val.is_object() {
                return Err(ApiError::bad_request("Request body must be a JSON object"));
            }
            Ok(val)
        }
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("JSON_DEPTH_EXCEEDED") {
                Err(ApiError::bad_request(
                    "JSON payload exceeds maximum nesting depth",
                ))
            } else if msg.contains("JSON_ELEMENT_LIMIT") {
                Err(ApiError::bad_request(
                    "JSON payload exceeds maximum element limit",
                ))
            } else if msg.contains("JSON_FORBIDDEN_KEY") {
                Err(ApiError::bad_request(
                    "Forbidden object key in JSON payload",
                ))
            } else {
                Err(ApiError::bad_request("Invalid JSON in request body"))
            }
        }
    }
}

struct LargeUploadPermit<'a>(&'a AtomicUsize);

impl Drop for LargeUploadPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_acquire_large_upload<'a>(counter: &'a AtomicUsize) -> ApiResult<LargeUploadPermit<'a>> {
    loop {
        let cur = counter.load(Ordering::Acquire);
        if cur >= MAX_CONCURRENT_LARGE_UPLOADS {
            return Err(ApiError::new(
                503,
                "SERVER_BUSY",
                "Server busy handling large uploads; please retry shortly.",
            )
            .with_header("Retry-After", "2"));
        }
        if counter
            .compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            return Ok(LargeUploadPermit(counter));
        }
    }
}

struct ActiveWorkerGuard<'a>(&'a AtomicUsize);

impl Drop for ActiveWorkerGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn allowed_methods_for_path(pathname: &str, cfg: &Config) -> String {
    let mut methods: Vec<&'static str> = Vec::new();
    for m in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"] {
        if match_route(m, pathname, cfg).is_some() {
            methods.push(m);
        }
    }
    if methods.is_empty() {
        String::new()
    } else {
        methods.push("OPTIONS");
        methods.join(", ")
    }
}

fn query_get<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn prefers_markdown(query: &[(String, String)], accept: Option<&str>) -> bool {
    if let Some(fmt) = query_get(query, "format") {
        let low = fmt.trim().to_ascii_lowercase();
        if low == "md" || low == "markdown" {
            return true;
        }
        if low == "json" {
            return false;
        }
    }

    let Some(hdr) = accept else {
        return false;
    };
    let mut md_q: f32 = 0.0;
    let mut json_q: f32 = 0.0;

    for part in hdr.split(',') {
        let mut segs = part.split(';').map(|s| s.trim().to_ascii_lowercase());
        let Some(media) = segs.next() else {
            continue;
        };
        let mut q = 1.0f32;
        for param in segs {
            if let Some(q_str) = param.strip_prefix("q=") {
                if let Ok(parsed) = q_str.parse::<f32>() {
                    if (0.0..=1.0).contains(&parsed) {
                        q = parsed;
                    }
                }
            }
        }
        if media == "text/markdown" {
            md_q = md_q.max(q);
        } else if media == "application/json" {
            json_q = json_q.max(q);
        }
    }
    md_q > 0.0 && md_q >= json_q
}

fn prefers_markdown_over_html(query: &[(String, String)], accept: Option<&str>) -> bool {
    if let Some(fmt) = query_get(query, "format") {
        let low = fmt.trim().to_ascii_lowercase();
        if low == "md" || low == "markdown" {
            return true;
        }
        if low == "html" || low == "json" {
            return false;
        }
    }
    let Some(hdr) = accept else {
        return false;
    };
    let mut md_q: f32 = 0.0;
    let mut html_q: f32 = 0.0;
    for part in hdr.split(',') {
        let mut segs = part.split(';').map(|s| s.trim().to_ascii_lowercase());
        let Some(media) = segs.next() else {
            continue;
        };
        let mut q = 1.0f32;
        for param in segs {
            if let Some(q_str) = param.strip_prefix("q=") {
                if let Ok(parsed) = q_str.parse::<f32>() {
                    if (0.0..=1.0).contains(&parsed) {
                        q = parsed;
                    }
                }
            }
        }
        if media == "text/markdown" {
            md_q = md_q.max(q);
        } else if media == "text/html" {
            html_q = html_q.max(q);
        }
    }
    md_q > 0.0 && md_q >= html_q
}

fn public_request_origin(headers: &HashMap<String, String>, cfg: &Config) -> String {
    let is_https = cfg.secure_cookies
        || (cfg.trust_proxy
            && headers
                .get("x-forwarded-proto")
                .and_then(|v| v.rsplit(',').next())
                .map(|s| s.trim().eq_ignore_ascii_case("https"))
                .unwrap_or(false));
    let scheme = if is_https { "https" } else { "http" };
    let raw_host = headers
        .get("host")
        .map(String::as_str)
        .unwrap_or("localhost:3000")
        .trim();
    let safe_host: String = raw_host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .collect();
    if safe_host.is_empty() {
        format!("{scheme}://localhost:3000")
    } else {
        format!("{scheme}://{safe_host}")
    }
}

fn html_ok_negotiated(html: String, alt_md: &str) -> HttpResponse {
    let mut resp = html_ok(html);
    for (k, v) in &mut resp.headers {
        if k.eq_ignore_ascii_case("vary") {
            *v = "Accept, Accept-Language, Cookie".to_string();
        }
    }
    let alt_link = format!(r#"<{alt_md}>; rel="alternate"; type="text/markdown""#);
    if let Some((_, existing)) = resp
        .headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case("link"))
    {
        existing.push_str(", ");
        existing.push_str(&alt_link);
    } else {
        resp.headers.push(("Link".to_string(), alt_link));
    }
    resp
}

fn markdown_agent_response(md: String, inm: Option<&str>) -> HttpResponse {
    let est_tokens = (md.len() / 4).max(1);
    let mut base = HttpResponse::text(200, "text/markdown; charset=utf-8", md);
    base.headers.push((
        "Cross-Origin-Resource-Policy".to_string(),
        "cross-origin".to_string(),
    ));
    let mut resp =
        base.with_public_etag_cc(inm, "public, max-age=300, stale-while-revalidate=3600");
    resp.headers
        .push(("X-JapanHandbook-Tokens-Est".to_string(), est_tokens.to_string()));
    resp.headers.push((
        "Vary".to_string(),
        "Accept, Accept-Language, Cookie".to_string(),
    ));
    resp
}

fn extract_cookie(headers: &HashMap<String, String>, cookie_name: &str) -> Option<String> {
    let cookie_hdr = headers.get("cookie")?;
    for part in cookie_hdr.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == cookie_name {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn extract_session_cookie(headers: &HashMap<String, String>) -> Option<String> {
    extract_cookie(headers, "__Host-jp_session")
        .or_else(|| extract_cookie(headers, "jp_session"))
}

fn revoke_request_session_cookies(db: &Db, headers: &HashMap<String, String>) {
    if let Some(tok) = extract_cookie(headers, "__Host-jp_session") {
        auth::revoke_session_by_raw_token(db, &tok);
    }
    if let Some(tok) = extract_cookie(headers, "jp_session") {
        auth::revoke_session_by_raw_token(db, &tok);
    }
}

fn resolve_request_lang(
    query_pairs: &[(String, String)],
    headers: &HashMap<String, String>,
) -> crate::i18n::ReaderLang {
    let query_lang = query_pairs
        .iter()
        .find(|(k, _)| k == "lang")
        .map(|(_, v)| v.as_str());
    let cookie_lang = extract_cookie(headers, "jp_lang");
    let accept_lang = headers.get("accept-language").map(String::as_str);
    crate::i18n::ReaderLang::resolve(query_lang, cookie_lang.as_deref(), accept_lang)
}

fn resolve_request_city(
    query_pairs: &[(String, String)],
    headers: &HashMap<String, String>,
) -> Option<&'static areas::AreaHub> {
    if let Some(raw) = query_get(query_pairs, "city") {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("clear") {
            return None;
        }
        if let Some(area) = areas::find_area(trimmed) {
            return Some(area);
        }
    }
    extract_cookie(headers, "jp_city").and_then(|c| areas::find_area(&c))
}

fn resolve_request_theme(
    query_pairs: &[(String, String)],
    headers: &HashMap<String, String>,
) -> web_ui::ReaderTheme {
    let query_theme = query_get(query_pairs, "theme");
    let cookie_theme = extract_cookie(headers, "jp_theme");
    web_ui::ReaderTheme::resolve(query_theme, cookie_theme.as_deref())
}

fn safe_relative_next(raw: Option<&str>) -> String {
    let Some(candidate) = raw else {
        return "/".to_string();
    };
    if candidate.len() > 512
        || !candidate.starts_with('/')
        || candidate.starts_with("//")
        || candidate.contains('\\')
        || !candidate.chars().all(|c| c.is_ascii_graphic())
    {
        return "/".to_string();
    }
    candidate.to_string()
}

fn sanitize_pref_redirect_next(raw: Option<&str>) -> String {
    let next = safe_relative_next(raw);
    let Some((path, qs)) = next.split_once('?') else {
        return next;
    };
    let mut out = path.to_string();
    let mut first = true;
    for part in qs.split('&') {
        let raw_key = part.split('=').next().unwrap_or("");
        if raw_key.is_empty() {
            continue;
        }
        let key_decoded = percent_decode(raw_key, true)
            .map(|k| k.to_ascii_lowercase())
            .unwrap_or_else(|_| raw_key.to_ascii_lowercase());
        if matches!(key_decoded.as_str(), "lang" | "city" | "theme") {
            continue;
        }
        out.push(if first { '?' } else { '&' });
        out.push_str(part);
        first = false;
    }
    out
}

fn safe_auth_next(raw: Option<&str>) -> String {
    let Some(candidate) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return "/account".to_string();
    };
    let cleaned = safe_relative_next(Some(candidate));
    if (cleaned == "/" && candidate != "/")
        || cleaned.starts_with("/login")
        || cleaned.starts_with("/register")
        || cleaned.starts_with("/forgot-password")
        || cleaned.starts_with("/reset-password")
        || cleaned.starts_with("/logout")
    {
        "/account".to_string()
    } else {
        cleaned
    }
}

fn prefers_html_error(pathname: &str, headers: &HashMap<String, String>) -> bool {
    if pathname.starts_with("/api/")
        || pathname == "/openapi.json"
        || pathname == "/llms.txt"
        || pathname == "/llms-full.txt"
        || pathname.ends_with(".json")
        || pathname.ends_with(".ics")
        || pathname.ends_with(".css")
    {
        return false;
    }
    headers
        .get("accept")
        .is_some_and(|a| a.to_ascii_lowercase().contains("text/html"))
}

fn csrf_token_for_raw_session(raw_token: &str) -> String {
    sha256_hex(format!("jp-csrf-v1:{raw_token}").as_bytes())[..32].to_string()
}

fn canonical_site_origin(headers: &HashMap<String, String>, cfg: &Config) -> String {
    let configured = cfg.public_base_url.trim().trim_end_matches('/');
    if !configured.is_empty() {
        configured.to_string()
    } else {
        public_request_origin(headers, cfg)
    }
}

fn is_forwarded_https(headers: &HashMap<String, String>, cfg: &Config) -> bool {
    if cfg.secure_cookies {
        return true;
    }
    if !cfg.trust_proxy {
        return false;
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.rsplit(',').next())
        .map(|s| s.trim().eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn has_auth_credential(auth_ctx: &Option<AuthContext>, headers: &HashMap<String, String>) -> bool {
    auth_ctx.is_some()
        || extract_session_cookie(headers).is_some()
        || headers.contains_key("authorization")
        || headers.contains_key("x-api-key")
}

fn is_static_asset_route(kind: &RouteKind) -> bool {
    matches!(
        kind,
        RouteKind::StaticCss(_)
            | RouteKind::StaticAsset(_)
            | RouteKind::SecurityTxt
            | RouteKind::SpeculationRules
    )
}

fn is_non_calc_query_param(key: &str) -> bool {
    matches!(
        key,
        "lang"
            | "city"
            | "theme"
            | "utm_source"
            | "utm_medium"
            | "utm_campaign"
            | "gclid"
            | "fbclid"
    )
}

fn is_parameterized_calculator_get(kind: &RouteKind, query: &[(String, String)]) -> bool {
    let is_calc_get = matches!(
        kind,
        RouteKind::UiScamCheckGet
            | RouteKind::UiToolPrPointsGet
            | RouteKind::UiToolTaxResidencyGet
            | RouteKind::UiToolMoveoutCostGet
            | RouteKind::UiToolLoanFinderGet
            | RouteKind::UiToolTakeHomeGet
            | RouteKind::UiToolFurusatoGet
            | RouteKind::UiToolMoveinCostGet
            | RouteKind::UiToolMailDecoder
            | RouteKind::UiToolMedicineChecker
            | RouteKind::UiToolFormHelperGet
    );
    is_calc_get
        && query
            .iter()
            .any(|(k, _)| !matches!(k.as_str(), "lang" | "city" | "theme"))
}

fn verify_same_origin_browser_request(headers: &HashMap<String, String>) -> ApiResult<()> {
    if let Some(sfs) = headers.get("sec-fetch-site") {
        let val = sfs.trim().to_ascii_lowercase();
        if !val.is_empty() && val != "same-origin" && val != "none" {
            return Err(ApiError::forbidden("Cross-site request rejected"));
        }
    }
    if let Some(origin) = headers.get("origin") {
        let trimmed = origin.trim();
        if trimmed.eq_ignore_ascii_case("null") {
            return Err(ApiError::forbidden("Null origin request rejected"));
        }
        if !trimmed.is_empty() {
            let expected_host = headers
                .get("host")
                .map(String::as_str)
                .map(str::trim)
                .unwrap_or("");
            let origin_host = trimmed
                .strip_prefix("https://")
                .or_else(|| trimmed.strip_prefix("http://"))
                .map(|rest| rest.split('/').next().unwrap_or(""))
                .unwrap_or("");
            if expected_host.is_empty()
                || origin_host.is_empty()
                || !origin_host.eq_ignore_ascii_case(expected_host)
            {
                return Err(ApiError::forbidden("Cross-origin request rejected"));
            }
        }
    }
    Ok(())
}

fn is_no_store_route(kind: &RouteKind) -> bool {
    matches!(
        kind,
        RouteKind::UiSetCity
            | RouteKind::UiSetLang
            | RouteKind::UiSetTheme
            | RouteKind::UiContributeGet
            | RouteKind::UiContributePost
            | RouteKind::UiAccountGet
            | RouteKind::UiAccountApiKeyCreate
            | RouteKind::UiAccountApiKeyRevoke
            | RouteKind::UiReviewGet
            | RouteKind::UiReviewActionPost(_)
            | RouteKind::UiVault
            | RouteKind::UiLoginGet
            | RouteKind::UiLoginPost
            | RouteKind::UiRegisterGet
            | RouteKind::UiRegisterPost
            | RouteKind::UiForgotPasswordGet
            | RouteKind::UiForgotPasswordPost
            | RouteKind::UiResetPasswordGet
            | RouteKind::UiResetPasswordPost
            | RouteKind::UiLogoutPost
            | RouteKind::AuthRegister
            | RouteKind::AuthLogin
            | RouteKind::AuthForgotPassword
            | RouteKind::AuthResetPassword
            | RouteKind::AuthLogout
            | RouteKind::AuthMe
            | RouteKind::ApiKeysCreate
            | RouteKind::ApiKeysList
            | RouteKind::ApiKeyRevoke(_)
            | RouteKind::VaultItemsCreate
            | RouteKind::VaultItemsList
            | RouteKind::VaultItemGet(_)
            | RouteKind::VaultItemUpdate(_)
            | RouteKind::VaultItemDelete(_)
            | RouteKind::VaultDocsCreate
            | RouteKind::VaultDocsList
            | RouteKind::VaultDocGet(_)
            | RouteKind::VaultDocBlob(_)
            | RouteKind::VaultDocDelete(_)
    )
}

fn build_session_cookie(
    token: &str,
    max_age_secs: u64,
    headers: &HashMap<String, String>,
    cfg: &Config,
) -> String {
    if is_forwarded_https(headers, cfg) {
        format!(
            "__Host-jp_session={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}; Secure"
        )
    } else {
        format!("jp_session={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}")
    }
}

fn build_city_cookie(
    slug: Option<&str>,
    headers: &HashMap<String, String>,
    cfg: &Config,
) -> String {
    let secure = if is_forwarded_https(headers, cfg) {
        "; Secure"
    } else {
        ""
    };
    match slug {
        Some(valid_slug) => {
            format!("jp_city={valid_slug}; SameSite=Lax; Path=/; Max-Age=15552000{secure}")
        }
        None => format!("jp_city=; SameSite=Lax; Path=/; Max-Age=0{secure}"),
    }
}

fn build_lang_cookie(
    lang: Option<crate::i18n::ReaderLang>,
    headers: &HashMap<String, String>,
    cfg: &Config,
) -> String {
    let secure = if is_forwarded_https(headers, cfg) {
        "; Secure"
    } else {
        ""
    };
    match lang {
        Some(valid_lang) => {
            format!(
                "jp_lang={}; SameSite=Lax; Path=/; Max-Age=15552000{secure}",
                valid_lang.code()
            )
        }
        None => format!("jp_lang=; SameSite=Lax; Path=/; Max-Age=0{secure}"),
    }
}

fn build_theme_cookie(
    theme: Option<web_ui::ReaderTheme>,
    headers: &HashMap<String, String>,
    cfg: &Config,
) -> String {
    let secure = if is_forwarded_https(headers, cfg) {
        "; Secure"
    } else {
        ""
    };
    match theme {
        Some(web_ui::ReaderTheme::Light | web_ui::ReaderTheme::Dark) => {
            let code = theme.map_or("", web_ui::ReaderTheme::code);
            format!("jp_theme={code}; SameSite=Lax; Path=/; Max-Age=15552000{secure}")
        }
        Some(web_ui::ReaderTheme::Auto) | None => {
            format!("jp_theme=; SameSite=Lax; Path=/; Max-Age=0{secure}")
        }
    }
}

fn resolve_ui_viewer(db: &Db, headers: &HashMap<String, String>) -> Option<ViewerSession> {
    let raw = extract_session_cookie(headers)?;
    let auth_ctx = auth::resolve_token(db, &raw)?;
    if auth_ctx.method != "session" {
        return None;
    }
    let csrf_token = csrf_token_for_raw_session(&raw);
    Some(ViewerSession {
        auth: auth_ctx,
        csrf_token,
    })
}

fn verify_ui_csrf<'a>(
    viewer: Option<&'a ViewerSession>,
    body: &Value,
) -> ApiResult<&'a ViewerSession> {
    let v = viewer.ok_or_else(|| ApiError::unauthorized("Please sign in to continue"))?;
    let submitted = body
        .get("csrf_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if submitted.is_empty() || !constant_time_eq(submitted.as_bytes(), v.csrf_token.as_bytes()) {
        return Err(ApiError::forbidden("Invalid or missing form security token"));
    }
    Ok(v)
}

fn html_ok(html: String) -> HttpResponse {
    let compact = crate::wire_opt::minify_html(&html);
    let mut resp = HttpResponse::text(200, "text/html; charset=utf-8", compact);
    let (tv, hv) = web_ui::css_version_hashes();
    resp.headers
        .push(("Content-Security-Policy".to_string(), STRICT_ZERO_JS_CSP.to_string()));
    resp.headers.push((
        "Cross-Origin-Opener-Policy".to_string(),
        "same-origin".to_string(),
    ));
    resp.headers.push((
        "Content-Language".to_string(),
        crate::i18n::current_reader_lang().code().to_string(),
    ));
    resp.headers
        .push(("Vary".to_string(), "Accept-Language, Cookie".to_string()));
    resp.headers.push((
        "Link".to_string(),
        format!("</tokens.css?v={tv}>; rel=preload; as=style, </handbook.css?v={hv}>; rel=preload; as=style"),
    ));
    resp.headers.push((
        "Speculation-Rules".to_string(),
        "\"/speculation-rules.json\"".to_string(),
    ));
    resp
}

fn extract_bearer_or_api_key(headers: &HashMap<String, String>) -> Option<String> {
    if let Some(auth_hdr) = headers.get("authorization") {
        let mut parts = auth_hdr.split_whitespace();
        let scheme = parts.next()?;
        let token = parts.next()?;
        if parts.next().is_some() || !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        return Some(token.to_string());
    }
    if let Some(api_key) = headers.get("x-api-key") {
        let trimmed = api_key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    stream: &TcpStream,
    deadline: Instant,
    max_len: usize,
) -> Result<Option<String>, u16> {
    let mut raw = Vec::with_capacity(256);
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(408);
        };
        if remaining.is_zero() {
            return Err(408);
        }
        let _ = stream.set_read_timeout(Some(remaining));
        let buf = match reader.fill_buf() {
            Ok(b) => b,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Err(408);
            }
            Err(_) => return Err(400),
        };
        if buf.is_empty() {
            if raw.is_empty() {
                return Ok(None);
            }
            return String::from_utf8(raw).map(Some).map_err(|_| 400);
        }
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if raw.len() + take > max_len {
                return Err(400);
            }
            raw.extend_from_slice(&buf[..take]);
            reader.consume(take);
            return String::from_utf8(raw).map(Some).map_err(|_| 400);
        }
        let avail = buf.len();
        if raw.len() + avail > max_len {
            return Err(400);
        }
        raw.extend_from_slice(buf);
        reader.consume(avail);
    }
}

fn read_bounded_body<R: Read>(
    reader: &mut R,
    stream: &TcpStream,
    content_len: usize,
    timeout: Duration,
) -> ApiResult<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::with_capacity(content_len.min(65_536));
    let mut chunk = [0u8; 8192];
    while out.len() < content_len {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ApiError::new(
                408,
                "REQUEST_TIMEOUT",
                "Request body exceeded transfer deadline",
            ));
        };
        if remaining.is_zero() {
            return Err(ApiError::new(
                408,
                "REQUEST_TIMEOUT",
                "Request body exceeded transfer deadline",
            ));
        }
        let _ = stream.set_read_timeout(Some(remaining));
        let want = (content_len - out.len()).min(chunk.len());
        match reader.read(&mut chunk[..want]) {
            Ok(0) => return Err(ApiError::bad_request("Incomplete request body")),
            Ok(n) => out.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Err(ApiError::new(
                    408,
                    "REQUEST_TIMEOUT",
                    "Request body exceeded transfer deadline",
                ));
            }
            Err(_) => return Err(ApiError::bad_request("Incomplete request body")),
        }
    }
    Ok(out)
}

fn check_rate_limit(
    limiter: &RateLimiter,
    remote_ip: &str,
    headers: &HashMap<String, String>,
    rl_headers: &mut Vec<(String, String)>,
) -> ApiResult<String> {
    let ip = limiter.extract_ip(
        remote_ip,
        headers.get("cf-connecting-ip").map(String::as_str),
        headers.get("x-forwarded-for").map(String::as_str),
    );
    let info = limiter.check(&ip)?;
    rl_headers.push(("X-RateLimit-Limit".to_string(), info.limit.to_string()));
    rl_headers.push((
        "X-RateLimit-Remaining".to_string(),
        info.remaining.to_string(),
    ));
    rl_headers.push((
        "X-RateLimit-Reset".to_string(),
        info.reset_epoch_secs.to_string(),
    ));
    Ok(ip)
}

fn route_uses_ui_viewer(kind: &RouteKind) -> bool {
    matches!(
        kind,
        RouteKind::UiHome
            | RouteKind::UiGuidesIndex
            | RouteKind::UiTopicHub(_)
            | RouteKind::UiJourney(_)
            | RouteKind::UiGuide(_)
            | RouteKind::UiAreasIndex
            | RouteKind::UiAreaCompare
            | RouteKind::UiAreaDetail(_)
            | RouteKind::UiPacketsIndex
            | RouteKind::UiPacketDetail(_)
            | RouteKind::UiToolsIndex
            | RouteKind::UiToolPrPointsGet
            | RouteKind::UiToolPrPointsPost
            | RouteKind::UiToolTaxResidencyGet
            | RouteKind::UiToolTaxResidencyPost
            | RouteKind::UiToolMoveoutCostGet
            | RouteKind::UiToolMoveoutCostPost
            | RouteKind::UiToolLoanFinderGet
            | RouteKind::UiToolLoanFinderPost
            | RouteKind::UiToolTakeHomeGet
            | RouteKind::UiToolTakeHomePost
            | RouteKind::UiToolFurusatoGet
            | RouteKind::UiToolFurusatoPost
            | RouteKind::UiToolMoveinCostGet
            | RouteKind::UiToolMoveinCostPost
            | RouteKind::UiToolMailDecoder
            | RouteKind::UiToolMedicineChecker
            | RouteKind::UiToolFormHelperGet
            | RouteKind::UiToolFormHelperPost
            | RouteKind::UiPhrases
            | RouteKind::UiCalendar
            | RouteKind::UiChecklist
            | RouteKind::UiCounter(_, _)
            | RouteKind::UiScamCheckGet
            | RouteKind::UiScamCheckPost
            | RouteKind::UiRequests
            | RouteKind::UiRequestsPost
            | RouteKind::UiRequestVotePost(_)
            | RouteKind::UiVault
            | RouteKind::UiLoginGet
            | RouteKind::UiLoginPost
            | RouteKind::UiRegisterGet
            | RouteKind::UiRegisterPost
            | RouteKind::UiForgotPasswordGet
            | RouteKind::UiForgotPasswordPost
            | RouteKind::UiResetPasswordGet
            | RouteKind::UiResetPasswordPost
            | RouteKind::UiLogoutPost
            | RouteKind::UiAccountGet
            | RouteKind::UiAccountApiKeyCreate
            | RouteKind::UiAccountApiKeyRevoke
            | RouteKind::UiContributeGet
            | RouteKind::UiContributePost
            | RouteKind::UiReviewGet
            | RouteKind::UiReviewActionPost(_)
            | RouteKind::UiAbout
            | RouteKind::UiDevelopers
    )
}

fn is_public_cacheable_ssr(kind: &RouteKind) -> bool {
    matches!(
        kind,
        RouteKind::UiHome
            | RouteKind::UiGuidesIndex
            | RouteKind::UiTopicHub(_)
            | RouteKind::UiJourney(_)
            | RouteKind::UiGuide(_)
            | RouteKind::UiAreasIndex
            | RouteKind::UiAreaCompare
            | RouteKind::UiAreaDetail(_)
            | RouteKind::UiPacketsIndex
            | RouteKind::UiPacketDetail(_)
            | RouteKind::UiToolsIndex
            | RouteKind::UiPhrases
            | RouteKind::UiCalendar
            | RouteKind::UiCounter(_, _)
            | RouteKind::UiAbout
            | RouteKind::UiDevelopers
    )
}

fn client_wants_keep_alive(http_version: &str, headers: &HashMap<String, String>) -> bool {
    let conn = headers
        .get("connection")
        .map(String::as_str)
        .unwrap_or("");
    let has_close = conn
        .split(',')
        .any(|tok| tok.trim().eq_ignore_ascii_case("close"));
    if has_close {
        return false;
    }
    if http_version.eq_ignore_ascii_case("HTTP/1.1") {
        true
    } else {
        conn.split(',')
            .any(|tok| tok.trim().eq_ignore_ascii_case("keep-alive"))
    }
}

fn handle_connection(mut stream: TcpStream, state: &AppState) {
    state.active_workers.fetch_add(1, Ordering::AcqRel);
    let _worker_guard = ActiveWorkerGuard(&state.active_workers);

    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(HEADER_DEADLINE));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let remote_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    for req_idx in 0..MAX_KEEP_ALIVE_REQUESTS {
        let started = Instant::now();
        let line_timeout = if req_idx == 0 {
            HEADER_DEADLINE
        } else {
            KEEP_ALIVE_IDLE_TIMEOUT
        };
        let header_deadline = started + line_timeout;
        let request_id = uuid_v4();

        let request_line =
            match read_bounded_line(&mut reader, &stream, header_deadline, MAX_LINE_BYTES) {
                Ok(Some(line)) => line,
                Ok(None) => return,
                Err(408) if req_idx > 0 => return,
                Err(408) => {
                    let err = ApiError::new(
                        408,
                        "REQUEST_TIMEOUT",
                        "Request line exceeded header deadline",
                    );
                    let _ = write_error(&mut stream, &err, &request_id, &[], false);
                    return;
                }
                Err(_) => {
                    let err = ApiError::bad_request("Request line invalid or exceeds limit");
                    let _ = write_error(&mut stream, &err, &request_id, &[], false);
                    return;
                }
            };

        let req_parts: Vec<&str> = request_line
            .trim_end_matches(['\r', '\n'])
            .split_whitespace()
            .collect();
        if req_parts.len() != 3 || !req_parts[2].starts_with("HTTP/1.") {
            let err = ApiError::bad_request("Malformed HTTP request line");
            let _ = write_error(&mut stream, &err, &request_id, &[], false);
            return;
        }
        let method = req_parts[0].to_ascii_uppercase();
        let raw_target = req_parts[1];
        let http_version = req_parts[2];

        let mut headers: HashMap<String, String> = HashMap::new();
        let mut header_bytes = request_line.len();
        // S06: Share one HEADER_DEADLINE across request line and headers on initial request
        // so slow-line + slow-header attacks cannot double the deadline.
        let header_read_deadline = if req_idx == 0 {
            header_deadline
        } else {
            Instant::now() + HEADER_DEADLINE
        };
        loop {
            let line =
                match read_bounded_line(&mut reader, &stream, header_read_deadline, MAX_LINE_BYTES)
                {
                    Ok(Some(l)) => l,
                    Ok(None) => break,
                    Err(408) => {
                        let err = ApiError::new(
                            408,
                            "REQUEST_TIMEOUT",
                            "Request headers exceeded transfer deadline",
                        );
                        let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                        return;
                    }
                    Err(_) => {
                        let err = ApiError::bad_request("Header line invalid or exceeds limit");
                        let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                        return;
                    }
                };
            header_bytes += line.len();
            if header_bytes > MAX_HEADER_BYTES {
                let err = ApiError::bad_request("Request headers exceed limit");
                let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                return;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if trimmed.starts_with([' ', '\t']) {
                let err = ApiError::bad_request("Obsolete header line folding is not permitted");
                let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                return;
            }
            let Some((raw_name, raw_val)) = trimmed.split_once(':') else {
                let err = ApiError::bad_request("Malformed HTTP header");
                let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                return;
            };
            if raw_name.is_empty()
                || raw_name
                    .bytes()
                    .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            {
                let err = ApiError::bad_request("Invalid HTTP header name");
                let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                return;
            }
            let name = raw_name.to_ascii_lowercase();
            let val = raw_val.trim();
            if name == "transfer-encoding" {
                let err =
                    ApiError::bad_request("Transfer-Encoding is not supported; send Content-Length");
                let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                return;
            }
            if let Some(prev) = headers.get_mut(&name) {
                if matches!(
                    name.as_str(),
                    "content-length"
                        | "host"
                        | "authorization"
                        | "content-type"
                        | "content-encoding"
                        | "cf-connecting-ip"
                ) {
                    let err = ApiError::bad_request(format!(
                        "Duplicate {name} header is not permitted"
                    ));
                    let _ = write_error(&mut stream, &err, &request_id, &[], method == "HEAD");
                    return;
                }
                if !val.is_empty() {
                    if name == "cookie" {
                        if !prev.is_empty() {
                            prev.push_str("; ");
                        }
                        prev.push_str(val);
                    } else {
                        if !prev.is_empty() {
                            prev.push_str(", ");
                        }
                        prev.push_str(val);
                    }
                }
            } else {
                headers.insert(name, val.to_string());
            }
        }

        let mut rl_headers: Vec<(String, String)> = Vec::new();
        let mut logged_path = "/".to_string();
        let mut not_found_or_unmatched = false;
        let mut charged_public_ip: Option<String> = None;
        let mut triggered_rl_bucket: Option<RateLimitBucketKind> = None;

        let result: ApiResult<HttpResponse> = (|| {
            let (pathname, query_pairs) = parse_target(raw_target)?;
            logged_path = pathname.clone();

            let route = match match_route(&method, &pathname, &state.config) {
                Some(r) => r,
                None => {
                    let allow_hdr = allowed_methods_for_path(&pathname, &state.config);
                    if !allow_hdr.is_empty() {
                        check_rate_limit(
                            &state.public_limiter,
                            &remote_ip,
                            &headers,
                            &mut rl_headers,
                        )
                        .inspect_err(|e| {
                            if e.status == 429 {
                                triggered_rl_bucket = Some(RateLimitBucketKind::Public);
                            }
                        })?;
                        assert_no_my_number(
                            &pathname,
                            &query_pairs,
                            headers.get("x-filename").map(String::as_str),
                            None,
                        )?;
                        assert_request_headers_no_my_number(&headers)?;
                        if method == "OPTIONS" {
                            let cl_bad = match headers.get("content-length") {
                                Some(cl) => match cl.parse::<usize>() {
                                    Ok(0) => false,
                                    Ok(_) | Err(_) => true,
                                },
                                None => false,
                            };
                            if cl_bad {
                                return Err(ApiError::bad_request(
                                    "Request body or invalid Content-Length is not permitted for OPTIONS",
                                ));
                            }
                            let mut resp = HttpResponse::no_content();
                            resp.headers.push(("Allow".to_string(), allow_hdr));
                            resp.headers
                                .push(("Cache-Control".to_string(), "private, no-store".to_string()));
                            if is_forwarded_https(&headers, &state.config) {
                                resp.headers.push((
                                    "Strict-Transport-Security".to_string(),
                                    "max-age=31536000; includeSubDomains".to_string(),
                                ));
                            }
                            return Ok(resp);
                        }
                        return Err(ApiError::new(
                            405,
                            "METHOD_NOT_ALLOWED",
                            format!("Method {method} is not allowed for this route"),
                        )
                        .with_header("Allow", allow_hdr)
                        .with_header("Cache-Control", "private, no-store"));
                    }
                    not_found_or_unmatched = true;
                    check_rate_limit(
                        &state.not_found_limiter,
                        &remote_ip,
                        &headers,
                        &mut rl_headers,
                    )
                    .inspect_err(|e| {
                        if e.status == 429 {
                            triggered_rl_bucket = Some(RateLimitBucketKind::NotFound);
                        }
                    })?;
                    return Err(ApiError::not_found("Route not found"));
                }
            };

            // Step 1: Pre-body / pre-crypto IP Rate Limiting (including expensive SSR queries)
            match route.bucket {
                RateBucket::None => {
                    if matches!(
                        route.kind,
                        RouteKind::UiHome | RouteKind::UiPhrases | RouteKind::UiGuidesIndex
                    ) && (query_get(&query_pairs, "q").is_some_and(|s| !s.trim().is_empty())
                        || query_get(&query_pairs, "category")
                            .is_some_and(|s| !s.trim().is_empty()))
                    {
                        charged_public_ip = Some(
                            check_rate_limit(
                                &state.public_limiter,
                                &remote_ip,
                                &headers,
                                &mut rl_headers,
                            )
                            .inspect_err(|e| {
                                if e.status == 429 {
                                    triggered_rl_bucket = Some(RateLimitBucketKind::Public);
                                }
                            })?,
                        );
                    }
                }
                RateBucket::Public => {
                    charged_public_ip = Some(
                        check_rate_limit(
                            &state.public_limiter,
                            &remote_ip,
                            &headers,
                            &mut rl_headers,
                        )
                        .inspect_err(|e| {
                            if e.status == 429 {
                                triggered_rl_bucket = Some(RateLimitBucketKind::Public);
                            }
                        })?,
                    );
                }
                RateBucket::Auth => {
                    check_rate_limit(&state.auth_limiter, &remote_ip, &headers, &mut rl_headers)
                        .inspect_err(|e| {
                            if e.status == 429 {
                                triggered_rl_bucket = Some(RateLimitBucketKind::Auth);
                            }
                        })?;
                }
            }

            // Step 2: Header metadata validation (Content-Length / Content-Type) BEFORE body read
            let content_len: usize = match headers.get("content-length") {
                Some(cl) => cl
                    .parse::<usize>()
                    .map_err(|_| ApiError::bad_request("Invalid Content-Length header"))?,
                None => 0,
            };
            let is_write_method = matches!(method.as_str(), "POST" | "PUT" | "PATCH");
            if !is_write_method && content_len > 0 {
                return Err(ApiError::bad_request(
                    "Request body is not permitted for this HTTP method",
                ));
            }

            let mut is_ssr_form = false;
            if is_write_method {
                if let Some(ce) = headers.get("content-encoding") {
                    if !ce.eq_ignore_ascii_case("identity") && !ce.is_empty() {
                        return Err(ApiError::unsupported_media_type(
                            "Unsupported Content-Encoding",
                        ));
                    }
                }
                if let Some(ct_raw) = headers.get("content-type") {
                    let media = ct_raw
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    is_ssr_form = matches!(
                        route.kind,
                        RouteKind::UiScamCheckPost
                            | RouteKind::UiToolPrPointsPost
                            | RouteKind::UiToolTaxResidencyPost
                            | RouteKind::UiToolMoveoutCostPost
                            | RouteKind::UiToolLoanFinderPost
                            | RouteKind::UiToolTakeHomePost
                            | RouteKind::UiToolFurusatoPost
                            | RouteKind::UiToolMoveinCostPost
                            | RouteKind::UiToolFormHelperPost
                            | RouteKind::UiRequestsPost
                            | RouteKind::UiRequestVotePost(_)
                            | RouteKind::UiLoginPost
                            | RouteKind::UiRegisterPost
                            | RouteKind::UiForgotPasswordPost
                            | RouteKind::UiResetPasswordPost
                            | RouteKind::UiLogoutPost
                            | RouteKind::UiAccountApiKeyCreate
                            | RouteKind::UiAccountApiKeyRevoke
                            | RouteKind::UiContributePost
                            | RouteKind::UiReviewActionPost(_)
                    ) && media == "application/x-www-form-urlencoded";
                    if media != "application/json" && !is_ssr_form {
                        return Err(ApiError::unsupported_media_type(
                            "Content-Type must be application/json",
                        ));
                    }
                    if content_len > route.max_body_bytes {
                        return Err(ApiError::payload_too_large(
                            "Request payload exceeds maximum allowed size",
                        ));
                    }
                    if content_len == 0 && !route.allow_empty_body {
                        return Err(ApiError::bad_request(
                            "Request body must be a valid JSON object",
                        ));
                    }
                } else if !(route.allow_empty_body && content_len == 0) {
                    return Err(ApiError::unsupported_media_type(
                        "Content-Type must be application/json",
                    ));
                }
            }

            // Step 3a: URL, query, and header My Number guard BEFORE body read / auth
            assert_no_my_number(
                &pathname,
                &query_pairs,
                headers.get("x-filename").map(String::as_str),
                None,
            )?;
            assert_request_headers_no_my_number(&headers)?;

            // Step 4: Auth Resolution & RBAC / Scope Enforcement BEFORE buffering request bodies
            let auth_ctx: Option<AuthContext> = extract_bearer_or_api_key(&headers)
                .and_then(|tok| auth::resolve_token(&state.db, &tok));

            match route.auth {
                AuthPolicy::None | AuthPolicy::Optional => {}
                AuthPolicy::Required => {
                    if auth_ctx.is_none() {
                        return Err(ApiError::unauthorized("Authentication required"));
                    }
                }
                AuthPolicy::SessionOnly => {
                    let Some(ref a) = auth_ctx else {
                        return Err(ApiError::unauthorized("Authentication required"));
                    };
                    if a.method != "session" {
                        return Err(ApiError::forbidden(
                            "Session authentication is required for this endpoint",
                        ));
                    }
                }
            }

            if !route.roles.is_empty() {
                let a = auth_ctx
                    .as_ref()
                    .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
                if !route.roles.contains(&a.user.role.as_str()) {
                    return Err(ApiError::forbidden(
                        "Insufficient permissions for this action",
                    ));
                }
            }

            if !route.scopes.is_empty() {
                let a = auth_ctx
                    .as_ref()
                    .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
                if a.method != "session" && !a.scopes.iter().any(|s| s == "*") {
                    for needed in route.scopes {
                        if !a.scopes.iter().any(|s| s == needed) {
                            return Err(ApiError::forbidden("API key lacks required scope"));
                        }
                    }
                }
            }

            // Step 5a: Bounded incremental body read under wall-clock deadline + My Number body check
            let mut body_val: Option<Value> = None;
            if is_write_method && content_len > 0 {
                let _large_permit = if content_len > LARGE_UPLOAD_THRESHOLD {
                    Some(try_acquire_large_upload(&state.large_upload_inflight)?)
                } else {
                    None
                };
                let timeout = if route.max_body_bytes > 262_144 {
                    LARGE_BODY_DEADLINE
                } else {
                    BODY_DEADLINE
                };
                let buf = read_bounded_body(&mut reader, &stream, content_len, timeout)?;
                if is_ssr_form {
                    let raw_form = std::str::from_utf8(&buf)
                        .map_err(|_| ApiError::bad_request("Invalid UTF-8 in form body"))?;
                    let pairs = parse_query_pairs(raw_form, false)?;
                    drop(buf);
                    if matches!(
                        route.kind,
                        RouteKind::UiRequestsPost | RouteKind::UiContributePost
                    ) {
                        assert_form_pairs_with_prose_fields(
                            &pairs,
                            &[
                                "title",
                                "question",
                                "details",
                                "rationale",
                                "summary",
                                "section_heading",
                                "section_body",
                                "citation_url",
                                "citation_title",
                                "citation_1_title",
                                "citation_2_title",
                            ],
                        )?;
                    } else {
                        assert_form_pairs_no_my_number(&pairs)?;
                    }
                    body_val = Some(match route.kind {
                        RouteKind::UiScamCheckPost => web_ui::parse_scam_form_to_json(&pairs),
                        RouteKind::UiToolPrPointsPost
                        | RouteKind::UiToolTaxResidencyPost
                        | RouteKind::UiToolMoveoutCostPost
                        | RouteKind::UiToolLoanFinderPost
                        | RouteKind::UiToolTakeHomePost
                        | RouteKind::UiToolFurusatoPost
                        | RouteKind::UiToolMoveinCostPost
                        | RouteKind::UiToolFormHelperPost => {
                            web_ui::parse_calculator_form_to_json(&pairs)
                        }
                        RouteKind::UiAccountApiKeyCreate => {
                            web_ui::parse_multi_form_to_json(&pairs)
                        }
                        _ => web_ui::parse_request_form_to_json(&pairs),
                    });
                } else {
                    assert_raw_json_no_my_number(&pathname, &buf)?;
                    let parsed = parse_bounded_json_object(&buf)?;
                    drop(buf);
                    body_val = Some(parsed);
                }
                assert_no_my_number(
                    &pathname,
                    &query_pairs,
                    headers.get("x-filename").map(String::as_str),
                    if matches!(
                        route.kind,
                        RouteKind::UiRequestsPost | RouteKind::UiContributePost
                    ) {
                        None
                    } else {
                        body_val.as_ref()
                    },
                )?;
            }

            // Step 5b: Execute Handler under resolved ReaderLang, ReaderCity, ReaderTheme & RequestPath
            let reader_lang = resolve_request_lang(&query_pairs, &headers);
            let reader_city = resolve_request_city(&query_pairs, &headers);
            let reader_theme = resolve_request_theme(&query_pairs, &headers);
            let norm_path = {
                let segs: Vec<&str> = pathname.split('/').filter(|s| !s.is_empty()).collect();
                if segs.is_empty() {
                    "/".to_string()
                } else {
                    format!("/{}", segs.join("/"))
                }
            };
            let is_private_ui_path = matches!(
                norm_path.as_str(),
                "/login"
                    | "/register"
                    | "/forgot-password"
                    | "/reset-password"
                    | "/logout"
                    | "/account"
                    | "/vault"
                    | "/review"
            );
            let safe_path = if norm_path.starts_with("/set-") {
                "/".to_string()
            } else if matches!(method.as_str(), "GET" | "HEAD") && !is_private_ui_path {
                let mut full = norm_path.clone();
                let mut first_q = true;
                for (k, v) in &query_pairs {
                    if matches!(k.as_str(), "lang" | "city" | "theme") {
                        continue;
                    }
                    let sep = if first_q { '?' } else { '&' };
                    let part = format!(
                        "{sep}{}={}",
                        web_ui::url_enc(k),
                        web_ui::url_enc(v)
                    );
                    if full.len() + part.len() > 512 {
                        break;
                    }
                    full.push_str(&part);
                    first_q = false;
                }
                safe_relative_next(Some(&full))
            } else {
                safe_relative_next(Some(&norm_path))
            };
            let dispatch_res = crate::i18n::with_reader_lang(reader_lang, || {
                crate::areas::with_reader_city(reader_city, || {
                    web_ui::with_reader_theme(reader_theme, || {
                        web_ui::with_request_path(&safe_path, || {
                            dispatch(
                                state,
                                route.kind.clone(),
                                &query_pairs,
                                &headers,
                                body_val.as_ref(),
                                auth_ctx.as_ref(),
                            )
                        })
                    })
                })
            });
            let mut resp = match dispatch_res {
                Ok(r) => r,
                Err(err) => {
                    if err.status == 404 {
                        not_found_or_unmatched = true;
                        if let Some(ref ip) = charged_public_ip {
                            state.public_limiter.refund(ip);
                        }
                        rl_headers.clear();
                        check_rate_limit(
                            &state.not_found_limiter,
                            &remote_ip,
                            &headers,
                            &mut rl_headers,
                        )
                        .inspect_err(|e| {
                            if e.status == 429 {
                                triggered_rl_bucket = Some(RateLimitBucketKind::NotFound);
                            }
                        })?;
                    }
                    return Err(err);
                }
            };

            let authed = has_auth_credential(&auth_ctx, &headers);
            let is_explicit_md_route = matches!(
                route.kind,
                RouteKind::GuideGetMd(_)
                    | RouteKind::AreaGetMd(_)
                    | RouteKind::PacketGetMd(_)
                    | RouteKind::LlmsTxt
                    | RouteKind::LlmsFullTxt
            );
            let has_md_format_query = query_get(&query_pairs, "format").is_some_and(|f| {
                matches!(f.trim().to_ascii_lowercase().as_str(), "md" | "markdown")
            });
            let is_negotiated_md = !is_explicit_md_route
                && !has_md_format_query
                && (resp.content_type.as_deref() == Some("text/markdown; charset=utf-8")
                    || (resp.status == 304
                        && prefers_markdown_over_html(
                            &query_pairs,
                            headers.get("accept").map(String::as_str),
                        )));
            let is_param_calc = is_parameterized_calculator_get(&route.kind, &query_pairs);
            let is_bare_calc_get = matches!(
                route.kind,
                RouteKind::UiScamCheckGet
                    | RouteKind::UiToolPrPointsGet
                    | RouteKind::UiToolTaxResidencyGet
                    | RouteKind::UiToolMoveoutCostGet
                    | RouteKind::UiToolLoanFinderGet
                    | RouteKind::UiToolTakeHomeGet
                    | RouteKind::UiToolFurusatoGet
                    | RouteKind::UiToolMoveinCostGet
                    | RouteKind::UiToolMailDecoder
                    | RouteKind::UiToolMedicineChecker
                    | RouteKind::UiToolFormHelperGet
            ) && !is_param_calc;

            if !is_static_asset_route(&route.kind) {
                if is_no_store_route(&route.kind)
                    || is_param_calc
                    || authed
                    || !matches!(method.as_str(), "GET" | "HEAD")
                {
                    resp.set_cache_control("private, no-store");
                } else if is_negotiated_md {
                    resp.set_cache_control("private, no-cache");
                } else if resp.status == 200
                    && (is_public_cacheable_ssr(&route.kind) || is_bare_calc_get)
                    && !resp
                        .headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("etag"))
                {
                    let has_pref_cookie = extract_cookie(&headers, "jp_lang").is_some()
                        || extract_cookie(&headers, "jp_city").is_some()
                        || extract_cookie(&headers, "jp_theme").is_some();
                    let accept_lang_non_en = query_get(&query_pairs, "lang").is_none()
                        && headers.get("accept-language").is_some_and(|al| {
                            !al.trim().is_empty()
                                && resolve_request_lang(&[], &headers) != crate::i18n::ReaderLang::En
                        });
                    let ssr_cc = if has_pref_cookie || accept_lang_non_en {
                        "private, max-age=60"
                    } else {
                        "public, max-age=60, stale-while-revalidate=300"
                    };
                    let inm = headers.get("if-none-match").map(String::as_str);
                    resp = resp.with_public_etag_cc(inm, ssr_cc);
                } else if !resp
                    .headers
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("cache-control"))
                {
                    resp.set_cache_control("private, no-store");
                }
            }
            if is_forwarded_https(&headers, &state.config)
                && !resp
                    .headers
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("strict-transport-security"))
            {
                resp.headers.push((
                    "Strict-Transport-Security".to_string(),
                    "max-age=31536000; includeSubDomains".to_string(),
                ));
            }
            Ok(resp)
        })();

        let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
        let is_head = method == "HEAD";
        match result {
            Ok(mut resp) => {
                let status = resp.status;
                apply_gzip_if_accepted(&mut resp, &headers, is_head);
                let busy_shed = state.active_workers.load(Ordering::Relaxed) * 2
                    > state.config.worker_threads.max(2);
                let keep_alive = status < 400
                    && !busy_shed
                    && req_idx + 1 < MAX_KEEP_ALIVE_REQUESTS
                    && client_wants_keep_alive(http_version, &headers);
                let has_resp_retry = status == 429
                    && resp
                        .headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("retry-after"));
                let extra_rl = if has_resp_retry {
                    &[][..]
                } else {
                    &rl_headers[..]
                };
                let write_res =
                    write_response(&mut stream, resp, &request_id, extra_rl, is_head, keep_alive);
                let safe_logged_path =
                    crate::telemetry::normalize_safe_path(&logged_path, status, None, false);
                state.logger.log_request(
                    &request_id,
                    &method,
                    &safe_logged_path,
                    status,
                    duration_ms,
                    None,
                );
                state.telemetry.record_request(
                    &method,
                    &safe_logged_path,
                    status,
                    duration_ms,
                    None,
                    false,
                    None,
                );
                if status >= 500 || status == 429 {
                    state.notify_alert_monitor();
                }
                if write_res.is_err() || !keep_alive {
                    return;
                }
            }
            Err(err) => {
                let status = err.status;
                let code = err.code.clone();
                let safe_logged_path = crate::telemetry::normalize_safe_path(
                    &logged_path,
                    status,
                    Some(&code),
                    not_found_or_unmatched,
                );
                let html_err_resp = if prefers_html_error(&logged_path, &headers) {
                    let err_lang = resolve_request_lang(&[], &headers);
                    let err_city = resolve_request_city(&[], &headers);
                    let err_theme = resolve_request_theme(&[], &headers);
                    let html = crate::i18n::with_reader_lang(err_lang, || {
                        crate::areas::with_reader_city(err_city, || {
                            web_ui::with_reader_theme(err_theme, || {
                                web_ui::render_error_page(err.status, &err.code, &err.message)
                            })
                        })
                    });
                    let mut resp = HttpResponse::text(err.status, "text/html; charset=utf-8", html);
                    resp.headers.push((
                        "Content-Security-Policy".to_string(),
                        STRICT_ZERO_JS_CSP.to_string(),
                    ));
                    resp.headers.push((
                        "Cross-Origin-Opener-Policy".to_string(),
                        "same-origin".to_string(),
                    ));
                    resp.headers
                        .push(("Content-Language".to_string(), err_lang.code().to_string()));
                    resp.headers
                        .push(("Vary".to_string(), "Accept-Language, Cookie".to_string()));
                    Some(resp)
                } else {
                    None
                };
                let _ = write_error_with_override(
                    &mut stream,
                    &err,
                    html_err_resp,
                    &request_id,
                    &rl_headers,
                    is_head,
                );
                state.logger.log_request(
                    &request_id,
                    &method,
                    &safe_logged_path,
                    status,
                    duration_ms,
                    Some(&code),
                );
                state.telemetry.record_request(
                    &method,
                    &safe_logged_path,
                    status,
                    duration_ms,
                    Some(&code),
                    not_found_or_unmatched,
                    triggered_rl_bucket,
                );
                if status >= 500 || status == 429 {
                    state.notify_alert_monitor();
                }
                return;
            }
        }
    }
}

fn extract_compare_slugs(query: &[(String, String)]) -> Vec<String> {
    let mut slugs = Vec::new();
    for (k, v) in query {
        if k == "slugs" || k == "slug" {
            for part in v.split(',') {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    slugs.push(trimmed.to_string());
                }
            }
        }
    }
    for key in ["a", "b", "c", "d"] {
        if let Some(val) = query_get(query, key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                slugs.push(trimmed.to_string());
            }
        }
    }
    slugs
}

fn parse_calendar_year(query: &[(String, String)]) -> ApiResult<i32> {
    let Some(raw) = query_get(query, "year").map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(calendar::default_calendar_year());
    };
    raw.parse::<i32>().map_err(|_| {
        ApiError::bad_request("Calendar year must be a valid integer between 2020 and 2100.")
    })
}

fn ics_response(ics: String, filename: &str) -> HttpResponse {
    let mut resp = HttpResponse::text(200, "text/calendar; charset=utf-8", ics);
    resp.headers.push((
        "Content-Disposition".to_string(),
        format!("attachment; filename=\"{filename}\""),
    ));
    resp
}

fn run_ssr_calculator<F, R>(
    input: Option<&Value>,
    calc: F,
    render: R,
) -> ApiResult<HttpResponse>
where
    F: FnOnce(&Value) -> ApiResult<Value>,
    R: FnOnce(Option<&Value>, Option<&Value>, Option<&str>) -> ApiResult<String>,
{
    let Some(payload) = input else {
        return Ok(html_ok(render(None, None, None)?));
    };
    match calc(payload) {
        Ok(res) => Ok(html_ok(render(Some(payload), Some(&res), None)?)),
        Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => Err(err),
        Err(err) => Ok(html_ok(render(Some(payload), None, Some(&err.message))?)),
    }
}

fn dispatch(
    state: &AppState,
    kind: RouteKind,
    query: &[(String, String)],
    headers: &HashMap<String, String>,
    body: Option<&Value>,
    auth_ctx: Option<&AuthContext>,
) -> ApiResult<HttpResponse> {
    let empty_obj = json!({});
    let body_or_empty = body.unwrap_or(&empty_obj);
    let inm = headers.get("if-none-match").map(String::as_str);
    let accept = headers.get("accept").map(String::as_str);

    let viewer = if route_uses_ui_viewer(&kind) {
        resolve_ui_viewer(&state.db, headers)
    } else {
        None
    };
    let viewer_ref = viewer.as_ref();

    match kind {
        RouteKind::StaticCss(filename) => serve_static_css_asset(state, filename, query, headers),
        RouteKind::StaticAsset(filename) => {
            let (content_type, fallback): (&str, &[u8]) = match filename {
                "favicon.svg" => ("image/svg+xml", EMBED_FAVICON_SVG),
                "favicon.ico" => ("image/x-icon", EMBED_FAVICON_ICO),
                "og-card.png" => ("image/png", EMBED_OG_CARD_PNG),
                _ => return Err(ApiError::not_found("Asset not found")),
            };
            let disk_path = state.config.web_dir.join(filename);
            let bytes = std::fs::read(&disk_path).unwrap_or_else(|_| fallback.to_vec());
            let mut resp = HttpResponse {
                status: 200,
                content_type: Some(content_type.to_string()),
                body: bytes,
                headers: vec![(
                    "Cross-Origin-Resource-Policy".to_string(),
                    "cross-origin".to_string(),
                )],
            };
            if filename == "favicon.svg" {
                resp.headers.push((
                    "Content-Security-Policy".to_string(),
                    "default-src 'none'; sandbox".to_string(),
                ));
            }
            Ok(resp.with_public_etag_cc(
                inm,
                "public, max-age=86400, stale-while-revalidate=604800",
            ))
        }
        RouteKind::SpeculationRules => {
            let rules = json!({
                "prefetch": [
                    {
                        "where": {
                            "and": [
                                { "href_matches": "/*" },
                                { "not": { "href_matches": "/logout" } },
                                { "not": { "href_matches": "/logout/*" } },
                                { "not": { "href_matches": "/login" } },
                                { "not": { "href_matches": "/login/*" } },
                                { "not": { "href_matches": "/register" } },
                                { "not": { "href_matches": "/register/*" } },
                                { "not": { "href_matches": "/forgot-password" } },
                                { "not": { "href_matches": "/forgot-password/*" } },
                                { "not": { "href_matches": "/reset-password" } },
                                { "not": { "href_matches": "/reset-password/*" } },
                                { "not": { "href_matches": "/set-lang" } },
                                { "not": { "href_matches": "/set-lang/*" } },
                                { "not": { "href_matches": "/set-city" } },
                                { "not": { "href_matches": "/set-city/*" } },
                                { "not": { "href_matches": "/set-theme" } },
                                { "not": { "href_matches": "/set-theme/*" } },
                                { "not": { "href_matches": "/account" } },
                                { "not": { "href_matches": "/account/*" } },
                                { "not": { "href_matches": "/vault" } },
                                { "not": { "href_matches": "/vault/*" } },
                                { "not": { "href_matches": "/contribute" } },
                                { "not": { "href_matches": "/contribute/*" } },
                                { "not": { "href_matches": "/review" } },
                                { "not": { "href_matches": "/review/*" } },
                                { "not": { "href_matches": "/requests" } },
                                { "not": { "href_matches": "/requests/*" } },
                                { "not": { "href_matches": "/calendar.ics" } },
                                { "not": { "href_matches": "/calendar/event/*" } },
                                { "not": { "href_matches": "/llms.txt" } },
                                { "not": { "href_matches": "/llms-full.txt" } },
                                { "not": { "href_matches": "/openapi.json" } },
                                { "not": { "href_matches": "/sitemap.xml" } },
                                { "not": { "href_matches": "/robots.txt" } },
                                { "not": { "href_matches": "/*.md" } },
                                { "not": { "href_matches": "/*.ics" } },
                                { "not": { "href_matches": "/.well-known/*" } },
                                { "not": { "href_matches": "/api/*" } },
                                { "not": { "selector_matches": "[rel~=nofollow]" } }
                            ]
                        },
                        "eagerness": "moderate"
                    }
                ]
            });
            let body = serde_json::to_vec(&rules).unwrap_or_default();
            let resp = HttpResponse {
                status: 200,
                content_type: Some("application/speculationrules+json; charset=utf-8".to_string()),
                body,
                headers: vec![(
                    "Cross-Origin-Resource-Policy".to_string(),
                    "cross-origin".to_string(),
                )],
            };
            Ok(resp.with_public_etag_cc(inm, "public, max-age=3600, stale-while-revalidate=86400"))
        }
        RouteKind::SecurityTxt => {
            let body = "Contact: https://github.com/Pieter-devries/japanhandbook/security/advisories/new\n\
                        Expires: 2027-12-15T23:59:59Z\n\
                        Preferred-Languages: en, ja\n\
                        Canonical: https://japanhandbook.jp/.well-known/security.txt\n\
                        Policy: https://github.com/Pieter-devries/japanhandbook/blob/main/SECURITY.md\n";
            let mut resp = HttpResponse::text(200, "text/plain; charset=utf-8", body.to_string());
            resp.headers.push((
                "Cross-Origin-Resource-Policy".to_string(),
                "cross-origin".to_string(),
            ));
            Ok(resp.with_public_etag_cc(inm, "public, max-age=86400"))
        }
        RouteKind::UiHome => {
            if prefers_markdown_over_html(query, accept) {
                let txt = guides::render_llms_txt(&state.db)?;
                return Ok(markdown_agent_response(txt, inm));
            }
            let q = query_get(query, "q").unwrap_or("");
            let exact = query_get(query, "exact") == Some("1");
            Ok(html_ok_negotiated(
                web_ui::render_home_page(&state.db, q, exact, viewer_ref)?,
                "/llms.txt",
            ))
        }
        RouteKind::UiGuidesIndex => {
            let q = query_get(query, "q").unwrap_or("").trim();
            if prefers_markdown_over_html(query, accept) {
                let res = if q.is_empty() {
                    guides::list_guides(&state.db, &guides::GuideFilters::default())?
                } else {
                    let matched = guides::search_guides_matched(&state.db, q)?;
                    json!({ "total": matched.len(), "guides": matched })
                };
                return Ok(markdown_agent_response(
                    guides::render_guides_index_markdown(&res),
                    inm,
                ));
            }
            let view = query_get(query, "view").unwrap_or("compact");
            let alt_md = if q.is_empty() {
                "/api/v1/guides?format=md".to_string()
            } else {
                format!("/guides?q={}&format=md", web_ui::url_enc(q))
            };
            Ok(html_ok_negotiated(
                web_ui::render_guides_index_page(&state.db, q, view, viewer_ref)?,
                &alt_md,
            ))
        }
        RouteKind::UiTopicHub(category) => Ok(html_ok(web_ui::render_topic_hub_page(
            &state.db,
            &category,
            viewer_ref,
        )?)),
        RouteKind::UiJourney(slug) => Ok(html_ok(web_ui::render_journey_page(
            &state.db,
            &slug,
            viewer_ref,
        )?)),
        RouteKind::UiGuide(slug) => {
            let g = guides::get_guide_by_slug(&state.db, &slug)?;
            if prefers_markdown_over_html(query, accept) {
                return Ok(markdown_agent_response(guides::render_guide_markdown(&g), inm));
            }
            let alt_md = format!("/api/v1/guides/{}.md", g.slug);
            Ok(html_ok_negotiated(
                web_ui::render_guide_page(&state.db, &g.slug, viewer_ref)?,
                &alt_md,
            ))
        }
        RouteKind::UiAreasIndex => {
            let pref = query_get(query, "pref");
            Ok(html_ok(web_ui::render_areas_index_page(pref, viewer_ref)?))
        }
        RouteKind::UiAreaCompare => {
            let requested = extract_compare_slugs(query);
            let slug_refs: Vec<&str> = requested.iter().map(String::as_str).collect();
            let (comparison, err_msg) = match areas::compare_areas(&slug_refs) {
                Ok(val) => (val, None),
                Err(err) if err.status >= 500 => return Err(err),
                Err(err) => (areas::compare_areas(&[])?, Some(err.message)),
            };
            let selected_slugs: Vec<String> = comparison
                .get("selected_slugs")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            Ok(html_ok(web_ui_extras::render_areas_compare_page(
                &comparison,
                &selected_slugs,
                err_msg.as_deref(),
                viewer_ref,
            )?))
        }
        RouteKind::UiAreaDetail(slug) => {
            let area = areas::find_area(&slug)
                .ok_or_else(|| ApiError::not_found(format!("Area '{slug}' not found")))?;
            if prefers_markdown_over_html(query, accept) {
                return Ok(markdown_agent_response(areas::render_area_markdown(area), inm));
            }
            let alt_md = format!("/api/v1/areas/{}.md", area.slug);
            Ok(html_ok_negotiated(
                web_ui::render_area_detail_page(&area.slug, viewer_ref)?,
                &alt_md,
            ))
        }
        RouteKind::UiSetCity => {
            verify_same_origin_browser_request(headers)?;
            let next = sanitize_pref_redirect_next(query_get(query, "next"));
            let city_slug = query_get(query, "city")
                .map(str::trim)
                .filter(|c| !c.is_empty() && !c.eq_ignore_ascii_case("clear"))
                .and_then(areas::find_area)
                .map(|a| a.slug.as_str());
            let mut resp = HttpResponse::redirect_found(&next);
            resp.headers.push((
                "Set-Cookie".to_string(),
                build_city_cookie(city_slug, headers, &state.config),
            ));
            resp.headers.push((
                "X-Robots-Tag".to_string(),
                "noindex, nofollow".to_string(),
            ));
            Ok(resp)
        }
        RouteKind::UiSetLang => {
            verify_same_origin_browser_request(headers)?;
            let next = sanitize_pref_redirect_next(query_get(query, "next"));
            let lang_opt = query_get(query, "lang")
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("clear"))
                .and_then(crate::i18n::ReaderLang::from_code);
            let mut resp = HttpResponse::redirect_found(&next);
            resp.headers.push((
                "Set-Cookie".to_string(),
                build_lang_cookie(lang_opt, headers, &state.config),
            ));
            resp.headers.push((
                "X-Robots-Tag".to_string(),
                "noindex, nofollow".to_string(),
            ));
            Ok(resp)
        }
        RouteKind::UiSetTheme => {
            verify_same_origin_browser_request(headers)?;
            let next = sanitize_pref_redirect_next(query_get(query, "next"));
            let theme_opt = query_get(query, "theme")
                .map(str::trim)
                .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("clear"))
                .and_then(web_ui::ReaderTheme::from_code);
            let mut resp = HttpResponse::redirect_found(&next);
            resp.headers.push((
                "Set-Cookie".to_string(),
                build_theme_cookie(theme_opt, headers, &state.config),
            ));
            resp.headers.push((
                "X-Robots-Tag".to_string(),
                "noindex, nofollow".to_string(),
            ));
            Ok(resp)
        }
        RouteKind::UiPacketsIndex => Ok(html_ok(web_ui::render_packets_index_page(viewer_ref)?)),
        RouteKind::UiPacketDetail(slug) => {
            let packet = packets::find_packet(&slug)
                .ok_or_else(|| ApiError::not_found(format!("Packet '{slug}' not found")))?;
            if prefers_markdown_over_html(query, accept) {
                return Ok(markdown_agent_response(
                    packets::render_packet_markdown(packet),
                    inm,
                ));
            }
            let alt_md = format!("/api/v1/packets/{}.md", packet.slug);
            Ok(html_ok_negotiated(
                web_ui::render_packet_detail_page(&packet.slug, viewer_ref)?,
                &alt_md,
            ))
        }
        RouteKind::UiToolsIndex => Ok(html_ok(web_ui::render_tools_index_page(viewer_ref)?)),
        RouteKind::UiToolPrPointsGet => Ok(html_ok(web_ui::render_pr_points_page(
            None, None, None, viewer_ref,
        )?)),
        RouteKind::UiToolPrPointsPost => {
            run_ssr_calculator(Some(body_or_empty), tools::calculate_pr_points, |p, r, e| {
                web_ui::render_pr_points_page(p, r, e, viewer_ref)
            })
        }
        RouteKind::UiToolTaxResidencyGet => Ok(html_ok(web_ui::render_tax_residency_page(
            None, None, None, viewer_ref,
        )?)),
        RouteKind::UiToolTaxResidencyPost => {
            run_ssr_calculator(Some(body_or_empty), tools::check_tax_residency, |p, r, e| {
                web_ui::render_tax_residency_page(p, r, e, viewer_ref)
            })
        }
        RouteKind::UiToolMoveoutCostGet => Ok(html_ok(web_ui::render_moveout_cost_page(
            None, None, None, viewer_ref,
        )?)),
        RouteKind::UiToolMoveoutCostPost => run_ssr_calculator(
            Some(body_or_empty),
            tools::estimate_moveout_cost,
            |p, r, e| web_ui::render_moveout_cost_page(p, r, e, viewer_ref),
        ),
        RouteKind::UiToolLoanFinderGet => Ok(html_ok(web_ui::render_loan_finder_page(
            None, None, None, viewer_ref,
        )?)),
        RouteKind::UiToolLoanFinderPost => {
            run_ssr_calculator(Some(body_or_empty), tools::find_loans, |p, r, e| {
                web_ui::render_loan_finder_page(p, r, e, viewer_ref)
            })
        }
        RouteKind::UiToolTakeHomeGet => {
            let has_calc_params = query.iter().any(|(k, _)| !is_non_calc_query_param(k));
            if has_calc_params {
                let prefill = web_ui::parse_calculator_form_to_json(query);
                run_ssr_calculator(Some(&prefill), salary_tax::calculate_take_home, |p, r, e| {
                    web_ui_extras::render_take_home_page(p, r, e, viewer_ref)
                })
            } else {
                Ok(html_ok(web_ui_extras::render_take_home_page(
                    None, None, None, viewer_ref,
                )?))
            }
        }
        RouteKind::UiToolTakeHomePost => {
            run_ssr_calculator(Some(body_or_empty), salary_tax::calculate_take_home, |p, r, e| {
                web_ui_extras::render_take_home_page(p, r, e, viewer_ref)
            })
        }
        RouteKind::UiToolFurusatoGet => {
            let has_calc_params = query.iter().any(|(k, v)| {
                if k == "mode" {
                    let m = v.trim().to_ascii_lowercase();
                    !m.is_empty()
                        && !matches!(
                            m.as_str(),
                            "quick"
                                | "salary"
                                | "estimate"
                                | "gensen"
                                | "slip"
                                | "gensen_choshuhyo"
                                | "exact"
                        )
                } else {
                    !is_non_calc_query_param(k)
                }
            });
            if has_calc_params {
                let prefill = web_ui::parse_calculator_form_to_json(query);
                run_ssr_calculator(
                    Some(&prefill),
                    furusato::calculate_furusato_limit,
                    |p, r, e| web_ui_extras::render_furusato_page(p, r, e, viewer_ref),
                )
            } else {
                let mode_prefill = query
                    .iter()
                    .any(|(k, _)| k == "mode")
                    .then(|| web_ui::parse_calculator_form_to_json(query));
                Ok(html_ok(web_ui_extras::render_furusato_page(
                    mode_prefill.as_ref(),
                    None,
                    None,
                    viewer_ref,
                )?))
            }
        }
        RouteKind::UiToolFurusatoPost => {
            run_ssr_calculator(
                Some(body_or_empty),
                furusato::calculate_furusato_limit,
                |p, r, e| web_ui_extras::render_furusato_page(p, r, e, viewer_ref),
            )
        }
        RouteKind::UiToolMoveinCostGet => {
            let has_calc_params = query.iter().any(|(k, _)| !is_non_calc_query_param(k));
            if has_calc_params {
                let prefill = web_ui::parse_calculator_form_to_json(query);
                run_ssr_calculator(Some(&prefill), movein_cost::estimate_movein_cost, |p, r, e| {
                    web_ui_extras::render_movein_cost_page(p, r, e, viewer_ref)
                })
            } else {
                Ok(html_ok(web_ui_extras::render_movein_cost_page(
                    None, None, None, viewer_ref,
                )?))
            }
        }
        RouteKind::UiToolMoveinCostPost => run_ssr_calculator(
            Some(body_or_empty),
            movein_cost::estimate_movein_cost,
            |p, r, e| web_ui_extras::render_movein_cost_page(p, r, e, viewer_ref),
        ),
        RouteKind::UiToolMailDecoder => {
            let params = web_ui::parse_multi_form_to_json(query);
            match mail_decoder::decode_mail_query(&params) {
                Ok(payload) => Ok(html_ok(web_ui_extras::render_mail_decoder_page(
                    &payload, None, viewer_ref,
                )?)),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => Err(err),
                Err(err) => {
                    let mut stripped = params;
                    if let Some(obj) = stripped.as_object_mut() {
                        if err.status == 404 {
                            obj.remove("doc");
                            obj.remove("id");
                        } else {
                            obj.remove("category");
                        }
                    }
                    let fallback = mail_decoder::decode_mail_query(&stripped)
                        .or_else(|_| mail_decoder::decode_mail_query(&json!({})))?;
                    Ok(html_ok(web_ui_extras::render_mail_decoder_page(
                        &fallback,
                        Some(&err.message),
                        viewer_ref,
                    )?))
                }
            }
        }
        RouteKind::UiToolMedicineChecker => {
            let params = web_ui::parse_multi_form_to_json(query);
            match medicine_checker::check_medicine_query(&params) {
                Ok(payload) => Ok(html_ok(web_ui_extras::render_medicine_checker_page(
                    &payload, None, viewer_ref,
                )?)),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => Err(err),
                Err(err) => {
                    let mut stripped = params;
                    if let Some(obj) = stripped.as_object_mut() {
                        if err.status == 404 {
                            obj.remove("med");
                            obj.remove("id");
                        } else {
                            obj.remove("category");
                            obj.remove("verdict");
                        }
                    }
                    let fallback = medicine_checker::check_medicine_query(&stripped)
                        .or_else(|_| medicine_checker::check_medicine_query(&json!({})))?;
                    Ok(html_ok(web_ui_extras::render_medicine_checker_page(
                        &fallback,
                        Some(&err.message),
                        viewer_ref,
                    )?))
                }
            }
        }
        RouteKind::UiToolFormHelperGet | RouteKind::UiToolFormHelperPost => {
            let params = if matches!(kind, RouteKind::UiToolFormHelperPost) {
                body_or_empty.clone()
            } else {
                web_ui::parse_calculator_form_to_json(query)
            };
            match form_helper::query_form_helper(&params) {
                Ok(payload) => Ok(html_ok(web_ui_extras::render_form_helper_page(
                    Some(&params),
                    &payload,
                    None,
                    viewer_ref,
                )?)),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => Err(err),
                Err(err) => {
                    let fallback = form_helper::query_form_helper(&json!({}))?;
                    Ok(html_ok(web_ui_extras::render_form_helper_page(
                        Some(&params),
                        &fallback,
                        Some(&err.message),
                        viewer_ref,
                    )?))
                }
            }
        }
        RouteKind::UiPhrases => {
            let q = query_get(query, "q");
            let category = query_get(query, "category").or_else(|| query_get(query, "topic"));
            let payload = phrases::filter_phrases(q, category);
            Ok(html_ok(web_ui_extras::render_phrases_page(
                &payload,
                viewer_ref,
            )?))
        }
        RouteKind::UiCalendar => {
            let filter = query_get(query, "filter").or_else(|| query_get(query, "category"));
            let kind_f = query_get(query, "kind");
            let q = query_get(query, "q");
            let event_date = query_get(query, "event_date");
            let (payload, err_msg) = match calendar::list_deadlines_json(filter, kind_f, q) {
                Ok(val) => (val, None),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => {
                    return Err(err);
                }
                Err(err) => {
                    let fallback = calendar::list_deadlines_json(None, kind_f, q)
                        .or_else(|_| calendar::list_deadlines_json(filter, None, q))
                        .or_else(|_| calendar::list_deadlines_json(None, None, q))?;
                    (fallback, Some(err.message))
                }
            };
            Ok(html_ok(web_ui_extras::render_calendar_page(
                &payload,
                event_date,
                err_msg.as_deref(),
                viewer_ref,
            )?))
        }
        RouteKind::CalendarIcs => {
            let filter = query_get(query, "filter").or_else(|| query_get(query, "category"));
            let year = parse_calendar_year(query)?;
            let ics = calendar::render_calendar_ics(filter, None, year)?;
            Ok(ics_response(ics, "japanhandbook-deadlines.ics").with_public_etag(inm))
        }
        RouteKind::CalendarEventIcs(id) => {
            let item = calendar::find_deadline(&id).ok_or_else(|| {
                ApiError::not_found(format!("Calendar deadline '{id}' not found."))
            })?;
            let date_opt = query_get(query, "date")
                .or_else(|| query_get(query, "event_date"))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let ics = if item.kind == "life_event" {
                let Some(date) = date_opt else {
                    return Err(ApiError::bad_request(
                        "?date=YYYY-MM-DD is required for life_event deadlines.",
                    ));
                };
                calendar::render_relative_ics(&item.id, date)?
            } else {
                let year = parse_calendar_year(query)?;
                calendar::render_calendar_ics(None, Some(&item.id), year)?
            };
            Ok(ics_response(ics, &format!("{}.ics", item.id)).with_public_etag(inm))
        }
        RouteKind::UiChecklist => {
            let profile_val = web_ui::parse_multi_form_to_json(query);
            match checklist::build_checklist(&state.db, &profile_val) {
                Ok(payload) => Ok(html_ok(web_ui_extras::render_checklist_page(
                    &payload, None, viewer_ref,
                )?)),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => Err(err),
                Err(err) => {
                    let empty = checklist::build_checklist(&state.db, &json!({}))?;
                    Ok(html_ok(web_ui_extras::render_checklist_page(
                        &empty,
                        Some(&err.message),
                        viewer_ref,
                    )?))
                }
            }
        }
        RouteKind::UiCounter(slug, idx) => Ok(html_ok(web_ui::render_counter_page(
            &state.db,
            &slug,
            idx,
            query_get(query, "from"),
        )?)),
        RouteKind::UiScamCheckGet => {
            let situation = query_get(query, "situation");
            let prefill = (query.len() > 1).then(|| web_ui::parse_multi_form_to_json(query));
            Ok(html_ok(web_ui::render_scam_check_page(
                &state.db,
                situation,
                prefill.as_ref(),
                None,
                viewer_ref,
            )?))
        }
        RouteKind::UiScamCheckPost => Ok(html_ok(web_ui::render_scam_check_page(
            &state.db,
            None,
            None,
            Some(body_or_empty),
            viewer_ref,
        )?)),
        RouteKind::UiRequests => {
            let sort = query_get(query, "sort").unwrap_or("votes");
            Ok(html_ok(web_ui::render_requests_page(
                &state.db,
                sort,
                None,
                viewer_ref,
            )?))
        }
        RouteKind::UiRequestsPost => {
            if viewer_ref.is_some() {
                let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
                Ok(html_ok(web_ui::handle_requests_post(
                    &state.db,
                    body_or_empty,
                    Some(v),
                )?))
            } else {
                verify_same_origin_browser_request(headers)?;
                Ok(html_ok(web_ui::handle_requests_post(
                    &state.db,
                    body_or_empty,
                    None,
                )?))
            }
        }
        RouteKind::UiRequestVotePost(id) => {
            let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
            let _ = requests::vote_info_request(
                &state.db,
                &id,
                &v.auth.user.id,
                Some(body_or_empty),
            )?;
            let sort = body_or_empty
                .get("sort")
                .and_then(Value::as_str)
                .or_else(|| query_get(query, "sort"))
                .unwrap_or("votes");
            let target = if sort == "recent" {
                "/requests?sort=recent"
            } else {
                "/requests"
            };
            Ok(HttpResponse::redirect(target))
        }
        RouteKind::UiVault => Ok(html_ok(web_ui::render_vault_page(&state.db, viewer_ref)?)),
        RouteKind::UiLoginGet => {
            let next_raw = query_get(query, "next");
            let next_target = safe_auth_next(next_raw);
            if viewer_ref.is_some() {
                return Ok(HttpResponse::redirect(&next_target));
            }
            let next_prop = next_raw
                .filter(|s| !s.trim().is_empty())
                .map(|_| next_target.as_str());
            let reset_notice = if query_get(query, "reset") == Some("1") {
                Some(match crate::i18n::current_reader_lang() {
                    crate::i18n::ReaderLang::Ja => {
                        "パスワードを更新しました。新しいパスワードでサインインしてください。有効なセッションとAPIキーは無効化されました。"
                    }
                    crate::i18n::ReaderLang::ZhHans => {
                        "密码已更新，请使用新密码登录。所有有效会话和 API 密钥均已吊销。"
                    }
                    crate::i18n::ReaderLang::En => {
                        "Your password has been updated. Please sign in with your new password. Active sessions and API keys have been revoked."
                    }
                })
            } else {
                None
            };
            Ok(html_ok(web_ui::render_login_page_with_notice(
                None,
                reset_notice,
                "",
                next_prop,
            )?))
        }
        RouteKind::UiLoginPost => {
            verify_same_origin_browser_request(headers)?;
            let email = body_or_empty
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let next_raw = body_or_empty
                .get("next")
                .and_then(Value::as_str)
                .or_else(|| query_get(query, "next"));
            let next_target = safe_auth_next(next_raw);
            let next_prop = next_raw
                .filter(|s| !s.trim().is_empty())
                .map(|_| next_target.as_str());
            match auth::login_user_with_limiter(
                &state.db,
                &state.config,
                body_or_empty,
                Some(&state.account_login_limiter),
            ) {
                Ok((_, token)) => {
                    revoke_request_session_cookies(&state.db, headers);
                    let mut resp = HttpResponse::redirect(&next_target);
                    let max_age = state.config.session_ttl_hours.saturating_mul(3600);
                    resp.headers.push((
                        "Set-Cookie".to_string(),
                        build_session_cookie(&token, max_age, headers, &state.config),
                    ));
                    Ok(resp)
                }
                Err(err) => {
                    let mut resp = html_ok(web_ui::render_login_page(
                        Some(&err.message),
                        email,
                        next_prop,
                    )?);
                    if err.status == 429 {
                        resp.status = 429;
                        resp.headers.extend(err.headers);
                    }
                    Ok(resp)
                }
            }
        }
        RouteKind::UiRegisterGet => {
            let next_raw = query_get(query, "next");
            let next_target = safe_auth_next(next_raw);
            if viewer_ref.is_some() {
                return Ok(HttpResponse::redirect(&next_target));
            }
            let next_prop = next_raw
                .filter(|s| !s.trim().is_empty())
                .map(|_| next_target.as_str());
            Ok(html_ok(web_ui::render_register_page(
                None, "", "", next_prop,
            )?))
        }
        RouteKind::UiRegisterPost => {
            verify_same_origin_browser_request(headers)?;
            let email = body_or_empty
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let display_name = body_or_empty
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let next_raw = body_or_empty
                .get("next")
                .and_then(Value::as_str)
                .or_else(|| query_get(query, "next"));
            let next_target = safe_auth_next(next_raw);
            let next_prop = next_raw
                .filter(|s| !s.trim().is_empty())
                .map(|_| next_target.as_str());
            match auth::register_user(&state.db, &state.config, body_or_empty) {
                Ok((_, token)) => {
                    revoke_request_session_cookies(&state.db, headers);
                    let mut resp = HttpResponse::redirect(&next_target);
                    let max_age = state.config.session_ttl_hours.saturating_mul(3600);
                    resp.headers.push((
                        "Set-Cookie".to_string(),
                        build_session_cookie(&token, max_age, headers, &state.config),
                    ));
                    Ok(resp)
                }
                Err(err) => Ok(html_ok(web_ui::render_register_page(
                    Some(&err.message),
                    email,
                    display_name,
                    next_prop,
                )?)),
            }
        }
        RouteKind::UiForgotPasswordGet => Ok(html_ok(web_ui::render_forgot_password_page(
            state.config.email_enabled(),
            &state.config.email_reply_to,
            None,
            None,
            "",
        )?)),
        RouteKind::UiForgotPasswordPost => {
            verify_same_origin_browser_request(headers)?;
            let email = body_or_empty
                .get("email")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !state.config.email_enabled() {
                let mut resp = html_ok(web_ui::render_forgot_password_page(
                    false,
                    &state.config.email_reply_to,
                    None,
                    None,
                    email,
                )?);
                resp.status = 503;
                return Ok(resp);
            }
            let lang = crate::i18n::current_reader_lang();
            match enqueue_password_reset(state, body_or_empty, lang) {
                Ok(()) => {
                    let sent_notice = match lang {
                        crate::i18n::ReaderLang::Ja => {
                            "ご入力のメールアドレスに該当するアカウントがある場合は、パスワード再設定リンクを送信しました。"
                        }
                        crate::i18n::ReaderLang::ZhHans => {
                            "如果该邮箱对应的账户存在，我们已向您发送密码重置链接。"
                        }
                        crate::i18n::ReaderLang::En => {
                            "If an account with that email exists, we have sent a password reset link."
                        }
                    };
                    Ok(html_ok(web_ui::render_forgot_password_page(
                        true,
                        &state.config.email_reply_to,
                        None,
                        Some(sent_notice),
                        "",
                    )?))
                }
                Err(err) if err.status == 503 => {
                    let mut resp = html_ok(web_ui::render_forgot_password_page(
                        false,
                        &state.config.email_reply_to,
                        None,
                        None,
                        email,
                    )?);
                    resp.status = 503;
                    Ok(resp)
                }
                Err(err) => Ok(html_ok(web_ui::render_forgot_password_page(
                    true,
                    &state.config.email_reply_to,
                    Some(&err.message),
                    None,
                    email,
                )?)),
            }
        }
        RouteKind::UiResetPasswordGet => {
            let token = query_get(query, "token");
            let valid = token.is_some_and(|t| auth::verify_password_reset_token(&state.db, t));
            let mut resp = html_ok(web_ui::render_reset_password_page(token, valid, None)?);
            // Use `same-origin` rather than `no-referrer`: it still prevents `?token=` from leaking
            // to any third-party origin in Referer, while preserving the real `Origin` header on
            // same-origin form POSTs (browsers send `Origin: null` under `no-referrer`).
            resp.headers
                .push(("Referrer-Policy".to_string(), "same-origin".to_string()));
            Ok(resp)
        }
        RouteKind::UiResetPasswordPost => {
            verify_same_origin_browser_request(headers)?;
            let token = body_or_empty
                .get("token")
                .and_then(Value::as_str)
                .map(str::trim);
            let reset_payload = json!({
                "token": token.unwrap_or(""),
                "password": body_or_empty
                    .get("password")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                "password_confirm": body_or_empty
                    .get("password_confirm")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            });
            match auth::complete_password_reset(&state.db, &reset_payload) {
                Ok(()) => {
                    revoke_request_session_cookies(&state.db, headers);
                    let lang = crate::i18n::current_reader_lang();
                    let redirect_to = if lang == crate::i18n::ReaderLang::En {
                        "/login?reset=1".to_string()
                    } else {
                        format!("/login?reset=1&lang={}", lang.code())
                    };
                    let mut resp = HttpResponse::redirect(&redirect_to);
                    resp.headers.push((
                        "Clear-Site-Data".to_string(),
                        "\"cookies\", \"storage\", \"cache\"".to_string(),
                    ));
                    if is_forwarded_https(headers, &state.config) {
                        resp.headers.push((
                            "Set-Cookie".to_string(),
                            "jp_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure"
                                .to_string(),
                        ));
                    }
                    resp.headers.push((
                        "Set-Cookie".to_string(),
                        build_session_cookie("", 0, headers, &state.config),
                    ));
                    resp.headers
                        .push(("Referrer-Policy".to_string(), "same-origin".to_string()));
                    Ok(resp)
                }
                Err(err) => {
                    let valid = err.code != "INVALID_RESET_TOKEN"
                        && token.is_some_and(|t| auth::verify_password_reset_token(&state.db, t));
                    let mut resp = html_ok(web_ui::render_reset_password_page(
                        token,
                        valid,
                        Some(&err.message),
                    )?);
                    resp.headers
                        .push(("Referrer-Policy".to_string(), "same-origin".to_string()));
                    Ok(resp)
                }
            }
        }
        RouteKind::UiLogoutPost => {
            if viewer_ref.is_some() {
                let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
                if let Some(sid) = &v.auth.session_id {
                    let _ = auth::logout_session(&state.db, sid);
                }
                revoke_request_session_cookies(&state.db, headers);
            } else {
                verify_same_origin_browser_request(headers)?;
            }
            let mut resp = HttpResponse::redirect("/");
            resp.headers.push((
                "Clear-Site-Data".to_string(),
                "\"cookies\", \"storage\", \"cache\"".to_string(),
            ));
            if is_forwarded_https(headers, &state.config) {
                resp.headers.push((
                    "Set-Cookie".to_string(),
                    "jp_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0; Secure".to_string(),
                ));
            }
            resp.headers.push((
                "Set-Cookie".to_string(),
                build_session_cookie("", 0, headers, &state.config),
            ));
            Ok(resp)
        }
        RouteKind::UiAccountGet => {
            let Some(v) = viewer_ref else {
                return Ok(HttpResponse::redirect("/login?next=%2Faccount"));
            };
            Ok(html_ok(web_ui::render_account_page(
                &state.db, v, None, None,
            )?))
        }
        RouteKind::UiAccountApiKeyCreate => {
            let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
            let key_name = body_or_empty
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let map_scope = |s: &str| {
                if s.trim() == "guides:read" {
                    "public:read".to_string()
                } else {
                    s.trim().to_string()
                }
            };
            let submitted_scopes: Vec<String> = match body_or_empty.get("scopes") {
                Some(Value::Array(arr)) => arr
                    .iter()
                    .filter_map(Value::as_str)
                    .map(map_scope)
                    .filter(|s| !s.is_empty())
                    .collect(),
                Some(Value::String(s)) => {
                    let mapped = map_scope(s);
                    if mapped.is_empty() {
                        Vec::new()
                    } else {
                        vec![mapped]
                    }
                }
                _ => Vec::new(),
            };
            let scopes = if submitted_scopes.is_empty() {
                vec!["public:read".to_string(), "proposals:write".to_string()]
            } else {
                submitted_scopes
            };
            let payload = json!({
                "name": key_name,
                "scopes": scopes,
            });
            match auth::create_api_key(&state.db, &v.auth.user.id, &payload) {
                Ok((_, secret)) => Ok(html_ok(web_ui::render_account_page(
                    &state.db,
                    v,
                    Some(&secret),
                    None,
                )?)),
                Err(err) => Ok(html_ok(web_ui::render_account_page(
                    &state.db,
                    v,
                    None,
                    Some(&err.message),
                )?)),
            }
        }
        RouteKind::UiAccountApiKeyRevoke => {
            let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
            let key_id = body_or_empty
                .get("key_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !key_id.is_empty() {
                let _ = auth::revoke_api_key(&state.db, &v.auth.user.id, key_id);
            }
            Ok(HttpResponse::redirect("/account"))
        }
        RouteKind::UiContributeGet => {
            let target = query_get(query, "guide").or_else(|| query_get(query, "slug"));
            Ok(html_ok(web_ui::render_contribute_page(
                &state.db, viewer_ref, target, None, None,
            )?))
        }
        RouteKind::UiContributePost => {
            let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
            Ok(html_ok(web_ui::handle_contribute_post(
                &state.db,
                v,
                body_or_empty,
            )?))
        }
        RouteKind::UiReviewGet => Ok(html_ok(web_ui::render_review_page(
            &state.db, viewer_ref, None,
        )?)),
        RouteKind::UiReviewActionPost(id) => {
            let v = verify_ui_csrf(viewer_ref, body_or_empty)?;
            if v.auth.user.role != "maintainer" {
                return Err(ApiError::forbidden("Maintainer access required"));
            }
            let action = body_or_empty
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("");
            let note = body_or_empty
                .get("review_note")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let expected_updated_at = body_or_empty
                .get("expected_updated_at")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let review_payload = json!({
                "action": action,
                "review_note": note,
                "expected_updated_at": expected_updated_at,
            });
            match proposals::review_proposal(&state.db, &id, &v.auth.user.id, &review_payload) {
                Ok(_) => Ok(HttpResponse::redirect("/review")),
                Err(err) => Ok(html_ok(web_ui::render_review_page(
                    &state.db,
                    Some(v),
                    Some(&err.message),
                )?)),
            }
        }
        RouteKind::UiAbout => Ok(html_ok(web_ui::render_about_page(viewer_ref)?)),
        RouteKind::UiDevelopers => Ok(html_ok(web_ui::render_developers_page(viewer_ref)?)),
        RouteKind::Health => Ok(HttpResponse::json(
            200,
            &json!({
                "status": "ok",
                "runtime": "rust",
                "my_number_policy": "strictly_prohibited",
            }),
        )),
        RouteKind::RobotsTxt => {
            let origin = canonical_site_origin(headers, &state.config);
            let txt = guides::render_robots_txt(&origin);
            let mut base = HttpResponse::text(200, "text/plain; charset=utf-8", txt);
            base.headers.push((
                "Cross-Origin-Resource-Policy".to_string(),
                "cross-origin".to_string(),
            ));
            let resp = base.with_public_etag_cc(inm, "public, max-age=3600");
            Ok(resp)
        }
        RouteKind::SitemapXml => {
            let origin = canonical_site_origin(headers, &state.config);
            let xml = guides::render_sitemap_xml(&state.db, &origin)?;
            let mut base = HttpResponse::text(200, "application/xml; charset=utf-8", xml);
            base.headers.push((
                "Cross-Origin-Resource-Policy".to_string(),
                "cross-origin".to_string(),
            ));
            let resp =
                base.with_public_etag_cc(inm, "public, max-age=300, stale-while-revalidate=3600");
            Ok(resp)
        }
        RouteKind::LlmsTxt => {
            let guides_arc = guides::cached_all_guides(&state.db)?;
            let guides_weak = Arc::downgrade(&guides_arc);
            let (raw, gz, tag) = {
                let mut cache = state.llms_cache.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = cache
                    .as_ref()
                    .filter(|e| e.guides_weak.strong_count() > 0 && e.guides_weak.ptr_eq(&guides_weak))
                {
                    (
                        Arc::clone(&entry.raw),
                        Arc::clone(&entry.gzip),
                        entry.etag.clone(),
                    )
                } else {
                    let txt = guides::render_llms_txt(&state.db)?;
                    let raw_bytes = txt.into_bytes();
                    let gz_bytes = crate::wire_opt::gzip_compress(&raw_bytes);
                    let tag = format!("W/\"{}\"", &sha256_hex(&raw_bytes)[..24]);
                    let arc_raw = Arc::new(raw_bytes);
                    let arc_gz = Arc::new(gz_bytes);
                    *cache = Some(CachedLlmsTxt {
                        guides_weak,
                        raw: Arc::clone(&arc_raw),
                        gzip: Arc::clone(&arc_gz),
                        etag: tag.clone(),
                    });
                    (arc_raw, arc_gz, tag)
                }
            };
            let cc = "public, max-age=300, stale-while-revalidate=3600";
            if let Some(inm_val) = inm {
                let strong_tag = tag.strip_prefix("W/").unwrap_or(&tag);
                if inm_val
                    .split(',')
                    .map(str::trim)
                    .any(|cand| cand == tag || cand == strong_tag || cand == "*")
                {
                    return Ok(HttpResponse::not_modified(
                        &tag,
                        cc,
                        vec![
                            ("Vary".to_string(), "Accept-Encoding".to_string()),
                            (
                                "Cross-Origin-Resource-Policy".to_string(),
                                "cross-origin".to_string(),
                            ),
                        ],
                    ));
                }
            }
            let use_gz = client_accepts_gzip(headers) && gz.len() + 24 < raw.len();
            let mut resp = HttpResponse {
                status: 200,
                content_type: Some("text/plain; charset=utf-8".to_string()),
                body: if use_gz {
                    gz.as_ref().clone()
                } else {
                    raw.as_ref().clone()
                },
                headers: Vec::new(),
            };
            resp.headers.push(("ETag".to_string(), tag));
            resp.headers.push(("Cache-Control".to_string(), cc.to_string()));
            resp.headers
                .push(("Vary".to_string(), "Accept-Encoding".to_string()));
            resp.headers.push((
                "Cross-Origin-Resource-Policy".to_string(),
                "cross-origin".to_string(),
            ));
            if use_gz {
                resp.headers
                    .push(("Content-Encoding".to_string(), "gzip".to_string()));
            }
            Ok(resp)
        }
        RouteKind::LlmsFullTxt => {
            let txt = guides::render_llms_full_txt(&state.db)?;
            Ok(markdown_agent_response(txt, inm))
        }
        RouteKind::OpenApi => {
            let spec = guides::render_openapi_spec();
            let mut base = HttpResponse::json(200, &spec);
            base.headers.push((
                "Cross-Origin-Resource-Policy".to_string(),
                "cross-origin".to_string(),
            ));
            Ok(base.with_public_etag_cc(inm, "public, max-age=300, stale-while-revalidate=3600"))
        }
        RouteKind::AgentFactApi => {
            let q = query_get(query, "q").unwrap_or("");
            let pref = query_get(query, "prefecture").or_else(|| query_get(query, "pref"));
            let fact = guides::answer_agent_fact(&state.db, q, pref)?;
            if prefers_markdown(query, accept) {
                let md = guides::render_agent_fact_markdown(&fact);
                Ok(markdown_agent_response(md, inm))
            } else {
                let mut resp = HttpResponse::json(200, &fact)
                    .with_public_etag_cc(inm, "public, max-age=300, stale-while-revalidate=3600");
                let est = (resp.body.len() / 4).max(1);
                resp.headers
                    .push(("X-JapanHandbook-Tokens-Est".to_string(), est.to_string()));
                resp.headers.push(("Vary".to_string(), "Accept".to_string()));
                Ok(resp)
            }
        }
        RouteKind::PolicyMyNumber => Ok(HttpResponse::json(
            200,
            &json!({
                "policy": "strictly_prohibited",
                "applies_to": ["all_endpoints", "vault_items", "vault_documents", "proposals", "info_requests", "query_parameters", "headers"],
                "legal_basis": "Act on the Use of Numbers to Identify a Specific Individual in Administrative Procedures (My Number Act / 番号法)",
                "message": "Japanese My Number (Individual Number / 個人番号 / マイナンバー) must never be submitted, collected, stored, or processed on this platform."
            }),
        )),
        RouteKind::MetaTaxonomy | RouteKind::GuidesStats => {
            let stats = guides::get_taxonomy_and_stats(&state.db)?;
            Ok(HttpResponse::json(200, &stats).with_public_etag(inm))
        }
        RouteKind::SearchGuides => {
            let q = query_get(query, "q").unwrap_or("");
            let limit = query_get(query, "limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(10)
                .clamp(1, 50);
            let result = search::search_guides(&state.db, q, limit)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::SearchSuggest => {
            let q = query_get(query, "q").unwrap_or("");
            let limit = query_get(query, "limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(8)
                .clamp(1, 20);
            let result = search::suggest_terms(&state.db, q, limit)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ScamCheckCategories => {
            let result = scam_check::list_categories();
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ScamCheckTemplates => {
            let result = scam_check::list_notice_templates();
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ScamCheckAnalyze => {
            let result = scam_check::analyze_scam_risk(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::AreasListApi => {
            let pref = query_get(query, "pref").or_else(|| query_get(query, "prefecture"));
            let list = areas::list_areas_by_prefecture(pref);
            Ok(HttpResponse::json(
                200,
                &json!({ "areas": list, "total": list.len() }),
            )
            .with_public_etag(inm))
        }
        RouteKind::AreasCompareApi => {
            let requested = extract_compare_slugs(query);
            let slug_refs: Vec<&str> = requested.iter().map(String::as_str).collect();
            let result = areas::compare_areas(&slug_refs)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::AreaGetMd(slug) => {
            let area =
                areas::find_area(&slug).ok_or_else(|| ApiError::not_found("Area not found"))?;
            Ok(markdown_agent_response(areas::render_area_markdown(area), inm))
        }
        RouteKind::AreaGetApi(slug) => {
            let area =
                areas::find_area(&slug).ok_or_else(|| ApiError::not_found("Area not found"))?;
            if prefers_markdown(query, accept) {
                Ok(markdown_agent_response(areas::render_area_markdown(area), inm))
            } else {
                let mut resp = HttpResponse::json(200, &json!(area)).with_public_etag(inm);
                resp.headers.push(("Vary".to_string(), "Accept".to_string()));
                Ok(resp)
            }
        }
        RouteKind::PacketsListApi => {
            let list = packets::all_packets();
            Ok(HttpResponse::json(
                200,
                &json!({ "packets": list, "total": list.len() }),
            )
            .with_public_etag(inm))
        }
        RouteKind::PacketGetMd(slug) => {
            let pkt = packets::find_packet(&slug)
                .ok_or_else(|| ApiError::not_found("Counter packet not found"))?;
            Ok(markdown_agent_response(
                packets::render_packet_markdown(pkt),
                inm,
            ))
        }
        RouteKind::PacketGetApi(slug) => {
            let pkt = packets::find_packet(&slug)
                .ok_or_else(|| ApiError::not_found("Counter packet not found"))?;
            if prefers_markdown(query, accept) {
                Ok(markdown_agent_response(
                    packets::render_packet_markdown(pkt),
                    inm,
                ))
            } else {
                let mut resp = HttpResponse::json(200, &json!(pkt)).with_public_etag(inm);
                resp.headers.push(("Vary".to_string(), "Accept".to_string()));
                Ok(resp)
            }
        }
        RouteKind::ToolsListApi => {
            let result = tools::list_tools();
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ToolPrPointsApi => {
            let result = tools::calculate_pr_points(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolTaxResidencyApi => {
            let result = tools::check_tax_residency(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolMoveoutCostApi => {
            let result = tools::estimate_moveout_cost(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolLoanFinderApi => {
            let result = tools::find_loans(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolTakeHomeApi => {
            let result = salary_tax::calculate_take_home(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolFurusatoApi => {
            let result = furusato::calculate_furusato_limit(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolMoveinCostApi => {
            let result = movein_cost::estimate_movein_cost(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolMailDecoderGetApi => {
            let params = web_ui::parse_multi_form_to_json(query);
            let result = mail_decoder::decode_mail_query(&params)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ToolMailDecoderPostApi => {
            let result = mail_decoder::decode_mail_query(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolMedicineCheckerGetApi => {
            let params = web_ui::parse_multi_form_to_json(query);
            let result = medicine_checker::check_medicine_query(&params)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ToolMedicineCheckerPostApi => {
            let result = medicine_checker::check_medicine_query(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ToolFormHelperGetApi => {
            let params = web_ui::parse_multi_form_to_json(query);
            let result = form_helper::query_form_helper(&params)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ToolFormHelperPostApi => {
            let result = form_helper::query_form_helper(body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::PhrasesApi => {
            let q = query_get(query, "q");
            let category = query_get(query, "category").or_else(|| query_get(query, "topic"));
            let result = phrases::filter_phrases(q, category);
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::CalendarApi => {
            let category = query_get(query, "category").or_else(|| query_get(query, "filter"));
            let kind_f = query_get(query, "kind");
            let q = query_get(query, "q");
            let result = calendar::list_deadlines_json(category, kind_f, q)?;
            Ok(HttpResponse::json(200, &result).with_public_etag(inm))
        }
        RouteKind::ChecklistGetApi => {
            let profile_val = web_ui::parse_multi_form_to_json(query);
            let result = checklist::build_checklist(&state.db, &profile_val)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::ChecklistPostApi => {
            let result = checklist::build_checklist(&state.db, body_or_empty)?;
            Ok(HttpResponse::json(200, &result))
        }
        RouteKind::GuidesList => {
            let filters = guides::GuideFilters {
                region: query_get(query, "region").map(str::to_string),
                prefecture: query_get(query, "prefecture").map(str::to_string),
                municipality: query_get(query, "municipality").map(str::to_string),
                category: query_get(query, "category").map(str::to_string),
                topic: query_get(query, "topic").map(str::to_string),
                resident_type: query_get(query, "resident_type").map(str::to_string),
                life_stage: query_get(query, "life_stage").map(str::to_string),
                q: query_get(query, "q").map(str::to_string),
                limit: query_get(query, "limit").and_then(|s| s.parse::<usize>().ok()),
                offset: query_get(query, "offset").and_then(|s| s.parse::<usize>().ok()),
            };
            let result = guides::list_guides(&state.db, &filters)?;
            if prefers_markdown(query, accept) {
                let md = guides::render_guides_index_markdown(&result);
                Ok(markdown_agent_response(md, inm))
            } else {
                let mut resp = HttpResponse::json(200, &result).with_public_etag(inm);
                resp.headers.push(("Vary".to_string(), "Accept".to_string()));
                Ok(resp)
            }
        }
        RouteKind::GuideGetMd(slug) => {
            let g = guides::get_guide_by_slug(&state.db, &slug)?;
            let md = guides::render_guide_markdown(&g);
            Ok(markdown_agent_response(md, inm))
        }
        RouteKind::GuideGet(slug) => {
            let g = guides::get_guide_by_slug(&state.db, &slug)?;
            if prefers_markdown(query, accept) {
                let md = guides::render_guide_markdown(&g);
                Ok(markdown_agent_response(md, inm))
            } else {
                let mut resp = HttpResponse::json(200, &json!(g)).with_public_etag(inm);
                resp.headers.push(("Vary".to_string(), "Accept".to_string()));
                Ok(resp)
            }
        }
        RouteKind::GuideRevisions(slug) => {
            let revs = guides::get_guide_revisions(&state.db, &slug)?;
            Ok(HttpResponse::json(200, &revs))
        }
        // Auth
        RouteKind::AuthRegister => {
            let (user, session_token) = auth::register_user(&state.db, &state.config, body_or_empty)?;
            Ok(HttpResponse::json(
                201,
                &json!({ "user": user, "session_token": session_token }),
            ))
        }
        RouteKind::AuthLogin => {
            let (user, session_token) = auth::login_user_with_limiter(
                &state.db,
                &state.config,
                body_or_empty,
                Some(&state.account_login_limiter),
            )?;
            Ok(HttpResponse::json(
                200,
                &json!({ "user": user, "session_token": session_token }),
            ))
        }
        RouteKind::AuthForgotPassword => {
            let lang = body_or_empty
                .get("lang")
                .and_then(Value::as_str)
                .and_then(crate::i18n::ReaderLang::from_code)
                .unwrap_or_else(crate::i18n::current_reader_lang);
            enqueue_password_reset(state, body_or_empty, lang)?;
            Ok(HttpResponse::json(
                202,
                &json!({
                    "ok": true,
                    "message": "If an account with that email exists, a password reset link has been sent."
                }),
            ))
        }
        RouteKind::AuthResetPassword => {
            auth::complete_password_reset(&state.db, body_or_empty)?;
            let mut resp = HttpResponse::json(
                200,
                &json!({
                    "ok": true,
                    "message": "Your password has been updated. Please sign in with your new password. Active sessions and API keys have been revoked."
                }),
            );
            resp.headers.push((
                "Clear-Site-Data".to_string(),
                "\"cookies\", \"storage\", \"cache\"".to_string(),
            ));
            Ok(resp)
        }
        RouteKind::AuthLogout => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            if let Some(sid) = &a.session_id {
                auth::logout_session(&state.db, sid)?;
            }
            let mut resp = HttpResponse::no_content();
            resp.headers.push((
                "Clear-Site-Data".to_string(),
                "\"cookies\", \"storage\", \"cache\"".to_string(),
            ));
            Ok(resp)
        }
        RouteKind::AuthMe => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            Ok(HttpResponse::json(
                200,
                &json!({
                    "user": a.user,
                    "auth_method": a.method,
                    "scopes": a.scopes,
                }),
            ))
        }
        // API keys
        RouteKind::ApiKeysCreate => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let (meta, secret_key) = auth::create_api_key(&state.db, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(
                201,
                &json!({ "api_key": meta, "secret_key": secret_key }),
            ))
        }
        RouteKind::ApiKeysList => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let items = auth::list_api_keys(&state.db, &a.user.id)?;
            Ok(HttpResponse::json(200, &json!({ "items": items })))
        }
        RouteKind::ApiKeyRevoke(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let (key_id, revoked_at) = auth::revoke_api_key(&state.db, &a.user.id, &id)?;
            Ok(HttpResponse::json(
                200,
                &json!({ "id": key_id, "revoked_at": revoked_at }),
            ))
        }
        // Proposals
        RouteKind::ProposalsCreate => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let prop = proposals::create_proposal(&state.db, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(201, &json!({ "proposal": prop })))
        }
        RouteKind::ProposalsList => {
            let mine = matches!(
                query_get(query, "mine").map(|s| s.to_ascii_lowercase()).as_deref(),
                Some("true" | "1")
            );
            let props = proposals::list_proposals(
                &state.db,
                query_get(query, "status"),
                query_get(query, "target_slug"),
                mine,
                auth_ctx,
            )?;
            Ok(HttpResponse::json(200, &json!({ "proposals": props })))
        }
        RouteKind::ProposalGet(id) => {
            let prop = proposals::get_proposal(&state.db, &id)?;
            Ok(HttpResponse::json(200, &json!({ "proposal": prop })))
        }
        RouteKind::ProposalUpdate(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let prop = proposals::update_proposal(&state.db, &id, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(200, &json!({ "proposal": prop })))
        }
        RouteKind::ProposalReview(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let (prop, maybe_guide) =
                proposals::review_proposal(&state.db, &id, &a.user.id, body_or_empty)?;
            if let Some(guide) = maybe_guide {
                Ok(HttpResponse::json(
                    200,
                    &json!({ "proposal": prop, "guide": guide }),
                ))
            } else {
                Ok(HttpResponse::json(200, &json!({ "proposal": prop })))
            }
        }
        // Info Requests
        RouteKind::RequestsCreate => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let req_item = requests::create_info_request(&state.db, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(201, &json!({ "request": req_item })))
        }
        RouteKind::RequestsList => {
            let mine = matches!(
                query_get(query, "mine").map(|s| s.to_ascii_lowercase()).as_deref(),
                Some("true" | "1")
            );
            let filters = requests::RequestFilters {
                status: query_get(query, "status").map(str::to_string),
                region: query_get(query, "region").map(str::to_string),
                prefecture: query_get(query, "prefecture").map(str::to_string),
                topic: query_get(query, "topic").map(str::to_string),
                target_slug: query_get(query, "target_slug").map(str::to_string),
                q: query_get(query, "q").map(str::to_string),
                mine,
                sort: query_get(query, "sort").map(str::to_string),
            };
            let list = requests::list_info_requests(&state.db, &filters, auth_ctx)?;
            Ok(HttpResponse::json(
                200,
                &json!({ "requests": list, "total": list.len() }),
            ))
        }
        RouteKind::RequestGet(id) => {
            let req_item = requests::get_info_request(&state.db, &id, auth_ctx)?;
            Ok(HttpResponse::json(200, &json!({ "request": req_item })))
        }
        RouteKind::RequestVote(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let req_item = requests::vote_info_request(&state.db, &id, &a.user.id, body)?;
            Ok(HttpResponse::json(200, &json!({ "request": req_item })))
        }
        RouteKind::RequestTriage(id) => {
            let req_item = requests::triage_info_request(&state.db, &id, body_or_empty)?;
            Ok(HttpResponse::json(200, &json!({ "request": req_item })))
        }
        // Vault items
        RouteKind::VaultItemsCreate => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let item = vault::create_vault_item(&state.db, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(201, &json!({ "item": item })))
        }
        RouteKind::VaultItemsList => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let items = vault::list_vault_items(&state.db, &a.user.id, query_get(query, "item_kind"))?;
            Ok(HttpResponse::json(200, &json!({ "items": items })))
        }
        RouteKind::VaultItemGet(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let item = vault::get_vault_item(&state.db, &a.user.id, &id)?;
            Ok(HttpResponse::json(200, &json!({ "item": item })))
        }
        RouteKind::VaultItemUpdate(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let item = vault::update_vault_item(&state.db, &a.user.id, &id, body_or_empty)?;
            Ok(HttpResponse::json(200, &json!({ "item": item })))
        }
        RouteKind::VaultItemDelete(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            vault::delete_vault_item(&state.db, &a.user.id, &id)?;
            Ok(HttpResponse::no_content())
        }
        // Vault documents
        RouteKind::VaultDocsCreate => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let doc =
                vault::create_vault_document(&state.db, &state.config, &a.user.id, body_or_empty)?;
            Ok(HttpResponse::json(201, &json!({ "document": doc })))
        }
        RouteKind::VaultDocsList => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let docs =
                vault::list_vault_documents(&state.db, &a.user.id, query_get(query, "doc_kind"))?;
            Ok(HttpResponse::json(200, &json!({ "documents": docs })))
        }
        RouteKind::VaultDocGet(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let doc = vault::get_vault_document(&state.db, &a.user.id, &id)?;
            Ok(HttpResponse::json(200, &json!({ "document": doc })))
        }
        RouteKind::VaultDocBlob(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            let bytes =
                vault::read_vault_document_blob(&state.db, &state.config, &a.user.id, &id)?;
            Ok(HttpResponse::binary(200, bytes))
        }
        RouteKind::VaultDocDelete(id) => {
            let a = auth_ctx.ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
            vault::delete_vault_document(&state.db, &state.config, &a.user.id, &id)?;
            Ok(HttpResponse::no_content())
        }
    }
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

fn client_accepts_gzip(headers: &HashMap<String, String>) -> bool {
    let Some(raw) = headers.get("accept-encoding") else {
        return false;
    };
    let mut explicit_gzip: Option<bool> = None;
    let mut wildcard_allowed = false;
    for part in raw.split(',') {
        let mut pieces = part.split(';');
        let enc = pieces.next().unwrap_or("").trim();
        let is_gzip = enc.eq_ignore_ascii_case("gzip");
        let is_star = enc == "*";
        if !is_gzip && !is_star {
            continue;
        }
        let mut q_positive = true;
        for param in pieces {
            let p = param.trim();
            if let Some(qval) = p.strip_prefix("q=").or_else(|| p.strip_prefix("Q=")) {
                if let Ok(q) = qval.trim().parse::<f32>() {
                    if q <= 0.0 {
                        q_positive = false;
                    }
                }
            }
        }
        if is_gzip {
            explicit_gzip = Some(q_positive);
        } else if is_star && q_positive {
            wildcard_allowed = true;
        }
    }
    explicit_gzip.unwrap_or(wildcard_allowed)
}

fn is_compressible_content_type(ct: Option<&str>) -> bool {
    let Some(ct) = ct else {
        return false;
    };
    let mime = ct.split(';').next().unwrap_or("").trim();
    mime.starts_with("text/")
        || mime.eq_ignore_ascii_case("application/json")
        || mime.eq_ignore_ascii_case("application/xml")
        || mime.eq_ignore_ascii_case("image/svg+xml")
}

fn merge_vary_header(resp: &mut HttpResponse, token: &str) {
    for (k, v) in &mut resp.headers {
        if k.eq_ignore_ascii_case("vary") {
            let exists = v
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(token));
            if !exists {
                if !v.trim().is_empty() {
                    v.push_str(", ");
                }
                v.push_str(token);
            }
            return;
        }
    }
    resp.headers.push(("Vary".to_string(), token.to_string()));
}

fn apply_gzip_if_accepted(resp: &mut HttpResponse, headers: &HashMap<String, String>, is_head: bool) {
    if resp.status == 304 {
        merge_vary_header(resp, "Accept-Encoding");
        return;
    }
    if resp.status != 200 || !is_compressible_content_type(resp.content_type.as_deref()) {
        return;
    }
    let already_encoded = resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-encoding"));
    if already_encoded {
        merge_vary_header(resp, "Accept-Encoding");
        return;
    }
    if resp.body.len() < 512 {
        return;
    }
    merge_vary_header(resp, "Accept-Encoding");
    if is_head || !client_accepts_gzip(headers) {
        return;
    }
    let gz = crate::wire_opt::gzip_compress(&resp.body);
    if gz.len() + 24 < resp.body.len() {
        resp.body = gz;
        resp.headers
            .push(("Content-Encoding".to_string(), "gzip".to_string()));
    }
}

fn write_response(
    stream: &mut TcpStream,
    resp: HttpResponse,
    request_id: &str,
    extra_headers: &[(String, String)],
    omit_body: bool,
    keep_alive: bool,
) -> std::io::Result<()> {
    let conn_hdr = if keep_alive {
        "Connection: keep-alive\r\nKeep-Alive: timeout=2, max=64\r\n"
    } else {
        "Connection: close\r\n"
    };
    let has_corp = resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("cross-origin-resource-policy"));
    let default_corp = if has_corp {
        ""
    } else {
        "Cross-Origin-Resource-Policy: same-origin\r\n"
    };
    let has_custom_referrer = extra_headers
        .iter()
        .chain(resp.headers.iter())
        .any(|(k, _)| k.eq_ignore_ascii_case("referrer-policy"));
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n{}Permissions-Policy: camera=(), geolocation=(), microphone=(), payment=(), usb=()\r\n{default_corp}X-My-Number-Policy: prohibited\r\nX-Request-Id: {}\r\n{conn_hdr}",
        resp.status,
        status_reason(resp.status),
        if has_custom_referrer {
            ""
        } else {
            "Referrer-Policy: strict-origin-when-cross-origin\r\n"
        },
        request_id
    );
    if let Some(ct) = &resp.content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    if resp.status != 204 && resp.status != 304 {
        head.push_str(&format!("Content-Length: {}\r\n", resp.body.len()));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    for (k, v) in &resp.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");

    let send_body = !omit_body && !resp.body.is_empty() && resp.status != 204 && resp.status != 304;
    if send_body && resp.body.len() <= 262_144 {
        let mut wire = Vec::with_capacity(head.len() + resp.body.len());
        wire.extend_from_slice(head.as_bytes());
        wire.extend_from_slice(&resp.body);
        stream.write_all(&wire)?;
    } else {
        stream.write_all(head.as_bytes())?;
        if send_body {
            stream.write_all(&resp.body)?;
        }
    }
    stream.flush()
}

fn graceful_close_after_error(stream: &mut TcpStream) {
    // RFC 9112 §9.6: half-close the write side first so the peer receives FIN after
    // the error response, then drain a bounded slice of unread request bytes under a
    // short deadline so closing the socket does not emit TCP RST (os error 104).
    let _ = stream.shutdown(Shutdown::Write);
    const MAX_DRAIN_BYTES: usize = 256 * 1024;
    let deadline = Instant::now() + Duration::from_millis(50);
    let mut discard = [0u8; 4096];
    let mut drained = 0usize;
    while drained < MAX_DRAIN_BYTES {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut discard) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

fn write_error(
    stream: &mut TcpStream,
    err: &ApiError,
    request_id: &str,
    rl_headers: &[(String, String)],
    omit_body: bool,
) -> std::io::Result<()> {
    write_error_with_override(stream, err, None, request_id, rl_headers, omit_body)
}

fn write_error_with_override(
    stream: &mut TcpStream,
    err: &ApiError,
    override_resp: Option<HttpResponse>,
    request_id: &str,
    rl_headers: &[(String, String)],
    omit_body: bool,
) -> std::io::Result<()> {
    let mut resp =
        override_resp.unwrap_or_else(|| HttpResponse::json(err.status, &err.to_json_body()));
    resp.headers.extend(err.headers.clone());
    // Avoid duplicating X-RateLimit headers when ApiError::rate_limited already carries them
    let extra = if err.status == 429 { &[][..] } else { rl_headers };
    let has_cc = extra
        .iter()
        .chain(resp.headers.iter())
        .any(|(k, _)| k.eq_ignore_ascii_case("cache-control"));
    if !has_cc {
        resp.headers
            .push(("Cache-Control".to_string(), "private, no-store".to_string()));
    }
    let res = write_response(stream, resp, request_id, extra, omit_body, false);
    if res.is_ok() {
        graceful_close_after_error(stream);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_client::{http_json, http_request};
    use crate::seeds::all_kanto_guides;

    fn start_test_server() -> (RunningServer, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("jp-srv-test-{}", uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            host: "127.0.0.1".to_string(),
            port: 0,
            data_dir: dir.clone(),
            web_dir: std::path::PathBuf::from("./web"),
            log_level: "silent".to_string(),
            worker_threads: 4,
            ..Default::default()
        };
        let db = Db::open(&cfg.db_path()).unwrap();
        db.migrate().unwrap();
        db.seed_guides(&all_kanto_guides()).unwrap();
        let logger = Logger::new("silent");
        let state = Arc::new(AppState::new(cfg, db, logger));
        let srv = start_server(state).unwrap();
        (srv, dir)
    }

    #[test]
    fn phase2b_ssr_api_ics_and_my_number_guard_routes_work() {
        let (mut srv, dir) = start_test_server();
        let base = srv.base_url.clone();

        for path in [
            "/tools/take-home",
            "/tools/take-home?annual_gross_yen=6000000&prefecture=tokyo",
            "/tools/take-home?annual_gross_yen=-500",
            "/tools/movein-cost",
            "/tools/movein-cost?monthly_rent_yen=120000&lease_type=ur",
            "/tools/movein-cost?monthly_rent_yen=100",
            "/tools/mail-decoder",
            "/tools/mail-decoder?q=fuzaihyo",
            "/tools/mail-decoder?doc=nonexistent-item",
            "/phrases?q=juminhyo&category=ward-office",
            "/calendar?filter=taxes&event_date=2026-12-10",
            "/checklist?pref=tokyo&mun=setagaya-ku&interests=daycare&interests=solar&child_ages=2&child_ages=5",
            "/areas/compare?a=setagaya-ku&b=minato-ku",
            "/areas/compare?a=unknown-ward",
        ] {
            let resp = http_request(&base, "GET", path, &[], None).unwrap();
            assert_eq!(resp.status, 200, "GET {path} failed: {}", resp.text());
            assert!(resp
                .header("content-security-policy")
                .unwrap()
                .contains("script-src 'none'"));
            let html = resp.text();
            assert!(!html.to_lowercase().contains("<script"), "JS in {path}");
            assert!(!html.contains("style=\""), "Inline style in {path}");
        }

        // POST SSR form routes for take-home & movein-cost (including friendly validation error)
        let post_th = http_request(
            &base,
            "POST",
            "/tools/take-home",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(b"annual_gross_yen=8000000&prefecture=kanagawa"),
        )
        .unwrap();
        assert_eq!(post_th.status, 200);
        assert!(post_th.text().contains("Kanagawa"));

        let post_bad = http_request(
            &base,
            "POST",
            "/tools/movein-cost",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(b"monthly_rent_yen=0"),
        )
        .unwrap();
        assert_eq!(post_bad.status, 200);

        // ICS endpoints
        let ics = http_request(&base, "GET", "/calendar.ics?filter=taxes", &[], None).unwrap();
        assert_eq!(ics.status, 200);
        assert!(ics.header("content-type").unwrap().starts_with("text/calendar"));
        assert!(ics
            .header("content-disposition")
            .unwrap()
            .contains("japanhandbook-deadlines.ics"));
        assert!(ics.text().contains("BEGIN:VCALENDAR\r\n"));

        let rel_ics = http_request(
            &base,
            "GET",
            "/calendar/event/within-14-days-move-in-ward.ics?date=2026-12-10",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(rel_ics.status, 200);
        assert!(rel_ics.text().contains("DTSTART;VALUE=DATE:20261224\r\n"));

        // JSON APIs
        assert_eq!(
            http_json(
                &base,
                "POST",
                "/api/v1/tools/take-home",
                &[],
                Some(&json!({"annual_gross_yen": 5000000}))
            )
            .unwrap()
            .status,
            200
        );
        assert_eq!(
            http_json(
                &base,
                "POST",
                "/api/v1/tools/movein-cost",
                &[],
                Some(&json!({"monthly_rent_yen": 120000}))
            )
            .unwrap()
            .status,
            200
        );
        assert_eq!(
            http_request(&base, "GET", "/api/v1/tools/mail-decoder?q=nhk", &[], None)
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            http_request(&base, "GET", "/api/v1/phrases?q=deposit", &[], None)
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            http_request(&base, "GET", "/api/v1/calendar?category=taxes", &[], None)
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            http_json(
                &base,
                "POST",
                "/api/v1/checklist",
                &[],
                Some(&json!({"prefecture": "tokyo", "municipality": "setagaya-ku"}))
            )
            .unwrap()
            .status,
            200
        );
        let cmp_api = http_request(
            &base,
            "GET",
            "/api/v1/areas/compare?slugs=setagaya-ku,minato-ku",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(cmp_api.status, 200);
        assert_eq!(cmp_api.json().unwrap()["areas"].as_array().unwrap().len(), 2);

        // My Number prohibition check across new routes
        let blocked = http_request(
            &base,
            "GET",
            "/tools/mail-decoder?q=123456789012",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(blocked.status, 422);

        // Spec checks
        assert!(http_request(&base, "GET", "/llms.txt", &[], None)
            .unwrap()
            .text()
            .contains("/api/v1/tools/take-home"));
        assert!(http_request(&base, "GET", "/openapi.json", &[], None)
            .unwrap()
            .text()
            .contains("/api/v1/areas/compare"));

        srv.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_speed_guide_cache_keep_alive_and_etag_304_work() {
        let (mut srv, dir) = start_test_server();
        let base = srv.base_url.clone();

        // 1. In-memory guide cache returns identical Arc pointer across reads and refreshes on invalidation
        let g1 = guides::cached_all_guides(&srv.state.db).unwrap();
        let g2 = guides::cached_all_guides(&srv.state.db).unwrap();
        assert!(Arc::ptr_eq(&g1, &g2));
        srv.state.db.invalidate_guides_cache();
        let g3 = guides::cached_all_guides(&srv.state.db).unwrap();
        assert!(!Arc::ptr_eq(&g1, &g3));
        assert_eq!(g1.len(), g3.len());

        // 2. Static CSS ETag + 304 Not Modified
        let css1 = http_request(&base, "GET", "/handbook.css", &[], None).unwrap();
        assert_eq!(css1.status, 200);
        let css_etag = css1.header("etag").expect("CSS ETag").to_string();
        assert!(css1
            .header("cache-control")
            .unwrap_or("")
            .contains("max-age=300"));
        let css304 = http_request(
            &base,
            "GET",
            "/handbook.css",
            &[("If-None-Match", &css_etag)],
            None,
        )
        .unwrap();
        assert_eq!(css304.status, 304);
        assert!(css304.body.is_empty());

        // 2b. Pre-compressed Gzip + versioned immutable CSS cache-busting
        let css_gz = http_request(
            &base,
            "GET",
            "/handbook.css",
            &[("Accept-Encoding", "gzip, deflate")],
            None,
        )
        .unwrap();
        assert_eq!(css_gz.status, 200);
        assert_eq!(css_gz.header("content-encoding"), Some("gzip"));
        assert_eq!(css_gz.header("vary"), Some("Accept-Encoding"));
        assert_eq!(&css_gz.body[..3], &[0x1F, 0x8B, 0x08]);
        assert!(
            css_gz.body.len() < css1.body.len() / 4,
            "Expected gzipped CSS < 25% of raw size: {} vs {}",
            css_gz.body.len(),
            css1.body.len()
        );
        let (_, hv) = crate::web_ui::css_version_hashes();
        let css_imm = http_request(&base, "GET", &format!("/handbook.css?v={hv}"), &[], None).unwrap();
        assert_eq!(css_imm.status, 200);
        assert!(css_imm
            .header("cache-control")
            .unwrap_or("")
            .contains("immutable"));

        // 2c. Dynamic gzip respects Accept-Encoding: gzip and honors gzip;q=0 opt-out
        let home_gz = http_request(&base, "GET", "/", &[("Accept-Encoding", "gzip")], None).unwrap();
        assert_eq!(home_gz.status, 200);
        assert_eq!(home_gz.header("content-encoding"), Some("gzip"));
        assert_eq!(&home_gz.body[..3], &[0x1F, 0x8B, 0x08]);
        let home_q0 =
            http_request(&base, "GET", "/", &[("Accept-Encoding", "gzip;q=0")], None).unwrap();
        assert_eq!(home_q0.status, 200);
        assert_eq!(home_q0.header("content-encoding"), None);

        // 3. Public SSR weak ETag + 304 Not Modified with distinct ETags across reader languages
        let home_en = http_request(&base, "GET", "/", &[], None).unwrap();
        assert_eq!(home_en.status, 200);
        let en_etag = home_en.header("etag").expect("EN home ETag").to_string();
        assert!(
            en_etag.starts_with("W/\""),
            "Public SSR HTML ETag should be weak so CDNs preserve it across compression: {en_etag}"
        );
        let home_ja = http_request(&base, "GET", "/", &[("Cookie", "jp_lang=ja")], None).unwrap();
        assert_eq!(home_ja.status, 200);
        let ja_etag = home_ja.header("etag").expect("JA home ETag").to_string();
        assert!(ja_etag.starts_with("W/\""));
        assert_ne!(en_etag, ja_etag);

        let home_304 = http_request(
            &base,
            "GET",
            "/",
            &[("Cookie", "jp_lang=ja"), ("If-None-Match", &ja_etag)],
            None,
        )
        .unwrap();
        assert_eq!(home_304.status, 304);
        assert!(home_304.body.is_empty());
        assert_eq!(home_304.header("content-language"), Some("ja"));
        assert_eq!(
            home_304.header("vary"),
            Some("Accept, Accept-Language, Cookie, Accept-Encoding")
        );
        assert!(home_304
            .header("content-security-policy")
            .unwrap_or("")
            .contains("script-src 'none'"));

        // 4. HTTP/1.1 Keep-Alive reuses a single TCP connection across multiple sequential requests
        let mut raw_stream = TcpStream::connect(srv.addr).expect("connect keep-alive");
        raw_stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        raw_stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n")
            .unwrap();
        raw_stream.flush().unwrap();

        let mut reader = BufReader::new(raw_stream.try_clone().unwrap());
        let read_one = |r: &mut BufReader<TcpStream>| -> (String, usize) {
            let mut status = String::new();
            r.read_line(&mut status).unwrap();
            let mut cl = 0usize;
            let mut conn_hdr = String::new();
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        cl = v.trim().parse().unwrap_or(0);
                    } else if k.eq_ignore_ascii_case("connection") {
                        conn_hdr = v.trim().to_ascii_lowercase();
                    }
                }
            }
            let mut body = vec![0u8; cl];
            r.read_exact(&mut body).unwrap();
            (format!("{status}|{conn_hdr}"), body.len())
        };

        let (h1, len1) = read_one(&mut reader);
        assert!(h1.contains("200 OK") && h1.contains("keep-alive"), "req1={h1}");
        assert!(len1 > 10);

        raw_stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        raw_stream.flush().unwrap();
        let (h2, len2) = read_one(&mut reader);
        assert!(h2.contains("200 OK") && h2.contains("close"), "req2={h2}");
        assert!(len2 > 10);

        srv.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
