mod common;

use common::TestServer;
use japanhandbook::config::RedactedSecret;
use japanhandbook::http_client::{http_json, http_request};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[test]
fn ops_port_isolation_headers_and_zero_js_strict_csp() {
    let disabled_srv = TestServer::start();
    assert!(disabled_srv.ops_base_url.is_none());

    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
    });
    let ops_url = srv
        .ops_base_url
        .as_deref()
        .expect("ops listener must start when OPS_PORT is set");

    // 1. Public port must NEVER expose ops routes
    for path in ["/", "/ops", "/api/telemetry", "/metrics"] {
        let pub_resp = srv.get(path);
        if path == "/" {
            assert_eq!(pub_resp.status, 200);
            assert!(!pub_resp.text().contains("JapanHandbook Server &amp; Tunnel Telemetry"));
        } else {
            assert_eq!(pub_resp.status, 404, "public port leaked ops path {path}");
        }
    }

    // 2. Ops dashboard HTML enforces Zero-JS CSP, no-store, noindex, DENY frame, and clean CSS
    let html_resp = http_request(ops_url, "GET", "/", &[], None).unwrap();
    assert_eq!(html_resp.status, 200);
    assert!(html_resp
        .header("content-type")
        .unwrap()
        .starts_with("text/html"));
    assert_eq!(
        html_resp.header("content-security-policy"),
        Some("default-src 'self'; script-src 'none'; style-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
    );
    assert_eq!(html_resp.header("x-frame-options"), Some("DENY"));
    assert_eq!(html_resp.header("x-robots-tag"), Some("noindex, nofollow"));
    assert_eq!(html_resp.header("cache-control"), Some("no-store"));
    let html = html_resp.text();
    assert!(html.contains("JapanHandbook Server &amp; Tunnel Telemetry"));
    assert!(!html.to_ascii_lowercase().contains("<script"));
    assert!(!html.contains("style=\""));

    let refresh_resp = http_request(ops_url, "GET", "/ops?refresh=30", &[], None).unwrap();
    assert_eq!(refresh_resp.status, 200);
    assert!(refresh_resp
        .text()
        .contains("<meta http-equiv=\"refresh\" content=\"30\" />"));

    let health_resp = http_request(ops_url, "GET", "/health", &[], None).unwrap();
    assert_eq!(health_resp.status, 200);
    let health_json = health_resp.json().unwrap();
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["scope"], "ops");

    let css_resp = http_request(ops_url, "GET", "/static/handbook.css", &[], None).unwrap();
    assert_eq!(css_resp.status, 200);
    assert!(css_resp.text().contains(".ops-card"));

    let post_denied = http_json(ops_url, "POST", "/api/telemetry", &[], None).unwrap();
    assert_eq!(post_denied.status, 405);
    assert_eq!(post_denied.header("allow"), Some("GET, HEAD"));
    assert_eq!(post_denied.header("cache-control"), Some("no-store"));
    assert_eq!(post_denied.header("x-robots-tag"), Some("noindex, nofollow"));

    let missing_ops = http_request(ops_url, "GET", "/does-not-exist", &[], None).unwrap();
    assert_eq!(missing_ops.status, 404);
    assert_eq!(missing_ops.header("cache-control"), Some("no-store"));
    assert_eq!(missing_ops.header("x-robots-tag"), Some("noindex, nofollow"));
}

