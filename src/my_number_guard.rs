use regex::Regex;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::OnceLock;

use crate::citations::is_authoritative_url;
use crate::crypto::is_strict_base64;
use crate::error::{ApiError, ApiResult};

const FORBIDDEN_KEY_SUBSTRINGS: &[&str] = &[
    "mynumber",
    "individualnumber",
    "kojinbango",
    "kojimbango",
    "マイナンバー",
    "まいなんばー",
    "個人番号",
    "こじんばんごう",
    "コジンバンゴウ",
    "通知カード",
    "つうちかーど",
    "mynumbercard",
    "kojinbangocard",
];

struct GuardPatterns {
    uuid_re: Regex,
    iso_date_re: Regex,
    keyword: Regex,
    vault_keyword: Regex,
    proximity_digit: Regex,
    benign_year: Regex,
    url_re: Regex,
    vault_base64_paths: HashSet<&'static str>,
}

fn patterns() -> &'static GuardPatterns {
    static PATTERNS: OnceLock<GuardPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let mut vault_base64_paths = HashSet::new();
        vault_base64_paths.insert("crypto_envelope.kdf_salt");
        vault_base64_paths.insert("crypto_envelope.iv");
        vault_base64_paths.insert("crypto_envelope.auth_tag");
        vault_base64_paths.insert("crypto_envelope.ciphertext");
        vault_base64_paths.insert("crypto_envelope.ciphertext_blob_b64");
        vault_base64_paths.insert("encrypted_meta.iv");
        vault_base64_paths.insert("encrypted_meta.auth_tag");
        vault_base64_paths.insert("encrypted_meta.ciphertext_b64");

        GuardPatterns {
            uuid_re: Regex::new(
                r"(?i)(?-u:\b)[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}(?-u:\b)",
            )
            .unwrap(),
            iso_date_re: Regex::new(
                r"\b(?:19|20)[0-9]{2}[-/](?:0[1-9]|1[0-2])[-/](?:0[1-9]|[12][0-9]|3[01])(?:[T ](?:[01][0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9](?:\.[0-9]+)?)?(?:Z|[+-][0-2][0-9]:?[0-5][0-9])?)?\b",
            )
            .unwrap(),
            keyword: Regex::new(
                r"(?i)(?:^|[^a-z])(?:my[\s_-]*number(?:[\s_-]*card)?|individual[\s_-]*number(?:[\s_-]*card)?|koji[nm][\s_-]*bango(?:[\s_-]*card)?)(?:[^a-z]|$)|マイナンバー|まいなんばー|個人番号|こじんばんごう|コジンバンゴウ|通知カード|つうちかーど",
            )
            .unwrap(),
            vault_keyword: Regex::new(
                r"(?i)(?:^|[^a-z])(?:my[\s_-]*number|individual[\s_-]*number|koji[nm][\s_-]*bango)(?:[^a-z]|$)|マイナンバー|まいなんばー|個人番号|こじんばんごう|コジンバンゴウ|通知カード",
            )
            .unwrap(),
            proximity_digit: Regex::new(r"[0-9]{4,}|[0-9]{4}[-\s._/・][0-9]{4}[-\s._/・][0-9]{4}")
                .unwrap(),
            benign_year: Regex::new(
                r"(?i)\b(?:in|since|from|until|before|after|for|as of)\s+(?:19|20)[0-9]{2}\b|(?:19|20)[0-9]{2}年",
            )
            .unwrap(),
            url_re: Regex::new(r"https?://\S+").unwrap(),
            vault_base64_paths,
        }
    })
}

fn is_ignored_format_or_combining(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{0300}'..='\u{036F}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
    )
}

