use serde_json::{json, Value};
use std::thread;
use std::time::Duration;

use crate::config::Config;
use crate::http_client::http_json;
use crate::i18n::ReaderLang;

const EMAIL_DARK_HEAD: &str = r##"<head>
  <meta charset="utf-8" />
  <meta name="color-scheme" content="light dark" />
  <meta name="supported-color-schemes" content="light dark" />
  <style>
    :root { color-scheme: light dark; supported-color-schemes: light dark; }
    @media (prefers-color-scheme: dark) {
      body, .em-body { background: #131417 !important; color: #ece9e2 !important; }
      .em-card { background: #1c1e24 !important; border-color: #2c303a !important; }
      .em-title { color: #ece9e2 !important; }
      .em-text { color: #c5c1b8 !important; }
      .em-muted { color: #9c978d !important; }
      .em-cta { background: #8ab8f0 !important; color: #0f1116 !important; }
      .em-link, .em-link a { color: #8ab8f0 !important; }
      .em-alert { color: #f28574 !important; }
      .em-hr { border-top-color: #2c303a !important; }
      .em-cell-k { border-bottom-color: #2c303a !important; color: #c5c1b8 !important; }
      .em-cell-v { border-bottom-color: #2c303a !important; color: #ece9e2 !important; }
    }
  </style>
</head>"##;

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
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

pub fn build_password_reset_message(
    reset_url: &str,
    reply_to: &str,
    ttl_minutes: u64,
    lang: ReaderLang,
) -> (String, String, String) {
    let esc_url = escape_html(reset_url);

    let (subject, heading, intro, btn_label, expiry_line, ignore_line, fallback_label, support_label) =
        match lang {
            ReaderLang::Ja => (
                "【JapanHandbook】パスワード再設定のご案内".to_string(),
                "パスワードの再設定".to_string(),
                "JapanHandbook アカウントのパスワード再設定リクエストを受け付けました。".to_string(),
                "新しいパスワードを設定する".to_string(),
                format!("このリンクはセキュリティのため {ttl_minutes} 分間有効（1回限り）です。"),
                "お心当たりがない場合は、このままこのメールを破棄してください（パスワードは変更されません）。"
                    .to_string(),
                "ボタンが開かない場合は、次のURLをブラウザに貼り付けてください：".to_string(),
                format!("ご不明点はこのメールへの返信、または {reply_to} までご連絡ください。"),
            ),
            ReaderLang::ZhHans => (
                "【JapanHandbook】重置密码链接".to_string(),
                "重置您的密码".to_string(),
                "我们收到了您重置 JapanHandbook 账户密码的请求。".to_string(),
                "设置新密码".to_string(),
                format!("出于安全考虑，此链接仅在 {ttl_minutes} 分钟内有效且只能使用一次。"),
                "如果这不是您本人的操作，请直接忽略此邮件，您的当前密码不会被更改。".to_string(),
                "如果上方按钮无法打开，请复制以下链接到浏览器访问：".to_string(),
                format!("如需帮助，请直接回复本邮件或联系 {reply_to}。"),
            ),
            ReaderLang::En => (
                "Reset your JapanHandbook password".to_string(),
                "Reset your password".to_string(),
                "We received a request to reset the password for your JapanHandbook account."
                    .to_string(),
                "Choose a new password".to_string(),
                format!("This single-use link expires in {ttl_minutes} minutes."),
                "If you did not request this, you can safely ignore this email — your password has not changed."
                    .to_string(),
                "If the button above does not open, paste this link into your browser:"
                    .to_string(),
                format!("Need help? Reply to this email or write to {reply_to}."),
            ),
        };

    let html_lang = lang.code();
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="{html_lang}">
{dark_head}
<body class="em-body" style="margin:0;padding:24px;background:#f7f4ed;color:#1c1b18;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;line-height:1.6;">
  <div class="em-card" style="max-width:540px;margin:0 auto;background:#ffffff;border:1px solid #e4dfd3;border-radius:12px;padding:28px;">
    <p class="em-muted" style="margin:0 0 8px;font-size:12px;letter-spacing:0.06em;text-transform:uppercase;color:#6c675e;">JapanHandbook</p>
    <h1 class="em-title" style="margin:0 0 12px;font-size:22px;color:#1c1b18;">{heading}</h1>
    <p class="em-text" style="margin:0 0 18px;color:#4a463f;">{intro}</p>
    <p style="margin:0 0 20px;">
      <a class="em-cta" href="{esc_url}" style="display:inline-block;background:#1f3a5f;color:#ffffff;text-decoration:none;font-weight:600;padding:12px 20px;border-radius:8px;">{btn_label}</a>
    </p>
    <p class="em-text" style="margin:0 0 10px;font-size:14px;color:#4a463f;">{expiry_line}</p>
    <p class="em-text" style="margin:0 0 16px;font-size:14px;color:#4a463f;">{ignore_line}</p>
    <p class="em-muted" style="margin:0 0 6px;font-size:13px;color:#6c675e;">{fallback_label}</p>
    <p class="em-link" style="margin:0 0 18px;font-size:13px;word-break:break-all;color:#1f3a5f;">{esc_url}</p>
    <hr class="em-hr" style="border:none;border-top:1px solid #e4dfd3;margin:18px 0;" />
    <p class="em-muted" style="margin:0;font-size:12px;color:#6c675e;">{esc_support}</p>
  </div>
</body>
</html>"#,
        html_lang = escape_html(html_lang),
        dark_head = EMAIL_DARK_HEAD,
        heading = escape_html(&heading),
        intro = escape_html(&intro),
        esc_url = esc_url,
        btn_label = escape_html(&btn_label),
        expiry_line = escape_html(&expiry_line),
        ignore_line = escape_html(&ignore_line),
        fallback_label = escape_html(&fallback_label),
        esc_support = escape_html(&support_label),
    );

    let text = format!(
        "{heading}\n\n{intro}\n\n{reset_url}\n\n{expiry_line}\n{ignore_line}\n\n{support_label}\n"
    );

    (subject, html, text)
}

fn retry_delay_for_status(attempt: usize, retry_after_hdr: Option<&str>) -> Duration {
    if let Some(raw) = retry_after_hdr {
        if let Ok(secs) = raw.trim().parse::<u64>() {
            if secs == 0 {
                return Duration::from_millis(250);
            }
            return Duration::from_secs(secs.min(2));
        }
    }
    match attempt {
        0 => Duration::from_millis(250),
        _ => Duration::from_millis(750),
    }
}

fn send_resend_payload(
    config: &Config,
    payload: &Value,
    idempotency_key: &str,
) -> Result<String, String> {
    let Some(ref secret) = config.resend_api_key else {
        return Err("RESEND_API_KEY is not configured".to_string());
    };

    let auth_header = format!("Bearer {}", secret.expose());
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("Idempotency-Key", idempotency_key),
        ("User-Agent", "japanhandbook/1.0"),
    ];

    for attempt in 0..3usize {
        match http_json(&config.resend_api_base_url, "POST", "/emails", &headers, Some(payload)) {
            Ok(resp) if (200..300).contains(&resp.status) => {
                let email_id = resp
                    .json()
                    .ok()
                    .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| format!("accepted-{}", resp.status));
                return Ok(email_id);
            }
            Ok(resp) if resp.status == 429 || (500..600).contains(&resp.status) => {
                if attempt < 2 {
                    let delay = if resp.status == 429 {
                        retry_delay_for_status(attempt, resp.header("retry-after"))
                    } else {
                        retry_delay_for_status(attempt, None)
                    };
                    thread::sleep(delay);
                    continue;
                }
                return Err(format!("Resend API error (HTTP {})", resp.status));
            }
            Ok(resp) => {
                return Err(format!("Resend API rejected request (HTTP {})", resp.status));
            }
            Err(err) => {
                if attempt < 2 {
                    thread::sleep(retry_delay_for_status(attempt, None));
                    continue;
                }
                return Err(err);
            }
        }
    }

    Err("Resend API send attempts exhausted".to_string())
}

pub fn send_password_reset_email(
    config: &Config,
    to_email: &str,
    reset_url: &str,
    token_id: &str,
    lang: ReaderLang,
) -> Result<String, String> {
    if config.resend_api_key.is_none() {
        return Err("RESEND_API_KEY is not configured".to_string());
    }

    let (subject, html, text) = build_password_reset_message(
        reset_url,
        &config.email_reply_to,
        config.password_reset_ttl_minutes,
        lang,
    );

    let payload = json!({
        "from": config.email_from,
        "to": [to_email],
        "reply_to": config.email_reply_to,
        "subject": subject,
        "html": html,
        "text": text,
    });
    let idempotency_key = format!("password-reset/{token_id}");
    send_resend_payload(config, &payload, &idempotency_key)
}

pub fn build_ops_alert_message(
    title: &str,
    details: &[(String, String)],
) -> (String, String) {
    let mut rows_html = String::new();
    let mut text_lines = String::new();
    for (k, v) in details {
        rows_html.push_str(&format!(
            "<tr><td class=\"em-cell-k\" style=\"padding:6px 10px;border-bottom:1px solid #e4dfd3;font-weight:600;color:#4a463f;\">{}</td><td class=\"em-cell-v\" style=\"padding:6px 10px;border-bottom:1px solid #e4dfd3;font-family:monospace;color:#1c1b18;\">{}</td></tr>",
            escape_html(k),
            escape_html(v)
        ));
        text_lines.push_str(&format!("{k}: {v}\n"));
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
{dark_head}
<body class="em-body" style="margin:0;padding:24px;background:#f7f4ed;color:#1c1b18;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;line-height:1.6;">
  <div class="em-card" style="max-width:600px;margin:0 auto;background:#ffffff;border:1px solid #e4dfd3;border-radius:12px;padding:24px;">
    <p class="em-alert" style="margin:0 0 6px;font-size:12px;letter-spacing:0.06em;text-transform:uppercase;color:#b93829;font-weight:700;">JapanHandbook Ops Alert</p>
    <h1 class="em-title" style="margin:0 0 14px;font-size:20px;color:#1c1b18;">{esc_title}</h1>
    <table style="width:100%;border-collapse:collapse;font-size:13px;margin:0 0 16px;">{rows_html}</table>
    <p class="em-muted" style="margin:0;font-size:12px;color:#6c675e;">Inspect live metrics at https://ops.japanhandbook.jp or GCP Cloud Logging.</p>
  </div>
</body>
</html>"#,
        dark_head = EMAIL_DARK_HEAD,
        esc_title = escape_html(title),
        rows_html = rows_html,
    );

    let text = format!("JapanHandbook Ops Alert: {title}\n\n{text_lines}\nInspect live metrics at https://ops.japanhandbook.jp or GCP Cloud Logging.\n");
    (html, text)
}

pub fn send_ops_alert_email(
    config: &Config,
    to_email: &str,
    subject: &str,
    title: &str,
    details: &[(String, String)],
    idempotency_key: &str,
) -> Result<String, String> {
    if config.resend_api_key.is_none() {
        return Err("RESEND_API_KEY is not configured".to_string());
    }

    let (html, text) = build_ops_alert_message(title, details);

    let payload = json!({
        "from": config.email_from,
        "to": [to_email],
        "reply_to": config.email_reply_to,
        "subject": subject,
        "html": html,
        "text": text,
    });
    send_resend_payload(config, &payload, idempotency_key)
}
