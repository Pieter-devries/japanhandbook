use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

use crate::error::{ApiError, ApiResult};
use crate::models::Citation;

pub const ALLOWED_LANGUAGES: &[&str] = &["en", "ja", "bilingual"];
pub const ALLOWED_AUTHORITY_TYPES: &[&str] = &[
    "national_gov",
    "prefectural_gov",
    "municipal_gov",
    "quasi_gov_primary",
];

struct HostPatterns {
    national_go_jp: Regex,
    local_lg_jp: Regex,
    prefectural_lg_jp: Regex,
    tokyo_metro_jp: Regex,
    kanagawa_pref_jp: Regex,
    tokyo_city_jp: Regex,
    kanto_city_jp: Regex,
    quasi_gov_primary: Regex,
}

fn host_patterns() -> &'static HostPatterns {
    static PATTERNS: OnceLock<HostPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| HostPatterns {
        national_go_jp: Regex::new(r"^([a-z0-9-]+\.)+go\.jp$").unwrap(),
        local_lg_jp: Regex::new(r"^([a-z0-9-]+\.)+lg\.jp$").unwrap(),
        prefectural_lg_jp: Regex::new(
            r"^(?:[a-z0-9-]+\.)*(?:metro\.tokyo|pref\.[a-z0-9-]+)\.lg\.jp$",
        )
        .unwrap(),
        tokyo_metro_jp: Regex::new(r"^(?:www\.)?metro\.tokyo\.jp$").unwrap(),
        kanagawa_pref_jp: Regex::new(r"^(?:[a-z0-9-]+\.)*pref\.(?:kanagawa|kyoto)\.jp$").unwrap(),
        tokyo_city_jp: Regex::new(r"^(?:www\.)?city\.[a-z0-9-]+\.tokyo\.jp$").unwrap(),
        kanto_city_jp: Regex::new(
            r"^(?:www\.)?city\.(?:kawasaki|chiba|sagamihara\.kanagawa|kamakura\.kanagawa)\.jp$",
        )
        .unwrap(),
        quasi_gov_primary: Regex::new(
            r"^(?:[a-z0-9-]+\.)*(?:clair\.or\.jp|houterasu\.or\.jp|tokyo-tsunagari\.or\.jp|tokyo-co2down\.jp|kyoukaikenpo\.or\.jp|ideco-koushiki\.jp|post\.japanpost\.jp)$",
        )
        .unwrap(),
    })
}

pub fn infer_authority_type(hostname: &str) -> Option<&'static str> {
    if hostname.is_empty() {
        return None;
    }
    let host = hostname.to_ascii_lowercase();
    let p = host_patterns();
    if p.national_go_jp.is_match(&host) {
        return Some("national_gov");
    }
    if p.local_lg_jp.is_match(&host) {
        return Some(if p.prefectural_lg_jp.is_match(&host) {
            "prefectural_gov"
        } else {
            "municipal_gov"
        });
    }
    if p.tokyo_metro_jp.is_match(&host) || p.kanagawa_pref_jp.is_match(&host) {
        return Some("prefectural_gov");
    }
    if p.tokyo_city_jp.is_match(&host) || p.kanto_city_jp.is_match(&host) {
        return Some("municipal_gov");
    }
    if p.quasi_gov_primary.is_match(&host) {
        return Some("quasi_gov_primary");
    }
    None
}

/// Strictly parse an HTTPS URL without userinfo and extract `(normalized_href, hostname)`.
pub fn parse_strict_https_url(raw: &str) -> Result<(String, String), (&'static str, &'static str)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(("VALIDATION_ERROR", "Citation url is not a valid URL"));
    }

    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") {
        if lower.contains("://") {
            return Err(("INVALID_CITATION_DOMAIN", "Citation URL must use https:"));
        }
        return Err(("VALIDATION_ERROR", "Citation url is not a valid URL"));
    }

    let after_scheme = &trimmed[8..];
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() {
        return Err(("VALIDATION_ERROR", "Citation url is not a valid URL"));
    }
    if authority.contains('@') {
        return Err((
            "INVALID_CITATION_DOMAIN",
            "Citation URL must not include userinfo credentials",
        ));
    }

    // Reject IPv6 brackets and validate optional port
    if authority.contains('[') || authority.contains(']') {
        return Err((
            "INVALID_CITATION_DOMAIN",
            "Citation domain is not in the authoritative primary source allowlist",
        ));
    }

    let (host, port_part) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };

    if let Some(p) = port_part {
        if p.is_empty() || p.parse::<u16>().is_err() {
            return Err(("VALIDATION_ERROR", "Citation url has an invalid port"));
        }
    }

    if host.is_empty() || host.contains('\\') || host.ends_with('.') || host.starts_with('.') {
        return Err(("VALIDATION_ERROR", "Citation url has an invalid hostname"));
    }

    let rest = &after_scheme[authority_end..];
    let normalized_rest = if rest.is_empty() { "/" } else { rest };
    let host_lower = host.to_ascii_lowercase();
    let normalized = match port_part {
        Some(p) if p != "443" => format!("https://{host_lower}:{p}{normalized_rest}"),
        _ => format!("https://{host_lower}{normalized_rest}"),
    };

    Ok((normalized, host_lower))
}