#[test]
fn ops_telemetry_records_traffic_redacts_404_my_number_and_rate_limits() {
    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
        cfg.trust_proxy = true;
        cfg.trust_cf_connecting_ip = true;
        cfg.rate_limit_max = 3;
        cfg.not_found_rate_limit_max = 2;
    });
    let ops_url = srv.ops_base_url.as_deref().unwrap();

    assert_eq!(srv.get("/guides").status, 200);
    assert_eq!(srv.get("/api/v1/guides").status, 200);

    // Exhaust public rate limit on an IP and verify a 429 on a dynamic My-Number path still redacts
    for _ in 0..3 {
        let _ = srv.get_with_headers("/api/v1/guides", &[("CF-Connecting-IP", "198.51.100.42")]);
    }
    let rl_my_num = srv.get_with_headers(
        "/api/v1/guides/999888777666",
        &[("CF-Connecting-IP", "198.51.100.42")],
    );
    assert_eq!(rl_my_num.status, 429);

    // GET /guides/1234-5678-9012 with non-zero body hits 400 BAD_REQUEST before Step 3a guard
    let bad_req = http_request(&srv.base_url, "GET", "/guides/1112-2233-3444", &[], Some(b"x")).unwrap();
    assert_eq!(bad_req.status, 400);

    // Trigger 2x 404 + 1x 429 from not_found_limiter
    for idx in 0..3 {
        let r = srv.get_with_headers(
            "/secret-scanner-123456.php",
            &[("CF-Connecting-IP", "203.0.113.55")],
        );
        if idx < 2 {
            assert_eq!(r.status, 404);
        } else {
            assert_eq!(r.status, 429);
        }
    }

    // Trigger My Number prohibition guard
    let mnb = srv.get("/api/v1/guides?q=123456789012");
    assert_eq!(mnb.status, 422);

    let json_resp = http_request(ops_url, "GET", "/api/telemetry?scrape=0", &[], None).unwrap();
    assert_eq!(json_resp.status, 200);
    assert_eq!(json_resp.header("cache-control"), Some("no-store"));
    assert_eq!(json_resp.header("x-robots-tag"), Some("noindex, nofollow"));
    let raw_json = json_resp.text();
    assert!(
        !raw_json.contains("secret-scanner-123456.php"),
        "telemetry leaked raw unmatched probe path: {raw_json}"
    );
    for forbidden in ["123456789012", "999888777666", "1112-2233-3444"] {
        assert!(
            !raw_json.contains(forbidden),
            "telemetry leaked {forbidden}: {raw_json}"
        );
    }

    let v = json_resp.json().unwrap();
    assert!(v["lifetime"]["total_requests"].as_u64().unwrap() >= 10);
    assert!(v["lifetime"]["s2xx"].as_u64().unwrap() >= 5);
    assert!(v["lifetime"]["s404"].as_u64().unwrap() >= 2);
    assert!(v["lifetime"]["s429"].as_u64().unwrap() >= 2);
    assert!(v["lifetime"]["rl_not_found_429"].as_u64().unwrap() >= 1);
    assert!(v["lifetime"]["rl_public_429"].as_u64().unwrap() >= 1);
    assert!(v["lifetime"]["my_number_blocks"].as_u64().unwrap() >= 3);

    let top_paths = v["top_paths"].as_array().unwrap();
    assert!(top_paths.iter().any(|p| p["path"] == "/<not-found>"));
    assert!(top_paths
        .iter()
        .any(|p| p["path"] == "[REDACTED_MY_NUMBER_POLICY]"));

    let prom_resp = http_request(ops_url, "GET", "/metrics?scrape=0", &[], None).unwrap();
    assert_eq!(prom_resp.status, 200);
    assert_eq!(prom_resp.header("cache-control"), Some("no-store"));
    assert_eq!(prom_resp.header("x-robots-tag"), Some("noindex, nofollow"));
    let prom = prom_resp.text();
    assert!(prom.contains("japanhandbook_rate_limit_429_total{bucket=\"not_found\"} 1"));
    assert!(prom.contains("japanhandbook_my_number_blocks_total 3"));
    assert!(prom.contains("japanhandbook_db_size_bytes "));
}

#[test]
fn ops_telemetry_scrapes_cloudflared_prometheus_metrics() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            if let Ok((mut s, _)) = listener.accept() {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let prom = "\
cloudflared_tunnel_ha_connections 4
cloudflared_tunnel_total_requests{tunnel_id=\"test\"} 9876
cloudflared_tunnel_request_errors{tunnel_id=\"test\"} 2
cloudflared_tunnel_concurrent_requests_per_tunnel 3
quic_client_smoothed_rtt{conn_index=\"0\"} 11.2
quic_client_smoothed_rtt{conn_index=\"1\"} 15.8
quic_client_lost_packets{conn_index=\"0\"} 3
process_resident_memory_bytes 33554432
";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{prom}",
                    prom.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        }
    });

    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
        cfg.cloudflared_metrics_url = Some(format!("http://127.0.0.1:{mock_port}/metrics"));
    });
    let ops_url = srv.ops_base_url.as_deref().unwrap();

    let json_resp = http_request(ops_url, "GET", "/api/telemetry", &[], None).unwrap();
    assert_eq!(json_resp.status, 200);
    let v = json_resp.json().unwrap();
    assert_eq!(v["cloudflared"]["configured"], true);
    assert_eq!(v["cloudflared"]["reachable"], true);
    assert_eq!(v["cloudflared"]["metrics"]["ha_connections"], 4);
    assert_eq!(v["cloudflared"]["metrics"]["total_requests"], 9876);
    assert_eq!(v["cloudflared"]["metrics"]["request_errors"], 2);
    assert_eq!(v["cloudflared"]["metrics"]["quic_rtt_avg_ms"], 13.5);
    assert_eq!(v["cloudflared"]["metrics"]["quic_lost_packets"], 3);

    let html_resp = http_request(ops_url, "GET", "/", &[], None).unwrap();
    assert_eq!(html_resp.status, 200);
    let html = html_resp.text();
    assert!(html.contains("Connected"));
    assert!(html.contains("13.50 ms"));

    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(("127.0.0.1", mock_port));
    let _ = handle.join();
}

