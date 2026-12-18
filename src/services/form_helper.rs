use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::error::{ApiError, ApiResult};
use crate::models::Citation;
use crate::my_number_guard::assert_no_my_number;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EraMeta {
    pub id: String,
    pub kanji: String,
    pub reading: String,
    pub romaji: String,
    pub abbr: String,
    pub start_date: String,
    pub end_date: Option<String>,
    pub start_year: i32,
    pub max_year: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaperFormField {
    pub japanese: String,
    pub reading: String,
    pub romaji: String,
    pub english: String,
    pub example: String,
    pub tip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaperFormSheet {
    pub id: String,
    pub title: String,
    pub japanese_title: String,
    pub where_used: String,
    pub related_guide_slug: String,
    pub related_packet_slug: String,
    pub fields: Vec<PaperFormField>,
    #[serde(default)]
    pub citations: Vec<Citation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormHelperDataset {
    pub schema_version: String,
    pub verified_at: String,
    pub disclaimer: String,
    pub eras: Vec<EraMeta>,
    pub forms: Vec<PaperFormSheet>,
}

pub fn try_form_helper_dataset() -> ApiResult<&'static FormHelperDataset> {
    static DATASET: OnceLock<Result<FormHelperDataset, String>> = OnceLock::new();
    let res = DATASET.get_or_init(|| {
        let raw = crate::content::read_content_file("data_sources/form_helper.json")
            .map_err(|e| format!("Failed to load data_sources/form_helper.json: {e}"))?;
        let ds: FormHelperDataset = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid data_sources/form_helper.json: {e}"))?;
        for form in &ds.forms {
            validate_citations_slice(&form.citations)
                .map_err(|e| format!("Invalid citations in form_helper {}: {e}", form.id))?;
        }
        Ok(ds)
    });
    res.as_ref().map_err(|e| ApiError::internal(e.clone()))
}

pub fn all_paper_forms() -> &'static [PaperFormSheet] {
    match try_form_helper_dataset() {
        Ok(ds) => &ds.forms,
        Err(_) => &[],
    }
}

pub fn find_paper_form(id: &str) -> Option<&'static PaperFormSheet> {
    let needle = id.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    all_paper_forms().iter().find(|f| f.id == needle)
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
        _ => 0,
    }
}

fn parse_opt_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_opt_i32_strict(body: &Value, key: &str, label: &str) -> ApiResult<Option<i32>> {
    let Some(val) = body.get(key) else {
        return Ok(None);
    };
    match val {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .map(Some)
            .ok_or_else(|| ApiError::bad_request(format!("{label} must be a whole integer."))),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed == "元年" {
                return Ok(Some(1));
            }
            trimmed
                .parse::<i32>()
                .map(Some)
                .map_err(|_| ApiError::bad_request(format!("{label} must be a valid integer.")))
        }
        _ => Err(ApiError::bad_request(format!(
            "{label} must be a valid integer."
        ))),
    }
}

fn era_label_ja(kanji: &str, era_year: u32) -> String {
    if era_year == 1 {
        format!("{kanji}元年 ({kanji}1年)")
    } else {
        format!("{kanji}{era_year}年")
    }
}

fn era_label_en(romaji: &str, era_year: u32) -> String {
    if era_year == 1 {
        format!("{romaji} 1 (Gannen)")
    } else {
        format!("{romaji} {era_year}")
    }
}

struct EraSpec {
    id: &'static str,
    kanji: &'static str,
    reading: &'static str,
    romaji: &'static str,
    abbr: &'static str,
    start_year: i32,
    max_year: u32,
    start_ymd: (i32, u32, u32),
    end_ymd: Option<(i32, u32, u32)>,
}

