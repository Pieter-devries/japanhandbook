use std::fmt::Write;

use crate::telemetry::{TelemetrySnapshot, WindowTotals};

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn fmt_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", (bytes as f64) / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", (bytes as f64) / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", (bytes as f64) / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn fmt_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m {rem}s")
    } else if mins > 0 {
        format!("{mins}m {rem}s")
    } else {
        format!("{rem}s")
    }
}

fn fmt_opt_u64(v: Option<u64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "—".to_string())
}

fn fmt_opt_ms(v: Option<f64>) -> String {
    v.map(|n| format!("{n:.2} ms"))
        .unwrap_or_else(|| "—".to_string())
}

fn render_window_row(label: &str, w: &WindowTotals) -> String {
    format!(
        "<tr><td>{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td></tr>",
        esc(label),
        w.requests,
        w.s2xx,
        w.s3xx,
        w.s4xx,
        w.s404,
        w.s429,
        w.s5xx
    )
}

pub fn render_ops_dashboard(snap: &TelemetrySnapshot, refresh_secs: Option<u32>) -> String {
    let meta_refresh = refresh_secs
        .map(|s| format!("<meta http-equiv=\"refresh\" content=\"{s}\" />"))
        .unwrap_or_default();

    let (status_cls, status_text) = if snap.status == "healthy" {
        ("ops-pill ops-pill-ok", "Healthy")
    } else {
        ("ops-pill ops-pill-warn", "Degraded")
    };

    let rss_str = snap
        .process
        .rss_bytes
        .map(fmt_bytes)
        .unwrap_or_else(|| "—".to_string());
    let limit_str = snap
        .process
        .cgroup_memory_limit_bytes
        .map(fmt_bytes)
        .unwrap_or_else(|| "unbounded".to_string());
    let threads_str = fmt_opt_u64(snap.process.threads);

    let (cf_badge_cls, cf_state_label, cf_rows) = if !snap.cloudflared.configured {
        (
            "ops-pill ops-pill-muted",
            "Not configured",
            "<p class=\"ops-muted\">Set <code>CLOUDFLARED_METRICS_URL=http://cloudflared:20241/metrics</code> in Compose to scrape tunnel QUIC metrics.</p>".to_string(),
        )
    } else if !snap.cloudflared.reachable {
        let err_msg = snap
            .cloudflared
            .error
            .as_deref()
            .unwrap_or("unreachable");
        (
            "ops-pill ops-pill-bad",
            "Unreachable",
            format!(
                "<p class=\"ops-alert-inline\">Metrics scrape failed: <code>{}</code></p>",
                esc(err_msg)
            ),
        )
    } else {
        let m = snap.cloudflared.metrics.as_ref();
        let ha = m.and_then(|x| x.ha_connections);
        let ha_cls = if ha == Some(0) {
            "ops-pill ops-pill-bad"
        } else {
            "ops-pill ops-pill-ok"
        };
        let label = if ha == Some(0) {
            "0 HA Connections"
        } else {
            "Connected"
        };
        let rows = format!(
            "<dl class=\"ops-kv\">
              <div><dt>HA Connections</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>QUIC Avg RTT</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>QUIC Max RTT</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>Lost QUIC Packets</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>Proxied Requests</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>Tunnel Req Errors</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>In-Flight Tunnel Reqs</dt><dd class=\"ops-num\">{}</dd></div>
              <div><dt>cloudflared RSS</dt><dd class=\"ops-num\">{}</dd></div>
            </dl>",
            fmt_opt_u64(ha),
            fmt_opt_ms(m.and_then(|x| x.quic_rtt_avg_ms)),
            fmt_opt_ms(m.and_then(|x| x.quic_rtt_max_ms)),
            fmt_opt_u64(m.and_then(|x| x.quic_lost_packets)),
            fmt_opt_u64(m.and_then(|x| x.total_requests)),
            fmt_opt_u64(m.and_then(|x| x.request_errors)),
            fmt_opt_u64(m.and_then(|x| x.concurrent_requests)),
            m.and_then(|x| x.rss_bytes)
                .map(fmt_bytes)
                .unwrap_or_else(|| "—".to_string()),
        );
        (ha_cls, label, rows)
    };

    let mut top_paths_rows = String::new();
    if snap.top_paths.is_empty() {
        top_paths_rows.push_str("<tr><td colspan=\"5\" class=\"ops-muted\">No recorded traffic yet.</td></tr>");
    } else {
        for p in &snap.top_paths {
            let _ = writeln!(
                top_paths_rows,
                "<tr><td><code>{}</code></td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{:.2} / {:.2} ms</td></tr>",
                esc(&p.path),
                p.requests,
                p.s4xx,
                p.s5xx,
                p.avg_ms,
                p.max_ms
            );
        }
    }

    let mut minute_rows = String::new();
    for mp in &snap.minute_history {
        let _ = writeln!(
            minute_rows,
            "<tr><td>{} UTC</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td></tr>",
            esc(&mp.minute_utc),
            mp.requests,
            mp.s4xx,
            mp.s429,
            mp.s5xx
        );
    }

    let mut recent_err_rows = String::new();
    if snap.recent_errors.is_empty() {
        recent_err_rows.push_str("<tr><td colspan=\"6\" class=\"ops-muted\">Zero 4xx/5xx events recorded since startup.</td></tr>");
    } else {
        for err in &snap.recent_errors {
            let _ = writeln!(
                recent_err_rows,
                "<tr><td class=\"ops-mono\">{}</td><td><code>{}</code></td><td><code>{}</code></td><td class=\"ops-num\">{}</td><td><code>{}</code></td><td class=\"ops-num\">{:.2} ms</td></tr>",
                esc(&err.ts),
                esc(&err.method),
                esc(&err.path),
                err.status,
                esc(err.error_code.as_deref().unwrap_or("—")),
                err.duration_ms
            );
        }
    }

    let mut recent_alert_rows = String::new();
    if snap.alerts.recent_alerts.is_empty() {
        recent_alert_rows.push_str("<p class=\"ops-muted\">No alerts fired yet.</p>");
    } else {
        recent_alert_rows.push_str("<ul class=\"ops-alert-list\">");
        for al in &snap.alerts.recent_alerts {
            let badge = if al.sent { "SENT" } else { "FAILED" };
            let _ = writeln!(
                recent_alert_rows,
                "<li><span class=\"ops-mono\">{}</span> <strong>{}</strong> [{}]: {}</li>",
                esc(&al.ts),
                esc(&al.kind),
                badge,
                esc(&al.detail)
            );
        }
        recent_alert_rows.push_str("</ul>");
    }

    let lifetime_row = format!(
        "<tr><td>Lifetime</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td><td class=\"ops-num\">{}</td></tr>",
        snap.lifetime.total_requests,
        snap.lifetime.s2xx,
        snap.lifetime.s3xx,
        snap.lifetime.s4xx,
        snap.lifetime.s404,
        snap.lifetime.s429,
        snap.lifetime.s5xx
    );

    let alert_status_pill = if snap.alerts.email_enabled {
        ("<span class=\"ops-pill ops-pill-ok\">Email alerts ON</span>").to_string()
    } else {
        ("<span class=\"ops-pill ops-pill-muted\">Email alerts OFF</span>").to_string()
    };

    let gcp_filter_snippet = "resource.type=\"gce_instance\" AND jsonPayload.container.name=\"japanhandbook\"";
    let active_theme = crate::web_ui::current_reader_theme();
    let theme_qs = match active_theme {
        crate::web_ui::ReaderTheme::Auto => None,
        t => Some(t.code()),
    };
    let refresh_href = match (refresh_secs, theme_qs) {
        (Some(s), Some(t)) => format!("/?refresh={s}&amp;theme={t}"),
        (Some(s), None) => format!("/?refresh={s}"),
        (None, Some(t)) => format!("/?theme={t}"),
        (None, None) => "/".to_string(),
    };
    let refresh_control = if refresh_secs.is_some() {
        let pause_href = match theme_qs {
            Some(t) => format!("/?theme={t}"),
            None => "/".to_string(),
        };
        format!("<a class=\"ops-btn\" href=\"{pause_href}\">Pause auto-refresh</a>")
    } else {
        let auto_href = match theme_qs {
            Some(t) => format!("/?refresh=30&amp;theme={t}"),
            None => "/?refresh=30".to_string(),
        };
        format!("<a class=\"ops-btn\" href=\"{auto_href}\">Auto-refresh 30s</a>")
    };
    let theme_next_enc = match refresh_secs {
        Some(s) => format!("%2F%3Frefresh%3D{s}"),
        None => "%2F".to_string(),
    };
    let mut ops_theme_links = String::new();
    for (opt, lbl) in [
        (crate::web_ui::ReaderTheme::Auto, "Auto"),
        (crate::web_ui::ReaderTheme::Light, "Light"),
        (crate::web_ui::ReaderTheme::Dark, "Dark"),
    ] {
        let cls = if opt == active_theme {
            "ops-btn ops-btn-active"
        } else {
            "ops-btn"
        };
        let cur = if opt == active_theme {
            r#" aria-current="true""#
        } else {
            ""
        };
        let _ = write!(
            ops_theme_links,
            r#"<a class="{cls}" href="/set-theme?theme={code}&amp;next={next}" rel="nofollow"{cur}>{lbl}</a>"#,
            code = opt.code(),
            next = theme_next_enc,
        );
    }
    let ops_theme_html = format!(
        r#"<div class="ops-theme-group" role="group" aria-label="Appearance">{ops_theme_links}</div>"#
    );

    format!(
        r#"<!DOCTYPE html>
<html lang="en"{theme_attr}>
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
{theme_meta}
  <meta name="robots" content="noindex, nofollow" />
  {meta_refresh}
  <title>JapanHandbook Ops Telemetry</title>
  <link rel="stylesheet" href="/static/tokens.css" />
  <link rel="stylesheet" href="/static/handbook.css" />
</head>
<body class="ops-body">
  <header class="ops-header">
    <div class="ops-container ops-header-inner">
      <div class="ops-brand-group">
        <span class="ops-badge">Ops</span>
        <h1 class="ops-title">JapanHandbook Server &amp; Tunnel Telemetry</h1>
        <span class="{status_cls}">{status_text}</span>
      </div>
      <div class="ops-actions">
        <span class="ops-meta">Uptime: <strong>{uptime}</strong></span>
        <span class="ops-meta">Checked: <code class="ops-mono">{checked_at}</code></span>
        <a class="ops-btn" href="{refresh_href}">Refresh</a>
        {refresh_control}
        {ops_theme_html}
        <a class="ops-btn" href="/api/telemetry">JSON</a>
        <a class="ops-btn" href="/metrics">Prometheus</a>
      </div>
    </div>
  </header>

  <main class="ops-container ops-main">
    <section class="ops-kpi-grid" aria-label="Key health indicators">
      <article class="ops-card">
        <p class="ops-kpi-label">Requests (5m / 60m / Total)</p>
        <p class="ops-kpi-value ops-num">{r5} <span class="ops-kpi-sub">/ {r60} / {rtot}</span></p>
        <p class="ops-muted">503 worker sheds: {sheds} &middot; My Number blocks: {mnb}</p>
      </article>
      <article class="ops-card">
        <p class="ops-kpi-label">5xx &amp; 429 (Rolling 5m)</p>
        <p class="ops-kpi-value ops-num">{s5_5m} <span class="ops-kpi-sub">5xx</span> &middot; {s429_5m} <span class="ops-kpi-sub">429</span></p>
        <p class="ops-muted">404 probes (5m / 60m): {s404_5m} / {s404_60m}</p>
      </article>
      <article class="ops-card">
        <p class="ops-kpi-label">Latency (last {lat_n} samples)</p>
        <p class="ops-kpi-value ops-num">{p50:.2} <span class="ops-kpi-sub">p50</span> &middot; {p95:.2} <span class="ops-kpi-sub">p95 ms</span></p>
        <p class="ops-muted">p99: {p99:.2} ms &middot; avg: {lat_avg:.2} ms &middot; max: {lat_max:.2} ms</p>
      </article>
      <article class="ops-card">
        <p class="ops-kpi-label">Origin Process &amp; Memory</p>
        <p class="ops-kpi-value ops-num">{rss_str} <span class="ops-kpi-sub">/ {limit_str}</span></p>
        <p class="ops-muted">Threads: {threads_str} &middot; Started: {started_at}</p>
      </article>
    </section>

    <section class="ops-two-col">
      <article class="ops-card">
        <div class="ops-card-head">
          <h2>Cloudflare Tunnel (<code>cloudflared</code>)</h2>
          <span class="{cf_badge_cls}">{cf_state_label}</span>
        </div>
        {cf_rows}
      </article>

      <article class="ops-card">
        <div class="ops-card-head">
          <h2>SQLite Storage &amp; Resend Alerts</h2>
          {alert_status_pill}
        </div>
        <dl class="ops-kv">
          <div><dt>SQLite + WAL</dt><dd class="ops-num">{db_size} + {wal_size}</dd></div>
          <div><dt>Guides / Proposals</dt><dd class="ops-num">{guides} / {proposals}</dd></div>
          <div><dt>Users / Active Sessions</dt><dd class="ops-num">{users} / {sessions}</dd></div>
          <div><dt>Requests / Vault Items</dt><dd class="ops-num">{reqs} / {vault}</dd></div>
          <div><dt>Alert Recipient</dt><dd>{alert_to}</dd></div>
          <div><dt>Alert Thresholds (5m)</dt><dd class="ops-num">5xx &ge; {th_5xx}, 429 &ge; {th_429} (cd {cd}s)</dd></div>
        </dl>
        {recent_alert_rows}
      </article>
    </section>

    <section class="ops-card">
      <div class="ops-card-head">
        <h2>Status Breakdown &amp; Rate Limiters</h2>
        <span class="ops-muted">Active IP buckets — Public: {pub_act}/{pub_cap} &middot; Auth: {auth_act}/{auth_cap} &middot; 404: {nf_act}/{nf_cap}</span>
      </div>
      <div class="ops-table-wrap">
        <table class="ops-table">
          <thead>
            <tr><th>Window</th><th class="ops-num">Total</th><th class="ops-num">2xx</th><th class="ops-num">3xx</th><th class="ops-num">4xx</th><th class="ops-num">404</th><th class="ops-num">429</th><th class="ops-num">5xx</th></tr>
          </thead>
          <tbody>
            {w5_row}
            {w60_row}
            {lifetime_row}
          </tbody>
        </table>
      </div>
      <p class="ops-muted ops-top-gap">429 breakdown (lifetime) — Public: {rl_pub} &middot; Auth: {rl_auth} &middot; 404 Probes: {rl_nf}</p>
    </section>

    <section class="ops-two-col">
      <article class="ops-card">
        <h2>Top Normalized Paths</h2>
        <div class="ops-table-wrap">
          <table class="ops-table">
            <thead>
              <tr><th>Path</th><th class="ops-num">Reqs</th><th class="ops-num">4xx</th><th class="ops-num">5xx</th><th class="ops-num">Avg / Max</th></tr>
            </thead>
            <tbody>{top_paths_rows}</tbody>
          </table>
        </div>
      </article>

      <article class="ops-card">
        <h2>Last 15 Minutes (UTC)</h2>
        <div class="ops-table-wrap">
          <table class="ops-table">
            <thead>
              <tr><th>Minute</th><th class="ops-num">Reqs</th><th class="ops-num">4xx</th><th class="ops-num">429</th><th class="ops-num">5xx</th></tr>
            </thead>
            <tbody>{minute_rows}</tbody>
          </table>
        </div>
      </article>
    </section>

    <section class="ops-card">
      <h2>Recent 4xx / 5xx Events (Last 30, PII-Redacted)</h2>
      <div class="ops-table-wrap">
        <table class="ops-table">
          <thead>
            <tr><th>Timestamp</th><th>Method</th><th>Safe Path</th><th class="ops-num">Status</th><th>Code</th><th class="ops-num">Duration</th></tr>
          </thead>
          <tbody>{recent_err_rows}</tbody>
        </table>
      </div>
    </section>

    <section class="ops-card">
      <h2>GCP Cloud Logging Query (Full Searchable Access &amp; Tunnel Logs)</h2>
      <p class="ops-muted">Filter structured container logs in Google Cloud Console &rarr; Logging &rarr; Logs Explorer:</p>
      <pre class="ops-code">{gcp_filter}</pre>
    </section>
  </main>
</body>
</html>"#,
        meta_refresh = meta_refresh,
        status_cls = status_cls,
        status_text = status_text,
        uptime = esc(&fmt_uptime(snap.uptime_secs)),
        checked_at = esc(&snap.checked_at),
        refresh_control = refresh_control,
        r5 = snap.window_5m.requests,
        r60 = snap.window_60m.requests,
        rtot = snap.lifetime.total_requests,
        sheds = snap.lifetime.server_busy_503,
        mnb = snap.lifetime.my_number_blocks,
        s5_5m = snap.window_5m.s5xx,
        s429_5m = snap.window_5m.s429,
        s404_5m = snap.window_5m.s404,
        s404_60m = snap.window_60m.s404,
        lat_n = snap.latency.sample_count,
        p50 = snap.latency.p50_ms,
        p95 = snap.latency.p95_ms,
        p99 = snap.latency.p99_ms,
        lat_avg = snap.latency.avg_ms,
        lat_max = snap.latency.max_ms,
        rss_str = esc(&rss_str),
        limit_str = esc(&limit_str),
        threads_str = esc(&threads_str),
        started_at = esc(&snap.started_at),
        cf_badge_cls = cf_badge_cls,
        cf_state_label = cf_state_label,
        cf_rows = cf_rows,
        alert_status_pill = alert_status_pill,
        db_size = esc(&fmt_bytes(snap.db.db_bytes)),
        wal_size = esc(&fmt_bytes(snap.db.wal_bytes)),
        guides = snap.db.guides,
        proposals = snap.db.proposals,
        users = snap.db.users,
        sessions = snap.db.active_sessions,
        reqs = snap.db.info_requests,
        vault = snap.db.vault_items,
        alert_to = esc(snap.alerts.alert_email_to.as_deref().unwrap_or("—")),
        th_5xx = snap.alerts.threshold_5xx_5m,
        th_429 = snap.alerts.threshold_429_5m,
        cd = snap.alerts.cooldown_secs,
        recent_alert_rows = recent_alert_rows,
        pub_act = snap.rate_limiters.public.active_buckets,
        pub_cap = snap.rate_limiters.public.max_entries,
        auth_act = snap.rate_limiters.auth.active_buckets,
        auth_cap = snap.rate_limiters.auth.max_entries,
        nf_act = snap.rate_limiters.not_found.active_buckets,
        nf_cap = snap.rate_limiters.not_found.max_entries,
        w5_row = render_window_row("5 min", &snap.window_5m),
        w60_row = render_window_row("60 min", &snap.window_60m),
        lifetime_row = lifetime_row,
        rl_pub = snap.lifetime.rl_public_429,
        rl_auth = snap.lifetime.rl_auth_429,
        rl_nf = snap.lifetime.rl_not_found_429,
        top_paths_rows = top_paths_rows,
        minute_rows = minute_rows,
        recent_err_rows = recent_err_rows,
        gcp_filter = esc(gcp_filter_snippet),
        theme_attr = active_theme.html_attr(),
        theme_meta = active_theme.head_color_meta_html(),
        refresh_href = refresh_href,
        ops_theme_html = ops_theme_html,
    )
}
