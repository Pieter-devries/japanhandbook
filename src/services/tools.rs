use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::OnceLock;

use crate::error::{ApiError, ApiResult};

/// Metadata catalog for JapanHandbook interactive calculators & checkers.
/// Used by `/tools`, `/api/v1/tools`, and unified search.
pub fn list_tools() -> Value {
    json!({
        "tools": [
            {
                "slug": "pr-points",
                "path": "/tools/pr-points",
                "api_path": "/api/v1/tools/pr-points",
                "title": "Permanent Residency & HSP Points Calculator",
                "japanese_title": "永住権・高度専門職ポイント計算",
                "summary": "Check your official ISA Highly Skilled Professional (70/80-point fast-track) score and see how close you are to Permanent Residency.",
                "keywords": ["pr", "permanent residency", "hsp", "points", "80 points", "70 points", "visa", "10 year", "isa", "高度専門職", "永住権"]
            },
            {
                "slug": "tax-residency",
                "path": "/tools/tax-residency",
                "api_path": "/api/v1/tools/tax-residency",
                "title": "5-Year Tax Residency, Overseas Assets & Exit Tax Checker",
                "japanese_title": "非永住者5年ルール・国外財産調書・出国税チェック",
                "summary": "See whether you are a Non-Permanent or Permanent tax resident, whether the ¥50M Overseas Asset Report applies, and if you face Japan's ¥100M Exit Tax.",
                "keywords": ["tax", "non-permanent", "npr", "5 year", "overseas assets", "50 million", "exit tax", "100 million", "remittance", "国外財産調書", "出国税", "非永住者"]
            },
            {
                "slug": "moveout-cost",
                "path": "/tools/moveout-cost",
                "api_path": "/api/v1/tools/moveout-cost",
                "title": "Rental Move-Out & Deposit Overcharge Estimator",
                "japanese_title": "賃貸退去費用・原状回復（6年減価償却）チェッカー",
                "summary": "Check a landlord's move-out bill against MLIT's 6-year wallpaper depreciation rule and normal wear-and-tear guidelines, with a ready-to-send Japanese request.",
                "keywords": ["deposit", "shikikin", "move-out", "moveout", "wallpaper", "genjo kaifuku", "landlord", "cleaning", "6 years", "敷金", "原状回復", "退去費用", "クロス"]
            },
            {
                "slug": "loan-finder",
                "path": "/tools/loan-finder",
                "api_path": "/api/v1/tools/loan-finder",
                "title": "Japan Loan Finder & Interest Comparison (House, Solar, Car, Startup)",
                "japanese_title": "外国人向けローン比較・金利シミュレーション（住宅・車・ソーラー・創業）",
                "summary": "Compare verified PR/non-PR bank rules (PRESTIA, Tokyo Star, SBI Shinsei, Flat 35, megabanks, JFC), calculate exact monthly & total interest savings, and spot Zan-kure, title-lock, and revolving-credit traps.",
                "keywords": ["loan", "loans", "mortgage", "prestia", "shinsei", "tokyo star", "flat 35", "car loan", "mycar", "zankure", "zan-kure", "solar loan", "reform loan", "jfc", "ribo", "revolving", "ltv", "住宅ローン", "マイカーローン", "残クレ", "リボ払い", "創業融資"]
            },
            {
                "slug": "take-home",
                "path": "/tools/take-home",
                "api_path": "/api/v1/tools/take-home",
                "title": "Japan Take-Home Pay, Resident Tax & Furusato Nozei Calculator",
                "japanese_title": "手取り給与・社会保険・ふるさと納税上限計算",
                "summary": "Estimate FY2025/FY2026 net salary or freelance income after Kyokai Kenpo, Kosei Nenkin, Child Support, Income Tax, Year-2 Resident Tax lag, and safe Furusato Nozei donation caps.",
                "keywords": ["salary", "take-home", "take home", "net pay", "income tax", "resident tax", "juminzei", "furusato", "furusato nozei", "shakai hoken", "kenpo", "nenkin", "ideco", "freelance", "手取り", "住民税", "ふるさと納税", "社会保険"]
            },
            {
                "slug": "furusato",
                "path": "/tools/furusato",
                "api_path": "/api/v1/tools/furusato",
                "title": "Furusato Nozei Limit & Remaining Room Calculator",
                "japanese_title": "ふるさと納税 控除上限額・残り枠・確定申告シミュレーター",
                "summary": "Calculate your exact FY2025/FY2026 Furusato Nozei ceiling in Quick Estimate or 4-box Gensen Slip (源泉徴収票) mode with mortgage spillover, medical expenses, iDeCo, RSUs, already-donated room tracking, and One-Stop vs. Kakutei Shinkoku eligibility (including the ¥20M salary cutoff).",
                "keywords": ["furusato", "nozei", "furusato nozei", "hometown tax", "donation limit", "furusato limit", "furusato cap", "gensen choshuhyo", "gensen", "withholding slip", "one-stop", "one stop", "kakutei shinkoku", "mortgage spillover", "jutaku kojo", "ふるさと納税", "控除上限額", "ふるさと納税 上限", "源泉徴収票", "ワンストップ特例", "確定申告", "故乡纳税", "家乡税"]
            },
            {
                "slug": "movein-cost",
                "path": "/tools/movein-cost",
                "api_path": "/api/v1/tools/movein-cost",
                "title": "Apartment Move-In Cost, Brokerage Cap & UR Savings Estimator",
                "japanese_title": "賃貸初期費用・仲介手数料（0.5ヶ月原則）・UR比較計算",
                "summary": "Break down upfront shikikin, reikin, prorated rent, and guarantor fees; catch Art. 46 brokerage overcharges and padded disinfection/24h support fees; compare UR '4 Zeros' savings.",
                "keywords": ["move-in", "movein", "initial cost", "upfront", "shikikin", "reikin", "key money", "brokerage", "chukai", "ur", "four zeros", "sharehouse", "guarantor", "rent affordability", "初期費用", "敷金", "礼金", "仲介手数料", "UR賃貸"]
            },
            {
                "slug": "mail-decoder",
                "path": "/tools/mail-decoder",
                "api_path": "/api/v1/tools/mail-decoder",
                "title": "Japanese Mail, Municipal Notice & Delivery Slip Decoder",
                "japanese_title": "日本の郵便物・通知書・不在票・納付書デコーダー",
                "summary": "Identify mysterious Japanese envelopes, tax payment slips, pension/NHI notices, Maina Card envelopes, and missed delivery slips (fuzaihyo) with paper anatomy guides and scam checks.",
                "keywords": ["mail", "letter", "envelope", "postcard", "hagaki", "notice", "bill", "payment slip", "fuzaihyo", "missed delivery", "red envelope", "tokusokujo", "nenkin", "tax slip", "juminzei", "nhk", "maina card", "通知書", "不在票", "納付書", "督促状", "ねんきん定期便"]
            },
            {
                "slug": "medicine-checker",
                "path": "/tools/medicine-checker",
                "api_path": "/api/v1/tools/medicine-checker",
                "title": "Japan Medicine & Prescription Import Checker",
                "japanese_title": "日本の医薬品・処方薬・ADHD薬持ち込みチェッカー（輸入確認証・麻薬取締部）",
                "summary": "Check 47 overseas prescription & OTC medications against Japan's MHLW Narcotics Control Department gram caps, Stimulants Control Act bans, and 1-month Rx / 2-month OTC Yunyu Kakunin-sho rules.",
                "keywords": ["medicine", "medication", "prescription", "import", "yunyu kakunin-sho", "yakkan", "adhd", "adderall", "vyvanse", "concerta", "ritalin", "strattera", "intuniv", "ambien", "zolpidem", "xanax", "alprazolam", "valium", "diazepam", "sudafed", "pseudoephedrine", "codeine", "vicks", "melatonin", "cbd", "epipen", "insulin", "持ち込み", "輸入確認証", "向精神薬", "コンサータ", "ビバンセ"]
            },
            {
                "slug": "form-helper",
                "path": "/tools/form-helper",
                "api_path": "/api/v1/tools/form-helper",
                "title": "Wareki Era Converter & Japanese Paper-Form Helper",
                "japanese_title": "和暦・西暦変換＆役所・入管・確定申告 書類記入ガイド",
                "summary": "Convert exact Western dates and Japanese Wareki eras (Reiwa, Heisei, Showa, Taisho, Meiji) with transition-year warnings, plus field-by-field kanji guides for Japan's 5 scariest recurring forms.",
                "keywords": ["wareki", "era", "reiwa", "heisei", "showa", "taisho", "meiji", "gannen", "japanese year", "paper form", "form helper", "tennyu todoke", "tax certificate", "visa extension", "furusato one-stop", "jiritsu shien", "和暦", "西暦", "令和", "平成", "昭和", "元年", "転入届", "課税証明書", "在留期間更新", "ワンストップ特例"]
            }
        ]
    })
}

// -----------------------------------------------------------------------------
// Tolerant JSON / HTML-Form Input Extractors
// -----------------------------------------------------------------------------

pub(crate) fn parse_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn parse_bool(body: &Value, key: &str, default: bool) -> bool {
    match body.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "y" => true,
            "false" | "0" | "no" | "off" | "n" | "" => false,
            _ => default,
        },
        _ => default,
    }
}

fn clean_numeric_token(raw: &str) -> Option<String> {
    let mut trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return None;
    }
    trimmed = trimmed.trim_start_matches(['¥', '￥']).trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return None;
    }
    let mut cleaned = String::with_capacity(trimmed.len());
    let mut seen_dot = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            cleaned.push(ch);
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            cleaned.push(ch);
        } else if matches!(ch, ',' | '_' | ' ' | '\t') {
            continue;
        } else {
            return None;
        }
    }
    if cleaned.is_empty() || cleaned == "." {
        None
    } else {
        Some(cleaned)
    }
}

pub(crate) fn parse_u64(body: &Value, key: &str) -> Option<u64> {
    match body.get(key) {
        Some(Value::Number(n)) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0 && *f <= 1e15)
                .map(|f| f.round() as u64)
        }),
        Some(Value::String(s)) => {
            let cleaned = clean_numeric_token(s)?;
            cleaned.parse::<u64>().ok().or_else(|| {
                cleaned
                    .parse::<f64>()
                    .ok()
                    .filter(|f| f.is_finite() && *f >= 0.0 && *f <= 1e15)
                    .map(|f| f.round() as u64)
            })
        }
        _ => None,
    }
}

pub(crate) fn parse_u32(body: &Value, key: &str) -> Option<u32> {
    parse_u64(body, key).and_then(|v| u32::try_from(v).ok())
}

fn parse_validated_opt_u64(body: &Value, key: &str, label: &str) -> ApiResult<Option<u64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(_) => parse_u64(body, key).map(Some).ok_or_else(|| {
            ApiError::bad_request(format!(
                "{label} must be a valid non-negative yen amount (e.g. 9,000,000)."
            ))
        }),
    }
}