fn fold_unicode_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        return Some(ch);
    }
    let cp = ch as u32;
    match ch {
        '\u{FF10}'..='\u{FF19}' => char::from_u32((cp - 0xFF10) + b'0' as u32),
        '\u{0660}'..='\u{0669}' => char::from_u32((cp - 0x0660) + b'0' as u32),
        '\u{06F0}'..='\u{06F9}' => char::from_u32((cp - 0x06F0) + b'0' as u32),
        '\u{2080}'..='\u{2089}' => char::from_u32((cp - 0x2080) + b'0' as u32),
        '\u{1D7CE}'..='\u{1D7FF}' => char::from_u32(((cp - 0x1D7CE) % 10) + b'0' as u32),
        '\u{2070}' | '\u{24EA}' => Some('0'),
        '\u{00B9}' => Some('1'),
        '\u{00B2}' => Some('2'),
        '\u{00B3}' => Some('3'),
        '\u{2074}'..='\u{2079}' => char::from_u32((cp - 0x2074) + b'4' as u32),
        '\u{2460}'..='\u{2468}' => char::from_u32((cp - 0x2460) + b'1' as u32),
        '\u{2776}'..='\u{277E}' => char::from_u32((cp - 0x2776) + b'1' as u32),
        '\u{2780}'..='\u{2788}' => char::from_u32((cp - 0x2780) + b'1' as u32),
        _ => None,
    }
}

const HW_KATAKANA_MAP: [char; 45] = [
    'ア', 'イ', 'ウ', 'エ', 'オ', 'カ', 'キ', 'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ',
    'チ', 'ツ', 'テ', 'ト', 'ナ', 'ニ', 'ヌ', 'ネ', 'ノ', 'ハ', 'ヒ', 'フ', 'ヘ', 'ホ', 'マ', 'ミ',
    'ム', 'メ', 'モ', 'ヤ', 'ユ', 'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ', 'ワ', 'ン',
];

fn fold_hw_katakana_dakuten(base: char, mark: char) -> Option<char> {
    match mark {
        '\u{FF9E}' => match base {
            'ウ' => Some('ヴ'),
            'カ' => Some('ガ'),
            'キ' => Some('ギ'),
            'ク' => Some('グ'),
            'ケ' => Some('ゲ'),
            'コ' => Some('ゴ'),
            'サ' => Some('ザ'),
            'シ' => Some('ジ'),
            'ス' => Some('ズ'),
            'セ' => Some('ゼ'),
            'ソ' => Some('ゾ'),
            'タ' => Some('ダ'),
            'チ' => Some('ヂ'),
            'ツ' => Some('ヅ'),
            'テ' => Some('デ'),
            'ト' => Some('ド'),
            'ハ' => Some('バ'),
            'ヒ' => Some('ビ'),
            'フ' => Some('ブ'),
            'ヘ' => Some('ベ'),
            'ホ' => Some('ボ'),
            _ => None,
        },
        '\u{FF9F}' => match base {
            'ハ' => Some('パ'),
            'ヒ' => Some('ピ'),
            'フ' => Some('プ'),
            'ヘ' => Some('ペ'),
            'ホ' => Some('ポ'),
            _ => None,
        },
        _ => None,
    }
}

