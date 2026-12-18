use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::services::tools::{format_yen, parse_bool, parse_f64, parse_str, parse_u32, parse_u64};

const MIN_RENT_YEN: u64 = 10_000;
const MAX_RENT_YEN: u64 = 5_000_000;
const MAX_FEE_YEN: u64 = 5_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeaseType {
    Standard,
    Ur,
    Sharehouse,
}

impl LeaseType {
    fn parse(raw: &str) -> ApiResult<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "standard" => Ok(Self::Standard),
            "ur" => Ok(Self::Ur),
            "sharehouse" => Ok(Self::Sharehouse),
            _ => Err(ApiError::bad_request(
                "Invalid lease_type. Use 'standard', 'ur', or 'sharehouse'.",
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Ur => "ur",
            Self::Sharehouse => "sharehouse",
        }
    }
}

#[derive(Debug, Clone)]
struct MoveInInput {
    monthly_rent_yen: u64,
    management_fee_yen: u64,
    lease_type: LeaseType,
    shikikin_months: f64,
    reikin_months: f64,
    brokerage_months: f64,
    brokerage_prior_consent: bool,
    guarantor_pct: f64,
    fire_insurance_yen: u64,
    lock_change_yen: u64,
    move_in_day: u32,
    disinfection_fee_yen: u64,
    support_24h_yen: u64,
    document_fee_yen: u64,
    monthly_net_income_yen: Option<u64>,
}

#[derive(Debug, Clone)]
struct MoveInTotals {
    monthly_total_yen: u64,
    shikikin_yen: u64,
    prorated_days: u32,
    prorated_rent_yen: u64,
    first_full_month_yen: u64,
    prepaid_rent_yen: u64,
    reikin_yen: u64,
    brokerage_base_yen: u64,
    brokerage_with_tax_yen: u64,
    guarantor_yen: u64,
    padded_fees_yen: u64,
    sunk_fees_yen: u64,
    total_upfront_yen: u64,
    rent_multiplier: f64,
    ur_four_zeros_savings_yen: u64,
    ur_estimated_total_upfront_yen: u64,
}

fn is_present_non_empty(body: &Value, key: &str) -> bool {
    match body.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.trim().is_empty(),
        _ => true,
    }
}

fn has_negative_sign(body: &Value, key: &str) -> bool {
    match body.get(key) {
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f < 0.0),
        Some(Value::String(s)) => s.trim().starts_with('-'),
        _ => false,
    }
}

fn movein_field_label(key: &str) -> &str {
    match key {
        "monthly_rent_yen" => "Monthly base rent",
        "management_fee_yen" => "Monthly management fee",
        "shikikin_months" => "Security deposit (months)",
        "reikin_months" => "Key money (months)",
        "brokerage_months" => "Brokerage fee (months)",
        "guarantor_pct" => "Guarantor company fee (%)",
        "fire_insurance_yen" => "Fire insurance fee",
        "lock_change_yen" => "Lock change fee",
        "move_in_day" => "Move-in day of month",
        "disinfection_fee_yen" => "Disinfection / pest control fee",
        "support_24h_yen" => "24-hour support fee",
        "document_fee_yen" => "Document processing fee",
        "monthly_net_income_yen" => "Monthly net take-home pay",
        _ => key,
    }
}

fn parse_u64_range(
    body: &Value,
    key: &str,
    default: u64,
    min_val: u64,
    max_val: u64,
) -> ApiResult<u64> {
    if !is_present_non_empty(body, key) {
        return Ok(default);
    }
    let label = movein_field_label(key);
    let min_disp = format!("¥{}", format_yen(min_val));
    let max_disp = format!("¥{}", format_yen(max_val));
    if has_negative_sign(body, key) {
        return Err(ApiError::validation(
            format!("{label} must be between {min_disp} and {max_disp}."),
            key,
        ));
    }
    let val = parse_u64(body, key).ok_or_else(|| {
        ApiError::validation(format!("{label} must be a valid non-negative integer."), key)
    })?;
    if !(min_val..=max_val).contains(&val) {
        return Err(ApiError::validation(
            format!("{label} must be between {min_disp} and {max_disp}."),
            key,
        ));
    }
    Ok(val)
}

fn parse_f64_range(
    body: &Value,
    key: &str,
    default: f64,
    min_val: f64,
    max_val: f64,
) -> ApiResult<f64> {
    if !is_present_non_empty(body, key) {
        return Ok(default);
    }
    let label = movein_field_label(key);
    if has_negative_sign(body, key) {
        return Err(ApiError::validation(
            format!("{label} must be between {min_val} and {max_val}."),
            key,
        ));
    }
    let val = parse_f64(body, key).ok_or_else(|| {
        ApiError::validation(format!("{label} must be a valid non-negative number."), key)
    })?;
    if !(min_val..=max_val).contains(&val) {
        return Err(ApiError::validation(
            format!("{label} must be between {min_val} and {max_val}."),
            key,
        ));
    }
    Ok(val)
}

