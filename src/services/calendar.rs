use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::crypto::today_ymd;
use crate::error::{ApiError, ApiResult};
use crate::models::Citation;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarCategoryMeta {
    pub id: String,
    pub label: String,
    pub japanese_label: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CivicDeadline {
    pub id: String,
    pub kind: String,
    pub category: String,
    pub title: String,
    pub japanese_title: String,
    #[serde(default)]
    pub month: Option<u32>,
    #[serde(default)]
    pub day: Option<u32>,
    #[serde(default)]
    pub end_month: Option<u32>,
    #[serde(default)]
    pub end_day: Option<u32>,
    pub date_label: String,
    #[serde(default)]
    pub window_days: Option<u32>,
    #[serde(default)]
    pub countdown_direction: Option<String>,
    #[serde(default)]
    pub inclusive_day_one: bool,
    pub trigger: String,
    pub summary: String,
    pub watch_out: String,
    #[serde(default)]
    pub action_steps: Vec<String>,
    #[serde(default)]
    pub related_guide_slugs: Vec<String>,
    #[serde(default)]
    pub related_packet_slugs: Vec<String>,
    #[serde(default)]
    pub related_tool_slugs: Vec<String>,
    #[serde(default)]
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarDataset {
    pub schema_version: String,
    pub verified_at: String,
    pub categories: Vec<CalendarCategoryMeta>,
    pub deadlines: Vec<CivicDeadline>,
}

pub fn try_calendar_dataset() -> ApiResult<&'static CalendarDataset> {
    static DATASET: OnceLock<Result<CalendarDataset, String>> = OnceLock::new();
    let res = DATASET.get_or_init(|| {
        let raw = crate::content::read_content_file("data_sources/civic_deadlines.json")
            .map_err(|e| format!("Failed to load data_sources/civic_deadlines.json: {e}"))?;
        let ds: CalendarDataset = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid data_sources/civic_deadlines.json: {e}"))?;
        for d in &ds.deadlines {
            validate_citations_slice(&d.citations)
                .map_err(|e| format!("Invalid citations in civic_deadlines entry {}: {e}", d.id))?;
        }
        Ok(ds)
    });
    res.as_ref().map_err(|e| ApiError::internal(e.clone()))
}

pub fn calendar_categories() -> &'static [CalendarCategoryMeta] {
    match try_calendar_dataset() {
        Ok(ds) => &ds.categories,
        Err(_) => &[],
    }
}

pub fn all_deadlines() -> &'static [CivicDeadline] {
    match try_calendar_dataset() {
        Ok(ds) => &ds.deadlines,
        Err(_) => &[],
    }
}

pub fn find_deadline(id: &str) -> Option<&'static CivicDeadline> {
    let needle = id.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    all_deadlines().iter().find(|d| d.id == needle)
}

pub fn default_calendar_year() -> i32 {
    let ymd = today_ymd();
    ymd.get(..4)
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|y| (2020..=2100).contains(y))
        .unwrap_or(2026)
}

fn validate_category_filter(category: Option<&str>) -> ApiResult<Option<String>> {
    let ds = try_calendar_dataset()?;
    let Some(raw) = category.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let low = raw.to_ascii_lowercase();
    if low == "all" {
        return Ok(None);
    }
    if ds.categories.iter().any(|c| c.id == low) {
        return Ok(Some(low));
    }
    Err(ApiError::bad_request(
        "Invalid calendar category. Use taxes, family, housing, immigration, or mobility.",
    ))
}

fn validate_kind_filter(kind: Option<&str>) -> ApiResult<Option<String>> {
    let Some(raw) = kind.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let low = raw.to_ascii_lowercase();
    match low.as_str() {
        "all" => Ok(None),
        "annual" | "life_event" => Ok(Some(low)),
        _ => Err(ApiError::bad_request(
            "Invalid calendar kind. Use 'annual', 'life_event', or 'all'.",
        )),
    }
}