#[test]
fn origin_alert_monitor_fires_resend_once_with_cooldown() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_bg = Arc::clone(&captured);

    let handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            if let Ok((mut s, _)) = listener.accept() {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut header_end: Option<usize> = None;
                let mut expected_total: Option<usize> = None;
                loop {
                    match s.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            if header_end.is_none() {
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    let end = pos + 4;
                                    header_end = Some(end);
                                    let hdr_text = String::from_utf8_lossy(&buf[..pos]);
                                    let cl = hdr_text
                                        .lines()
                                        .find_map(|line| {
                                            let (k, v) = line.split_once(':')?;
                                            k.trim()
                                                .eq_ignore_ascii_case("content-length")
                                                .then(|| v.trim().parse::<usize>().ok())
                                                .flatten()
                                        })
                                        .unwrap_or(0);
                                    expected_total = Some(end + cl);
                                }
                            }
                            if let Some(total) = expected_total {
                                if buf.len() >= total {
                                    break;
                                }
                            }
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                if text.starts_with("POST /emails") {
                    cap_bg.lock().unwrap().push(text);
                }
                let body = r#"{"id":"re_ops_alert_1"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        }
    });

    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
        cfg.resend_api_base_url = format!("http://127.0.0.1:{mock_port}");
        cfg.resend_api_key = RedactedSecret::new("re_test_ops_key_12345");
        cfg.alert_email_to = Some("support@japanhandbook.jp".into());
        cfg.alert_429_threshold = 2;
        cfg.alert_5xx_threshold = 2;
        cfg.alert_cooldown_secs = 300;
        cfg.not_found_rate_limit_max = 1;
    });
    let ops_url = srv.ops_base_url.as_deref().unwrap();

    // 1x 404 + 2x 429 => crosses alert_429_threshold=2
    for _ in 0..3 {
        let _ = srv.get("/missing-alert-probe");
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if !captured.lock().unwrap().is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // Trigger additional 429s inside cooldown; must NOT resend duplicate email
    for _ in 0..2 {
        assert_eq!(srv.get("/missing-alert-probe").status, 429);
    }
    std::thread::sleep(Duration::from_millis(150));

    {
        let sent = captured.lock().unwrap();
        assert_eq!(sent.len(), 1, "expected 1 cooldown-gated alert email, got {}", sent.len());
        assert!(sent[0].contains("Bearer re_test_ops_key_12345"));
        assert!(sent[0].contains("support@japanhandbook.jp"));
        assert!(sent[0].contains("rate-limit 429"));
    }

    // Trigger 2x 503 => crosses alert_5xx_threshold=2 and sends origin_5xx_spike email
    srv.server.state.telemetry.record_server_busy_503();
    srv.server.state.telemetry.record_server_busy_503();
    srv.server.state.notify_alert_monitor();

    let deadline2 = Instant::now() + Duration::from_secs(3);
    loop {
        if captured.lock().unwrap().len() >= 2 || Instant::now() >= deadline2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    {
        let sent = captured.lock().unwrap();
        assert_eq!(sent.len(), 2, "expected second alert for 5xx spike, got {}", sent.len());
        assert!(sent[1].contains("server 5xx errors"));
    }

    let snap = http_request(ops_url, "GET", "/api/telemetry?scrape=0", &[], None)
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(snap["alerts"]["email_enabled"], true);
    let recent = snap["alerts"]["recent_alerts"].as_array().unwrap();
    assert_eq!(recent.len(), 2);
    assert!(recent.iter().any(|r| r["kind"] == "rate_limit_429_burst" && r["sent"] == true));
    assert!(recent.iter().any(|r| r["kind"] == "origin_5xx_spike" && r["sent"] == true));

    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(("127.0.0.1", mock_port));
    let _ = handle.join();
}

#[test]
fn ops_port_collision_header_rejection_log_redaction_and_tunnel_degraded() {
    let err_msg = match japanhandbook::boot_server(
        japanhandbook::config::Config {
            host: "127.0.0.1".to_string(),
            port: 39123,
            ops_port: Some(39123),
            data_dir: std::env::temp_dir().join(format!("jh-port-coll-{}", std::process::id())),
            ..Default::default()
        },
        japanhandbook::logger::Logger::new("silent"),
    ) {
        Ok(_) => panic!("boot_server must reject OPS_PORT == PORT"),
        Err(e) => e,
    };
    assert!(err_msg.contains("OPS_PORT"), "unexpected error: {err_msg}");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let cf_handle = std::thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            if let Ok((mut s, _)) = listener.accept() {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                // Missing cloudflared_tunnel_ha_connections metric => must treat tunnel as degraded
                let prom = "cloudflared_tunnel_total_requests{tunnel_id=\"test\"} 5\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{prom}",
                    prom.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        }
    });

    let srv = TestServer::start_with(|cfg| {
        cfg.ops_port = Some(0);
        cfg.cloudflared_metrics_url = Some(format!("http://127.0.0.1:{mock_port}/metrics"));
    });
    let ops_url = srv.ops_base_url.as_deref().unwrap();
    let ops_host_port = ops_url.strip_prefix("http://").unwrap();

    // 1. Raw wire 405 status reason + Allow + no-store
    let raw_post = format!("POST /health HTTP/1.1\r\nHost: {ops_host_port}\r\nConnection: close\r\n\r\n");
    let mut s1 = std::net::TcpStream::connect(ops_host_port).unwrap();
    s1.write_all(raw_post.as_bytes()).unwrap();
    let mut post_wire = String::new();
    s1.read_to_string(&mut post_wire).unwrap();
    assert!(post_wire.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"), "{post_wire}");
    assert!(post_wire.to_ascii_lowercase().contains("allow: get, head"));
    assert!(post_wire.to_ascii_lowercase().contains("cache-control: no-store"));

    // 2. Folded header rejected on ops listener with 400 + no-store + noindex
    let raw_folded = format!(
        "GET /health HTTP/1.1\r\nHost: {ops_host_port}\r\nX-Folded: a\r\n b\r\nConnection: close\r\n\r\n"
    );
    let mut s2 = std::net::TcpStream::connect(ops_host_port).unwrap();
    s2.write_all(raw_folded.as_bytes()).unwrap();
    let mut fold_wire = String::new();
    s2.read_to_string(&mut fold_wire).unwrap();
    assert!(fold_wire.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{fold_wire}");
    assert!(fold_wire.to_ascii_lowercase().contains("x-robots-tag: noindex, nofollow"));

    // 3. Early 400 with My Number in dynamic path redacts in Cloud Logging output
    let bad = http_request(&srv.base_url, "GET", "/guides/777888999000", &[], Some(b"body")).unwrap();
    assert_eq!(bad.status, 400);
    let log_deadline = Instant::now() + Duration::from_secs(1);
    let joined_logs = loop {
        let joined = srv.logs.lock().unwrap().join("\n");
        if joined.contains("[REDACTED_MY_NUMBER_POLICY]") || Instant::now() >= log_deadline {
            break joined;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!joined_logs.contains("777888999000"), "logs leaked My Number: {joined_logs}");
    assert!(joined_logs.contains("[REDACTED_MY_NUMBER_POLICY]"), "missing redacted marker in logs: {joined_logs}");

    // 4. Missing ha_connections from reachable metrics marks status == "degraded"
    let snap = http_request(ops_url, "GET", "/api/telemetry", &[], None)
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(snap["cloudflared"]["reachable"], true);
    assert_eq!(snap["status"], "degraded");

    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(("127.0.0.1", mock_port));
    let _ = cf_handle.join();
}