pub fn is_authoritative_url(raw: &str) -> bool {
    match parse_strict_https_url(raw) {
        Ok((_, host)) => infer_authority_type(&host).is_some(),
        Err(_) => false,
    }
}

pub fn validate_citations_value(citations_val: &Value) -> ApiResult<Vec<Citation>> {
    let arr = citations_val.as_array().ok_or_else(|| {
        ApiError::validation(
            "citations must be a non-empty array of authoritative primary sources",
            "citations",
        )
    })?;

    if arr.is_empty() {
        return Err(ApiError::validation(
            "citations must be a non-empty array of authoritative primary sources",
            "citations",
        ));
    }
    if arr.len() > 30 {
        return Err(ApiError::validation(
            "citations must contain at most 30 entries",
            "citations",
        ));
    }

    let mut normalized = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let obj = item.as_object().ok_or_else(|| {
            ApiError::unprocessable("VALIDATION_ERROR", "Each citation entry must be an object")
                .with_details(json!({ "field": "citations", "index": idx }))
        })?;

        let raw_url = obj
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ApiError::unprocessable(
                    "VALIDATION_ERROR",
                    "Each citation must include a non-empty url",
                )
                .with_details(json!({ "field": "citations", "index": idx }))
            })?;

        let (href, host) = parse_strict_https_url(raw_url).map_err(|(code, msg)| {
            ApiError::unprocessable(code, msg)
                .with_details(json!({ "field": "citations", "index": idx }))
        })?;

        let inferred = infer_authority_type(&host).ok_or_else(|| {
            ApiError::unprocessable(
                "INVALID_CITATION_DOMAIN",
                "Citation domain is not in the authoritative primary source allowlist",
            )
            .with_details(json!({ "field": "citations", "index": idx }))
        })?;

        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ApiError::unprocessable(
                    "VALIDATION_ERROR",
                    "Each citation must include a non-empty title",
                )
                .with_details(json!({ "field": "citations", "index": idx }))
            })?;

        let language = obj
            .get("language")
            .and_then(Value::as_str)
            .filter(|s| ALLOWED_LANGUAGES.contains(s))
            .ok_or_else(|| {
                ApiError::unprocessable(
                    "VALIDATION_ERROR",
                    "Citation language must be one of en, ja, or bilingual",
                )
                .with_details(json!({ "field": "citations", "index": idx }))
            })?;

        let authority_type = match obj.get("authority_type") {
            None | Some(Value::Null) => inferred.to_string(),
            Some(Value::String(s)) if ALLOWED_AUTHORITY_TYPES.contains(&s.as_str()) => s.clone(),
            _ => {
                return Err(ApiError::unprocessable(
                    "VALIDATION_ERROR",
                    "Citation authority_type is invalid",
                )
                .with_details(json!({ "field": "citations", "index": idx })));
            }
        };

        normalized.push(Citation {
            url: href,
            title: title.to_string(),
            authority_type,
            language: language.to_string(),
        });
    }

    Ok(normalized)
}

pub fn validate_citations_slice(citations: &[Citation]) -> ApiResult<Vec<Citation>> {
    let val = serde_json::to_value(citations)
        .map_err(|_| ApiError::validation("Invalid citations", "citations"))?;
    validate_citations_value(&val)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japan_post_domains_are_allowlisted_and_spoofed_subdomains_rejected() {
        assert_eq!(
            infer_authority_type("www.post.japanpost.jp"),
            Some("quasi_gov_primary")
        );
        assert_eq!(
            infer_authority_type("post.japanpost.jp"),
            Some("quasi_gov_primary")
        );
        assert!(is_authoritative_url(
            "https://www.post.japanpost.jp/service/send/domestic/option/syomei/"
        ));
        assert!(is_authoritative_url(
            "https://www.post.japanpost.jp/service/send/domestic/web/electronic-certified-mail/"
        ));
        assert!(!is_authoritative_url(
            "http://www.post.japanpost.jp/service/send/domestic/option/syomei/"
        ));
        assert!(!is_authoritative_url(
            "https://post.japanpost.jp.evil.example/service/"
        ));
    }
}