/// Bidirectional Japanese / romaji / English equivalence groups for `/calendar` search
/// so queries like `q=kakutei` and `q=確定` return the exact same civic deadlines.
const CALENDAR_BILINGUAL_SYNONYMS: &[&[&str]] = &[
    &["kakutei", "kakutei shinkoku", "kakutei-shinkoku", "確定申告", "確定", "かくてい", "确定申告", "报税", "退税"],
    &["aoiro", "aoiro shinkoku", "青色申告", "青色", "blue return"],
    &["furusato", "furusato nozei", "ふるさと納税", "ふるさと", "故乡纳税"],
    &["juminzei", "住民税", "resident tax"],
    &["juminhyo", "住民票", "residence certificate"],
    &["tennyu", "転入", "転入届", "move-in", "move in", "迁入", "搬家"],
    &["tenshutsu", "転出", "転出届", "move-out", "move out", "迁出", "转出"],
    &["hoikuen", "保育園", "認可保育園", "daycare", "hokatsu", "保活", "保育园", "幼儿园"],
    &["nenkin", "年金", "国民年金", "pension", "养老金"],
    &["kokuho", "kokumin kenko hoken", "国民健康保険", "国保", "nhi", "国民健康保险", "医保"],
    &["shakai hoken", "社会保険", "社会保险", "santei", "算定基礎", "算定基礎届"],
    &["zairyu", "在留", "在留資格", "在留资格", "visa", "ビザ", "签证"],
    &["shaken", "車検", "车检", "vehicle inspection"],
    &["jidoshazei", "自動車税", "軽自動車税", "汽车税", "auto tax", "vehicle tax"],
    &["kotei", "kotei shisanzei", "固定資産税", "固定资产税", "fixed asset tax", "property tax"],
    &["shussho", "出生届", "出生", "newborn", "birth", "新生儿"],
    &["nenmatsu", "nenmatsu chosei", "年末調整", "年末调整", "year-end adjustment"],
    &["gensen", "源泉徴収票", "源泉征收票", "withholding"],
    &["kokugai", "国外財産調書", "国外财产调书", "overseas asset"],
    &["dattai", "脱退一時金", "脱退一时金", "lump-sum withdrawal"],
    &["cooling off", "cooling-off", "クーリング・オフ", "クーリングオフ", "冷静期"],
    &["jiritsu", "自立支援医療", "精神障害者保健福祉手帳"],
];

fn expand_calendar_query_needles(needle: &str) -> Vec<String> {
    let norm = needle
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut terms = vec![norm.clone()];
    for group in CALENDAR_BILINGUAL_SYNONYMS {
        if group.iter().any(|alias| *alias == norm) {
            for alias in *group {
                if !terms.iter().any(|t| t == alias) {
                    terms.push((*alias).to_string());
                }
            }
        }
    }
    terms
}