/// Fold full-width ASCII (`FF01..FF5E`), Unicode digits, half-width katakana (incl. dakuten),
/// invisible/combining format chars, ideographic spaces, and Unicode dashes/hyphens
/// into canonical form so obfuscated My Numbers cannot bypass detection.
pub fn normalize_text(input: &str) -> String {
    let chars: Vec<char> = input
        .chars()
        .filter(|&c| !is_ignored_format_or_combining(c))
        .collect();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;

    while idx < chars.len() {
        let ch = chars[idx];
        if let Some(d) = fold_unicode_digit(ch) {
            out.push(d);
            idx += 1;
            continue;
        }
        if ('\u{FF66}'..='\u{FF9F}').contains(&ch) {
            let base = match ch {
                '\u{FF66}' => 'ヲ',
                '\u{FF67}' => 'ァ',
                '\u{FF68}' => 'ィ',
                '\u{FF69}' => 'ゥ',
                '\u{FF6A}' => 'ェ',
                '\u{FF6B}' => 'ォ',
                '\u{FF6C}' => 'ャ',
                '\u{FF6D}' => 'ュ',
                '\u{FF6E}' => 'ョ',
                '\u{FF6F}' => 'ッ',
                '\u{FF70}' => {
                    let prev_digit = idx > 0 && is_ascii_or_fw_digit(chars[idx - 1]);
                    let next_digit = idx + 1 < chars.len() && is_ascii_or_fw_digit(chars[idx + 1]);
                    if prev_digit && next_digit {
                        '-'
                    } else {
                        'ー'
                    }
                }
                '\u{FF71}'..='\u{FF9D}' => HW_KATAKANA_MAP[(ch as u32 - 0xFF71) as usize],
                '\u{FF9E}' => '゛',
                '\u{FF9F}' => '゜',
                _ => ch,
            };
            if idx + 1 < chars.len() {
                if let Some(voiced) = fold_hw_katakana_dakuten(base, chars[idx + 1]) {
                    out.push(voiced);
                    idx += 2;
                    continue;
                }
            }
            out.push(base);
            idx += 1;
            continue;
        }
        let folded = match ch {
            '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32((ch as u32) - 0xFEE0).unwrap_or(ch),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            '\u{30FC}' | '\u{30FB}' | '\u{FF65}' => {
                // Prolonged sound mark or middle dot between digits acts like a separator
                let prev_digit = idx > 0 && is_ascii_or_fw_digit(chars[idx - 1]);
                let next_digit = idx + 1 < chars.len() && is_ascii_or_fw_digit(chars[idx + 1]);
                if prev_digit && next_digit {
                    '-'
                } else {
                    ch
                }
            }
            _ => ch,
        };
        out.push(folded);
        idx += 1;
    }
    out
}

fn is_ascii_or_fw_digit(ch: char) -> bool {
    fold_unicode_digit(ch).is_some()
}

fn normalize_key(key: &str) -> String {
    normalize_text(key)
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | ' ' | '\t' | '.'))
        .collect()
}

pub fn is_forbidden_key(key: &str) -> bool {
    let norm = normalize_key(key);
    FORBIDDEN_KEY_SUBSTRINGS
        .iter()
        .any(|forbidden| norm.contains(forbidden))
}

fn is_digit_separator(ch: char) -> bool {
    matches!(
        ch,
        '-' | ' ' | '\t' | '.' | '_' | '/' | '・' | '\u{30FC}' | '\u{FF65}'
    )
}

fn is_uniform_digit_run_12(chars: &[char], sep: char) -> bool {
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut digit_count = 0usize;
        let mut j = i;
        while j < chars.len() {
            if chars[j].is_ascii_digit() {
                digit_count += 1;
                j += 1;
                continue;
            }
            if chars[j] == sep {
                let mut k = j;
                while k < chars.len() && chars[k] == sep {
                    k += 1;
                }
                if k < chars.len() && chars[k].is_ascii_digit() {
                    j = k;
                    continue;
                }
            }
            break;
        }
        if digit_count == 12 {
            return true;
        }
        i = j;
    }
    false
}

fn has_twelve_digit_pattern(norm: &str) -> bool {
    let p = patterns();
    let no_uuid = p.uuid_re.replace_all(norm, " ");
    let cleaned = p.iso_date_re.replace_all(&no_uuid, " ");

    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // Scan maximal run of digit groups separated by valid My Number separators.
        let mut groups: Vec<usize> = Vec::new();
        let mut j = i;
        while j < chars.len() {
            let d_start = j;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            groups.push(j - d_start);
            let mut k = j;
            while k < chars.len() && is_digit_separator(chars[k]) {
                k += 1;
            }
            if k > j && k < chars.len() && chars[k].is_ascii_digit() {
                j = k;
                continue;
            }
            break;
        }
        if groups.contains(&12) || groups.windows(3).any(|w| w == [4, 4, 4]) {
            return true;
        }
        i = j;
    }

    // Also catch arbitrary chunkings (e.g. 3-3-3-3 or 2-2-2-2-2-2) ONLY when using one
    // consistent non-IPv4/non-path separator so mixed phone+hours or IPv4/URLs never trigger.
    ['-', ' ', '_', '・', '\u{30FC}', '\u{FF65}']
        .into_iter()
        .any(|sep| is_uniform_digit_run_12(&chars, sep))
}