fn parse_move_in_day(body: &Value) -> ApiResult<u32> {
    if !is_present_non_empty(body, "move_in_day") {
        return Ok(1);
    }
    if has_negative_sign(body, "move_in_day") {
        return Err(ApiError::validation(
            "Move-in day of month must be between 1 and 31.",
            "move_in_day",
        ));
    }
    let day = parse_u32(body, "move_in_day").ok_or_else(|| {
        ApiError::validation(
            "Move-in day of month must be between 1 and 31.",
            "move_in_day",
        )
    })?;
    if !(1..=31).contains(&day) {
        return Err(ApiError::validation(
            "Move-in day of month must be between 1 and 31.",
            "move_in_day",
        ));
    }
    Ok(day)
}

fn parse_optional_income(body: &Value) -> ApiResult<Option<u64>> {
    if !is_present_non_empty(body, "monthly_net_income_yen") {
        return Ok(None);
    }
    if has_negative_sign(body, "monthly_net_income_yen") {
        return Err(ApiError::validation(
            "Monthly net take-home pay cannot be negative.",
            "monthly_net_income_yen",
        ));
    }
    let val = parse_u64(body, "monthly_net_income_yen").ok_or_else(|| {
        ApiError::validation(
            "Monthly net take-home pay must be a valid integer.",
            "monthly_net_income_yen",
        )
    })?;
    if val == 0 {
        return Ok(None);
    }
    Ok(Some(val.min(50_000_000)))
}

fn parse_inputs(body: &Value, mi: &crate::rules::MoveInRules) -> ApiResult<MoveInInput> {
    if matches!(body.get("monthly_rent_yen"), Some(Value::String(s)) if s.trim().is_empty()) {
        return Err(ApiError::validation(
            "Monthly base rent is required — enter an amount in yen (e.g. 120,000).",
            "monthly_rent_yen",
        ));
    }
    let monthly_rent_yen = parse_u64_range(
        body,
        "monthly_rent_yen",
        120_000,
        MIN_RENT_YEN,
        MAX_RENT_YEN,
    )?;
    let management_fee_yen = parse_u64_range(body, "management_fee_yen", 8_000, 0, MAX_FEE_YEN)?;
    let lease_type = LeaseType::parse(parse_str(body, "lease_type").unwrap_or("standard"))?;

    let (def_shikikin, def_reikin, def_brokerage, def_guarantor, def_fire, def_lock) =
        match lease_type {
            LeaseType::Standard => (1.0, 1.0, mi.brokerage_default_months, 50.0, 18_000, 22_000),
            LeaseType::Ur => (mi.ur_deposit_months as f64, 0.0, 0.0, 0.0, 18_000, 0),
            LeaseType::Sharehouse => (0.0, 0.0, 0.0, 0.0, 0, 0),
        };

    let shikikin_months = parse_f64_range(body, "shikikin_months", def_shikikin, 0.0, 12.0)?;
    let reikin_months = parse_f64_range(body, "reikin_months", def_reikin, 0.0, 12.0)?;
    let brokerage_months = parse_f64_range(body, "brokerage_months", def_brokerage, 0.0, 12.0)?;
    let brokerage_prior_consent = parse_bool(body, "brokerage_prior_consent", false);
    let guarantor_pct = parse_f64_range(body, "guarantor_pct", def_guarantor, 0.0, 200.0)?;
    let fire_insurance_yen = parse_u64_range(body, "fire_insurance_yen", def_fire, 0, MAX_FEE_YEN)?;
    let lock_change_yen = parse_u64_range(body, "lock_change_yen", def_lock, 0, MAX_FEE_YEN)?;
    let move_in_day = parse_move_in_day(body)?;
    let disinfection_fee_yen = parse_u64_range(body, "disinfection_fee_yen", 0, 0, MAX_FEE_YEN)?;
    let support_24h_yen = parse_u64_range(body, "support_24h_yen", 0, 0, MAX_FEE_YEN)?;
    let document_fee_yen = parse_u64_range(body, "document_fee_yen", 0, 0, MAX_FEE_YEN)?;
    let monthly_net_income_yen = parse_optional_income(body)?;

    Ok(MoveInInput {
        monthly_rent_yen,
        management_fee_yen,
        lease_type,
        shikikin_months,
        reikin_months,
        brokerage_months,
        brokerage_prior_consent,
        guarantor_pct,
        fire_insurance_yen,
        lock_change_yen,
        move_in_day,
        disinfection_fee_yen,
        support_24h_yen,
        document_fee_yen,
        monthly_net_income_yen,
    })
}