fn deadline_matches_single_needle(d: &CivicDeadline, needle: &str) -> bool {
    let in_steps = d
        .action_steps
        .iter()
        .any(|s| s.to_lowercase().contains(needle));
    if d.id.contains(needle)
        || d.title.to_lowercase().contains(needle)
        || d.japanese_title.to_lowercase().contains(needle)
        || d.date_label.to_lowercase().contains(needle)
        || d.trigger.to_lowercase().contains(needle)
        || d.summary.to_lowercase().contains(needle)
        || d.watch_out.to_lowercase().contains(needle)
        || in_steps
    {
        return true;
    }
    if !needle.is_ascii() {
        for lang in [crate::i18n::ReaderLang::ZhHans, crate::i18n::ReaderLang::Ja] {
            if let Some(tr) = crate::i18n::localized_deadlines_dataset(lang)
                .and_then(|ds| ds.deadlines.get(&d.id))
            {
                if tr.title.to_lowercase().contains(needle)
                    || tr.date_label.to_lowercase().contains(needle)
                    || tr.trigger.to_lowercase().contains(needle)
                    || tr.summary.to_lowercase().contains(needle)
                    || tr.watch_out.to_lowercase().contains(needle)
                    || tr
                        .action_steps
                        .iter()
                        .any(|s| s.to_lowercase().contains(needle))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn deadline_matches_query(d: &CivicDeadline, needle: &str) -> bool {
    expand_calendar_query_needles(needle)
        .iter()
        .any(|term| deadline_matches_single_needle(d, term))
}

pub fn filter_deadlines(
    category: Option<&str>,
    kind: Option<&str>,
    q: Option<&str>,
) -> Vec<&'static CivicDeadline> {
    let cat_norm = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .filter(|s| s != "all");
    let kind_norm = kind
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .filter(|s| s != "all");
    let q_norm = q
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    all_deadlines()
        .iter()
        .filter(|d| cat_norm.as_deref().is_none_or(|c| d.category == c))
        .filter(|d| kind_norm.as_deref().is_none_or(|k| d.kind == k))
        .filter(|d| {
            q_norm
                .as_deref()
                .is_none_or(|needle| deadline_matches_query(d, needle))
        })
        .collect()
}

pub fn list_deadlines_json(
    category: Option<&str>,
    kind: Option<&str>,
    q: Option<&str>,
) -> ApiResult<Value> {
    let valid_cat = validate_category_filter(category)?;
    let valid_kind = validate_kind_filter(kind)?;
    let ds = try_calendar_dataset()?;
    let cat_q_filtered = filter_deadlines(valid_cat.as_deref(), None, q);
    let filtered = filter_deadlines(valid_cat.as_deref(), valid_kind.as_deref(), q);

    let mut cat_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &ds.deadlines {
        *cat_counts.entry(d.category.as_str()).or_insert(0) += 1;
    }
    let categories_json: Vec<Value> = ds
        .categories
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "label": c.label,
                "japanese_label": c.japanese_label,
                "description": c.description,
                "count": cat_counts.get(c.id.as_str()).copied().unwrap_or(0),
            })
        })
        .collect();

    let all_kind_count = cat_q_filtered.len();
    let annual_count = cat_q_filtered.iter().filter(|d| d.kind == "annual").count();
    let life_event_count = cat_q_filtered.iter().filter(|d| d.kind == "life_event").count();

    Ok(json!({
        "verified_at": ds.verified_at,
        "year": default_calendar_year(),
        "category": valid_cat.unwrap_or_else(|| "all".to_string()),
        "kind": valid_kind.unwrap_or_else(|| "all".to_string()),
        "query": q.map(str::trim).unwrap_or(""),
        "total": filtered.len(),
        "all_kind_count": all_kind_count,
        "total_catalog": ds.deadlines.len(),
        "annual_count": annual_count,
        "life_event_count": life_event_count,
        "categories": categories_json,
        "deadlines": filtered,
    }))
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn add_days_ymd(year: i32, month: u32, day: u32, delta_days: u32) -> (i32, u32, u32) {
    let mut y = year;
    let mut m = month.clamp(1, 12);
    let mut d = day.clamp(1, days_in_month(y, m));
    for _ in 0..delta_days {
        let dim = days_in_month(y, m);
        if d < dim {
            d += 1;
        } else {
            d = 1;
            if m == 12 {
                m = 1;
                y += 1;
            } else {
                m += 1;
            }
        }
    }
    (y, m, d)
}

fn subtract_days_ymd(year: i32, month: u32, day: u32, delta_days: u32) -> (i32, u32, u32) {
    let mut y = year;
    let mut m = month.clamp(1, 12);
    let mut d = day.clamp(1, days_in_month(y, m));
    for _ in 0..delta_days {
        if d > 1 {
            d -= 1;
        } else if m > 1 {
            m -= 1;
            d = days_in_month(y, m);
        } else {
            y -= 1;
            m = 12;
            d = 31;
        }
    }
    (y, m, d)
}

fn format_ics_date(year: i32, month: u32, day: u32) -> String {
    format!("{year:04}{month:02}{day:02}")
}

fn escape_ics_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// Appends one RFC 5545 content line folded at <= 75 UTF-8 octets with CRLF line endings.
fn push_folded_ics_line(out: &mut String, line: &str) {
    let mut rest = line;
    let mut first = true;
    while !rest.is_empty() {
        let max_octets = if first { 75 } else { 74 };
        if rest.len() <= max_octets {
            if !first {
                out.push(' ');
            }
            out.push_str(rest);
            out.push_str("\r\n");
            break;
        }
        let mut split_idx = max_octets;
        while split_idx > 0 && !rest.is_char_boundary(split_idx) {
            split_idx -= 1;
        }
        if split_idx == 0 {
            split_idx = rest.chars().next().map_or(0, char::len_utf8);
        }
        let (chunk, tail) = rest.split_at(split_idx);
        if !first {
            out.push(' ');
        }
        out.push_str(chunk);
        out.push_str("\r\n");
        rest = tail;
        first = false;
    }
    if line.is_empty() {
        out.push_str("\r\n");
    }
}