const ERAS: &[EraSpec] = &[
    EraSpec {
        id: "reiwa",
        kanji: "令和",
        reading: "れいわ",
        romaji: "Reiwa",
        abbr: "R",
        start_year: 2019,
        max_year: 82, // up to 2100
        start_ymd: (2019, 5, 1),
        end_ymd: None,
    },
    EraSpec {
        id: "heisei",
        kanji: "平成",
        reading: "へいせい",
        romaji: "Heisei",
        abbr: "H",
        start_year: 1989,
        max_year: 31,
        start_ymd: (1989, 1, 8),
        end_ymd: Some((2019, 4, 30)),
    },
    EraSpec {
        id: "showa",
        kanji: "昭和",
        reading: "しょうわ",
        romaji: "Showa",
        abbr: "S",
        start_year: 1926,
        max_year: 64,
        start_ymd: (1926, 12, 25),
        end_ymd: Some((1989, 1, 7)),
    },
    EraSpec {
        id: "taisho",
        kanji: "大正",
        reading: "たいしょう",
        romaji: "Taisho",
        abbr: "T",
        start_year: 1912,
        max_year: 15,
        start_ymd: (1912, 7, 30),
        end_ymd: Some((1926, 12, 24)),
    },
    EraSpec {
        id: "meiji",
        kanji: "明治",
        reading: "めいじ",
        romaji: "Meiji",
        abbr: "M",
        start_year: 1868,
        max_year: 45,
        start_ymd: (1868, 1, 25),
        end_ymd: Some((1912, 7, 29)),
    },
];

fn lookup_era(raw: &str) -> Option<&'static EraSpec> {
    let norm = raw.trim().to_ascii_lowercase();
    match norm.as_str() {
        "reiwa" | "r" | "令和" => Some(&ERAS[0]),
        "heisei" | "h" | "平成" => Some(&ERAS[1]),
        "showa" | "s" | "昭和" => Some(&ERAS[2]),
        "taisho" | "t" | "大正" => Some(&ERAS[3]),
        "meiji" | "m" | "明治" => Some(&ERAS[4]),
        _ => None,
    }
}

fn find_era_for_ymd(year: i32, month: u32, day: u32) -> ApiResult<&'static EraSpec> {
    let ymd = (year, month, day);
    if ymd < (1868, 1, 25) {
        return Err(ApiError::bad_request(
            "Date is before Meiji 1 (1868-01-25). Enter a date from 1868-01-25 through 2100-12-31.",
        ));
    }
    for era in ERAS {
        let after_start = ymd >= era.start_ymd;
        let before_end = era.end_ymd.is_none_or(|end| ymd <= end);
        if after_start && before_end {
            return Ok(era);
        }
    }
    Err(ApiError::bad_request(
        "Date is outside the supported Wareki range (1868-01-25 through 2100-12-31).",
    ))
}