fn assert_strict_text(raw: &str) -> ApiResult<()> {
    let norm = normalize_text(raw);
    if has_twelve_digit_pattern(&norm) || patterns().keyword.is_match(&norm) {
        return Err(ApiError::my_number_prohibited());
    }
    if raw.contains('%') {
        let decoded = percent_decode_lossy(raw);
        if decoded != raw {
            let decoded_norm = normalize_text(&decoded);
            if has_twelve_digit_pattern(&decoded_norm) || patterns().keyword.is_match(&decoded_norm) {
                return Err(ApiError::my_number_prohibited());
            }
        }
    }
    Ok(())
}

fn percent_decode_lossy(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn inspect_url_query_and_hash(candidate: &str) -> ApiResult<()> {
    if let Some(q_idx) = candidate.find('?') {
        let after_q = &candidate[q_idx + 1..];
        let (query_part, hash_part) = match after_q.find('#') {
            Some(h_idx) => (&after_q[..h_idx], Some(&after_q[h_idx + 1..])),
            None => (after_q, None),
        };
        assert_strict_text(&percent_decode_lossy(query_part))?;
        for pair in query_part.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let k_dec = percent_decode_lossy(k);
            let v_dec = percent_decode_lossy(v);
            if is_forbidden_key(&k_dec) {
                return Err(ApiError::my_number_prohibited());
            }
            assert_strict_text(&k_dec)?;
            assert_strict_text(&v_dec)?;
        }
        if let Some(h) = hash_part {
            assert_strict_text(&percent_decode_lossy(h))?;
        }
    } else if let Some(h_idx) = candidate.find('#') {
        assert_strict_text(&percent_decode_lossy(&candidate[h_idx + 1..]))?;
    }
    Ok(())
}

fn assert_proposal_prose(raw: &str) -> ApiResult<()> {
    let p = patterns();
    let mut prose = raw.to_string();

    for m in p.url_re.find_iter(raw) {
        let candidate = m
            .as_str()
            .trim_end_matches([')', '.', ',', ';', '>', ']', '\'', '"']);
        inspect_url_query_and_hash(candidate)?;
        let origin_and_path = candidate
            .split(['?', '#'])
            .next()
            .unwrap_or(candidate);
        if is_authoritative_url(origin_and_path) {
            prose = prose.replace(origin_and_path, " ");
        } else {
            assert_strict_text(&percent_decode_lossy(candidate))?;
        }
    }

    let norm = normalize_text(&prose);
    if has_twelve_digit_pattern(&norm) {
        return Err(ApiError::my_number_prohibited());
    }

    for m in p.keyword.find_iter(&norm) {
        let start = floor_char_boundary(&norm, m.start().saturating_sub(32));
        let end = ceil_char_boundary(&norm, (m.end() + 32).min(norm.len()));
        let window = p.benign_year.replace_all(&norm[start..end], " ");
        if p.proximity_digit.is_match(&window) {
            return Err(ApiError::my_number_prohibited());
        }
    }

    Ok(())
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn is_valid_csrf_digest(key: &str, val: &str) -> bool {
    key.eq_ignore_ascii_case("csrf_token")
        && val.len() == 32
        && val.bytes().all(|b| b.is_ascii_hexdigit())
}

fn inspect_string_at_path(
    s: &str,
    path_parts: &[String],
    is_prose_route: bool,
    is_vault_route: bool,
) -> ApiResult<()> {
    if path_parts.len() == 1 && is_valid_csrf_digest(&path_parts[0], s) {
        return Ok(());
    }
    let joined = path_parts.join(".");
    if is_vault_route && patterns().vault_base64_paths.contains(joined.as_str()) {
        if !s.is_empty() && is_strict_base64(s) {
            if patterns().vault_keyword.is_match(s) {
                return Err(ApiError::my_number_prohibited());
            }
            if s.len() <= 256 || s.bytes().all(|b| b.is_ascii_digit() || b == b'=') {
                return assert_strict_text(s);
            }
            return Ok(());
        }
        return assert_strict_text(s);
    }
    if is_prose_route {
        return assert_proposal_prose(s);
    }
    assert_strict_text(s)
}

fn inspect_body_value(
    value: &Value,
    path_parts: &mut Vec<String>,
    is_prose_route: bool,
    is_vault_route: bool,
) -> ApiResult<()> {
    match value {
        Value::Null | Value::Bool(_) => Ok(()),
        Value::Number(n) => {
            if has_twelve_digit_pattern(&n.to_string()) {
                return Err(ApiError::my_number_prohibited());
            }
            Ok(())
        }
        Value::String(s) => inspect_string_at_path(s, path_parts, is_prose_route, is_vault_route),
        Value::Array(arr) => {
            for item in arr {
                inspect_body_value(item, path_parts, is_prose_route, is_vault_route)?;
            }
            Ok(())
        }
        Value::Object(map) => {
            for (k, v) in map {
                if is_forbidden_key(k) {
                    return Err(ApiError::my_number_prohibited());
                }
                assert_strict_text(k)?;
                path_parts.push(k.clone());
                inspect_body_value(v, path_parts, is_prose_route, is_vault_route)?;
                path_parts.pop();
            }
            Ok(())
        }
    }
}

struct RawGuardSeed<'a> {
    path_parts: &'a mut Vec<String>,
    is_prose_route: bool,
    is_vault_route: bool,
    depth: usize,
}