fn dtstamp_utc() -> String {
    let compact: String = today_ymd().chars().filter(char::is_ascii_digit).collect();
    if compact.len() == 8 {
        format!("{compact}T000000Z")
    } else {
        "20261210T000000Z".to_string()
    }
}

fn append_vevent(
    out: &mut String,
    d: &CivicDeadline,
    start: (i32, u32, u32),
    recurring_annual: bool,
    dtstamp: &str,
    relative_target: Option<(&str, bool)>,
) {
    let (sy, sm, sd) = start;
    let (ey, em, ed) = match (d.end_month, d.end_day) {
        (Some(em_raw), Some(ed_raw)) => {
            let em_c = em_raw.clamp(1, 12);
            let end_year = if (em_c, ed_raw) < (sm, sd) {
                sy + 1
            } else {
                sy
            };
            let ed_c = ed_raw.clamp(1, days_in_month(end_year, em_c));
            add_days_ymd(end_year, em_c, ed_c, 1)
        }
        _ => add_days_ymd(sy, sm, sd, 1),
    };
    let primary_url = d
        .citations
        .first()
        .map_or("https://www.moj.go.jp/isa/", |c| c.url.as_str());

    let (uid, summary_text, target_note) = match relative_target {
        Some((entered_date, true)) => (
            format!("{}-{sy:04}{sm:02}{sd:02}@japanhandbook.jp", d.id),
            format!("[JapanHandbook] {} (before target {})", d.title, entered_date),
            format!("Target date entered: {entered_date} (window starts before target date)\n"),
        ),
        Some((entered_date, false)) => (
            format!("{}-{sy:04}{sm:02}{sd:02}@japanhandbook.jp", d.id),
            format!(
                "[JapanHandbook] {} ({}, from {})",
                d.title, d.date_label, entered_date
            ),
            format!("Trigger date entered: {entered_date}\n"),
        ),
        None => (
            format!("{}-{sy:04}@japanhandbook.jp", d.id),
            format!("[JapanHandbook] {} ({})", d.title, d.date_label),
            String::new(),
        ),
    };
    let desc_raw = format!(
        "{} ({})\n{}Window: {}\nTrigger: {}\n\n{}\n\nWatch out: {}\nOfficial source: {}",
        d.title,
        d.japanese_title,
        target_note,
        d.date_label,
        d.trigger,
        d.summary,
        d.watch_out,
        primary_url
    );

    push_folded_ics_line(out, "BEGIN:VEVENT");
    push_folded_ics_line(out, &format!("UID:{uid}"));
    push_folded_ics_line(out, &format!("DTSTAMP:{dtstamp}"));
    push_folded_ics_line(
        out,
        &format!("DTSTART;VALUE=DATE:{}", format_ics_date(sy, sm, sd)),
    );
    push_folded_ics_line(
        out,
        &format!("DTEND;VALUE=DATE:{}", format_ics_date(ey, em, ed)),
    );
    push_folded_ics_line(out, &format!("SUMMARY:{}", escape_ics_text(&summary_text)));
    push_folded_ics_line(out, &format!("DESCRIPTION:{}", escape_ics_text(&desc_raw)));
    push_folded_ics_line(out, &format!("URL:{primary_url}"));
    push_folded_ics_line(out, &format!("CATEGORIES:JapanHandbook,{}", d.category));
    push_folded_ics_line(out, "TRANSP:TRANSPARENT");
    if recurring_annual {
        push_folded_ics_line(out, "RRULE:FREQ=YEARLY");
    }
    push_folded_ics_line(out, "BEGIN:VALARM");
    push_folded_ics_line(out, "TRIGGER:-P7D");
    push_folded_ics_line(out, "ACTION:DISPLAY");
    push_folded_ics_line(
        out,
        &format!(
            "DESCRIPTION:{}",
            escape_ics_text(&format!("7-day reminder: {}", d.title))
        ),
    );
    push_folded_ics_line(out, "END:VALARM");
    push_folded_ics_line(out, "END:VEVENT");
}