fn convert_western_to_wareki(
    western_year: i32,
    month_opt: Option<u32>,
    day_opt: Option<u32>,
) -> ApiResult<Value> {
    if !(1868..=2100).contains(&western_year) {
        return Err(ApiError::bad_request(
            "western_year must be between 1868 and 2100.",
        ));
    }
    if day_opt.is_some() && month_opt.is_none() {
        return Err(ApiError::bad_request(
            "Provide month alongside day when specifying an exact calendar date.",
        ));
    }
    if let Some(m) = month_opt {
        if !(1..=12).contains(&m) {
            return Err(ApiError::bad_request("Month must be between 1 and 12."));
        }
        if let Some(d) = day_opt {
            let max_d = days_in_month(western_year, m);
            if d < 1 || d > max_d {
                return Err(ApiError::bad_request(format!(
                    "day must be between 1 and {max_d} for {western_year}-{m:02}."
                )));
            }
        }
    }

    // Determine exact era and any dual-era transition note when month/day are omitted
    let (primary_era, transition_note): (&EraSpec, Option<String>) = match (month_opt, day_opt) {
        (Some(m), Some(d)) => (find_era_for_ymd(western_year, m, d)?, None),
        (Some(m), None) => {
            let first_day = find_era_for_ymd(western_year, m, 1);
            let last_day = find_era_for_ymd(western_year, m, days_in_month(western_year, m))?;
            match first_day {
                Ok(e1) if e1.id == last_day.id => (e1, None),
                Ok(e1) => {
                    let y1 = (western_year - e1.start_year + 1) as u32;
                    let y2 = (western_year - last_day.start_year + 1) as u32;
                    let note = format!(
                        "{western_year}-{m:02} spans two eras: {} ({:04}-{:02}-01 through {:04}-{:02}-{:02}) and {} (from {:04}-{:02}-{:02}). Enter an exact day for a single era.",
                        era_label_ja(e1.kanji, y1),
                        western_year,
                        m,
                        e1.end_ymd.map_or(western_year, |x| x.0),
                        e1.end_ymd.map_or(m, |x| x.1),
                        e1.end_ymd.map_or(1, |x| x.2),
                        era_label_ja(last_day.kanji, y2),
                        last_day.start_ymd.0,
                        last_day.start_ymd.1,
                        last_day.start_ymd.2,
                    );
                    (last_day, Some(note))
                }
                Err(_) => {
                    // 1868-01: Meiji started Jan 25, 1868
                    let note = "Meiji 1 (明治元年) began on 1868-01-25; dates from 1868-01-01 to 1868-01-24 precede Meiji.".to_string();
                    (last_day, Some(note))
                }
            }
        }
        (None, None) => match western_year {
            2019 => (
                &ERAS[0],
                Some(
                    "Dual-era transition year: 2019-01-01 to 2019-04-30 is 平成31年 (Heisei 31); 2019-05-01 to 2019-12-31 is 令和元年 (Reiwa 1). Enter month and day for an exact match."
                        .to_string(),
                ),
            ),
            1989 => (
                &ERAS[1],
                Some(
                    "Dual-era transition year: 1989-01-01 to 1989-01-07 is 昭和64年 (Showa 64); 1989-01-08 to 1989-12-31 is 平成元年 (Heisei 1). Enter month and day for an exact match."
                        .to_string(),
                ),
            ),
            1926 => (
                &ERAS[2],
                Some(
                    "Dual-era transition year: 1926-01-01 to 1926-12-24 is 大正15年 (Taisho 15); 1926-12-25 to 1926-12-31 is 昭和元年 (Showa 1). Enter month and day for an exact match."
                        .to_string(),
                ),
            ),
            1912 => (
                &ERAS[3],
                Some(
                    "Dual-era transition year: 1912-01-01 to 1912-07-29 is 明治45年 (Meiji 45); 1912-07-30 to 1912-12-31 is 大正元年 (Taisho 1). Enter month and day for an exact match."
                        .to_string(),
                ),
            ),
            1868 => (
                &ERAS[4],
                Some(
                    "Transition year: 明治元年 (Meiji 1) began on 1868-01-25."
                        .to_string(),
                ),
            ),
            _ => (find_era_for_ymd(western_year, 6, 15)?, None),
        },
        (None, Some(_)) => unreachable!("validated above"),
    };

    let era_year = (western_year - primary_era.start_year + 1) as u32;
    let is_gannen = era_year == 1;
    let wareki_year_ja = era_label_ja(primary_era.kanji, era_year);
    let wareki_full_ja = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{wareki_year_ja}{m}月{d}日"),
        (Some(m), None) => format!("{wareki_year_ja}{m}月"),
        _ => wareki_year_ja.clone(),
    };
    let western_display = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{western_year:04}-{m:02}-{d:02}"),
        (Some(m), None) => format!("{western_year:04}-{m:02}"),
        _ => format!("{western_year:04}"),
    };
    let wareki_abbr = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{}{}.{m:02}.{d:02}", primary_era.abbr, era_year),
        (Some(m), None) => format!("{}{}.{m:02}", primary_era.abbr, era_year),
        _ => format!("{}{}", primary_era.abbr, era_year),
    };

    Ok(json!({
        "direction": "western_to_wareki",
        "western_year": western_year,
        "month": month_opt,
        "day": day_opt,
        "western_display": western_display,
        "era": primary_era.id,
        "era_kanji": primary_era.kanji,
        "era_reading": primary_era.reading,
        "era_romaji": primary_era.romaji,
        "era_abbr": primary_era.abbr,
        "era_year": era_year,
        "is_gannen": is_gannen,
        "wareki_ja": wareki_year_ja,
        "wareki_full_ja": wareki_full_ja,
        "wareki_en": era_label_en(primary_era.romaji, era_year),
        "wareki_abbr": wareki_abbr,
        "transition_note": transition_note,
    }))
}