fn compute_totals(input: &MoveInInput, mi: &crate::rules::MoveInRules) -> MoveInTotals {
    let monthly_total_yen = input
        .monthly_rent_yen
        .saturating_add(input.management_fee_yen);
    let rent_f = input.monthly_rent_yen as f64;
    let total_f = monthly_total_yen as f64;

    let shikikin_yen = (rent_f * input.shikikin_months).round() as u64;
    let prorated_days = if input.move_in_day == 1 {
        0
    } else {
        31u32.saturating_sub(input.move_in_day).max(1)
    };
    let prorated_rent_yen = if prorated_days == 0 {
        0
    } else {
        (total_f * (f64::from(prorated_days) / 30.0)).round() as u64
    };
    let first_full_month_yen = monthly_total_yen;
    let prepaid_rent_yen = first_full_month_yen.saturating_add(prorated_rent_yen);

    let reikin_yen = (rent_f * input.reikin_months).round() as u64;
    let brokerage_base_yen = (rent_f * input.brokerage_months).round() as u64;
    let brokerage_with_tax_yen =
        (rent_f * input.brokerage_months * mi.consumption_tax_multiplier).round() as u64;
    let guarantor_yen = (total_f * (input.guarantor_pct / 100.0)).round() as u64;
    let padded_fees_yen = input
        .disinfection_fee_yen
        .saturating_add(input.support_24h_yen)
        .saturating_add(input.document_fee_yen);
    let sunk_fees_yen = reikin_yen
        .saturating_add(brokerage_with_tax_yen)
        .saturating_add(guarantor_yen)
        .saturating_add(input.fire_insurance_yen)
        .saturating_add(input.lock_change_yen)
        .saturating_add(padded_fees_yen);

    let total_upfront_yen = shikikin_yen
        .saturating_add(prepaid_rent_yen)
        .saturating_add(sunk_fees_yen);
    let rent_multiplier = ((total_upfront_yen as f64 / total_f) * 100.0).round() / 100.0;

    let ur_four_zeros_savings_yen = reikin_yen
        .saturating_add(brokerage_with_tax_yen)
        .saturating_add(guarantor_yen);
    let ur_estimated_total_upfront_yen = input
        .monthly_rent_yen
        .saturating_mul(mi.ur_deposit_months)
        .saturating_add(prepaid_rent_yen)
        .saturating_add(input.fire_insurance_yen);

    MoveInTotals {
        monthly_total_yen,
        shikikin_yen,
        prorated_days,
        prorated_rent_yen,
        first_full_month_yen,
        prepaid_rent_yen,
        reikin_yen,
        brokerage_base_yen,
        brokerage_with_tax_yen,
        guarantor_yen,
        padded_fees_yen,
        sunk_fees_yen,
        total_upfront_yen,
        rent_multiplier,
        ur_four_zeros_savings_yen,
        ur_estimated_total_upfront_yen,
    }
}