fn reject_explicit_empty(body: &Value, key: &str, label: &str) -> ApiResult<()> {
    if matches!(body.get(key), Some(Value::String(s)) if s.trim().is_empty()) {
        return Err(ApiError::bad_request(format!("{label} is required.")));
    }
    Ok(())
}

fn parse_validated_opt_u64_range(
    body: &Value,
    key: &str,
    label: &str,
    min_val: u64,
    max_val: u64,
) -> ApiResult<Option<u64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(_) => {
            let val = parse_u64(body, key).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "{label} must be a valid number between {} and {}.",
                    format_yen(min_val),
                    format_yen(max_val)
                ))
            })?;
            if val < min_val || val > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between {} and {}.",
                    format_yen(min_val),
                    format_yen(max_val)
                )));
            }
            Ok(Some(val))
        }
    }
}

fn parse_validated_opt_u32_range(
    body: &Value,
    key: &str,
    label: &str,
    min_val: u32,
    max_val: u32,
) -> ApiResult<Option<u32>> {
    let Some(raw) = parse_validated_opt_u64_range(
        body,
        key,
        label,
        u64::from(min_val),
        u64::from(max_val),
    )? else {
        return Ok(None);
    };
    u32::try_from(raw)
        .map(Some)
        .map_err(|_| ApiError::bad_request(format!("{label} must be between {min_val} and {max_val}.")))
}

fn parse_validated_opt_f64_range(
    body: &Value,
    key: &str,
    label: &str,
    min_val: f64,
    max_val: f64,
) -> ApiResult<Option<f64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(_) => {
            let val = parse_f64(body, key).ok_or_else(|| {
                ApiError::bad_request(format!(
                    "{label} must be a valid number between {min_val} and {max_val}."
                ))
            })?;
            if !val.is_finite() || val < min_val || val > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between {min_val} and {max_val}."
                )));
            }
            Ok(Some(val))
        }
    }
}

pub(crate) fn parse_f64(body: &Value, key: &str) -> Option<f64> {
    match body.get(key) {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite() && *f >= 0.0 && *f <= 1e15),
        Some(Value::String(s)) => {
            let cleaned = clean_numeric_token(s)?;
            cleaned
                .parse::<f64>()
                .ok()
                .filter(|f| f.is_finite() && *f >= 0.0 && *f <= 1e15)
        }
        _ => None,
    }
}