fn convert_wareki_to_western(
    era_raw: &str,
    era_year_raw: i32,
    month_opt: Option<u32>,
    day_opt: Option<u32>,
) -> ApiResult<Value> {
    let era = lookup_era(era_raw).ok_or_else(|| {
        ApiError::bad_request(
            "Invalid era. Use reiwa, heisei, showa, taisho, or meiji.",
        )
    })?;

    if era_year_raw < 1 || (era_year_raw as u32) > era.max_year {
        return Err(ApiError::bad_request(format!(
            "{} ({}) era_year must be between 1 and {}.",
            era.romaji, era.kanji, era.max_year
        )));
    }
    if day_opt.is_some() && month_opt.is_none() {
        return Err(ApiError::bad_request(
            "Provide month alongside day when specifying an exact calendar date.",
        ));
    }

    let era_year = era_year_raw as u32;
    let western_year = era.start_year + (era_year_raw - 1);
    let is_gannen = era_year == 1;

    if let Some(m) = month_opt {
        if !(1..=12).contains(&m) {
            return Err(ApiError::bad_request("Month must be between 1 and 12."));
        }
        if let Some(d) = day_opt {
            let max_d = days_in_month(western_year, m);
            if d < 1 || d > max_d {
                return Err(ApiError::bad_request(format!(
                    "day must be between 1 and {max_d} for {western_year:04}-{m:02}."
                )));
            }
            let ymd = (western_year, m, d);
            if ymd < era.start_ymd {
                return Err(ApiError::bad_request(format!(
                    "{} started on {:04}-{:02}-{:02}; {western_year:04}-{m:02}-{d:02} predates this era.",
                    era_label_ja(era.kanji, 1),
                    era.start_ymd.0,
                    era.start_ymd.1,
                    era.start_ymd.2,
                )));
            }
            if let Some((ey, em, ed)) = era.end_ymd {
                if ymd > (ey, em, ed) {
                    return Err(ApiError::bad_request(format!(
                        "{} ({}) ended on {ey:04}-{em:02}-{ed:02}; {western_year:04}-{m:02}-{d:02} falls in the next era.",
                        era.romaji, era.kanji,
                    )));
                }
            }
        } else {
            if western_year == era.start_ymd.0 && m < era.start_ymd.1 {
                return Err(ApiError::bad_request(format!(
                    "{} started in {:04}-{:02}.",
                    era_label_ja(era.kanji, 1),
                    era.start_ymd.0,
                    era.start_ymd.1,
                )));
            }
            if let Some((ey, em, _)) = era.end_ymd {
                if western_year == ey && m > em {
                    return Err(ApiError::bad_request(format!(
                        "{} ({}) ended in {ey:04}-{em:02}.",
                        era.romaji, era.kanji,
                    )));
                }
            }
        }
    }

    let transition_note = if is_gannen {
        Some(format!(
            "{} began on {:04}-{:02}-{:02} (dates earlier in {western_year} belong to the preceding era).",
            era_label_ja(era.kanji, 1),
            era.start_ymd.0,
            era.start_ymd.1,
            era.start_ymd.2,
        ))
    } else if let Some((ey, em, ed)) = era.end_ymd {
        if western_year == ey {
            Some(format!(
                "{} covers only {:04}-01-01 through {:04}-{:02}-{:02} (the next era started immediately after).",
                era_label_ja(era.kanji, era_year),
                ey,
                ey,
                em,
                ed,
            ))
        } else {
            None
        }
    } else {
        None
    };

    let wareki_year_ja = era_label_ja(era.kanji, era_year);
    let wareki_full_ja = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{wareki_year_ja}{m}月{d}日"),
        (Some(m), None) => format!("{wareki_year_ja}{m}月"),
        _ => wareki_year_ja.clone(),
    };
    let western_display = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{western_year:04}-{m:02}-{d:02}"),
        (Some(m), None) => format!("{western_year:04}-{m:02}"),
        _ => format!("{western_year:04}"),
    };
    let wareki_abbr = match (month_opt, day_opt) {
        (Some(m), Some(d)) => format!("{}{}.{}.{}", era.abbr, era_year, m, d),
        (Some(m), None) => format!("{}{}.{}", era.abbr, era_year, m),
        _ => format!("{}{}", era.abbr, era_year),
    };

    Ok(json!({
        "direction": "wareki_to_western",
        "western_year": western_year,
        "month": month_opt,
        "day": day_opt,
        "western_display": western_display,
        "era": era.id,
        "era_kanji": era.kanji,
        "era_reading": era.reading,
        "era_romaji": era.romaji,
        "era_abbr": era.abbr,
        "era_year": era_year,
        "is_gannen": is_gannen,
        "wareki_ja": wareki_year_ja,
        "wareki_full_ja": wareki_full_ja,
        "wareki_en": era_label_en(era.romaji, era_year),
        "wareki_abbr": wareki_abbr,
        "transition_note": transition_note,
    }))
}