pub fn render_calendar_ics(
    category: Option<&str>,
    single_id: Option<&str>,
    year: i32,
) -> ApiResult<String> {
    if !(2020..=2100).contains(&year) {
        return Err(ApiError::bad_request(
            "Calendar year must be between 2020 and 2100.",
        ));
    }

    let valid_cat = validate_category_filter(category)?;
    let dtstamp = dtstamp_utc();
    let mut out = String::with_capacity(4096);

    push_folded_ics_line(&mut out, "BEGIN:VCALENDAR");
    push_folded_ics_line(&mut out, "VERSION:2.0");
    push_folded_ics_line(&mut out, "PRODID:-//JapanHandbook//Resident Civic Calendar//EN");
    push_folded_ics_line(&mut out, "CALSCALE:GREGORIAN");
    push_folded_ics_line(&mut out, "METHOD:PUBLISH");

    let cal_name = match valid_cat.as_deref() {
        Some(cat) => format!("JapanHandbook Resident Calendar ({cat})"),
        None => "JapanHandbook Resident Calendar".to_string(),
    };
    push_folded_ics_line(
        &mut out,
        &format!("X-WR-CALNAME:{}", escape_ics_text(&cal_name)),
    );

    if let Some(raw_id) = single_id.map(str::trim).filter(|s| !s.is_empty()) {
        let item = find_deadline(raw_id).ok_or_else(|| {
            ApiError::not_found(format!("Calendar deadline '{raw_id}' not found."))
        })?;
        if item.kind == "life_event" || item.month.is_none() {
            return Err(ApiError::bad_request(
                "?date=YYYY-MM-DD is required for life_event deadlines.",
            ));
        }
        let is_annual = item.kind == "annual";
        let sm = item.month.unwrap_or(1).clamp(1, 12);
        let sd = item.day.unwrap_or(1).clamp(1, days_in_month(year, sm));
        append_vevent(&mut out, item, (year, sm, sd), is_annual, &dtstamp, None);
    } else {
        let mut annual_items: Vec<&'static CivicDeadline> =
            filter_deadlines(valid_cat.as_deref(), Some("annual"), None);
        annual_items.sort_by(|a, b| {
            a.month
                .unwrap_or(1)
                .cmp(&b.month.unwrap_or(1))
                .then_with(|| a.day.unwrap_or(1).cmp(&b.day.unwrap_or(1)))
                .then_with(|| a.id.cmp(&b.id))
        });
        for item in annual_items {
            let sm = item.month.unwrap_or(1).clamp(1, 12);
            let sd = item.day.unwrap_or(1).clamp(1, days_in_month(year, sm));
            append_vevent(&mut out, item, (year, sm, sd), true, &dtstamp, None);
        }
    }

    push_folded_ics_line(&mut out, "END:VCALENDAR");
    Ok(out)
}

fn parse_ymd_parts(raw: &str) -> ApiResult<(i32, u32, u32)> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split('-');
    let (Some(ys), Some(ms), Some(ds), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(ApiError::bad_request("Date must use YYYY-MM-DD format."));
    };
    if ys.len() != 4
        || !ys.bytes().all(|b| b.is_ascii_digit())
        || !(1..=2).contains(&ms.len())
        || !ms.bytes().all(|b| b.is_ascii_digit())
        || !(1..=2).contains(&ds.len())
        || !ds.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(ApiError::bad_request("Date must use YYYY-MM-DD format."));
    }
    let y = ys
        .parse::<i32>()
        .map_err(|_| ApiError::bad_request("Invalid year in YYYY-MM-DD date."))?;
    let m = ms
        .parse::<u32>()
        .map_err(|_| ApiError::bad_request("Invalid month in YYYY-MM-DD date."))?;
    let d = ds
        .parse::<u32>()
        .map_err(|_| ApiError::bad_request("Invalid day in YYYY-MM-DD date."))?;
    if !(2020..=2100).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=days_in_month(y, m)).contains(&d)
    {
        return Err(ApiError::bad_request(
            "Date is out of valid calendar range.",
        ));
    }
    Ok((y, m, d))
}

