use serde_json::json;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crate::crypto::now_iso8601;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Debug = 10,
    Info = 20,
    Warn = 30,
    Error = 40,
    Silent = 100,
}

impl Level {
    fn parse(raw: &str) -> Self {
        match raw.to_lowercase().as_str() {
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" => Self::Warn,
            "error" => Self::Error,
            "silent" => Self::Silent,
            _ => Self::Info,
        }
    }

    fn gcp_severity(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARNING",
            Self::Error => "ERROR",
            Self::Silent => "DEFAULT",
        }
    }
}

/// PII-safe structured JSON logger.
/// Logs only allowlisted request metadata (ts, level, request_id, method, path, status,
/// duration_ms, error_code) and safe lifecycle events. Never logs bodies, query strings,
/// headers, tokens, or IP addresses.
#[derive(Clone)]
pub struct Logger {
    min_level: Level,
    sink: Option<Arc<Mutex<Vec<String>>>>,
}

impl Logger {
    pub fn new(level_str: &str) -> Self {
        Self {
            min_level: Level::parse(level_str),
            sink: None,
        }
    }

    pub fn with_capture(level_str: &str) -> (Self, Arc<Mutex<Vec<String>>>) {
        let buf = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                min_level: Level::parse(level_str),
                sink: Some(Arc::clone(&buf)),
            },
            buf,
        )
    }

    fn emit(&self, level: Level, level_name: &str, payload: serde_json::Value) {
        if level < self.min_level {
            return;
        }
        let mut obj = match payload {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        obj.insert("ts".to_string(), json!(now_iso8601()));
        obj.insert("level".to_string(), json!(level_name));
        obj.insert("severity".to_string(), json!(level.gcp_severity()));

        let line = serde_json::Value::Object(obj).to_string();
        if let Some(sink) = &self.sink {
            if let Ok(mut guard) = sink.lock() {
                guard.push(line);
            }
        } else {
            let mut stdout = io::stdout().lock();
            let _ = writeln!(stdout, "{line}");
        }
    }

    pub fn log_request(
        &self,
        request_id: &str,
        method: &str,
        path: &str,
        status: u16,
        duration_ms: f64,
        error_code: Option<&str>,
    ) {
        let (lvl, lvl_str) = if status >= 500 {
            (Level::Error, "error")
        } else if status >= 400 {
            (Level::Warn, "warn")
        } else {
            (Level::Info, "info")
        };

        self.emit(
            lvl,
            lvl_str,
            json!({
                "event": "http_request",
                "request_id": sanitize_log_field(request_id),
                "method": sanitize_log_field(method),
                "path": sanitize_log_field(path),
                "status": status,
                "duration_ms": (duration_ms * 100.0).round() / 100.0,
                "error_code": error_code.map(sanitize_log_field),
            }),
        );
    }

    pub fn log_server_started(&self, host: &str, port: u16) {
        self.emit(
            Level::Info,
            "info",
            json!({
                "event": "server_started",
                "host": sanitize_log_field(host),
                "port": port,
            }),
        );
    }

    pub fn log_ops_server_started(&self, host: &str, port: u16) {
        self.emit(
            Level::Info,
            "info",
            json!({
                "event": "ops_server_started",
                "host": sanitize_log_field(host),
                "port": port,
            }),
        );
    }

    pub fn log_server_stopped(&self) {
        self.emit(
            Level::Info,
            "info",
            json!({
                "event": "server_stopped",
            }),
        );
    }

    pub fn log_password_reset_dispatched(&self, token_id: &str, email_id: &str) {
        self.emit(
            Level::Info,
            "info",
            json!({
                "event": "password_reset_dispatched",
                "token_id": sanitize_log_field(token_id),
                "email_id": sanitize_log_field(email_id),
            }),
        );
    }

    pub fn log_password_reset_failed(&self, token_id: &str, reason: &str) {
        self.emit(
            Level::Warn,
            "warn",
            json!({
                "event": "password_reset_send_failed",
                "token_id": sanitize_log_field(token_id),
                "reason": sanitize_log_field(reason),
            }),
        );
    }

    pub fn log_ops_alert_sent(&self, kind: &str, email_id: &str) {
        self.emit(
            Level::Warn,
            "warn",
            json!({
                "event": "ops_alert_sent",
                "kind": sanitize_log_field(kind),
                "email_id": sanitize_log_field(email_id),
            }),
        );
    }

    pub fn log_ops_alert_failed(&self, kind: &str, reason: &str) {
        self.emit(
            Level::Error,
            "error",
            json!({
                "event": "ops_alert_failed",
                "kind": sanitize_log_field(kind),
                "reason": sanitize_log_field(reason),
            }),
        );
    }

    pub fn log_worker_panic(&self, worker_name: &str) {
        self.emit(
            Level::Error,
            "error",
            json!({
                "event": "worker_panic",
                "worker": sanitize_log_field(worker_name),
            }),
        );
    }
}

fn sanitize_log_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(256));
    let mut chars = raw.chars().peekable();
    let mut count = 0usize;
    while let Some(ch) = chars.next() {
        if count >= 256 {
            break;
        }
        // Strip ANSI CSI sequences (ESC [ ... final_byte)
        if ch == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                let _ = chars.next();
                for seq_ch in chars.by_ref() {
                    if ('@'..='~').contains(&seq_ch) {
                        break;
                    }
                }
            }
            continue;
        }
        if ch.is_control()
            || matches!(
                ch,
                '\u{009B}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
        {
            out.push(' ');
        } else {
            out.push(ch);
        }
        count += 1;
    }
    out
}