fn quick_reference_rows() -> Vec<Value> {
    let samples = [
        (2026, "令和8年", "R8", "Current year / FY2026 tax cert (2025 income)"),
        (2025, "令和7年", "R7", "FY2025"),
        (2024, "令和6年", "R6", "FY2024"),
        (2019, "平成31年 / 令和元年", "H31 / R1", "Reiwa began May 1, 2019"),
        (2000, "平成12年", "H12", "Common birth year reference"),
        (1995, "平成7年", "H7", "Common birth year reference"),
        (1990, "平成2年", "H2", "Common birth year reference"),
        (1989, "昭和64年 / 平成元年", "S64 / H1", "Heisei began Jan 8, 1989"),
        (1985, "昭和60年", "S60", "Common birth year reference"),
        (1980, "昭和55年", "S55", "Common birth year reference"),
    ];
    samples
        .iter()
        .map(|(y, ja, abbr, note)| {
            json!({
                "western_year": y,
                "wareki_ja": ja,
                "abbr": abbr,
                "note": note,
            })
        })
        .collect()
}

pub fn query_form_helper(body: &Value) -> ApiResult<Value> {
    assert_no_my_number("/api/v1/tools/form-helper", &[], None, Some(body))?;

    let ds = try_form_helper_dataset()?;
    let mode = parse_opt_str(body, "mode").map(str::to_ascii_lowercase);
    if let Some(ref m) = mode {
        if !matches!(m.as_str(), "western_to_wareki" | "wareki_to_western") {
            return Err(ApiError::bad_request(
                "Invalid mode. Use 'western_to_wareki' or 'wareki_to_western'.",
            ));
        }
    }

    let form_filter = parse_opt_str(body, "form").map(str::to_ascii_lowercase);
    let selected_form = match form_filter.as_deref() {
        None | Some("all") => None,
        Some(fid) => Some(find_paper_form(fid).ok_or_else(|| {
            ApiError::bad_request(format!(
                "Unknown form '{fid}'. Use all, tennyu-todoke, tax-certificate, mental-health-support, visa-extension, or furusato-one-stop."
            ))
        })?),
    };

    let western_year = parse_opt_i32_strict(body, "western_year", "Western year")?;
    let month_i = parse_opt_i32_strict(body, "month", "Month")?;
    let day_i = parse_opt_i32_strict(body, "day", "Day")?;
    let era = parse_opt_str(body, "era");
    let era_year = parse_opt_i32_strict(body, "era_year", "Era year")?;

    let month_opt = match month_i {
        None => None,
        Some(m) if m >= 0 => Some(m as u32),
        Some(_) => return Err(ApiError::bad_request("Month must be between 1 and 12.")),
    };
    let day_opt = match day_i {
        None => None,
        Some(d) if d >= 0 => Some(d as u32),
        Some(_) => return Err(ApiError::bad_request("Day must be between 1 and 31.")),
    };

    let conversion = match mode.as_deref() {
        Some("wareki_to_western") => {
            let e = era.ok_or_else(|| {
                ApiError::bad_request(
                    "Please choose a Japanese era (Reiwa, Heisei, Showa, Taisho, or Meiji).",
                )
            })?;
            let ey = era_year.ok_or_else(|| {
                ApiError::bad_request("Please enter an era year (positive integer or 元年).")
            })?;
            Some(convert_wareki_to_western(e, ey, month_opt, day_opt)?)
        }
        Some("western_to_wareki") => {
            let wy = western_year.ok_or_else(|| {
                ApiError::bad_request("Please enter a Western year between 1868 and 2100.")
            })?;
            Some(convert_western_to_wareki(wy, month_opt, day_opt)?)
        }
        None => {
            if era.is_some() || era_year.is_some() {
                if western_year.is_some() && era.is_none() {
                    let wy = western_year.unwrap_or(2026);
                    Some(convert_western_to_wareki(wy, month_opt, day_opt)?)
                } else {
                    let e = era.ok_or_else(|| {
                        ApiError::bad_request(
                            "Please choose a Japanese era alongside the era year (Reiwa, Heisei, Showa, Taisho, or Meiji).",
                        )
                    })?;
                    let ey = era_year.ok_or_else(|| {
                        ApiError::bad_request(
                            "Please enter an era year alongside the Japanese era (positive integer or 元年).",
                        )
                    })?;
                    Some(convert_wareki_to_western(e, ey, month_opt, day_opt)?)
                }
            } else if let Some(wy) = western_year {
                Some(convert_western_to_wareki(wy, month_opt, day_opt)?)
            } else if month_opt.is_some() || day_opt.is_some() {
                return Err(ApiError::bad_request(
                    "Please enter a Western year alongside the month and day.",
                ));
            } else {
                None
            }
        }
        _ => None,
    };

    let forms: Vec<&'static PaperFormSheet> = match selected_form {
        Some(f) => vec![f],
        None => ds.forms.iter().collect(),
    };

    let form_tabs: Vec<Value> = ds
        .forms
        .iter()
        .map(|f| {
            json!({
                "id": f.id,
                "title": f.title,
                "japanese_title": f.japanese_title,
                "field_count": f.fields.len(),
            })
        })
        .collect();

    Ok(json!({
        "tool": "form-helper",
        "verified_at": ds.verified_at,
        "disclaimer": ds.disclaimer,
        "selected_form_id": form_filter.unwrap_or_else(|| "all".to_string()),
        "conversion": conversion,
        "quick_reference": quick_reference_rows(),
        "eras": ds.eras,
        "form_tabs": form_tabs,
        "total_forms": ds.forms.len(),
        "forms": forms,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::all_packets;
    use crate::seeds::all_kanto_guides;
    use std::collections::HashSet;

    #[test]
    fn form_helper_dataset_has_5_valid_cited_forms_and_zero_pii() {
        let ds = try_form_helper_dataset().unwrap();
        assert_eq!(ds.forms.len(), 5);
        assert_eq!(ds.eras.len(), 5);

        let guide_slugs: HashSet<String> = all_kanto_guides().into_iter().map(|g| g.slug).collect();
        let packet_slugs: HashSet<&str> = all_packets().iter().map(|p| p.slug.as_str()).collect();

        for expected in [
            "tennyu-todoke",
            "tax-certificate",
            "mental-health-support",
            "visa-extension",
            "furusato-one-stop",
        ] {
            assert!(
                find_paper_form(expected).is_some(),
                "Missing expected form {expected}"
            );
        }

        for form in &ds.forms {
            assert!(form.fields.len() >= 6, "Expected rich fields in {}", form.id);
            assert!(
                guide_slugs.contains(&form.related_guide_slug),
                "Missing guide slug {} on {}",
                form.related_guide_slug,
                form.id
            );
            assert!(
                packet_slugs.contains(form.related_packet_slug.as_str()),
                "Missing packet slug {} on {}",
                form.related_packet_slug,
                form.id
            );
            assert!(validate_citations_slice(&form.citations).is_ok());

            for f in &form.fields {
                assert!(!f.japanese.trim().is_empty());
                assert!(!f.reading.trim().is_empty());
                assert!(!f.romaji.trim().is_empty());
                assert!(!f.english.trim().is_empty());
                assert!(!f.example.trim().is_empty());
                assert!(!f.tip.trim().is_empty());

                let probe = json!({
                    "jp": f.japanese,
                    "ex": f.example,
                    "tip": f.tip,
                });
                assert!(
                    assert_no_my_number("/api/v1/tools/form-helper", &[], None, Some(&probe))
                        .is_ok(),
                    "Form {} field {} tripped my_number_guard",
                    form.id,
                    f.japanese
                );
            }
        }
    }

    #[test]
    fn wareki_boundary_dates_reverse_conversion_and_validation() {
        // Exact boundary: 2019-04-30 -> Heisei 31 vs 2019-05-01 -> Reiwa 1 (元年)
        let h31 = query_form_helper(&json!({ "western_year": 2019, "month": 4, "day": 30 })).unwrap();
        assert_eq!(h31["conversion"]["era"], "heisei");
        assert_eq!(h31["conversion"]["era_year"], 31);
        assert_eq!(h31["conversion"]["wareki_ja"], "平成31年");
        assert!(h31["conversion"]["transition_note"].is_null());

        let r1 = query_form_helper(&json!({ "western_year": 2019, "month": 5, "day": 1 })).unwrap();
        assert_eq!(r1["conversion"]["era"], "reiwa");
        assert_eq!(r1["conversion"]["era_year"], 1);
        assert_eq!(r1["conversion"]["is_gannen"], true);
        assert_eq!(r1["conversion"]["wareki_ja"], "令和元年 (令和1年)");

        // 1989-01-07 -> Showa 64 vs 1989-01-08 -> Heisei 1
        let s64 = query_form_helper(&json!({ "western_year": 1989, "month": 1, "day": 7 })).unwrap();
        assert_eq!(s64["conversion"]["era"], "showa");
        assert_eq!(s64["conversion"]["era_year"], 64);

        let h1 = query_form_helper(&json!({ "western_year": 1989, "month": 1, "day": 8 })).unwrap();
        assert_eq!(h1["conversion"]["era"], "heisei");
        assert_eq!(h1["conversion"]["era_year"], 1);
        assert_eq!(h1["conversion"]["is_gannen"], true);

        // 1926-12-24 -> Taisho 15 vs 1926-12-25 -> Showa 1
        let t15 = query_form_helper(&json!({ "western_year": 1926, "month": 12, "day": 24 })).unwrap();
        assert_eq!(t15["conversion"]["era"], "taisho");
        assert_eq!(t15["conversion"]["era_year"], 15);

        let s1 = query_form_helper(&json!({ "western_year": 1926, "month": 12, "day": 25 })).unwrap();
        assert_eq!(s1["conversion"]["era"], "showa");
        assert_eq!(s1["conversion"]["era_year"], 1);

        // 1912-07-29 -> Meiji 45 vs 1912-07-30 -> Taisho 1
        let m45 = query_form_helper(&json!({ "western_year": 1912, "month": 7, "day": 29 })).unwrap();
        assert_eq!(m45["conversion"]["era"], "meiji");
        assert_eq!(m45["conversion"]["era_year"], 45);

        let t1 = query_form_helper(&json!({ "western_year": 1912, "month": 7, "day": 30 })).unwrap();
        assert_eq!(t1["conversion"]["era"], "taisho");
        assert_eq!(t1["conversion"]["era_year"], 1);

        // Year-only boundary produces dual-era transition note
        let y2019 = query_form_helper(&json!({ "western_year": 2019 })).unwrap();
        assert!(y2019["conversion"]["transition_note"]
            .as_str()
            .unwrap()
            .contains("平成31年"));
        assert!(y2019["conversion"]["transition_note"]
            .as_str()
            .unwrap()
            .contains("令和元年"));

        // Reverse conversions
        let rev_r8 = query_form_helper(&json!({ "era": "reiwa", "era_year": 8 })).unwrap();
        assert_eq!(rev_r8["conversion"]["western_year"], 2026);
        assert_eq!(rev_r8["conversion"]["direction"], "wareki_to_western");

        let rev_h2 = query_form_helper(&json!({ "era": "heisei", "era_year": 2 })).unwrap();
        assert_eq!(rev_h2["conversion"]["western_year"], 1990);

        let rev_s64 = query_form_helper(&json!({ "era": "showa", "era_year": 64 })).unwrap();
        assert_eq!(rev_s64["conversion"]["western_year"], 1989);
        assert!(rev_s64["conversion"]["transition_note"]
            .as_str()
            .unwrap()
            .contains("1989-01-07"));

        // Form filter works and rejects unknown form with 400
        let filtered = query_form_helper(&json!({ "form": "tennyu-todoke" })).unwrap();
        assert_eq!(filtered["forms"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["forms"][0]["id"], "tennyu-todoke");

        assert_eq!(
            query_form_helper(&json!({ "form": "nonexistent-form" }))
                .unwrap_err()
                .status,
            400
        );

        // Strict 400 validation on out-of-range inputs
        for bad in [
            json!({ "western_year": 1867 }),
            json!({ "western_year": 2101 }),
            json!({ "western_year": 2026, "month": 13 }),
            json!({ "western_year": 2025, "month": 2, "day": 29 }),
            json!({ "western_year": 1868, "month": 1, "day": 10 }),
            json!({ "era": "heisei", "era_year": 32 }),
            json!({ "era": "showa", "era_year": 0 }),
            json!({ "era": "showa", "era_year": -1 }),
            json!({ "era": "edo", "era_year": 10 }),
            json!({ "era": "reiwa" }),
        ] {
            let err = query_form_helper(&bad).unwrap_err();
            assert_eq!(err.status, 400, "Expected 400 for {bad}");
        }

        // My Number guard -> 422
        let blocked = query_form_helper(&json!({ "form": "123456789012" })).unwrap_err();
        assert_eq!(blocked.status, 422);
        assert_eq!(blocked.code, "MY_NUMBER_PROHIBITED");
    }
}