pub fn render_relative_ics(id: &str, event_date_ymd: &str) -> ApiResult<String> {
    let item = find_deadline(id)
        .ok_or_else(|| ApiError::not_found(format!("Calendar deadline '{id}' not found.")))?;
    let (ey, em, ed) = parse_ymd_parts(event_date_ymd)?;
    let window = item.window_days.unwrap_or(14);
    let is_before = item.countdown_direction.as_deref() == Some("before");
    let target = if is_before {
        subtract_days_ymd(ey, em, ed, window.max(1))
    } else {
        let add_days = if item.inclusive_day_one {
            window.saturating_sub(1)
        } else {
            window
        };
        add_days_ymd(ey, em, ed, add_days)
    };
    let canonical_date = format!("{ey:04}-{em:02}-{ed:02}");
    let dtstamp = dtstamp_utc();
    let mut out = String::with_capacity(2048);

    push_folded_ics_line(&mut out, "BEGIN:VCALENDAR");
    push_folded_ics_line(&mut out, "VERSION:2.0");
    push_folded_ics_line(&mut out, "PRODID:-//JapanHandbook//Resident Civic Calendar//EN");
    push_folded_ics_line(&mut out, "CALSCALE:GREGORIAN");
    push_folded_ics_line(&mut out, "METHOD:PUBLISH");
    append_vevent(
        &mut out,
        item,
        target,
        false,
        &dtstamp,
        Some((&canonical_date, is_before)),
    );
    push_folded_ics_line(&mut out, "END:VCALENDAR");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::all_packets;
    use crate::seeds::all_kanto_guides;
    use std::collections::HashSet;

    #[test]
    fn civic_deadlines_dataset_covers_annual_and_life_events_with_valid_citations() {
        let ds = try_calendar_dataset().unwrap();
        assert!(ds.deadlines.len() >= 24);
        assert_eq!(ds.categories.len(), 5);

        let annual_cnt = ds.deadlines.iter().filter(|d| d.kind == "annual").count();
        let life_cnt = ds
            .deadlines
            .iter()
            .filter(|d| d.kind == "life_event")
            .count();
        assert!(annual_cnt >= 12);
        assert!(life_cnt >= 12);

        let guide_slugs: HashSet<String> = all_kanto_guides().into_iter().map(|g| g.slug).collect();
        let packet_slugs: HashSet<&str> = all_packets().iter().map(|p| p.slug.as_str()).collect();

        for d in &ds.deadlines {
            assert!(validate_citations_slice(&d.citations).is_ok());
            assert!(!d.action_steps.is_empty());
            if d.kind == "annual" {
                assert!(d.month.is_some() && d.day.is_some());
            }
            for g in &d.related_guide_slugs {
                assert!(guide_slugs.contains(g), "Missing guide {g}");
            }
            for p in &d.related_packet_slugs {
                assert!(packet_slugs.contains(p.as_str()), "Missing packet {p}");
            }
        }
    }

    #[test]
    fn calendar_ics_renders_valid_rfc5545_crlf_rrule_and_valarm() {
        let ics = render_calendar_ics(None, None, 2026).unwrap();
        assert!(ics.contains("BEGIN:VCALENDAR\r\n"));
        assert!(ics.contains("END:VCALENDAR\r\n"));
        assert!(ics.contains("RRULE:FREQ=YEARLY\r\n"));
        assert!(ics.contains("BEGIN:VALARM\r\n"));
        assert!(ics.contains("TRIGGER:-P7D\r\n"));
        assert!(ics.contains("DTSTART;VALUE=DATE:20260110\r\n"));
        assert!(ics.contains("DTEND;VALUE=DATE:20260111\r\n"));
        // Verify zero bare LF characters
        for (i, b) in ics.bytes().enumerate() {
            if b == b'\n' {
                assert!(
                    i > 0 && ics.as_bytes()[i - 1] == b'\r',
                    "Bare LF found at {i}"
                );
            }
        }
        // Verify folded line octet length <= 75 bytes
        for raw_line in ics.split("\r\n") {
            assert!(raw_line.len() <= 75, "Line exceeded 75 octets: {raw_line}");
        }

        let single = render_calendar_ics(None, Some("jun-30-overseas-asset-report"), 2026).unwrap();
        assert!(single.contains("UID:jun-30-overseas-asset-report-2026@japanhandbook.jp"));
        assert!(single.contains("RRULE:FREQ=YEARLY\r\n"));

        let rel = render_relative_ics("within-14-days-move-in-ward", "2026-03-20").unwrap();
        assert!(rel.contains("DTSTART;VALUE=DATE:20260403\r\n"));
        assert!(!rel.contains("RRULE:FREQ=YEARLY"));
    }

    #[test]
    fn calendar_before_countdown_inclusive_day_one_and_validation_work() {
        // jul-10-shakai-hoken-santei moved from family to taxes
        let santei = find_deadline("jul-10-shakai-hoken-santei").unwrap();
        assert_eq!(santei.category, "taxes");

        // "before" countdown subtracts window_days from target/expiry date
        let visa_rel =
            render_relative_ics("within-3-months-visa-maina-renewal", "2026-12-10").unwrap();
        assert!(visa_rel.contains("DTSTART;VALUE=DATE:20260911\r\n"));
        assert!(visa_rel.contains("BEGIN:VALARM\r\n"));
        let unfolded = visa_rel.replace("\r\n ", "");
        assert!(unfolded.contains("target 2026-12-10"));

        let solar_rel =
            render_relative_ics("before-solar-contract-subsidy-approval", "2026-05-01").unwrap();
        assert!(solar_rel.contains("DTSTART;VALUE=DATE:20260417\r\n"));

        // inclusive_day_one adds window_days - 1 so birth/receipt date counts as Day 1
        let birth_rel = render_relative_ics("within-14-days-newborn-birth", "2026-04-01").unwrap();
        assert!(birth_rel.contains("DTSTART;VALUE=DATE:20260414\r\n"));

        let cooling_rel = render_relative_ics("within-8-days-cooling-off", "2026-04-01").unwrap();
        assert!(cooling_rel.contains("DTSTART;VALUE=DATE:20260408\r\n"));

        // life_event without ?date= must return 400 BAD_REQUEST instead of Jan 1 fallback
        let missing_date =
            render_calendar_ics(None, Some("within-3-months-visa-maina-renewal"), 2026);
        assert!(missing_date.is_err());
        assert_eq!(missing_date.unwrap_err().status, 400);

        // Invalid kind must return 400 BAD_REQUEST
        let bad_kind = list_deadlines_json(None, Some("unknown_kind"), None);
        assert!(bad_kind.is_err());
        assert_eq!(bad_kind.unwrap_err().status, 400);
        assert!(list_deadlines_json(None, Some("annual"), None).is_ok());
        assert!(list_deadlines_json(None, Some("life_event"), None).is_ok());
        assert!(list_deadlines_json(None, Some("all"), None).is_ok());
        assert!(list_deadlines_json(None, Some(""), None).is_ok());
    }

    #[test]
    fn calendar_bilingual_romaji_and_japanese_queries_return_identical_results() {
        let ids_for = |q: &str| -> Vec<&'static str> {
            filter_deadlines(None, None, Some(q))
                .into_iter()
                .map(|d| d.id.as_str())
                .collect()
        };

        let kakutei_spaced = ids_for("kakutei ");
        let kakutei_kanji = ids_for("確定");
        let kakutei_full_kanji = ids_for("確定申告");
        let kakutei_full_romaji = ids_for("kakutei shinkoku");
        assert_eq!(kakutei_spaced, kakutei_kanji);
        assert_eq!(kakutei_spaced, kakutei_full_kanji);
        assert_eq!(kakutei_spaced, kakutei_full_romaji);
        assert!(
            kakutei_spaced.contains(&"feb-16-mar-15-kakutei-shinkoku"),
            "Expected income tax kakutei deadline"
        );
        assert!(
            kakutei_spaced.contains(&"mar-31-consumption-tax-fy-cutoff"),
            "Expected consumption tax kakutei deadline"
        );

        for (romaji, ja) in [
            ("shaken", "車検"),
            ("juminzei", "住民税"),
            ("hoikuen", "保育園"),
            ("furusato", "ふるさと"),
            ("nenkin", "年金"),
            ("aoiro", "青色申告"),
            ("kokuho", "国民健康保険"),
        ] {
            let r_ids = ids_for(romaji);
            let j_ids = ids_for(ja);
            assert!(
                !r_ids.is_empty(),
                "Expected non-empty calendar results for '{romaji}'"
            );
            assert_eq!(
                r_ids, j_ids,
                "Expected identical calendar deadlines for '{romaji}' and '{ja}'"
            );
        }
    }
}