fn round_one_decimal(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

fn compute_ratio_bars(totals: &MoveInTotals) -> Value {
    if totals.total_upfront_yen == 0 {
        return json!({ "refundable_pct": 0.0, "prepaid_pct": 0.0, "sunk_pct": 0.0 });
    }
    let total = totals.total_upfront_yen as f64;
    let refundable_pct = round_one_decimal((totals.shikikin_yen as f64 / total) * 100.0);
    let prepaid_pct = round_one_decimal((totals.prepaid_rent_yen as f64 / total) * 100.0);
    let sunk_pct = round_one_decimal((100.0 - refundable_pct - prepaid_pct).max(0.0));
    json!({
        "refundable_pct": refundable_pct,
        "prepaid_pct": prepaid_pct,
        "sunk_pct": sunk_pct,
    })
}

fn compute_affordability(
    input: &MoveInInput,
    totals: &MoveInTotals,
    mi: &crate::rules::MoveInRules,
) -> Value {
    let Some(net_income) = input.monthly_net_income_yen else {
        return Value::Null;
    };
    let ratio_pct =
        round_one_decimal((totals.monthly_total_yen as f64 / net_income as f64) * 100.0);
    let (status, guidance) = if ratio_pct <= mi.affordability_comfortable_pct {
        (
            "comfortable",
            "Monthly rent + management fee is <= 25% of your net monthly income — healthy cash-flow margin.",
        )
    } else if ratio_pct <= mi.affordability_tight_pct {
        (
            "tight",
            "Monthly rent + management fee is 25%–33% of net income — manageable, though tight if utilities or Resident Tax kick in next June.",
        )
    } else {
        (
            "strained",
            "Monthly rent + management fee exceeds 33% of net income — high risk of screening rejection and budget strain.",
        )
    };
    let upfront_months = round_one_decimal(totals.total_upfront_yen as f64 / net_income as f64);

    json!({
        "monthly_net_income_yen": net_income,
        "rent_to_income_pct": ratio_pct,
        "status": status,
        "upfront_months_of_net_income": upfront_months,
        "summary": guidance,
    })
}

fn push_red_flag(flags: &mut Vec<Value>, code: &str, severity: &str, title: &str, detail: String) {
    flags.push(json!({
        "code": code,
        "severity": severity,
        "title": title,
        "detail": detail,
    }));
}

fn audit_red_flags(
    input: &MoveInInput,
    totals: &MoveInTotals,
    mi: &crate::rules::MoveInRules,
) -> Vec<Value> {
    let mut flags = Vec::new();
    let max_brokerage_taxed = mi.brokerage_max_months_with_consent * mi.consumption_tax_multiplier;
    let default_brokerage_taxed = mi.brokerage_default_months * mi.consumption_tax_multiplier;
    if input.brokerage_months > mi.brokerage_max_months_with_consent {
        push_red_flag(
            &mut flags,
            "ILLEGAL_BROKERAGE_CAP",
            "critical",
            "Illegal brokerage fee (> 1.0 month + 10% tax)",
            format!(
                "Real Estate Brokerage Act Art. 46 & MLIT Notice No. 1552 cap residential tenant brokerage at 1.0 month rent + 10% tax (max ¥{}). Your quote charges {:.2} months (¥{}) — verify current terms directly with agency/landlord and refuse illegal excess charges.",
                format_yen((input.monthly_rent_yen as f64 * max_brokerage_taxed).round() as u64),
                input.brokerage_months,
                format_yen(totals.brokerage_with_tax_yen)
            ),
        );
    } else if input.brokerage_months > mi.brokerage_default_months && !input.brokerage_prior_consent {
        push_red_flag(
            &mut flags,
            "UNCONSENTED_BROKERAGE_OVER_HALF",
            "high",
            "Brokerage > 0.5 month without prior consent (Art. 46)",
            format!(
                "Under MLIT Notice No. 1552, residential brokerage defaults to <= 0.5 month + 10% tax (¥{}). Charging {:.2} months (¥{}) requires your explicit prior consent BEFORE engaging the broker (媒介依頼時の事前承諾) — not retroactively at signing.",
                format_yen((input.monthly_rent_yen as f64 * default_brokerage_taxed).round() as u64),
                input.brokerage_months,
                format_yen(totals.brokerage_with_tax_yen)
            ),
        );
    }
    if input.lease_type == LeaseType::Ur
        && (input.reikin_months > 0.0 || input.brokerage_months > 0.0 || input.guarantor_pct > 0.0)
    {
        push_red_flag(
            &mut flags,
            "UR_FOUR_ZEROS_MISMATCH",
            "critical",
            "UR Housing must not charge Reikin, Brokerage, or Guarantor fees",
            "Official UR Rental Housing carries the '4 Zeros' (礼金0・仲介手数料0・更新料0・保証人0). Verify whether you are booking through an unauthorized fee-charging middleman."
                .to_string(),
        );
    }
    audit_optional_upsells(input, &mut flags);
    flags
}

fn audit_optional_upsells(input: &MoveInInput, flags: &mut Vec<Value>) {
    if input.disinfection_fee_yen > 0 {
        push_red_flag(
            flags,
            "DISINFECTION_UPSELL",
            "elevated",
            "Optional disinfection / antibacterial fee (室内消毒費)",
            format!(
                "¥{} charged for disinfection/pest spray — typically a high-margin optional agency upsell. Ask whether removal is permitted before signing.",
                format_yen(input.disinfection_fee_yen)
            ),
        );
    }
    if input.support_24h_yen > 0 {
        push_red_flag(
            flags,
            "SUPPORT_24H_UPSELL",
            "elevated",
            "24-hour support add-on (24時間安心サポート)",
            format!(
                "¥{} charged for 24h hotline/lockout support — check if your fire insurance or building management already covers emergencies and ask if optional.",
                format_yen(input.support_24h_yen)
            ),
        );
    }
    if input.document_fee_yen > 0 {
        push_red_flag(
            flags,
            "DOCUMENT_FEE_DISALLOWED",
            "high",
            "Admin / document preparation fee (書類作成費・事務手数料)",
            format!(
                "¥{} charged for admin/document paperwork — under Real Estate Brokerage Act Art. 46 and MLIT interpretations, broker-charged admin or document fees count toward the statutory brokerage commission cap (0.5 mo + tax default, max 1.0 mo + tax) and cannot be tacked on as extra fees for standard lease work.",
                format_yen(input.document_fee_yen)
            ),
        );
    }
    if input.reikin_months >= 2.0 {
        push_red_flag(
            flags,
            "HIGH_REIKIN",
            "elevated",
            "High non-refundable key money (礼金 >= 2 months)",
            "Key money is 100% sunk and non-refundable; ask to negotiate or compare UR / 0-reikin listings."
                .to_string(),
        );
    }
    if input.guarantor_pct > 100.0 {
        push_red_flag(
            flags,
            "HIGH_GUARANTOR_FEE",
            "elevated",
            "Guarantor initial fee exceeds 100% of monthly rent",
            "Standard guarantor initial fees are 50%–100% of monthly rent+management; check annual renewal fees too."
                .to_string(),
        );
    }
}

fn item_row(cat: &str, label: &str, jp: &str, amount_yen: u64, note: String) -> Value {
    json!({
        "category": cat,
        "label": label,
        "japanese_label": jp,
        "amount_yen": amount_yen,
        "note": note,
    })
}

fn build_sunk_breakdown_rows(input: &MoveInInput, totals: &MoveInTotals) -> Vec<Value> {
    let mut rows = vec![
        item_row(
            "sunk",
            "Key Money (Reikin)",
            "礼金",
            totals.reikin_yen,
            format!(
                "{:.2} months × base rent (non-refundable)",
                input.reikin_months
            ),
        ),
        item_row(
            "sunk",
            "Brokerage Fee (+10% Consumption Tax)",
            "仲介手数料（税込）",
            totals.brokerage_with_tax_yen,
            format!(
                "{:.2} months (¥{} base × 1.10 tax; Art. 46 default is 0.5 mo + tax unless prior consent)",
                input.brokerage_months,
                format_yen(totals.brokerage_base_yen)
            ),
        ),
        item_row(
            "sunk",
            "Guarantor Company Initial Fee",
            "保証会社初回保証料",
            totals.guarantor_yen,
            format!(
                "{:.1}% of total monthly rent + management fee",
                input.guarantor_pct
            ),
        ),
        item_row(
            "sunk",
            "Fire / Renter's Insurance",
            "火災保険料",
            input.fire_insurance_yen,
            "Typically 2-year policy (ask if you may choose your own qualifying policy)"
                .to_string(),
        ),
        item_row(
            "sunk",
            "Lock / Key Replacement Fee",
            "鍵交換費用",
            input.lock_change_yen,
            "Upfront security swap — confirm whether mandatory in lease terms".to_string(),
        ),
    ];
    if totals.padded_fees_yen > 0 {
        rows.push(item_row(
            "sunk",
            "Optional / Padded Agency Fees (Disinfection / 24h / Docs)",
            "消毒費・24時間サポート・書類作成費",
            totals.padded_fees_yen,
            format!(
                "Disinfection ¥{} + 24h Support ¥{} + Document Fee ¥{} — challenge optional items",
                format_yen(input.disinfection_fee_yen),
                format_yen(input.support_24h_yen),
                format_yen(input.document_fee_yen)
            ),
        ));
    }
    rows
}

fn build_breakdown(input: &MoveInInput, totals: &MoveInTotals) -> Vec<Value> {
    let mut rows = vec![
        item_row(
            "refundable",
            "Security Deposit (Shikikin)",
            "敷金",
            totals.shikikin_yen,
            format!(
                "{:.2} months × ¥{} base rent — refundable minus tenant-fault repairs (MLIT 6-yr depreciation)",
                input.shikikin_months,
                format_yen(input.monthly_rent_yen)
            ),
        ),
        item_row(
            "prepaid",
            "First Full Month Rent + Management Fee",
            "前家賃・共益費（1ヶ月分）",
            totals.first_full_month_yen,
            format!(
                "¥{} rent + ¥{} management fee",
                format_yen(input.monthly_rent_yen),
                format_yen(input.management_fee_yen)
            ),
        ),
    ];
    if totals.prorated_rent_yen > 0 {
        rows.push(item_row(
            "prepaid",
            "Prorated Move-In Month Rent",
            "日割り家賃",
            totals.prorated_rent_yen,
            format!(
                "{} remaining days (day {} move-in, 30-day convention)",
                totals.prorated_days, input.move_in_day
            ),
        ));
    }
    rows.extend(build_sunk_breakdown_rows(input, totals));
    rows
}

fn build_negotiation_messages(
    input: &MoveInInput,
    totals: &MoveInTotals,
    mi: &crate::rules::MoveInRules,
) -> (String, String) {
    let mut ja_points = Vec::new();
    let mut en_points = Vec::new();

    if input.brokerage_months > mi.brokerage_max_months_with_consent
        || (input.brokerage_months > mi.brokerage_default_months && !input.brokerage_prior_consent)
    {
        ja_points.push(format!(
            "1. 仲介手数料について：現在{:.2}ヶ月分（税込{}円）となっておりますが、宅地建物取引業法第46条および国土交通省告示の原則である「0.5ヶ月分＋消費税」へ見直し可能かご確認いただけますでしょうか（事前のご承諾書面を締結していないため）。",
            input.brokerage_months,
            format_yen(totals.brokerage_with_tax_yen)
        ));
        en_points.push(format!(
            "1. Brokerage fee: It is currently listed at {:.2} months (¥{} incl. tax). Since we did not sign prior consent before engaging brokerage, could you adjust this to the MLIT Art. 46 residential standard of 0.5 months + tax?",
            input.brokerage_months,
            format_yen(totals.brokerage_with_tax_yen)
        ));
    } else {
        ja_points.push("1. 初期費用お見積書の項目ごとの詳細明細（必須項目と任意オプションの区別）をご共有いただけますでしょうか。".to_string());
        en_points.push("1. Could you share an itemized breakdown separating mandatory contract items from optional agency services?".to_string());
    }

    if totals.padded_fees_yen > 0 {
        ja_points.push(format!(
            "2. 付帯サービス費用（計{}円：消毒費・24時間サポート・書類作成費等）について、契約上の任意項目であれば削除または外した状態での再見積りをお願いできますでしょうか。",
            format_yen(totals.padded_fees_yen)
        ));
        en_points.push(format!(
            "2. Regarding optional add-ons totaling ¥{} (disinfection / 24h support / document fees), if they are optional rather than landlord-mandated, could you provide a revised quote with them removed?",
            format_yen(totals.padded_fees_yen)
        ));
    } else {
        ja_points.push("2. 火災保険につきまして、指定プラン以外の同等補償の保険（個人加入）が利用可能かもあわせて確認させてください。".to_string());
        en_points.push("2. Please also confirm whether an equivalent independently arranged renter's fire insurance policy is acceptable.".to_string());
    }

    let ja = format!(
        "件名：初期費用のお見積書明細および項目確認のお願い\n\n〇〇不動産 ご担当者様\n\nお世話になっております。検討中の物件の初期費用お見積書（合計：{}円）につきまして、申込前にお手数ですが以下の点を確認させていただけますでしょうか。\n\n{}\n\n上記内容を確認の上で前向きに検討いたしたく存じます。お忙しいところ恐縮ですが、ご確認のほどよろしくお願い申し上げます。",
        format_yen(totals.total_upfront_yen),
        ja_points.join("\n")
    );
    let en = format!(
        "Subject: Itemized Move-In Cost Quote & Fee Confirmation\n\nDear Leasing Representative,\n\nThank you for the move-in estimate (total: ¥{}). Before submitting my application, could you kindly clarify the following items?\n\n{}\n\nOnce confirmed, I would be glad to proceed with the application. Thank you for your assistance.",
        format_yen(totals.total_upfront_yen),
        en_points.join("\n")
    );
    (ja, en)
}

fn build_verdict(input: &MoveInInput, totals: &MoveInTotals, flags: &[Value]) -> Value {
    let has_critical = flags.iter().any(|f| f["severity"] == "critical");
    let has_high = flags.iter().any(|f| f["severity"] == "high");
    let tone = if has_critical {
        "critical"
    } else if has_high || totals.rent_multiplier >= 5.0 {
        "high"
    } else if !flags.is_empty() || totals.rent_multiplier >= 4.0 {
        "elevated"
    } else {
        "low"
    };
    let headline = format!(
        "Estimated upfront move-in cash: ¥{} ({:.2}× monthly rent+mgmt)",
        format_yen(totals.total_upfront_yen),
        totals.rent_multiplier
    );
    let detail = if has_critical || has_high {
        "Potential Real Estate Brokerage Act Art. 46 or padded-fee red flags detected — send the fee-check message below before paying. Verify current terms directly with agency/landlord."
    } else if input.lease_type == LeaseType::Ur {
        "UR '4 Zeros' structure keeps sunk fees minimal (mostly refundable deposit + prepaid rent). Verify current terms directly with agency/landlord."
    } else {
        "Compare refundable deposit vs. sunk fees below, and consider UR Housing if non-refundable fees feel steep. Verify current terms directly with agency/landlord."
    };
    json!({
        "tone": tone,
        "headline": headline,
        "detail": detail,
    })
}

fn build_warnings(input: &MoveInInput, totals: &MoveInTotals, flags: &[Value]) -> Vec<String> {
    let mut warnings = Vec::new();
    for flag in flags {
        if let Some(detail) = flag["detail"].as_str() {
            warnings.push(detail.to_string());
        }
    }
    if totals.ur_four_zeros_savings_yen > 0 && input.lease_type == LeaseType::Standard {
        warnings.push(format!(
            "UR '4 Zeros' comparison: ¥{} of your upfront quote goes to unrecoverable key money, brokerage, and guarantor fees that official UR rentals waive.",
            format_yen(totals.ur_four_zeros_savings_yen)
        ));
    }
    warnings.push(
        "Proration uses a 30-day convention and fee practices vary by landlord — verify current terms directly with agency/landlord before transferring funds."
            .to_string(),
    );
    warnings
}

fn build_related_guides() -> Vec<Value> {
    vec![
        json!({
            "slug": "real-estate-broker-fees-key-money-negotiation-kanto",
            "title": "Real Estate Broker Fees, Key Money, Guarantors & Cooling-Off in Kanto"
        }),
        json!({
            "slug": "short-term-furnished-housing-sharehouses-ur-kanto",
            "title": "UR Apartments, Monthly Mansions, Sharehouses & Legal Minpaku in Kanto"
        }),
        json!({
            "slug": "rental-contracts-tenant-rights-disputes-kanto",
            "title": "Rental Leases, Deposit Disputes & Tenant Rights in Kanto"
        }),
        json!({
            "slug": "moving-companies-estimates-change-of-address-kanto",
            "title": "Moving Companies, Quotes, Cancellation Caps & Address Changes in Kanto"
        }),
    ]
}

fn build_official_sources(mi: &crate::rules::MoveInRules) -> Vec<Value> {
    crate::rules::CalculatorRules::sources_to_json(&mi.official_sources)
}

fn build_inputs_json(input: &MoveInInput) -> Value {
    json!({
        "monthly_rent_yen": input.monthly_rent_yen,
        "management_fee_yen": input.management_fee_yen,
        "lease_type": input.lease_type.as_str(),
        "shikikin_months": input.shikikin_months,
        "reikin_months": input.reikin_months,
        "brokerage_months": input.brokerage_months,
        "brokerage_prior_consent": input.brokerage_prior_consent,
        "guarantor_pct": input.guarantor_pct,
        "fire_insurance_yen": input.fire_insurance_yen,
        "lock_change_yen": input.lock_change_yen,
        "move_in_day": input.move_in_day,
        "disinfection_fee_yen": input.disinfection_fee_yen,
        "support_24h_yen": input.support_24h_yen,
        "document_fee_yen": input.document_fee_yen,
        "monthly_net_income_yen": input.monthly_net_income_yen,
    })
}

/// Estimate upfront apartment move-in cash, Art. 46 red flags, UR savings, and affordability.
pub fn estimate_movein_cost(body: &Value) -> ApiResult<Value> {
    let mi = &crate::rules::calculator_rules_api()?.movein_cost;
    let input = parse_inputs(body, mi)?;
    let totals = compute_totals(&input, mi);
    let flags = audit_red_flags(&input, &totals, mi);
    let (msg_ja, msg_en) = build_negotiation_messages(&input, &totals, mi);
    let warnings = build_warnings(&input, &totals, &flags);

    Ok(json!({
        "tool": "movein-cost",
        "disclaimer": "Estimate uses standard 30-day proration and MLIT guidelines — verify current terms directly with agency/landlord.",
        "inputs": build_inputs_json(&input),
        "summary": {
            "monthly_rent_yen": input.monthly_rent_yen,
            "management_fee_yen": input.management_fee_yen,
            "monthly_total_yen": totals.monthly_total_yen,
            "total_upfront_yen": totals.total_upfront_yen,
            "rent_multiplier": totals.rent_multiplier,
            "refundable_yen": totals.shikikin_yen,
            "prepaid_rent_yen": totals.prepaid_rent_yen,
            "sunk_fees_yen": totals.sunk_fees_yen,
            "ur_four_zeros_savings_yen": totals.ur_four_zeros_savings_yen,
            "ur_estimated_total_upfront_yen": totals.ur_estimated_total_upfront_yen,
            "padded_fees_yen": totals.padded_fees_yen,
        },
        "ratio_bars": compute_ratio_bars(&totals),
        "affordability": compute_affordability(&input, &totals, mi),
        "verdict": build_verdict(&input, &totals, &flags),
        "red_flags": flags,
        "breakdown": build_breakdown(&input, &totals),
        "negotiation_message_ja": msg_ja,
        "negotiation_message_en": msg_en,
        "warnings": warnings,
        "next_steps": [
            "Ask the agency for an itemized quote (初期費用見積書) separating mandatory items from optional agency services before transferring any deposit.",
            "Confirm whether brokerage exceeds 0.5 months + 10% tax and whether prior consent was given before engaging the broker.",
            "Compare total unrecoverable sunk fees against UR '4 Zeros' listings (礼金・仲介手数料・更新料・保証人 0円).",
            "Verify current terms directly with agency/landlord before signing the Important Matters Explanation (重要事項説明)."
        ],
        "related_guides": build_related_guides(),
        "official_sources": build_official_sources(mi),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::is_authoritative_url;

    #[test]
    fn standard_default_quote_calculates_exact_upfront_and_ur_savings() {
        let res = estimate_movein_cost(&json!({})).unwrap();
        let s = &res["summary"];
        // monthly_total = 128,000; shikikin = 120,000; prepaid (day 1) = 128,000
        // sunk = 120,000 (reikin) + 66,000 (0.5*120k*1.10) + 64,000 (50% of 128k) + 18,000 + 22,000 = 290,000
        // total = 120,000 + 128,000 + 290,000 = 538,000
        assert_eq!(s["monthly_total_yen"], 128_000);
        assert_eq!(s["refundable_yen"], 120_000);
        assert_eq!(s["prepaid_rent_yen"], 128_000);
        assert_eq!(s["sunk_fees_yen"], 290_000);
        assert_eq!(s["total_upfront_yen"], 538_000);
        assert_eq!(s["ur_four_zeros_savings_yen"], 120_000 + 66_000 + 64_000);
        assert!(res["red_flags"].as_array().unwrap().is_empty());
        assert!(res["affordability"].is_null());

        let rb = &res["ratio_bars"];
        let sum = rb["refundable_pct"].as_f64().unwrap()
            + rb["prepaid_pct"].as_f64().unwrap()
            + rb["sunk_pct"].as_f64().unwrap();
        assert!((sum - 100.0).abs() < 0.25);
    }

    #[test]
    fn mid_month_move_in_adds_prorated_remainder() {
        let res = estimate_movein_cost(&json!({
            "monthly_rent_yen": 112_000,
            "management_fee_yen": 8_000,
            "move_in_day": 16
        }))
        .unwrap();
        // monthly_total = 120,000; day 16 -> 31-16 = 15 days -> 60,000 prorated + 120,000 = 180,000
        assert_eq!(res["summary"]["prepaid_rent_yen"], 180_000);
    }

    #[test]
    fn brokerage_art46_and_padded_fees_trigger_red_flags_and_tailored_japanese() {
        let over_half = estimate_movein_cost(&json!({
            "brokerage_months": 1.0,
            "brokerage_prior_consent": false,
            "disinfection_fee_yen": 22_000,
            "support_24h_yen": 16_500,
            "document_fee_yen": 11_000
        }))
        .unwrap();
        let codes: Vec<&str> = over_half["red_flags"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f["code"].as_str())
            .collect();
        assert!(codes.contains(&"UNCONSENTED_BROKERAGE_OVER_HALF"));
        assert!(codes.contains(&"DISINFECTION_UPSELL"));
        assert!(codes.contains(&"SUPPORT_24H_UPSELL"));
        assert!(codes.contains(&"DOCUMENT_FEE_DISALLOWED"));
        assert_eq!(over_half["summary"]["padded_fees_yen"], 49_500);
        assert!(over_half["negotiation_message_ja"]
            .as_str()
            .unwrap()
            .contains("宅地建物取引業法第46条"));

        let consented = estimate_movein_cost(&json!({
            "brokerage_months": 1.0,
            "brokerage_prior_consent": true
        }))
        .unwrap();
        assert!(!consented["red_flags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == "UNCONSENTED_BROKERAGE_OVER_HALF"));

        let illegal = estimate_movein_cost(&json!({ "brokerage_months": 1.5 })).unwrap();
        assert!(illegal["red_flags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == "ILLEGAL_BROKERAGE_CAP"));
        assert_eq!(illegal["verdict"]["tone"], "critical");
    }

    #[test]
    fn affordability_tiers_and_ur_lease_mode_work_accurately() {
        let comfortable = estimate_movein_cost(&json!({
            "monthly_rent_yen": 90_000,
            "management_fee_yen": 10_000,
            "monthly_net_income_yen": 400_000
        }))
        .unwrap();
        assert_eq!(comfortable["affordability"]["status"], "comfortable");
        assert_eq!(comfortable["affordability"]["rent_to_income_pct"], 25.0);

        let tight = estimate_movein_cost(&json!({
            "monthly_rent_yen": 92_000,
            "management_fee_yen": 8_000,
            "monthly_net_income_yen": 330_000
        }))
        .unwrap();
        assert_eq!(tight["affordability"]["status"], "tight");

        let strained = estimate_movein_cost(&json!({
            "monthly_rent_yen": 120_000,
            "management_fee_yen": 10_000,
            "monthly_net_income_yen": 300_000
        }))
        .unwrap();
        assert_eq!(strained["affordability"]["status"], "strained");

        let ur = estimate_movein_cost(&json!({ "lease_type": "ur" })).unwrap();
        assert_eq!(ur["summary"]["ur_four_zeros_savings_yen"], 0);
        assert_eq!(ur["summary"]["refundable_yen"], 240_000);
        assert_eq!(ur["summary"]["sunk_fees_yen"], 18_000);
    }

    #[test]
    fn validation_rejects_bad_inputs_and_all_sources_are_authoritative() {
        assert!(estimate_movein_cost(&json!({ "monthly_rent_yen": 9_999 })).is_err());
        assert!(estimate_movein_cost(&json!({ "monthly_rent_yen": 5_000_001 })).is_err());
        assert!(estimate_movein_cost(&json!({ "move_in_day": 0 })).is_err());
        assert!(estimate_movein_cost(&json!({ "move_in_day": 32 })).is_err());
        assert!(estimate_movein_cost(&json!({ "lease_type": "mansion" })).is_err());
        assert!(estimate_movein_cost(&json!({ "disinfection_fee_yen": -500 })).is_err());

        let ok = estimate_movein_cost(&json!({})).unwrap();
        assert!(ok["disclaimer"]
            .as_str()
            .unwrap()
            .contains("verify current terms directly with agency/landlord"));
        for src in ok["official_sources"].as_array().unwrap() {
            let url = src["url"].as_str().unwrap();
            assert!(is_authoritative_url(url), "Unapproved URL: {url}");
        }
        let breakdown_sum: u64 = ok["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["amount_yen"].as_u64())
            .sum();
        assert_eq!(
            breakdown_sum,
            ok["summary"]["total_upfront_yen"].as_u64().unwrap()
        );

        let sh = estimate_movein_cost(&json!({ "lease_type": "sharehouse" })).unwrap();
        assert_eq!(sh["summary"]["total_upfront_yen"], 128_000);
    }
}