pub(crate) fn format_yen(amount: u64) -> String {
    let s = amount.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub(crate) fn format_signed_yen(amount: i64) -> String {
    if amount < 0 {
        format!("-¥{}", format_yen(amount.unsigned_abs()))
    } else {
        format!("¥{}", format_yen(amount as u64))
    }
}

// -----------------------------------------------------------------------------
// Calculator 1: ISA Permanent Residency & HSP Points Calculator
// -----------------------------------------------------------------------------

pub fn calculate_pr_points(body: &Value) -> ApiResult<Value> {
    let track = parse_str(body, "track")
        .unwrap_or("technical")
        .to_ascii_lowercase();
    let track = match track.as_str() {
        "technical" | "hsp_tech" | "specialist" | "engineer" => "technical",
        "research" | "hsp_research" | "academic" => "research",
        "management" | "hsp_management" | "business" => "management",
        _ => {
            return Err(ApiError::bad_request(
                "Invalid track. Use 'technical', 'research', or 'management'.",
            ))
        }
    };

    let education = parse_str(body, "education")
        .unwrap_or("bachelors")
        .to_ascii_lowercase();
    let dual_degree_bonus = parse_bool(body, "dual_degree_bonus", false);
    reject_explicit_empty(body, "work_years", "Work experience (years)")?;
    reject_explicit_empty(body, "age", "Age")?;
    if body
        .get("annual_income_man")
        .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
    {
        reject_explicit_empty(body, "annual_income_jpy", "Annual gross income")?;
    }

    let work_years =
        parse_validated_opt_u32_range(body, "work_years", "Work experience (years)", 0, 60)?
            .unwrap_or(0);
    let age = parse_validated_opt_u32_range(body, "age", "Age", 18, 90)?.unwrap_or(32);

    let annual_income_jpy = match parse_validated_opt_u64_range(
        body,
        "annual_income_jpy",
        "Annual gross income",
        0,
        10_000_000_000,
    )? {
        Some(v) => v,
        None => parse_validated_opt_u64_range(
            body,
            "annual_income_man",
            "Annual gross income (man-yen)",
            0,
            1_000_000,
        )?
        .map(|m| m.saturating_mul(10_000))
        .unwrap_or(0),
    };

    let jlpt_level = parse_str(body, "jlpt_level")
        .unwrap_or("none")
        .to_ascii_uppercase();
    let graduated_japan_university = parse_bool(body, "graduated_japan_university", false);
    let top_world_university = parse_bool(body, "top_world_university", false);
    let national_licenses_count = parse_validated_opt_u32_range(
        body,
        "national_licenses_count",
        "Japanese national licenses",
        0,
        10,
    )?
    .unwrap_or_else(|| u32::from(parse_bool(body, "japanese_national_license", false)))
    .min(5);
    let research_achievements = parse_bool(body, "research_achievements", false);
    let innovation_or_sme_bonus = parse_bool(body, "innovation_or_sme_bonus", false);

    let years_in_japan_opt =
        parse_validated_opt_f64_range(body, "years_in_japan", "Years lived in Japan", 0.0, 80.0)?;
    let years_in_japan = years_in_japan_opt.unwrap_or(0.0);
    let years_on_work_visa = parse_validated_opt_f64_range(
        body,
        "years_on_work_visa",
        "Years on work visa",
        0.0,
        80.0,
    )?
    .unwrap_or(years_in_japan)
    .min(years_in_japan_opt.unwrap_or(80.0));
    let hsp_points_held_years = parse_validated_opt_f64_range(
        body,
        "hsp_points_held_years",
        "Years holding HSP points",
        0.0,
        80.0,
    )?
    .unwrap_or(0.0)
    .min(years_in_japan_opt.map_or(20.0, |y| y.min(20.0)));
    let current_visa_length_years = parse_validated_opt_u32_range(
        body,
        "current_visa_length_years",
        "Current visa duration (years)",
        1,
        10,
    )?
    .unwrap_or(3);
    let married_to_japanese_or_pr_years = parse_validated_opt_f64_range(
        body,
        "married_to_japanese_or_pr_years",
        "Years married to a Japanese national or PR",
        0.0,
        80.0,
    )?
    .unwrap_or(0.0);

    let mut breakdown: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    // 1. Academic background
    let (edu_pts, edu_label) = match (track, education.as_str()) {
        ("management", "doctorate" | "phd" | "masters" | "mba") => {
            (20u32, "Doctorate, Master's, or MBA/MOT")
        }
        (_, "doctorate" | "phd") => (30u32, "Doctorate (PhD)"),
        (_, "masters" | "mba") => (20u32, "Master's or professional degree"),
        (_, "bachelors" | "university") => (10u32, "Bachelor's degree or equivalent"),
        _ => (0u32, "No university degree"),
    };
    let dual_pts = if dual_degree_bonus && matches!(education.as_str(), "doctorate" | "phd" | "masters" | "mba") {
        5u32
    } else {
        0u32
    };
    breakdown.push(json!({
        "category": "Education",
        "label": if dual_pts > 0 { format!("{edu_label} (+ dual degree bonus)") } else { edu_label.to_string() },
        "points": edu_pts + dual_pts,
        "detail": if dual_pts > 0 {
            "Includes +5 bonus points for holding multiple degrees in different fields (or MBA/MOT in business management)."
        } else {
            "ISA official academic background points."
        }
    }));

    // 2. Professional career
    let career_pts = match track {
        "management" => {
            if work_years >= 10 { 25 }
            else if work_years >= 7 { 20 }
            else if work_years >= 5 { 15 }
            else if work_years >= 3 { 10 }
            else { 0 }
        }
        "research" => {
            if work_years >= 7 { 15 }
            else if work_years >= 5 { 10 }
            else if work_years >= 3 { 5 }
            else { 0 }
        }
        _ => {
            if work_years >= 10 { 20 }
            else if work_years >= 7 { 15 }
            else if work_years >= 5 { 10 }
            else if work_years >= 3 { 5 }
            else { 0 }
        }
    };
    breakdown.push(json!({
        "category": "Work experience",
        "label": format!("{work_years} years of relevant experience"),
        "points": career_pts,
        "detail": "Must be documented with employment certificates (在職証明書) covering relevant work."
    }));

    let pr = &crate::rules::calculator_rules_api()?.pr_points;

    // 3. Annual salary (official ISA age-indexed matrix for technical & research; flat for management)
    let mut below_hsp_salary_floor = false;
    let salary_pts = if track == "management" {
        if annual_income_jpy >= 30_000_000 { 40 }
        else if annual_income_jpy >= 25_000_000 { 35 }
        else if annual_income_jpy >= 20_000_000 { 30 }
        else if annual_income_jpy >= 15_000_000 { 20 }
        else if annual_income_jpy >= 10_000_000 { 10 }
        else { 0 }
    } else {
        if annual_income_jpy < pr.hsp_salary_floor_yen {
            below_hsp_salary_floor = true;
            0
        } else if annual_income_jpy >= 10_000_000 {
            40
        } else if annual_income_jpy >= 9_000_000 {
            35
        } else if annual_income_jpy >= 8_000_000 {
            30
        } else if annual_income_jpy >= 7_000_000 && age < 40 {
            25
        } else if annual_income_jpy >= 6_000_000 && age < 40 {
            20
        } else if annual_income_jpy >= 5_000_000 && age < 35 {
            15
        } else if annual_income_jpy >= 4_000_000 && age < 30 {
            10
        } else {
            0
        }
    };
    if below_hsp_salary_floor {
        warnings.push(
            "HSP technical and research tracks require a minimum expected annual salary of ¥3,000,000. Below ¥3M, HSP points cannot be used for fast-track PR."
                .to_string(),
        );
    }
    if track != "management" && age >= 40 && (4_000_000..8_000_000).contains(&annual_income_jpy) {
        warnings.push(
            "For applicants aged 40 or older on the technical/research track, ISA only awards salary points starting at ¥8,000,000/year."
                .to_string(),
        );
    }
    breakdown.push(json!({
        "category": "Annual salary",
        "label": format!("¥{} (age {age})", format_yen(annual_income_jpy)),
        "points": salary_pts,
        "detail": "Expected gross annual salary (base + contractual bonuses; excludes overtime, commuting, and housing allowances)."
    }));

    // 4. Age (technical & research tracks only)
    let age_pts = if track == "management" {
        0
    } else if age < 30 {
        15
    } else if age <= 34 {
        10
    } else if age <= 39 {
        5
    } else {
        0
    };
    if track != "management" {
        breakdown.push(json!({
            "category": "Age",
            "label": format!("Age {age}"),
            "points": age_pts,
            "detail": "Under 30 = 15 pts; 30–34 = 10 pts; 35–39 = 5 pts; 40+ = 0 pts."
        }));
    }

    // 5. Bonus points
    let jp_pts = match jlpt_level.as_str() {
        "N1" => pr.jlpt_n1_points,
        "N2" => pr.jlpt_n2_points,
        _ => 0,
    };
    if jp_pts > 0 {
        breakdown.push(json!({
            "category": "Japanese language",
            "label": format!("JLPT {jlpt_level}"),
            "points": jp_pts,
            "detail": "JLPT N1 (or BJT 480+) = 15 pts; JLPT N2 (or BJT 400+) = 10 pts."
        }));
    }

    let jp_uni_pts = if graduated_japan_university { pr.japan_uni_points } else { 0 };
    if jp_uni_pts > 0 {
        breakdown.push(json!({
            "category": "Japanese university",
            "label": "Graduated from a university or graduate school in Japan",
            "points": jp_uni_pts,
            "detail": "Degree earned at a recognized Japanese higher-education institution."
        }));
    }

    let top_uni_pts = if top_world_university { pr.top_world_uni_points } else { 0 };
    if top_uni_pts > 0 {
        breakdown.push(json!({
            "category": "Top-ranked university",
            "label": "Graduated from an ISA-listed top global or MEXT university",
            "points": top_uni_pts,
            "detail": "Ranked top 300 in at least two of QS, THE, or ARWU, or listed by MEXT Top Global."
        }));
    }

    let license_pts = national_licenses_count.min(pr.license_max_count) * pr.license_points_each;
    if license_pts > 0 {
        breakdown.push(json!({
            "category": "Japanese national licenses",
            "label": format!("{} recognized license(s)", national_licenses_count.min(pr.license_max_count)),
            "points": license_pts,
            "detail": "5 points per relevant Japanese national qualification (including recognized ITPEC/IPA exams), up to 10 points."
        }));
    }

    let research_pts = if research_achievements {
        if track == "research" {
            pr.research_points_research_track
        } else {
            pr.research_points_other_track
        }
    } else {
        0
    };
    if research_pts > 0 {
        breakdown.push(json!({
            "category": "Research / patents",
            "label": "Patents, published academic papers, or funded research",
            "points": research_pts,
            "detail": "Requires official patent filings or indexed publication records."
        }));
    }

    let innov_pts = if innovation_or_sme_bonus { pr.innovation_bonus_points } else { 0 };
    if innov_pts > 0 {
        breakdown.push(json!({
            "category": "Employer / innovation bonus",
            "label": "Eligible SME with R&D >3% or government-supported innovation firm",
            "points": innov_pts,
            "detail": "Requires employer documentation confirming eligibility under METI/ISA lists."
        }));
    }

    let total_points: u32 = edu_pts
        + dual_pts
        + career_pts
        + salary_pts
        + age_pts
        + jp_pts
        + jp_uni_pts
        + top_uni_pts
        + license_pts
        + research_pts
        + innov_pts;

    let hsp_qualified_80 = total_points >= pr.hsp_fast_track_1y_points && !below_hsp_salary_floor;
    let hsp_qualified_70 = total_points >= pr.hsp_fast_track_3y_points && !below_hsp_salary_floor;

    let has_long_visa = current_visa_length_years >= pr.min_visa_length_years;
    if !has_long_visa {
        warnings.push(
            "You currently hold a 1-year visa. ISA requires the maximum period of stay (currently a 3-year or 5-year visa) before you can submit a PR application."
                .to_string(),
        );
    }

    // Evaluate all PR pathways and pick the fastest
    let spouse_route_years_ok = married_to_japanese_or_pr_years >= pr.spouse_pr_marriage_years
        && years_in_japan >= pr.spouse_pr_years_in_japan;
    let standard_10y_ok = years_in_japan >= pr.standard_pr_years_in_japan
        && years_on_work_visa >= pr.standard_pr_work_visa_years;
    let hsp_1y_ok = hsp_qualified_80 && hsp_points_held_years >= pr.hsp_fast_track_1y_years;
    let hsp_3y_ok = hsp_qualified_70 && hsp_points_held_years >= pr.hsp_fast_track_3y_years;

    let (hsp_tier, pr_pathway, eligible_now, years_remaining, verdict_level, verdict_headline, verdict_summary) =
        if hsp_1y_ok && has_long_visa {
            (
                "fast_track_1y",
                "1-Year Fast-Track PR (80+ HSP points)",
                true,
                0.0,
                "low",
                "You appear eligible to apply for Permanent Residency now (80+ points, 1-year track).",
                format!("Your estimated score is {total_points} points (80+ required) and you have held 80+ points for at least 1 year with a {current_visa_length_years}-year visa. You do NOT need to switch to an HSP visa first — you can apply directly from a regular work visa by submitting proof of 80+ points both 1 year ago and today."),
            )
        } else if hsp_3y_ok && has_long_visa {
            (
                "fast_track_3y",
                "3-Year Fast-Track PR (70–79 HSP points)",
                true,
                0.0,
                "low",
                "You appear eligible to apply for Permanent Residency now (70+ points, 3-year track).",
                format!("Your estimated score is {total_points} points (70+ required) and you have maintained 70+ points for at least 3 years with a {current_visa_length_years}-year visa."),
            )
        } else if spouse_route_years_ok && has_long_visa {
            (
                if hsp_qualified_80 { "fast_track_1y" } else if hsp_qualified_70 { "fast_track_3y" } else { "below_hsp_threshold" },
                "Spouse of Japanese National / PR Route",
                true,
                0.0,
                "low",
                "You appear eligible to apply for Permanent Residency via the Spouse route.",
                format!("Being married to a Japanese national or PR holder for 3+ years with 1+ year in Japan qualifies you for PR with a {current_visa_length_years}-year visa, regardless of HSP points (your HSP score is {total_points})."),
            )
        } else if standard_10y_ok && has_long_visa {
            (
                if hsp_qualified_80 { "fast_track_1y" } else if hsp_qualified_70 { "fast_track_3y" } else { "below_hsp_threshold" },
                "Standard 10-Year Residency Route",
                true,
                0.0,
                "low",
                "You appear eligible to apply for Permanent Residency via the 10-year route.",
                format!("You meet the 10 years of continuous residency (with 5+ years on a work/resident status) and hold a {current_visa_length_years}-year visa."),
            )
        } else if hsp_qualified_80 {
            let rem = (pr.hsp_fast_track_1y_years - hsp_points_held_years).max(0.0);
            let headline = if !has_long_visa && rem == 0.0 {
                "You hit 80+ points, but need a 3- or 5-year visa before applying."
            } else {
                "You qualify for the 1-year PR fast track (80+ points) — keep maintaining your score."
            };
            (
                "fast_track_1y",
                "1-Year Fast-Track PR (80+ HSP points)",
                false,
                (rem * 10.0).round() / 10.0,
                "elevated",
                headline,
                format!("Your estimated score is {total_points} points. Once you have maintained 80+ points continuously for 1 year (about {:.1} year(s) left) and hold a 3- or 5-year visa, you can file directly for PR.", rem),
            )
        } else if hsp_qualified_70 {
            let rem = (pr.hsp_fast_track_3y_years - hsp_points_held_years).max(0.0);
            let pts_to_80 = pr.hsp_fast_track_1y_points.saturating_sub(total_points);
            (
                "fast_track_3y",
                "3-Year Fast-Track PR (70–79 HSP points)",
                false,
                (rem * 10.0).round() / 10.0,
                "elevated",
                "You qualify for the 3-year PR fast track (70+ points).",
                format!("Your estimated score is {total_points} points. You need {:.1} more year(s) at 70+ points — or just {pts_to_80} more point(s) (e.g., JLPT N2/N1, salary step, or license) to unlock the 1-year track.", rem),
            )
        } else {
            let rem_10y = (pr.standard_pr_years_in_japan - years_in_japan)
                .max(0.0)
                .max((pr.standard_pr_work_visa_years - years_on_work_visa).max(0.0));
            let pts_to_70 = pr.hsp_fast_track_3y_points.saturating_sub(total_points);
            (
                "below_hsp_threshold",
                "Standard 10-Year Residency Route (or build toward 70 points)",
                false,
                (rem_10y * 10.0).round() / 10.0,
                "elevated",
                "Not yet at 70 HSP points — check the quickest ways to close the gap.",
                format!("Your estimated HSP score is {total_points} points ({pts_to_70} points short of the 70-point 3-year fast track). On the standard 10-year route, you have roughly {:.1} year(s) remaining.", rem_10y),
            )
        };

    warnings.push(
        "On-time tax, pension, and health insurance payment check: ISA strictly rejects PR applications if even one resident tax, National Pension, or NHI payment was paid late in the past 2 years."
            .to_string(),
    );

    let mut next_steps = vec![
        "Verify every point category with documentary proof (diplomas, employer salary certificate, employment history letters, JLPT certificate).".to_string(),
        "Order your municipal tax certificates (課税証明書 & 納税証明書) and check your Nenkin Net record for zero late or unpaid months.".to_string(),
    ];
    if !has_long_visa {
        next_steps.push("When renewing your current visa, keep taxes/pension spotless or switch to HSP (which grants a 5-year visa automatically) to unlock PR eligibility.".to_string());
    }
    if (55..pr.hsp_fast_track_1y_points).contains(&total_points) {
        next_steps.push("Fastest point boosters: JLPT N2 (+10) or N1 (+15), a Japanese national IT/professional license (+5 each, max +10), or reaching the next ISA salary bracket.".to_string());
    }
    next_steps.push("Use our Permanent Residency Counter Packet when gathering documents for Shinagawa or Yokohama Immigration.".to_string());

    Ok(json!({
        "tool": "pr-points",
        "track": track,
        "total_points": total_points,
        "hsp_tier": hsp_tier,
        "pr_pathway": pr_pathway,
        "eligible_now": eligible_now,
        "years_remaining_estimate": years_remaining,
        "verdict_level": verdict_level,
        "verdict_headline": verdict_headline,
        "verdict_summary": verdict_summary,
        "stats": [
            { "label": "Estimated HSP score", "value": format!("{total_points} pts") },
            { "label": "Fastest pathway", "value": if hsp_qualified_80 { "1-year track (80+)" } else if hsp_qualified_70 { "3-year track (70+)" } else if spouse_route_years_ok { "Spouse route" } else { "10-year route" } },
            { "label": "Estimated wait", "value": if eligible_now { "Eligible now".to_string() } else { format!("{:.1} yrs", years_remaining) } }
        ],
        "breakdown": breakdown,
        "warnings": warnings,
        "next_steps": next_steps,
        "related_guides": [
            { "slug": "visas-permanent-residency-hsp-kanto", "title": "Visas, Permanent Residency (PR) & HSP Points in Kanto" },
            { "slug": "visa-renewal-change-status-switching-jobs-kanto", "title": "Renewing a Visa, Changing Status & Switching Jobs in Kanto" },
            { "slug": "naturalization-kika-vs-permanent-residency-kanto", "title": "Naturalization (Kika) vs. Permanent Residency in Kanto" }
        ],
        "related_packets": [
            { "slug": "permanent-residency-application", "title": "Submitting a Permanent Residency Application" },
            { "slug": "getting-tax-certificates", "title": "Getting Tax Certificates for Visas & Mortgages" }
        ],
        "official_sources": crate::rules::CalculatorRules::sources_to_json(&pr.official_sources)
    }))
}

// -----------------------------------------------------------------------------
// Calculator 2: 5-Year Tax Residency, Overseas Asset Report & Exit Tax Checker
// -----------------------------------------------------------------------------

pub fn check_tax_residency(body: &Value) -> ApiResult<Value> {
    let currently_living_in_japan = parse_bool(body, "currently_living_in_japan", true);
    let is_japanese_national = parse_bool(body, "is_japanese_national", false);
    if body
        .get("months_in_japan_last_10_years")
        .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
    {
        reject_explicit_empty(
            body,
            "years_in_japan_last_10_years",
            "Years in Japan in the last 10 years",
        )?;
    }
    let months_in_japan = match parse_validated_opt_u32_range(
        body,
        "months_in_japan_last_10_years",
        "Months in Japan in the last 10 years",
        0,
        120,
    )? {
        Some(m) => m,
        None => parse_validated_opt_f64_range(
            body,
            "years_in_japan_last_10_years",
            "Years in Japan in the last 10 years",
            0.0,
            10.0,
        )?
        .map(|y| (y * 12.0).round() as u32)
        .unwrap_or(0),
    };

    let has_foreign_source_income = parse_bool(body, "has_foreign_source_income", false);
    let remits_to_japan = parse_bool(body, "remits_to_japan", false);

    let overseas_assets_jpy =
        match parse_validated_opt_u64(body, "overseas_assets_jpy", "Total overseas assets")? {
            Some(v) => v,
            None => parse_validated_opt_u64(
                body,
                "overseas_assets_man",
                "Total overseas assets (man-yen)",
            )?
            .map(|m| m.saturating_mul(10_000))
            .unwrap_or(0),
        };
    let exit_tax_securities_jpy = match parse_validated_opt_u64(
        body,
        "exit_tax_securities_jpy",
        "Exit Tax securities",
    )? {
        Some(v) => v,
        None => parse_validated_opt_u64(
            body,
            "exit_tax_securities_man",
            "Exit Tax securities (man-yen)",
        )?
        .map(|m| m.saturating_mul(10_000))
        .unwrap_or(0),
    };
    let total_worldwide_assets_jpy = match parse_validated_opt_u64(
        body,
        "total_worldwide_assets_jpy",
        "Total worldwide assets",
    )? {
        Some(v) => v,
        None => parse_validated_opt_u64(
            body,
            "total_worldwide_assets_man",
            "Total worldwide assets (man-yen)",
        )?
        .map(|m| m.saturating_mul(10_000))
        .unwrap_or(0),
    }
    .max(overseas_assets_jpy)
    .max(exit_tax_securities_jpy);
    let annual_income_jpy =
        match parse_validated_opt_u64(body, "annual_income_jpy", "Annual gross income")? {
            Some(v) => v,
            None => parse_validated_opt_u64(
                body,
                "annual_income_man",
                "Annual gross income (man-yen)",
            )?
            .map(|m| m.saturating_mul(10_000))
            .unwrap_or(0),
        };

    let visa_table_raw = parse_str(body, "visa_table")
        .unwrap_or("table_1")
        .to_ascii_lowercase();
    let visa_table = match visa_table_raw.as_str() {
        "table_2" | "table2" | "pr" | "spouse" | "long_term_resident" => "table_2",
        _ => "table_1",
    };

    let years_on_table2 = parse_validated_opt_f64_range(
        body,
        "years_on_table2_visa_last_10_years",
        "Years on a Table 2 visa in the last 10 years",
        0.0,
        10.0,
    )?
    .unwrap_or_else(|| {
        if visa_table == "table_2" || is_japanese_national {
            (months_in_japan as f64) / 12.0
        } else {
            0.0
        }
    })
    .min(10.0);

    let tr = &crate::rules::calculator_rules_api()?.tax_residency;

    // 1. Tax residency classification (NTA Income Tax Act Art. 2)
    let (residency_status, residency_label, months_until_permanent, worldwide_income_scope) =
        if !currently_living_in_japan {
            (
                "non_resident",
                "Non-Resident for Tax Purposes (非居住者)",
                None,
                "Taxed only on Japan-source income (e.g., Japanese real estate rental or work physically performed in Japan).",
            )
        } else if is_japanese_national || months_in_japan > tr.npr_max_months_in_10y {
            (
                "permanent_tax_resident",
                "Permanent Tax Resident (永住者 — tax sense)",
                Some(0u32),
                "Taxed on worldwide income regardless of whether money is remitted to Japan. Note: this is purely a tax status under the 5-year rule and is completely separate from immigration Permanent Residency (PR).",
            )
        } else {
            let rem = (tr.npr_max_months_in_10y + 1).saturating_sub(months_in_japan);
            (
                "non_permanent_resident",
                "Non-Permanent Tax Resident (非永住者)",
                Some(rem),
                "Taxed on Japan-source income (including all work performed while physically in Japan, even if paid into a foreign bank account) plus foreign-source income only to the extent it is paid in Japan or remitted to Japan in the same calendar year.",
            )
        };

    // 2. Overseas Asset Report (国外財産調書): Permanent Tax Resident + > ¥50,000,000 on Dec 31
    let oar_threshold: u64 = tr.overseas_asset_report_threshold_yen;
    let oar_required = residency_status == "permanent_tax_resident" && overseas_assets_jpy > oar_threshold;
    let oar_detail = if residency_status == "non_permanent_resident" {
        if overseas_assets_jpy > oar_threshold {
            format!(
                "Exempt while you remain a Non-Permanent Tax Resident (≤ 5 years in Japan). Once you cross 5 years (in about {} month(s)), holding over ¥50,000,000 overseas as of Dec 31 will require filing the Overseas Asset Report by June 30.",
                months_until_permanent.unwrap_or(0)
            )
        } else {
            "Not required: Non-Permanent Tax Residents are exempt, and your overseas assets are ¥50,000,000 or less.".to_string()
        }
    } else if residency_status == "non_resident" {
        if overseas_assets_jpy > oar_threshold {
            format!(
                "Not required while you are a Non-Resident (not domiciled in Japan on Dec 31), even with ¥{} in overseas assets. Filing applies once you are a Permanent Tax Resident (> 5 years in Japan within 10 years).",
                format_yen(overseas_assets_jpy)
            )
        } else {
            "Not required: Non-Residents are out of scope, and your overseas assets are ¥50,000,000 or less.".to_string()
        }
    } else if oar_required {
        format!(
            "REQUIRED: As a Permanent Tax Resident holding ¥{} (> ¥50,000,000) in overseas assets on December 31, you must file the Statement of Overseas Assets (国外財産調書) with your tax office by June 30 of the following year.",
            format_yen(overseas_assets_jpy)
        )
    } else {
        "Not required: Overseas assets do not exceed ¥50,000,000 as of December 31.".to_string()
    };

    // 3. Statement of Assets & Liabilities (財産債務調書)
    let alr_required = currently_living_in_japan
        && (total_worldwide_assets_jpy >= tr.assets_liabilities_assets_only_threshold_yen
            || (annual_income_jpy > tr.assets_liabilities_income_threshold_yen
                && (total_worldwide_assets_jpy >= tr.assets_liabilities_paired_assets_threshold_yen
                    || exit_tax_securities_jpy >= tr.exit_tax_securities_threshold_yen)));
    let alr_detail = if alr_required {
        "REQUIRED: You meet the NTA Statement of Assets and Liabilities (財産債務調書) threshold (≥ ¥1B assets, OR > ¥20M income with ≥ ¥300M assets / ≥ ¥100M exit-tax securities). Deadline: June 30.".to_string()
    } else {
        "Not required based on the income and asset figures entered.".to_string()
    };

    // 4. Exit Tax (国外転出時課税): ≥ ¥100M covered securities + > 5 years on Table 2 visa (or Japanese national) in last 10 years
    let exit_tax_threshold: u64 = tr.exit_tax_securities_threshold_yen;
    let exit_tax_at_risk = currently_living_in_japan
        && exit_tax_securities_jpy >= exit_tax_threshold
        && years_on_table2 > tr.exit_tax_table2_years_threshold;
    let exit_tax_approaching = currently_living_in_japan
        && exit_tax_securities_jpy >= exit_tax_threshold
        && (visa_table == "table_2" || is_japanese_national)
        && years_on_table2 <= tr.exit_tax_table2_years_threshold;

    let exit_tax_detail = if exit_tax_at_risk {
        format!(
            "AT RISK IF LEAVING JAPAN: You hold ¥{} (≥ ¥100,000,000) in covered securities AND have spent {:.1} years (> 5 years) in Japan on a Table 2 visa (PR / Spouse / Long-Term Resident). Moving out of Japan triggers deemed capital-gains tax (~15.315% national) on unrealized gains unless you appoint a tax agent and apply for a 5–10 year deferral.",
            format_yen(exit_tax_securities_jpy),
            years_on_table2
        )
    } else if exit_tax_approaching {
        format!(
            "WATCH THE 5-YEAR TABLE-2 CLOCK: You hold ¥{} in covered securities on a Table 2 visa ({:.1} years so far). Exit Tax will apply once you exceed 5.0 years on a Table 2 visa within the prior 10 years.",
            format_yen(exit_tax_securities_jpy),
            years_on_table2
        )
    } else if !currently_living_in_japan {
        if exit_tax_securities_jpy >= exit_tax_threshold {
            format!(
                "NOT APPLICABLE WHILE NON-RESIDENT: You indicated you are not currently living in Japan, even though you entered ¥{} (≥ ¥100,000,000) in securities. Exit Tax is assessed at the moment a covered resident departs Japan after > 5 years on a Table 2 visa (or as a Japanese national) within the prior 10 years.",
                format_yen(exit_tax_securities_jpy)
            )
        } else {
            "Not applicable while living outside Japan, and your covered securities are under the ¥100,000,000 threshold.".to_string()
        }
    } else if exit_tax_securities_jpy >= exit_tax_threshold && visa_table == "table_1" && !is_japanese_national {
        "EXEMPT ON TABLE 1 VISA: Even with ≥ ¥100,000,000 in securities, years lived on Table 1 visas (Work, HSP, Student, Dependent) do NOT count toward the 5-year Exit Tax clock. However, switching to PR or a Spouse visa starts the 5-year Table 2 clock.".to_string()
    } else {
        "Not triggered: Covered financial securities are under the ¥100,000,000 Exit Tax threshold (cash and real estate do not count toward this threshold).".to_string()
    };

    let mut warnings: Vec<String> = Vec::new();
    if residency_status == "non_permanent_resident" && has_foreign_source_income && remits_to_japan {
        warnings.push(
            "Remittance trap: As a Non-Permanent Tax Resident with foreign-source income, ANY transfer into Japan in the same calendar year — including spending on a foreign credit card paid from an overseas bank account or ATM withdrawals — can make that foreign-source income taxable in Japan up to the remitted amount."
                .to_string(),
        );
    }
    if residency_status == "non_permanent_resident" && months_in_japan >= 48 {
        warnings.push(
            format!(
                "Approaching 5-year switch: You are about {} month(s) away from becoming a Permanent Tax Resident, when worldwide income and the ¥50M Overseas Asset Report kick in.",
                months_until_permanent.unwrap_or(0)
            ),
        );
    }
    if oar_required {
        warnings.push(
            "Failure to file the Overseas Asset Report carries an extra 5% penalty surcharge on underreported foreign income (while timely filing reduces penalties by 5%)."
                .to_string(),
        );
    }
    if exit_tax_at_risk {
        warnings.push(
            "Before departing Japan, appoint a Tax Representative (納税管理人) and review NTA Exit Tax deferral rules with a bilingual zeirishi (licensed tax accountant)."
                .to_string(),
        );
    }

    let (risk_level, verdict_headline, verdict_summary) = if exit_tax_at_risk || oar_required || alr_required {
        (
            "high",
            "Special NTA asset reporting or Exit Tax rules apply to your profile.",
            format!("You are classified as a {residency_label}. Review the mandatory filing deadlines (June 30 for asset reports) and Exit Tax planning steps below."),
        )
    } else if residency_status == "permanent_tax_resident"
        || (residency_status == "non_permanent_resident" && has_foreign_source_income && remits_to_japan)
        || exit_tax_approaching
    {
        (
            "elevated",
            if residency_status == "permanent_tax_resident" {
                "You are a Permanent Tax Resident — worldwide income is reportable in Japan."
            } else {
                "You are a Non-Permanent Tax Resident — watch remittance and clock rules."
            },
            worldwide_income_scope.to_string(),
        )
    } else {
        (
            "low",
            "Standard tax residency rules apply with no special overseas asset filings triggered.",
            worldwide_income_scope.to_string(),
        )
    };

    let breakdown = vec![
        json!({
            "label": "Tax residency classification",
            "status": if residency_status == "permanent_tax_resident" { "warning" } else { "ok" },
            "detail": format!("{residency_label} ({months_in_japan} months in Japan over the last 10 years).")
        }),
        json!({
            "label": "Overseas Asset Report (> ¥50M)",
            "status": if oar_required { "critical" } else { "ok" },
            "detail": oar_detail
        }),
        json!({
            "label": "Statement of Assets & Liabilities",
            "status": if alr_required { "critical" } else { "ok" },
            "detail": alr_detail
        }),
        json!({
            "label": "Japan Exit Tax (≥ ¥100M securities + >5y Table 2 visa)",
            "status": if exit_tax_at_risk { "critical" } else if exit_tax_approaching { "warning" } else { "ok" },
            "detail": exit_tax_detail
        }),
    ];

    let mut next_steps = vec![
        "Keep a simple log of your exact entry/exit dates in Japan over the last 10 years so you know the exact day you cross 5 years (60 months).".to_string(),
    ];
    if oar_required || alr_required {
        next_steps.push("Record December 31 market values (converted at NTA TTM exchange rates) for every overseas bank, brokerage, pension, and property account, and file by June 30.".to_string());
    }
    if has_foreign_source_income {
        next_steps.push("Keep annual statements of foreign dividends, capital gains, rental income, and foreign taxes paid so you can claim the Foreign Tax Credit (外国税額控除) on your Kakutei Shinkoku.".to_string());
    }
    if exit_tax_at_risk || exit_tax_approaching {
        next_steps.push("Before switching to PR/Spouse visa or departing Japan with ≥ ¥100M in securities, consult a bilingual Japanese tax accountant (税理士) about Exit Tax deferral.".to_string());
    }

    Ok(json!({
        "tool": "tax-residency",
        "residency_status": residency_status,
        "residency_label": residency_label,
        "months_in_japan_last_10_years": months_in_japan,
        "months_until_permanent_tax_resident": months_until_permanent,
        "worldwide_income_scope": worldwide_income_scope,
        "verdict_level": risk_level,
        "verdict_headline": verdict_headline,
        "verdict_summary": verdict_summary,
        "overseas_asset_report": {
            "required": oar_required,
            "threshold_jpy": oar_threshold,
            "deadline": "June 30 of the following year",
            "detail": oar_detail
        },
        "assets_and_liabilities_report": {
            "required": alr_required,
            "deadline": "June 30 of the following year",
            "detail": alr_detail
        },
        "exit_tax": {
            "at_risk": exit_tax_at_risk,
            "approaching": exit_tax_approaching,
            "threshold_jpy": exit_tax_threshold,
            "detail": exit_tax_detail
        },
        "stats": [
            { "label": "Tax status", "value": match residency_status { "non_permanent_resident" => "Non-Permanent (NPR)", "permanent_tax_resident" => "Permanent Tax Resident", _ => "Non-Resident" } },
            { "label": "Overseas Asset Report", "value": if oar_required { "Required (June 30)" } else { "Not required" } },
            { "label": "Exit Tax risk", "value": if exit_tax_at_risk { "At risk on exit" } else if exit_tax_approaching { "Watch 5-yr clock" } else { "Not triggered" } }
        ],
        "breakdown": breakdown,
        "warnings": warnings,
        "next_steps": next_steps,
        "related_guides": [
            { "slug": "taxes-kakutei-shinkoku-banking-kanto", "title": "Income Tax (Kakutei Shinkoku), Resident Tax, Asset Reporting & Banking in Kanto" },
            { "slug": "consumer-rights-cooling-off-leaving-japan-kanto", "title": "Consumer Rights (Cooling-Off / 188), Legal Aid & Leaving Japan Permanently" }
        ],
        "related_packets": [
            { "slug": "filing-kakutei-shinkoku", "title": "Filing Your Annual Tax Return at the Tax Office" },
            { "slug": "moving-out-leaving-japan", "title": "Filing Moving-Out / Overseas Departure Notice" }
        ],
        "official_sources": crate::rules::CalculatorRules::sources_to_json(&tr.official_sources)
    }))
}

// -----------------------------------------------------------------------------
// Calculator 3: MLIT Rental Move-Out & 6-Year Wallpaper Depreciation Estimator
// -----------------------------------------------------------------------------

pub fn estimate_moveout_cost(body: &Value) -> ApiResult<Value> {
    if body
        .get("months_lived")
        .is_none_or(|v| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()))
    {
        reject_explicit_empty(body, "years_lived", "Years lived in apartment")?;
    }
    let months_lived = match parse_validated_opt_u32_range(
        body,
        "months_lived",
        "Months lived in apartment",
        0,
        960,
    )? {
        Some(m) => m,
        None => parse_validated_opt_f64_range(
            body,
            "years_lived",
            "Years lived in apartment",
            0.0,
            80.0,
        )?
        .map(|y| (y * 12.0).round() as u32)
        .unwrap_or(24),
    }
    .min(600);

    let deposit_paid_jpy =
        parse_validated_opt_u64(body, "deposit_paid_jpy", "Security deposit")?.unwrap_or(0);
    let claimed_wallpaper_jpy =
        parse_validated_opt_u64(body, "claimed_wallpaper_jpy", "Wallpaper charge")?.unwrap_or(0);
    let wallpaper_cause = parse_str(body, "wallpaper_damage_cause")
        .unwrap_or("normal_wear")
        .to_ascii_lowercase();

    let claimed_flooring_jpy =
        parse_validated_opt_u64(body, "claimed_flooring_jpy", "Flooring repair charge")?
            .unwrap_or(0);
    let flooring_cause = parse_str(body, "flooring_damage_cause")
        .unwrap_or("normal_wear")
        .to_ascii_lowercase();

    let claimed_cleaning_jpy =
        parse_validated_opt_u64(body, "claimed_cleaning_jpy", "Cleaning fee")?.unwrap_or(0);
    let cleaning_clause_in_lease = parse_bool(body, "cleaning_clause_in_lease", false);

    let claimed_key_change_jpy =
        parse_validated_opt_u64(body, "claimed_key_change_jpy", "Key exchange fee")?.unwrap_or(0);
    let keys_lost = parse_bool(body, "keys_lost", false);

    let claimed_tatami_jpy =
        parse_validated_opt_u64(body, "claimed_tatami_jpy", "Tatami charge")?.unwrap_or(0);
    let tatami_cause = parse_str(body, "tatami_damage_cause")
        .unwrap_or("normal_wear")
        .to_ascii_lowercase();

    let claimed_other_jpy =
        parse_validated_opt_u64(body, "claimed_other_jpy", "Other charges")?.unwrap_or(0);

    let mo = &crate::rules::calculator_rules_api()?.moveout_cost;
    let dep_months = mo.wallpaper_depreciation_months;
    let residual_yen = mo.wallpaper_residual_yen;

    // Official MLIT 6-year (72-month) straight-line depreciation for wallpaper / cushion floor
    let wallpaper_remaining_ratio = if months_lived >= dep_months {
        0.0
    } else {
        (f64::from(dep_months) - months_lived as f64) / f64::from(dep_months)
    };
    let wallpaper_remaining_pct = (wallpaper_remaining_ratio * 1000.0).round() / 10.0;

    let mut line_items: Vec<Value> = Vec::new();
    let mut fair_total: u64 = 0;

    // 1. Wallpaper / Cloth (クロス)
    if claimed_wallpaper_jpy > 0 {
        let (fair, rule) = if wallpaper_cause == "tenant_fault" {
            let depreciated = if months_lived >= dep_months {
                residual_yen
            } else {
                ((claimed_wallpaper_jpy as f64) * wallpaper_remaining_ratio).round() as u64
            };
            (
                depreciated.min(claimed_wallpaper_jpy),
                format!(
                    "Even for tenant-caused damage (e.g., smoking or pet scratches), MLIT guidelines depreciate wallpaper straight-line over 6 years (72 months) down to ¥1. After {months_lived} months, remaining value is {wallpaper_remaining_pct:.1}% — and only the damaged m²/wall panel should be charged, not the entire apartment."
                ),
            )
        } else {
            (
                0u64,
                "Under Civil Code Art. 621 and MLIT Guidelines, sunlight fading, TV/fridge wall marks, and standard thumbtack pinholes are normal wear and tear (通常損耗) paid 100% by the landlord."
                    .to_string(),
            )
        };
        fair_total = fair_total.saturating_add(fair);
        line_items.push(json!({
            "item": "Wallpaper / wall cloth (クロス)",
            "claimed_jpy": claimed_wallpaper_jpy,
            "estimated_fair_jpy": fair,
            "potential_overcharge_jpy": claimed_wallpaper_jpy.saturating_sub(fair),
            "rule_explanation": rule,
        }));
    }

    // 2. Flooring (フローリング)
    if claimed_flooring_jpy > 0 {
        let (fair, rule) = if flooring_cause == "tenant_fault" {
            // MLIT guideline: tenant pays only for repairing damaged boards/m², not whole-room replacement.
            // Because we do not collect the damaged m² vs room size here, keep 100% of the billed charge
            // as a worst-case ceiling unless the landlord supplies an itemized per-m² repair breakdown.
            let est = claimed_flooring_jpy;
            (
                est,
                format!(
                    "For deep scratches or water damage caused by tenant negligence, MLIT states the tenant owes only repair of the damaged m²/boards — we hold the billed ¥{} as a worst-case ceiling until you obtain an itemized m² repair invoice proving they are not billing for whole-room replacement.",
                    format_yen(claimed_flooring_jpy)
                ),
            )
        } else {
            (
                0u64,
                "Sunlight discoloration and furniture dents on flooring are normal wear and tear (通常損耗) covered by the landlord."
                    .to_string(),
            )
        };
        fair_total = fair_total.saturating_add(fair);
        line_items.push(json!({
            "item": "Flooring (フローリング)",
            "claimed_jpy": claimed_flooring_jpy,
            "estimated_fair_jpy": fair,
            "potential_overcharge_jpy": claimed_flooring_jpy.saturating_sub(fair),
            "rule_explanation": rule,
        }));
    }

    // 3. House Cleaning (ハウスクリーニング)
    if claimed_cleaning_jpy > 0 {
        let (fair, rule) = if cleaning_clause_in_lease {
            (
                claimed_cleaning_jpy,
                "If your signed lease includes a clear special clause (特約) stating a specific yen amount for professional cleaning, that agreed amount is generally enforceable. Check that the invoice matches your contract exactly."
                    .to_string(),
            )
        } else {
            (
                0u64,
                "Without an explicit cleaning special clause (特約) in your lease, standard move-out cleaning for the next tenant is a landlord expense under MLIT guidelines (provided you left the unit reasonably clean)."
                    .to_string(),
            )
        };
        fair_total = fair_total.saturating_add(fair);
        line_items.push(json!({
            "item": "Professional cleaning (ハウスクリーニング)",
            "claimed_jpy": claimed_cleaning_jpy,
            "estimated_fair_jpy": fair,
            "potential_overcharge_jpy": claimed_cleaning_jpy.saturating_sub(fair),
            "rule_explanation": rule,
        }));
    }

    // 4. Key / Lock Change (鍵交換)
    if claimed_key_change_jpy > 0 {
        let (fair, rule) = if keys_lost {
            (
                claimed_key_change_jpy,
                "If you lost a key or damaged the lock, replacing it is a valid tenant cost (ask for the locksmith receipt)."
                    .to_string(),
            )
        } else {
            (
                0u64,
                "Under MLIT guidelines, changing locks for the next tenant's security is a landlord cost unless you lost a key or signed an explicit special clause."
                    .to_string(),
            )
        };
        fair_total = fair_total.saturating_add(fair);
        line_items.push(json!({
            "item": "Key / lock replacement (鍵交換)",
            "claimed_jpy": claimed_key_change_jpy,
            "estimated_fair_jpy": fair,
            "potential_overcharge_jpy": claimed_key_change_jpy.saturating_sub(fair),
            "rule_explanation": rule,
        }));
    }

    // 5. Tatami (畳)
    if claimed_tatami_jpy > 0 {
        let (fair, rule) = if tatami_cause == "tenant_fault" {
            let depreciated = if months_lived >= dep_months {
                residual_yen
            } else {
                ((claimed_tatami_jpy as f64) * wallpaper_remaining_ratio).round() as u64
            };
            (
                depreciated.min(claimed_tatami_jpy),
                format!(
                    "Tatami base (畳床) depreciates over 6 years ({wallpaper_remaining_pct:.1}% remaining after {months_lived} months). Only the damaged mat(s) should be charged."
                ),
            )
        } else {
            (
                0u64,
                "Sun-faded tatami and routine resurfacing (表替え) for the next tenant are landlord costs under MLIT guidelines."
                    .to_string(),
            )
        };
        fair_total = fair_total.saturating_add(fair);
        line_items.push(json!({
            "item": "Tatami mats (畳)",
            "claimed_jpy": claimed_tatami_jpy,
            "estimated_fair_jpy": fair,
            "potential_overcharge_jpy": claimed_tatami_jpy.saturating_sub(fair),
            "rule_explanation": rule,
        }));
    }

    // 6. Other / Unitemized
    let itemized_sum = claimed_wallpaper_jpy
        .saturating_add(claimed_flooring_jpy)
        .saturating_add(claimed_cleaning_jpy)
        .saturating_add(claimed_key_change_jpy)
        .saturating_add(claimed_tatami_jpy)
        .saturating_add(claimed_other_jpy);

    let claimed_total_jpy =
        parse_validated_opt_u64(body, "claimed_total_jpy", "Total claimed bill")?
            .map(|t| t.max(itemized_sum))
            .unwrap_or(itemized_sum);

    let unitemized_extra = claimed_total_jpy
        .saturating_sub(itemized_sum)
        .saturating_add(claimed_other_jpy);
    if unitemized_extra > 0 {
        fair_total = fair_total.saturating_add(unitemized_extra);
        line_items.push(json!({
            "item": "Other / unitemized charges",
            "claimed_jpy": unitemized_extra,
            "estimated_fair_jpy": unitemized_extra,
            "potential_overcharge_jpy": 0u64,
            "rule_explanation": "Ask for a line-by-line invoice with photos and contractor receipts for any 'miscellaneous' or 'lump-sum (一式)' charges."
        }));
    }

    let potential_overcharge_jpy = claimed_total_jpy.saturating_sub(fair_total);
    let estimated_deposit_refund_jpy = ((deposit_paid_jpy as i128) - (fair_total as i128))
        .clamp(i64::MIN as i128, i64::MAX as i128) as i64;

    let (verdict_level, verdict_headline, verdict_summary) = if potential_overcharge_jpy >= 50_000 {
        (
            "critical",
            format!("Likely overcharged by about ¥{} — do not sign or pay yet.", format_yen(potential_overcharge_jpy)),
            format!("Based on {months_lived} months of tenancy (wallpaper remaining value: {wallpaper_remaining_pct:.1}%), your estimated fair share is around ¥{} out of the ¥{} claimed.", format_yen(fair_total), format_yen(claimed_total_jpy)),
        )
    } else if potential_overcharge_jpy > 0 {
        (
            "high",
            format!("Possible overcharge of about ¥{} — ask for an MLIT-compliant breakdown.", format_yen(potential_overcharge_jpy)),
            "Some items appear to shift normal wear-and-tear or undepreciated wallpaper costs onto you. Send the Japanese request below before agreeing to deductions.".to_string(),
        )
    } else if claimed_total_jpy == 0 {
        (
            "low",
            format!("After {months_lived} months, your wallpaper's remaining depreciated value is {wallpaper_remaining_pct:.1}%."),
            "Enter the amounts from your landlord's move-out estimate above to check for potential MLIT guideline overcharges.".to_string(),
        )
    } else {
        (
            "elevated",
            "No obvious MLIT wear-and-tear violation found — still request itemized receipts."
                .to_string(),
            "Even when a cleaning clause or tenant damage applies, you have the right to see itemized unit prices, before/after photos, and contractor receipts before settling."
                .to_string(),
        )
    };

    let japanese_notice_template = json!({
        "id": "genjo-kaifuku-request",
        "title": "Request for MLIT-compliant itemized move-out bill",
        "japanese_title": "原状回復費用の明細および減価償却計算のご提示依頼",
        "english_summary": "Polite written request asking the management company to exclude normal wear and tear and apply MLIT's 6-year wallpaper depreciation schedule.",
        "japanese_body": format!(
            "件名：退去精算（原状回復費用）の明細確認のお願い\n\n\
            〇〇不動産管理株式会社 ご担当者様\n\n\
            お世話になっております。［物件名・部屋番号］を退去いたしました［氏名］です。\n\
            先ほど受領いたしました退去精算書（ご請求額：{}円）の内容につきまして、\
            民法第621条および国土交通省「原状回復をめぐるトラブルとガイドライン」に基づき、\
            以下の点を確認させていただきたくご連絡いたしました。\n\n\
            1. 経年劣化・通常損耗に該当する項目（日焼け・家具設置跡・画鋲跡・通常清掃・鍵交換等）が請求に含まれていないかのご確認\n\
            2. クロス・畳等の張替費用について、居住期間（約{}ヶ月・残存価値割合{:.1}%）に応じた6年定額法による減価償却計算の内訳および損傷箇所の写真\n\
            3. 「一式」表記ではなく、㎡単価・数量・特約条項の該当箇所を明記した再見積書のご提示\n\n\
            上記をご確認・ご提示いただいた上で、適正な金額にて精算を進めたいと存じます。\
            お手数をおかけいたしますが、ご返信のほどよろしくお願い申し上げます。\n\n\
            ［氏名］\n［連絡先］",
            format_yen(claimed_total_jpy),
            months_lived,
            wallpaper_remaining_pct
        )
    });

    let next_steps = vec![
        "Do NOT sign a move-out settlement sheet (退去立会確認書) on the spot if you disagree with the charges — you can sign only that the walkthrough occurred, or take the quote home to review.".to_string(),
        "Send the Japanese itemized-breakdown request above by email or registered mail so there is a written record.".to_string(),
        "If the management company refuses to follow MLIT guidelines, call the Consumer Hotline on 188 or the Tokyo/prefectural housing consultation desk.".to_string(),
        format!(
            "For unresolved deposit disputes up to ¥{}, Japan's Summary Court Small Claims procedure (少額訴訟) resolves cases in a single day for a low filing fee.",
            format_yen(mo.small_claims_limit_yen)
        ),
    ];

    Ok(json!({
        "tool": "moveout-cost",
        "months_lived": months_lived,
        "wallpaper_remaining_pct": wallpaper_remaining_pct,
        "deposit_paid_jpy": deposit_paid_jpy,
        "claimed_total_jpy": claimed_total_jpy,
        "estimated_fair_tenant_share_jpy": fair_total,
        "potential_overcharge_jpy": potential_overcharge_jpy,
        "estimated_deposit_refund_jpy": estimated_deposit_refund_jpy,
        "verdict_level": verdict_level,
        "verdict_headline": verdict_headline,
        "verdict_summary": verdict_summary,
        "stats": [
            { "label": "Wallpaper value left", "value": format!("{wallpaper_remaining_pct:.1}%") },
            { "label": "Potential overcharge", "value": format!("¥{}", format_yen(potential_overcharge_jpy)) },
            { "label": "Est. deposit refund", "value": format_signed_yen(estimated_deposit_refund_jpy) }
        ],
        "line_items": line_items,
        "japanese_notice_template": japanese_notice_template,
        "next_steps": next_steps,
        "related_guides": [
            { "slug": "rental-contracts-tenant-rights-disputes-kanto", "title": "Rental Contracts, Tenant Rights & Move-Out Disputes in Kanto" },
            { "slug": "scam-detection-contractor-contract-traps-kanto", "title": "Am I Being Scammed? Contractor Traps, Subsidy Clawbacks, Cooling-Off & Red Flags in Kanto" }
        ],
        "official_sources": crate::rules::CalculatorRules::sources_to_json(&mo.official_sources)
    }))
}