impl<'de, 'a> DeserializeSeed<'de> for RawGuardSeed<'a> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        if self.depth > 64 {
            return Err(de::Error::custom("JSON_DEPTH_EXCEEDED"));
        }
        deserializer.deserialize_any(self)
    }
}

impl<'de, 'a> Visitor<'de> for RawGuardSeed<'a> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_bool<E>(self, _v: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_none<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<(), E> {
        if has_twelve_digit_pattern(&v.to_string()) {
            return Err(de::Error::custom("MY_NUMBER_PROHIBITED"));
        }
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<(), E> {
        if has_twelve_digit_pattern(&v.to_string()) {
            return Err(de::Error::custom("MY_NUMBER_PROHIBITED"));
        }
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<(), E> {
        if has_twelve_digit_pattern(&v.to_string()) {
            return Err(de::Error::custom("MY_NUMBER_PROHIBITED"));
        }
        Ok(())
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<(), E> {
        inspect_string_at_path(v, self.path_parts, self.is_prose_route, self.is_vault_route)
            .map_err(|_| de::Error::custom("MY_NUMBER_PROHIBITED"))
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<(), A::Error>
    where
        A: SeqAccess<'de>,
    {
        while seq
            .next_element_seed(RawGuardSeed {
                path_parts: self.path_parts,
                is_prose_route: self.is_prose_route,
                is_vault_route: self.is_vault_route,
                depth: self.depth + 1,
            })?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<(), A::Error>
    where
        A: MapAccess<'de>,
    {
        while let Some(key) = map.next_key::<String>()? {
            if is_forbidden_key(&key) || assert_strict_text(&key).is_err() {
                return Err(de::Error::custom("MY_NUMBER_PROHIBITED"));
            }
            self.path_parts.push(key);
            let res = map.next_value_seed(RawGuardSeed {
                path_parts: self.path_parts,
                is_prose_route: self.is_prose_route,
                is_vault_route: self.is_vault_route,
                depth: self.depth + 1,
            });
            self.path_parts.pop();
            res?;
        }
        Ok(())
    }
}

pub fn assert_raw_json_no_my_number(pathname: &str, raw_json: &[u8]) -> ApiResult<()> {
    let is_prose_route = pathname == "/api/v1/proposals"
        || pathname.starts_with("/api/v1/proposals/")
        || pathname == "/api/v1/requests"
        || pathname.starts_with("/api/v1/requests/");
    let is_vault_route = pathname == "/api/v1/vault" || pathname.starts_with("/api/v1/vault/");
    let mut path_parts = Vec::new();
    let mut de = serde_json::Deserializer::from_slice(raw_json);
    let seed = RawGuardSeed {
        path_parts: &mut path_parts,
        is_prose_route,
        is_vault_route,
        depth: 0,
    };
    match seed.deserialize(&mut de) {
        Ok(()) => Ok(()),
        Err(e) => {
            if e.to_string().contains("MY_NUMBER_PROHIBITED") {
                Err(ApiError::my_number_prohibited())
            } else {
                Err(ApiError::bad_request("Invalid JSON in request body"))
            }
        }
    }
}

pub fn assert_form_pairs_no_my_number(pairs: &[(String, String)]) -> ApiResult<()> {
    for (k, v) in pairs {
        if is_forbidden_key(k) {
            return Err(ApiError::my_number_prohibited());
        }
        assert_strict_text(k)?;
        // Server-issued 32-hex-char SHA-256 CSRF digests can randomly contain 12 consecutive digits.
        if !is_valid_csrf_digest(k, v) {
            assert_strict_text(v)?;
        }
    }
    Ok(())
}

pub fn assert_request_headers_no_my_number(headers: &HashMap<String, String>) -> ApiResult<()> {
    if let Some(filename) = headers.get("x-filename") {
        assert_strict_text(&percent_decode_lossy(filename))?;
    }
    if let Some(referer) = headers.get("referer") {
        inspect_url_query_and_hash(referer)?;
        if has_twelve_digit_pattern(&normalize_text(&percent_decode_lossy(referer))) {
            return Err(ApiError::my_number_prohibited());
        }
    }
    if let Some(ua) = headers.get("user-agent") {
        assert_strict_text(ua)?;
    }
    if let Some(lang) = headers.get("accept-language") {
        assert_strict_text(lang)?;
    }
    if let Some(cookie_hdr) = headers.get("cookie") {
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (k, v) = trimmed.split_once('=').unwrap_or((trimmed, ""));
            let k_t = k.trim();
            if is_forbidden_key(k_t) {
                return Err(ApiError::my_number_prohibited());
            }
            assert_strict_text(k_t)?;
            if k_t != "jp_session" && k_t != "__Host-jp_session" {
                assert_strict_text(&percent_decode_lossy(v))?;
            }
        }
    }
    Ok(())
}

pub fn assert_no_my_number(
    pathname: &str,
    query_pairs: &[(String, String)],
    x_filename: Option<&str>,
    body: Option<&Value>,
) -> ApiResult<()> {
    let is_policy_route = pathname == "/api/v1/policy/my-number";
    for seg in pathname.split('/').filter(|s| !s.is_empty()) {
        if is_policy_route {
            if has_twelve_digit_pattern(&normalize_text(seg)) {
                return Err(ApiError::my_number_prohibited());
            }
        } else {
            if is_forbidden_key(seg) {
                return Err(ApiError::my_number_prohibited());
            }
            assert_strict_text(seg)?;
        }
    }

    for (k, v) in query_pairs {
        if is_forbidden_key(k) {
            return Err(ApiError::my_number_prohibited());
        }
        assert_strict_text(k)?;
        assert_strict_text(v)?;
    }

    if let Some(filename) = x_filename {
        assert_strict_text(filename)?;
    }

    if let Some(json_body) = body {
        let is_prose_route = pathname == "/api/v1/proposals"
            || pathname.starts_with("/api/v1/proposals/")
            || pathname == "/api/v1/requests"
            || pathname.starts_with("/api/v1/requests/");
        let is_vault_route =
            pathname == "/api/v1/vault" || pathname.starts_with("/api/v1/vault/");
        let mut path_parts = Vec::new();
        inspect_body_value(json_body, &mut path_parts, is_prose_route, is_vault_route)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn uuid_ending_in_twelve_digits_passes_without_false_positive() {
        let valid_paths = [
            "/api/v1/vault/documents/550e8400-e29b-41d4-a716-123456789012",
            "/api/v1/api-keys/550E8400-E29B-41D4-A716-123456789012",
            "/api/v1/vault/items/12345678-1234-4567-8901-123456789012",
        ];
        for path in valid_paths {
            assert!(
                assert_no_my_number(path, &[], None, None).is_ok(),
                "Expected valid UUID path to pass: {path}"
            );
        }

        let query = vec![(
            "id".to_string(),
            "550e8400-e29b-41d4-a716-123456789012".to_string(),
        )];
        let body = json!({
            "document_id": "550e8400-e29b-41d4-a716-123456789012",
            "title": "Ref 550E8400-E29B-41D4-A716-000000000001"
        });
        assert!(assert_no_my_number(
            "/api/v1/vault/documents",
            &query,
            Some("doc-550e8400-e29b-41d4-a716-123456789012.bin"),
            Some(&body),
        )
        .is_ok());
    }

    #[test]
    fn raw_my_numbers_and_keywords_remain_strictly_rejected() {
        let forbidden_values = [
            "123456789012",
            "1234-5678-9012",
            "1234 5678 9012",
            "１２３４ー５６７８ー９０１２",
            "mynumber",
            "マイナンバー",
            "個人番号",
            "550e8400-e29b-41d4-a716-123456789012 987654321098",
            "550e8400-e29b-41d4-a716-123456789012-1234-5678-9012",
            "mynumber-550e8400-e29b-41d4-a716-123456789012",
        ];

        for val in forbidden_values {
            let body = json!({ "note": val });
            let err = assert_no_my_number("/api/v1/vault/items", &[], None, Some(&body))
                .expect_err(&format!("Expected 422 rejection for body value: {val}"));
            assert_eq!(err.status, 422, "Unexpected status for {val}");
            assert_eq!(err.code, "MY_NUMBER_PROHIBITED", "Unexpected code for {val}");

            let path = format!("/api/v1/vault/items/{val}");
            let path_err = assert_no_my_number(&path, &[], None, None)
                .expect_err(&format!("Expected 422 rejection for path: {path}"));
            assert_eq!(path_err.status, 422, "Unexpected path status for {val}");
            assert_eq!(
                path_err.code, "MY_NUMBER_PROHIBITED",
                "Unexpected path code for {val}"
            );
        }
    }

    #[test]
    fn valid_32_hex_csrf_token_with_12_digits_passes_while_non_hex_still_rejects() {
        let valid_pairs = vec![
            (
                "csrf_token".to_string(),
                "a123456789012bcdef0123456789abcd".to_string(),
            ),
            ("name".to_string(), "CLI Agent".to_string()),
        ];
        assert!(assert_form_pairs_no_my_number(&valid_pairs).is_ok());

        let valid_json = json!({
            "csrf_token": "a123456789012bcdef0123456789abcd",
            "action": "approve_and_merge"
        });
        assert!(assert_no_my_number("/review/prop-1", &[], None, Some(&valid_json)).is_ok());

        for bad_val in [
            "123456789012",
            "1234-5678-9012",
            "mynumber123456789012345678901234",
            "a123456789012bcdef0123456789abcde",
        ] {
            let bad_pairs = vec![("csrf_token".to_string(), bad_val.to_string())];
            let err = assert_form_pairs_no_my_number(&bad_pairs)
                .expect_err(&format!("Expected 422 for non-digest csrf_token: {bad_val}"));
            assert_eq!(err.status, 422);
            assert_eq!(err.code, "MY_NUMBER_PROHIBITED");

            let bad_json = json!({ "csrf_token": bad_val });
            let j_err = assert_no_my_number("/review/prop-1", &[], None, Some(&bad_json))
                .expect_err(&format!("Expected 422 JSON for non-digest csrf_token: {bad_val}"));
            assert_eq!(j_err.status, 422);
            assert_eq!(j_err.code, "MY_NUMBER_PROHIBITED");
        }
    }
}