// -----------------------------------------------------------------------------
// Calculator 4: Verified Foreigner-Friendly Loan Finder & Amortization Checker
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct VerifiedLoansDataset {
    verified_at: String,
    disclaimer: String,
    statutory_rules: StatutoryRules,
    loan_categories: Vec<LoanCategoryInfo>,
    lenders: Vec<VerifiedLender>,
}

#[derive(Debug, Clone, Deserialize)]
struct StatutoryRules {
    interest_rate_restriction_act: InterestRateCapRule,
    money_lending_total_cap: MoneyLendingCapRule,
}

#[derive(Debug, Clone, Deserialize)]
struct InterestRateCapRule {
    under_100k_jpy_max_apr_pct: f64,
    from_100k_to_999k_jpy_max_apr_pct: f64,
    from_1m_jpy_max_apr_pct: f64,
    summary: String,
    source_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct MoneyLendingCapRule {
    summary: String,
    #[allow(dead_code)]
    source_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct OfficialGovLink {
    url: String,
    title: String,
    authority_type: String,
    #[allow(dead_code)]
    language: String,
}

#[derive(Debug, Clone, Deserialize)]
struct LoanCategoryInfo {
    purpose: String,
    label: String,
    japanese_name: String,
    illustrative_benchmark_apr_pct: f64,
    illustrative_comparison_apr_pct: f64,
    typical_apr_range_note: String,
    collateral_and_title: String,
    key_traps: Vec<String>,
    official_gov_urls: Vec<OfficialGovLink>,
}

#[derive(Debug, Clone, Deserialize)]
struct VerifiedLender {
    id: String,
    lender_name: String,
    product_name: String,
    purposes: Vec<String>,
    source_url: String,
    verified_at: String,
    pr_required: bool,
    eligible_visas: Vec<String>,
    non_pr_pathway: String,
    max_ltv_note: String,
    english_support: String,
    english_support_note: String,
    min_income_note: String,
    typical_apr_range_note: String,
    collateral_and_title: String,
    key_traps: Vec<String>,
}

fn try_loans_dataset() -> ApiResult<&'static VerifiedLoansDataset> {
    static DATA: OnceLock<Result<VerifiedLoansDataset, String>> = OnceLock::new();
    let res = DATA.get_or_init(|| {
        let raw = crate::content::read_content_file("data_sources/loans_verified.json")
            .map_err(|e| format!("Failed to load data_sources/loans_verified.json: {e}"))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid data_sources/loans_verified.json: {e}"))
    });
    res.as_ref().map_err(|e| ApiError::internal(e.clone()))
}

/// Level-payment amortization returning `(monthly_payment_jpy, total_interest_jpy)`.
fn compute_amortization(principal_jpy: u64, apr_pct: f64, term_years: u32) -> (u64, u64) {
    let months = (term_years.max(1) as f64) * 12.0;
    let p = principal_jpy as f64;
    let r = if apr_pct.is_finite() {
        (apr_pct.max(0.0) / 100.0) / 12.0
    } else {
        0.0
    };
    let monthly = if r < 1e-12 {
        p / months
    } else {
        let pow = (1.0 + r).powf(months);
        let denom = pow - 1.0;
        if !denom.is_finite() || denom.abs() < 1e-12 {
            p / months
        } else {
            p * r * pow / denom
        }
    };
    let monthly_rounded = if monthly.is_finite() && monthly >= 0.0 {
        (monthly.round() as u128).min(u128::from(u64::MAX)) as u64
    } else {
        0
    };
    let total_paid = if monthly.is_finite() && monthly >= 0.0 {
        ((monthly * months).round() as u128).min(u128::from(u64::MAX)) as u64
    } else {
        principal_jpy
    };
    let total_interest = total_paid.saturating_sub(principal_jpy);
    (monthly_rounded, total_interest)
}

pub fn find_loans(body: &Value) -> ApiResult<Value> {
    let purpose = parse_str(body, "purpose")
        .unwrap_or("house_buy")
        .to_ascii_lowercase();
    let valid_purposes = [
        "house_buy",
        "house_build_exterior",
        "solar_reform",
        "car",
        "education_personal",
        "business_startup",
    ];
    if !valid_purposes.contains(&purpose.as_str()) {
        return Err(ApiError::bad_request(
            "Invalid purpose. Use house_buy, house_build_exterior, solar_reform, car, education_personal, or business_startup.",
        ));
    }

    let visa_status = parse_str(body, "visa_status")
        .unwrap_or("work_visa_3plus")
        .to_ascii_lowercase();
    let valid_visas = [
        "pr",
        "spouse_jp_or_pr",
        "work_visa_3plus",
        "work_visa_under3",
        "student_dependent",
    ];
    if !valid_visas.contains(&visa_status.as_str()) {
        return Err(ApiError::bad_request(
            "Invalid visa_status. Use pr, spouse_jp_or_pr, work_visa_3plus, work_visa_under3, or student_dependent.",
        ));
    }

    let japanese_ability = parse_str(body, "japanese_ability")
        .unwrap_or("basic")
        .to_ascii_lowercase();
    let valid_jp = ["fluent", "basic", "english_needed"];
    if !valid_jp.contains(&japanese_ability.as_str()) {
        return Err(ApiError::bad_request(
            "Invalid japanese_ability. Use fluent, basic, or english_needed.",
        ));
    }

    let loan_amount_jpy = match parse_validated_opt_u64_range(
        body,
        "loan_amount_jpy",
        "Loan amount",
        0,
        10_000_000_000,
    )? {
        Some(v) => Some(v),
        None => parse_validated_opt_u64_range(
            body,
            "loan_amount_man",
            "Loan amount (man-yen)",
            0,
            1_000_000,
        )?
        .map(|m| m.saturating_mul(10_000)),
    };
    let default_term = match purpose.as_str() {
        "house_buy" | "house_build_exterior" => 35u32,
        "solar_reform" => 10u32,
        "car" => 5u32,
        "education_personal" => 5u32,
        "business_startup" => 7u32,
        _ => 10u32,
    };
    let term_years =
        parse_validated_opt_u32_range(body, "term_years", "Loan term (years)", 1, 40)?
            .unwrap_or(default_term);
    let quoted_apr_pct =
        parse_validated_opt_f64_range(body, "quoted_apr_pct", "Quoted APR (%)", 0.0, 50.0)?;
    let down_payment_pct = parse_validated_opt_f64_range(
        body,
        "down_payment_pct",
        "Down payment (%)",
        0.0,
        100.0,
    )?;

    let ds = try_loans_dataset()?;
    let cat = ds
        .loan_categories
        .iter()
        .find(|c| c.purpose == purpose)
        .ok_or_else(|| ApiError::internal("Loan category missing from verified dataset"))?;

    let mut ranked_lenders: Vec<(u8, Value)> = Vec::new();
    let mut eligible_count = 0usize;
    let mut conditional_count = 0usize;

    for lender in ds
        .lenders
        .iter()
        .filter(|l| l.purposes.iter().any(|p| p == &purpose))
    {
        let visa_ok = lender.eligible_visas.iter().any(|v| v == &visa_status);
        let needs_jp = lender.english_support == "japanese_required";
        let is_revolving_warning = lender.id == "card_revolving_warning";

        let (status, rank, note) = if !visa_ok {
            let reason = if lender.pr_required {
                "Permanent Residency (PR) required by official product rules.".to_string()
            } else {
                lender.non_pr_pathway.clone()
            };
            ("ineligible", 3u8, reason)
        } else if is_revolving_warning {
            conditional_count += 1;
            (
                "conditional",
                2u8,
                "High-cost warning (typically 15%–18% APR) — avoid for purchases you can pay in lump sum or finance with a purpose loan.".to_string(),
            )
        } else if purpose == "business_startup"
            && matches!(visa_status.as_str(), "work_visa_3plus" | "work_visa_under3")
        {
            conditional_count += 1;
            (
                "conditional",
                1u8,
                "Standard employee work visas do not permit independent company management — you must hold or switch to a business-permitting visa (Business Manager, PR, Spouse, or Long-Term Resident) before JFC disbursement.".to_string(),
            )
        } else if japanese_ability == "english_needed" && needs_jp {
            conditional_count += 1;
            (
                "conditional",
                1u8,
                format!(
                    "Visa matches, but Japanese language required: {}",
                    lender.english_support_note
                ),
            )
        } else if japanese_ability == "english_needed" && lender.english_support == "partial_bilingual" {
            eligible_count += 1;
            (
                "eligible",
                0u8,
                format!(
                    "Visa matches (partial English support — confirm mortgage-specific language requirements): {}",
                    lender.english_support_note
                ),
            )
        } else {
            eligible_count += 1;
            let mut ok_note = if lender.pr_required {
                "Matches your Permanent Residency status.".to_string()
            } else {
                lender.non_pr_pathway.clone()
            };
            if lender.id == "prestia_housing"
                && loan_amount_jpy.map(|a| a < 10_000_000).unwrap_or(false)
            {
                ok_note.push_str(" Note: PRESTIA's minimum housing loan amount is ¥10,000,000.");
            }
            ("eligible", 0u8, ok_note)
        };

        ranked_lenders.push((
            rank,
            json!({
                "id": lender.id,
                "name": lender.lender_name,
                "product_name": lender.product_name,
                "eligibility_status": status,
                "eligibility_note": note,
                "pr_required": lender.pr_required,
                "non_pr_pathway": lender.non_pr_pathway,
                "max_ltv_note": lender.max_ltv_note,
                "english_support": lender.english_support,
                "english_support_note": lender.english_support_note,
                "min_income_note": lender.min_income_note,
                "typical_apr_range_note": lender.typical_apr_range_note,
                "collateral_and_title": lender.collateral_and_title,
                "key_traps": lender.key_traps,
                "source_url": lender.source_url,
                "verified_at": lender.verified_at,
            }),
        ));
    }

    ranked_lenders.sort_by_key(|(rank, _)| *rank);
    let eligible_lenders: Vec<Value> = ranked_lenders.into_iter().map(|(_, v)| v).collect();

    // Amortization comparison math
    let mut warnings: Vec<String> = Vec::new();
    let mut amortization_comparison = Value::Null;
    let mut interest_diff_display = "Enter amount".to_string();
    let mut monthly_display = "—".to_string();

    if let Some(principal) = loan_amount_jpy.filter(|&a| a > 0) {
        let bench_apr = cat.illustrative_benchmark_apr_pct;
        let cmp_apr = quoted_apr_pct.unwrap_or(cat.illustrative_comparison_apr_pct);
        let (quoted_monthly, quoted_interest) = compute_amortization(principal, cmp_apr, term_years);
        let (bench_monthly, bench_interest) = compute_amortization(principal, bench_apr, term_years);
        let interest_diff = ((quoted_interest as i128) - (bench_interest as i128))
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        let monthly_diff = ((quoted_monthly as i128) - (bench_monthly as i128))
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;

        monthly_display = format!("¥{}/mo", format_yen(quoted_monthly));
        interest_diff_display = if interest_diff > 0 {
            format!("Save ¥{}", format_yen(interest_diff as u64))
        } else if interest_diff < 0 {
            format!("¥{} lower", format_yen(interest_diff.unsigned_abs()))
        } else {
            "¥0 diff".to_string()
        };

        let cap = &ds.statutory_rules.interest_rate_restriction_act;
        let statutory_max = if principal < 100_000 {
            cap.under_100k_jpy_max_apr_pct
        } else if principal < 1_000_000 {
            cap.from_100k_to_999k_jpy_max_apr_pct
        } else {
            cap.from_1m_jpy_max_apr_pct
        };
        if let Some(q_apr) = quoted_apr_pct {
            if q_apr > statutory_max {
                warnings.push(format!(
                    "ILLEGAL INTEREST RATE ALERT: Your quoted {:.2}% APR exceeds Japan's statutory Interest Rate Restriction Act maximum of {:.0}% for a ¥{} loan.",
                    q_apr,
                    statutory_max,
                    format_yen(principal)
                ));
            } else if q_apr >= 14.0 {
                warnings.push(format!(
                    "High-cost revolving/card APR ({:.2}%): {}",
                    q_apr, cap.summary
                ));
            }
        }

        amortization_comparison = json!({
            "loan_amount_jpy": principal,
            "term_years": term_years,
            "quoted_apr_pct": cmp_apr,
            "quoted_apr_is_user_input": quoted_apr_pct.is_some(),
            "benchmark_apr_pct": bench_apr,
            "quoted_monthly_jpy": quoted_monthly,
            "benchmark_monthly_jpy": bench_monthly,
            "quoted_total_interest_jpy": quoted_interest,
            "benchmark_total_interest_jpy": bench_interest,
            "interest_difference_jpy": interest_diff,
            "monthly_difference_jpy": monthly_diff,
            "note": format!(
                "Illustrative level-payment amortization over {term_years} years comparing {:.2}% APR against an illustrative {:.2}% benchmark rate. Actual monthly rates vary by bank and credit screening — verify exact rates directly with lenders.",
                cmp_apr, bench_apr
            ),
        });
    }

    // Purpose & profile-specific verified warnings
    if matches!(purpose.as_str(), "house_buy" | "house_build_exterior") {
        if let Some(dp) = down_payment_pct {
            if dp < 10.0 {
                warnings.push(
                    "Down payment under 10% (LTV > 90%): JHF Flat 35 charges a higher fixed rate tier above 90% LTV, non-PR lenders often tighten screening for low down payments, and closing costs typically add 6%–10% on top of purchase price."
                        .to_string(),
                );
            }
        }
        if visa_status == "spouse_jp_or_pr" {
            warnings.push(
                "Marriage does NOT waive Permanent Residency on JHF Flat 35 (though SBI Shinsei PowerSmart allows non-PR applicants if the Japanese/PR spouse joins as joint guarantor)."
                    .to_string(),
            );
        }
    }
    if purpose == "business_startup"
        && matches!(visa_status.as_str(), "work_visa_3plus" | "work_visa_under3" | "student_dependent")
    {
        warnings.push(
            "Visa activity check: Standard employee/student/dependent visas do not permit running an independent business. JFC startup financing requires a visa that legally allows business management (PR, Business Manager, Spouse, or Long-Term Resident)."
                .to_string(),
        );
    }
    if purpose == "education_personal" {
        warnings.push(ds.statutory_rules.money_lending_total_cap.summary.clone());
    }

    let (verdict_level, verdict_headline, verdict_summary) =
        if warnings.iter().any(|w| w.starts_with("ILLEGAL INTEREST RATE")) {
            (
                "critical",
                "Quoted APR exceeds Japan's statutory Interest Rate Restriction Act cap — do not sign.",
                "Under Japan's Interest Rate Restriction Act, interest above 20% (<¥100k), 18% (¥100k–¥999k), or 15% (≥¥1M) is void. Compare verified bank or public lenders below.",
            )
        } else if eligible_count == 0 && conditional_count == 0 {
            (
                "high",
                "Few standard Japanese lenders match your current visa status for this loan type.",
                "Most standard loans in Japan require stable work/residency status or Permanent Residency. Review the verified lender requirements below before signing any purchase contract.",
            )
        } else if eligible_count == 0 {
            (
                "elevated",
                "Conditional options found — check Japanese-language or visa-status requirements.",
                "Some verified lenders match parts of your profile, but require independent Japanese contract comprehension or a specific visa pathway. Confirm directly with each lender before paying any deposit.",
            )
        } else {
            (
                "low",
                "Verified lender options match your visa and language profile.",
                "Compare collateral/title rules, down-payment/LTV limits, and total interest below — and always confirm current monthly rates and LTV terms directly with each lender before signing.",
            )
        };

    let mut next_steps = vec![
        "Confirm current monthly interest rates, LTV/down-payment limits, and screening rules directly with each bank before signing any sales contract.".to_string(),
        "Compare the effective APR (実質年率) and total yen repaid — not just the monthly payment — especially against dealer loans, Zan-kure balloon plans, or shinpan solar loans.".to_string(),
    ];
    if matches!(purpose.as_str(), "house_buy" | "house_build_exterior") {
        next_steps.push("Do NOT sign a separate car loan, solar installment contract, or revolving credit balance while your mortgage screening is active.".to_string());
    }
    if purpose == "car" {
        next_steps.push("Ask your bank for a My Car loan pre-approval BEFORE visiting the dealership so you get legal vehicle title (所有者) on Day 1 and can benchmark dealer financing.".to_string());
    }
    if purpose == "solar_reform" {
        next_steps.push("Check whether solar/reform can be bundled into a home mortgage or JHF Green Reform Loan (paired with insulation) before accepting a contractor's shinpan loan.".to_string());
    }

    let mut related_guides = vec![json!({
        "slug": "loans-in-japan-house-car-solar-foreigners-kanto",
        "title": "Loans in Japan for Foreign Residents: Mortgages, Solar/Reform, Car, Education & Startup"
    })];
    match purpose.as_str() {
        "house_buy" => {
            related_guides.push(json!({ "slug": "mortgages-home-loans-buying-property-kanto", "title": "Mortgages, Home Loans & Buying Property in Kanto" }));
            related_guides.push(json!({ "slug": "co-buying-pair-loans-joint-ownership-kanto", "title": "Co-Buying a Home, Pair Loans & Joint Ownership in Kanto" }));
        }
        "house_build_exterior" => {
            related_guides.push(json!({ "slug": "building-a-house-exterior-gaiko-kanto", "title": "Building a Custom House (Chumon Jutaku) & Exterior (Gaiko) Contracts in Kanto" }));
            related_guides.push(json!({ "slug": "mortgages-home-loans-buying-property-kanto", "title": "Mortgages, Home Loans & Buying Property in Kanto" }));
        }
        "solar_reform" => {
            related_guides.push(json!({ "slug": "solar-panels-subsidies-kanto", "title": "Solar Panels, Home Batteries & Subsidy Stacking in Kanto" }));
            related_guides.push(json!({ "slug": "home-renovations-eco-subsidies-kanto", "title": "Home Renovations, Insulation & Eco Subsidies in Kanto" }));
        }
        "car" => {
            related_guides.push(json!({ "slug": "buying-used-car-shaken-taxes-parking-kanto", "title": "Buying a Used Car, Shaken, Taxes & Parking Certificates in Kanto" }));
        }
        "business_startup" => {
            related_guides.push(json!({ "slug": "freelancing-sole-proprietor-kk-gk-kanto", "title": "Freelancing, Sole Proprietorship & Incorporating (KK/GK) in Kanto" }));
            related_guides.push(json!({ "slug": "business-manager-startup-visa-tokyo-kanto", "title": "Business Manager & Tokyo Startup Visa in Kanto" }));
        }
        _ => {
            related_guides.push(json!({ "slug": "credit-card-rejections-building-credit-history-kanto", "title": "Credit Card Rejections & Building Credit History (CIC/JICC) in Kanto" }));
        }
    }

    let mut official_sources: Vec<Value> = cat
        .official_gov_urls
        .iter()
        .map(|s| {
            json!({
                "title": s.title,
                "url": s.url,
                "authority_type": s.authority_type,
            })
        })
        .collect();
    if !official_sources
        .iter()
        .any(|s| s["url"].as_str() == Some(ds.statutory_rules.interest_rate_restriction_act.source_url.as_str()))
    {
        official_sources.push(json!({
            "title": "Financial Services Agency (FSA): Money Lending Business Act & Statutory Interest Caps",
            "url": ds.statutory_rules.interest_rate_restriction_act.source_url,
            "authority_type": "national_gov",
        }));
    }

    Ok(json!({
        "tool": "loan-finder",
        "verified_at": ds.verified_at,
        "disclaimer": ds.disclaimer,
        "purpose": purpose,
        "purpose_label": cat.label,
        "purpose_japanese": cat.japanese_name,
        "visa_status": visa_status,
        "japanese_ability": japanese_ability,
        "typical_apr_range_note": cat.typical_apr_range_note,
        "collateral_and_title": cat.collateral_and_title,
        "verdict_level": verdict_level,
        "verdict_headline": verdict_headline,
        "verdict_summary": verdict_summary,
        "stats": [
            { "label": "Eligible options", "value": format!("{eligible_count} direct · {conditional_count} conditional") },
            { "label": "Est. monthly payment", "value": monthly_display },
            { "label": "Interest vs benchmark", "value": interest_diff_display }
        ],
        "eligible_lenders": eligible_lenders,
        "amortization_comparison": amortization_comparison,
        "loan_type_traps": cat.key_traps,
        "warnings": warnings,
        "next_steps": next_steps,
        "related_guides": related_guides,
        "official_sources": official_sources,
    }))
}
