use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::services::tools::{format_yen, parse_bool, parse_str};

const MAX_ANNUAL_GROSS_YEN: u64 = 500_000_000;
const MAX_DEPENDENTS: u32 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Prefecture {
    Tokyo,
    Kanagawa,
    Saitama,
    Chiba,
    Osaka,
    Kyoto,
    Hyogo,
}

impl Prefecture {
    pub(crate) fn parse(raw: &str) -> ApiResult<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "tokyo" => Ok(Self::Tokyo),
            "kanagawa" => Ok(Self::Kanagawa),
            "saitama" => Ok(Self::Saitama),
            "chiba" => Ok(Self::Chiba),
            "osaka" => Ok(Self::Osaka),
            "kyoto" => Ok(Self::Kyoto),
            "hyogo" => Ok(Self::Hyogo),
            _ => Err(ApiError::bad_request(
                "Invalid prefecture. Use 'tokyo', 'kanagawa', 'saitama', 'chiba', 'osaka', 'kyoto', or 'hyogo'.",
            )),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Tokyo => "tokyo",
            Self::Kanagawa => "kanagawa",
            Self::Saitama => "saitama",
            Self::Chiba => "chiba",
            Self::Osaka => "osaka",
            Self::Kyoto => "kyoto",
            Self::Hyogo => "hyogo",
        }
    }

    #[allow(dead_code)]
    pub(crate) fn display_name(self) -> &'static str {
        match self {
            Self::Tokyo => "Tokyo",
            Self::Kanagawa => "Kanagawa",
            Self::Saitama => "Saitama",
            Self::Chiba => "Chiba",
            Self::Osaka => "Osaka",
            Self::Kyoto => "Kyoto",
            Self::Hyogo => "Hyogo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EmploymentMode {
    Employee,
    Freelancer,
}

impl EmploymentMode {
    pub(crate) fn parse(raw: &str) -> ApiResult<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "employee" => Ok(Self::Employee),
            "freelancer" => Ok(Self::Freelancer),
            _ => Err(ApiError::bad_request(
                "Invalid employment_mode. Use 'employee' or 'freelancer'.",
            )),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Employee => "employee",
            Self::Freelancer => "freelancer",
        }
    }
}

#[derive(Debug, Clone)]
struct TakeHomeInput {
    annual_gross_yen: u64,
    bonus_annual_yen: u64,
    prefecture: Prefecture,
    employment_mode: EmploymentMode,
    age_40_to_64: bool,
    dependents: u32,
    has_spouse: bool,
    ideco_monthly_yen: u64,
    blue_return_650k: bool,
    first_year_in_japan: bool,
    tax_year: u32,
}

#[derive(Debug, Clone)]
struct SocialInsuranceBreakdown {
    total_yen: u64,
    rows: Vec<Value>,
}

#[derive(Debug, Clone)]
struct TaxDeductions {
    earned_deduction_yen: u64,
    total_income_yen: u64,
    ideco_annual_yen: u64,
    basic_it_yen: u64,
    basic_rt_yen: u64,
    spouse_it_yen: u64,
    spouse_rt_yen: u64,
    dependent_it_yen: u64,
    dependent_rt_yen: u64,
}

#[derive(Debug, Clone)]
struct TaxResult {
    income_tax_yen: u64,
    marginal_rate: f64,
    taxable_income_it_yen: u64,
    resident_income_levy_yen: u64,
    resident_per_capita_yen: u64,
    resident_tax_yen: u64,
    taxable_income_rt_yen: u64,
    furusato_safe_cap_yen: u64,
    furusato_hard_cap_yen: u64,
    furusato_net_cost_yen: u64,
}

pub(crate) fn is_present_non_empty(body: &Value, key: &str) -> bool {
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

pub(crate) fn parse_strict_nonneg_u64(body: &Value, key: &str) -> Option<u64> {
    match body.get(key) {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => {
            let mut trimmed = s.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
                return None;
            }
            trimmed = trimmed.trim_start_matches(['¥', '￥']).trim();
            if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
                return None;
            }
            let mut digits = String::with_capacity(trimmed.len());
            for ch in trimmed.chars() {
                if ch.is_ascii_digit() {
                    digits.push(ch);
                } else if ch == ',' || ch.is_ascii_whitespace() {
                    continue;
                } else {
                    return None;
                }
            }
            if digits.is_empty() {
                None
            } else {
                digits.parse::<u64>().ok()
            }
        }
        _ => None,
    }
}

fn field_label(key: &str) -> &str {
    match key {
        "annual_gross_yen" => "Annual gross compensation",
        "bonus_annual_yen" => "Annual bonus",
        "ideco_monthly_yen" => "Monthly iDeCo contribution",
        "dependents" => "Number of dependents",
        "tax_year" => "Tax year",
        "annual_salary_yen" => "Annual base salary",
        "slip_gross_yen" => "Gensen Box 1 (Gross pay)",
        "slip_after_earned_yen" => "Gensen Box 2 (Income after deduction)",
        "slip_total_deductions_yen" => "Gensen Box 3 (Total deductions)",
        "slip_mortgage_credit_yen" => "Gensen Box 4 (Mortgage credit)",
        "mortgage_credit_yen" => "Annual mortgage credit",
        "medical_expenses_yen" => "Annual medical expenses",
        "insurance_deduction_yen" => "Insurance premium deduction",
        "other_income_yen" => "Other taxable income",
        "already_donated_yen" => "Already donated this year",
        "municipalities_count" | "towns_count" => "Number of municipalities",
        _ => key,
    }
}

pub(crate) fn is_explicitly_empty(body: &Value, key: &str) -> bool {
    matches!(body.get(key), Some(Value::String(s)) if s.trim().is_empty())
}

pub(crate) fn parse_validated_u64(
    body: &Value,
    key: &str,
    default: u64,
    min_val: u64,
    max_val: u64,
) -> ApiResult<u64> {
    if !is_present_non_empty(body, key) {
        return Ok(default);
    }
    let label = field_label(key);
    let min_disp = if key.contains("_yen") {
        format!("¥{}", format_yen(min_val))
    } else {
        min_val.to_string()
    };
    let max_disp = if key.contains("_yen") {
        format!("¥{}", format_yen(max_val))
    } else {
        max_val.to_string()
    };
    if has_negative_sign(body, key) {
        return Err(ApiError::bad_request(format!(
            "{label} must be between {min_disp} and {max_disp}."
        )));
    }
    let val = parse_strict_nonneg_u64(body, key).ok_or_else(|| {
        ApiError::bad_request(format!("{label} must be a valid non-negative integer."))
    })?;
    if !(min_val..=max_val).contains(&val) {
        return Err(ApiError::bad_request(format!(
            "{label} must be between {min_disp} and {max_disp}."
        )));
    }
    Ok(val)
}

pub(crate) fn parse_tax_year(body: &Value) -> ApiResult<u32> {
    let rules = crate::rules::calculator_rules_api()?;
    if !is_present_non_empty(body, "tax_year") {
        return Ok(rules.default_tax_year);
    }
    if has_negative_sign(body, "tax_year") {
        return Err(ApiError::bad_request("Invalid tax year. Use 2026 or 2025."));
    }
    if let Some(v) = parse_strict_nonneg_u64(body, "tax_year") {
        if let Ok(y) = u32::try_from(v) {
            if rules.take_home.supported_tax_years.contains(&y) {
                return Ok(y);
            }
        }
    }
    Err(ApiError::bad_request("Invalid tax year. Use 2026 or 2025."))
}

fn parse_inputs(body: &Value, rules: &crate::rules::CalculatorRules) -> ApiResult<TakeHomeInput> {
    if is_explicitly_empty(body, "annual_gross_yen") {
        return Err(ApiError::bad_request(
            "Annual gross compensation is required — enter an amount in yen (e.g. 5,000,000).",
        ));
    }
    let annual_gross_yen =
        parse_validated_u64(body, "annual_gross_yen", 5_000_000, 1, MAX_ANNUAL_GROSS_YEN)?;
    let bonus_annual_yen =
        parse_validated_u64(body, "bonus_annual_yen", 0, 0, MAX_ANNUAL_GROSS_YEN)?
            .min(annual_gross_yen);

    let pref_raw = parse_str(body, "prefecture")
        .or_else(|| parse_str(body, "pref"))
        .unwrap_or("tokyo");
    let prefecture = Prefecture::parse(pref_raw)?;
    let employment_mode =
        EmploymentMode::parse(parse_str(body, "employment_mode").unwrap_or("employee"))?;
    let age_40_to_64 = parse_bool(body, "age_40_to_64", false);
    let dependents_u64 = parse_validated_u64(body, "dependents", 0, 0, u64::from(MAX_DEPENDENTS))?;
    let dependents = u32::try_from(dependents_u64).unwrap_or(MAX_DEPENDENTS);
    let has_spouse = parse_bool(body, "has_spouse", false);
    let ideco_monthly_yen = parse_validated_u64(
        body,
        "ideco_monthly_yen",
        0,
        0,
        rules.take_home.ideco_freelancer_monthly_cap_yen,
    )?;
    if employment_mode == EmploymentMode::Employee
        && ideco_monthly_yen > rules.take_home.ideco_employee_monthly_cap_yen
    {
        return Err(ApiError::bad_request(
            "Monthly iDeCo contribution cannot exceed ¥23,000/mo in employee mode (max ¥23,000 without a corporate pension, or ¥20,000/¥12,000 with a corporate DB/DC plan; switch to freelancer mode for the ¥68,000/mo cap).",
        ));
    }
    let blue_return_650k = parse_bool(body, "blue_return_650k", true);
    let first_year_in_japan = parse_bool(body, "first_year_in_japan", false);
    let tax_year = parse_tax_year(body)?;

    Ok(TakeHomeInput {
        annual_gross_yen,
        bonus_annual_yen,
        prefecture,
        employment_mode,
        age_40_to_64,
        dependents,
        has_spouse,
        ideco_monthly_yen,
        blue_return_650k,
        first_year_in_japan,
        tax_year,
    })
}

fn breakdown_row(label: &str, jp: &str, annual_yen: u64, rate_note: String) -> Value {
    json!({
        "label": label,
        "japanese_label": jp,
        "annual_yen": annual_yen,
        "monthly_yen": (annual_yen as f64 / 12.0).round() as u64,
        "rate_note": rate_note,
    })
}

struct EmployeeSocialRates {
    health_rate: f64,
    child_rate: f64,
    care_rate: f64,
    ei_rate: f64,
    health_yen: u64,
    child_yen: u64,
    care_yen: u64,
    pension_yen: u64,
    ei_yen: u64,
}

fn build_employee_social_rows(input: &TakeHomeInput, rates: &EmployeeSocialRates) -> Vec<Value> {
    let mut rows = vec![breakdown_row(
        "Health Insurance (Kyokai Kenpo)",
        "健康保険（協会けんぽ）",
        rates.health_yen,
        format!(
            "{} FY{} employee rate {:.3}% (SMR cap ¥1,390,000/mo; bonus cap ¥5,730,000/yr)",
            input.prefecture.display_name(),
            input.tax_year,
            rates.health_rate * 100.0
        ),
    )];
    if rates.child_yen > 0 {
        rows.push(breakdown_row(
            "Child & Childcare Support",
            "子ども・子育て支援金",
            rates.child_yen,
            format!(
                "{:.3}% employee share (Apr 2026 national rate on health SMR & bonus base)",
                rates.child_rate * 100.0
            ),
        ));
    }
    if input.age_40_to_64 {
        rows.push(breakdown_row(
            "Nursing Care Insurance (Age 40–64)",
            "介護保険料",
            rates.care_yen,
            format!(
                "FY{} employee rate {:.3}% (applies ages 40–64 on health SMR & bonus base)",
                input.tax_year,
                rates.care_rate * 100.0
            ),
        ));
    }
    rows.push(breakdown_row(
        "Employees' Pension (Kosei Nenkin)",
        "厚生年金保険料",
        rates.pension_yen,
        "9.15% employee share (SMR cap ¥650,000/mo; bonus cap ¥1.5M/payment, up to ¥4.5M/yr)"
            .to_string(),
    ));
    rows.push(breakdown_row(
        "Employment Insurance",
        "雇用保険料",
        rates.ei_yen,
        format!(
            "FY{} general employee rate {:.2}% on total gross pay",
            input.tax_year,
            rates.ei_rate * 100.0
        ),
    ));
    rows
}

fn compute_employee_social(
    input: &TakeHomeInput,
    rules: &crate::rules::CalculatorRules,
) -> SocialInsuranceBreakdown {
    let caps = &rules.take_home.social_insurance_caps;
    let regular_annual = input
        .annual_gross_yen
        .saturating_sub(input.bonus_annual_yen);
    let monthly_salary = (regular_annual as f64) / 12.0;
    let bonus = input.bonus_annual_yen as f64;

    let health_base = monthly_salary.min(caps.health_smr_monthly_cap_yen) * 12.0
        + bonus.min(caps.health_bonus_annual_cap_yen);
    let pension_base = monthly_salary.min(caps.pension_smr_monthly_cap_yen) * 12.0
        + bonus.min(caps.pension_bonus_annual_cap_yen);

    let yr = rules.year_rules(input.tax_year);
    let health_rate = rules.kenpo_employee_rate(input.prefecture.as_str(), input.tax_year);
    let child_rate = yr.map_or(0.0, |y| y.child_support_employee_rate);
    let care_rate = if input.age_40_to_64 {
        yr.map_or(0.0, |y| y.nursing_care_employee_rate)
    } else {
        0.0
    };
    let ei_rate = yr.map_or(0.0, |y| y.employment_insurance_employee_rate);

    let rates = EmployeeSocialRates {
        health_rate,
        child_rate,
        care_rate,
        ei_rate,
        health_yen: (health_base * health_rate).round() as u64,
        child_yen: (health_base * child_rate).round() as u64,
        care_yen: (health_base * care_rate).round() as u64,
        pension_yen: (pension_base * caps.kosei_nenkin_employee_rate).round() as u64,
        ei_yen: ((input.annual_gross_yen as f64) * ei_rate).round() as u64,
    };
    let total_yen =
        rates.health_yen + rates.child_yen + rates.care_yen + rates.pension_yen + rates.ei_yen;
    let rows = build_employee_social_rows(input, &rates);

    SocialInsuranceBreakdown { total_yen, rows }
}

fn compute_freelancer_social(
    input: &TakeHomeInput,
    business_income_yen: u64,
    rules: &crate::rules::CalculatorRules,
) -> SocialInsuranceBreakdown {
    let pension_monthly = rules
        .year_rules(input.tax_year)
        .map_or(0, |y| y.national_pension_monthly_yen);
    let pension_yen = pension_monthly * 12;

    let nhi = &rules.take_home.freelancer_nhi_benchmark;
    let assessable =
        business_income_yen.saturating_sub(nhi.assessable_basic_deduction_yen) as f64;
    let medical_support = (assessable * nhi.medical_support_rate + nhi.medical_support_base_yen)
        .round()
        .min(nhi.medical_support_cap_yen) as u64;
    let care = if input.age_40_to_64 {
        (assessable * nhi.care_rate + nhi.care_base_yen)
            .round()
            .min(nhi.care_cap_yen) as u64
    } else {
        0
    };
    let nhi_yen = (medical_support + care).min(nhi.total_nhi_cap_yen);

    let nhi_note = if input.age_40_to_64 {
        "Kanto benchmark NHI estimate (~10.5% + ¥65k base, +2.4% / ¥17k nursing care age 40–64, ¥1,090,000 cap) — verify exact municipal NHI/tax rates with your city office"
    } else {
        "Kanto benchmark NHI estimate (~10.5% of net income over ¥430k + ¥65k base, ¥920,000 cap) — verify exact municipal NHI/tax rates with your city office"
    };

    let rows = vec![
        breakdown_row(
            "National Health Insurance (Benchmark Est.)",
            "国民健康保険料（関東目安）",
            nhi_yen,
            nhi_note.to_string(),
        ),
        breakdown_row(
            "National Pension (Category 1)",
            "国民年金保険料",
            pension_yen,
            format!(
                "FY{} statutory flat premium ¥{}/mo × 12 months",
                input.tax_year,
                format_yen(pension_monthly)
            ),
        ),
    ];

    SocialInsuranceBreakdown {
        total_yen: nhi_yen + pension_yen,
        rows,
    }
}

pub(crate) fn estimate_social_insurance_yen(
    annual_gross_yen: u64,
    bonus_annual_yen: u64,
    prefecture: Prefecture,
    employment_mode: EmploymentMode,
    age_40_to_64: bool,
    blue_return_650k: bool,
    tax_year: u32,
) -> u64 {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return 0;
    };
    let synthetic = TakeHomeInput {
        annual_gross_yen,
        bonus_annual_yen,
        prefecture,
        employment_mode,
        age_40_to_64,
        dependents: 0,
        has_spouse: false,
        ideco_monthly_yen: 0,
        blue_return_650k,
        first_year_in_japan: false,
        tax_year,
    };
    match employment_mode {
        EmploymentMode::Employee => compute_employee_social(&synthetic, rules).total_yen,
        EmploymentMode::Freelancer => {
            let earned_ded = if blue_return_650k {
                rules
                    .take_home
                    .blue_return_etax_deduction_yen
                    .min(annual_gross_yen)
            } else {
                0
            };
            let biz = annual_gross_yen.saturating_sub(earned_ded);
            compute_freelancer_social(&synthetic, biz, rules).total_yen
        }
    }
}

pub(crate) fn employment_income_deduction(salary: u64, tax_year: u32) -> u64 {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return 0;
    };
    employment_income_deduction_with(rules, salary, tax_year)
}

fn employment_income_deduction_with(
    rules: &crate::rules::CalculatorRules,
    salary: u64,
    tax_year: u32,
) -> u64 {
    let Some(yr) = rules.year_rules(tax_year) else {
        return 0;
    };
    if salary <= yr.employment_deduction_min_cutoff_yen {
        return yr.employment_deduction_min_yen.min(salary);
    }
    for b in &rules.take_home.employment_income_deduction_brackets {
        if salary <= b.max_inclusive_yen {
            return ((salary as f64) * b.rate + b.offset_yen).round() as u64;
        }
    }
    rules.take_home.employment_income_deduction_cap_yen
}

pub(crate) fn basic_deduction_income_tax(total_income: u64, tax_year: u32) -> u64 {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return 0;
    };
    basic_deduction_income_tax_with(rules, total_income, tax_year)
}

fn basic_deduction_income_tax_with(
    rules: &crate::rules::CalculatorRules,
    total_income: u64,
    tax_year: u32,
) -> u64 {
    rules
        .year_rules(tax_year)
        .and_then(|yr| {
            yr.basic_deduction_income_tax_tiers
                .iter()
                .find(|t| total_income <= t.max_inclusive_yen)
        })
        .map_or(0, |t| t.deduction_yen)
}

pub(crate) fn basic_deduction_resident_tax(total_income: u64) -> u64 {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return 0;
    };
    basic_deduction_resident_tax_with(rules, total_income)
}

fn basic_deduction_resident_tax_with(
    rules: &crate::rules::CalculatorRules,
    total_income: u64,
) -> u64 {
    rules
        .take_home
        .resident_tax
        .basic_deduction_tiers
        .iter()
        .find(|t| total_income <= t.max_inclusive_yen)
        .map_or(0, |t| t.deduction_yen)
}

pub(crate) fn spouse_deduction(has_spouse: bool, total_income: u64) -> (u64, u64) {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return (0, 0);
    };
    spouse_deduction_with(rules, has_spouse, total_income)
}

fn spouse_deduction_with(
    rules: &crate::rules::CalculatorRules,
    has_spouse: bool,
    total_income: u64,
) -> (u64, u64) {
    let sp = &rules.take_home.spouse_deduction;
    if !has_spouse || total_income > sp.max_eligible_total_income_yen {
        return (0, 0);
    }
    sp.tiers
        .iter()
        .find(|t| total_income <= t.max_inclusive_yen)
        .map_or((0, 0), |t| (t.income_tax_yen, t.resident_tax_yen))
}

fn compute_deductions(
    input: &TakeHomeInput,
    rules: &crate::rules::CalculatorRules,
) -> TaxDeductions {
    let th = &rules.take_home;
    let earned_deduction_yen = match input.employment_mode {
        EmploymentMode::Employee => {
            employment_income_deduction_with(rules, input.annual_gross_yen, input.tax_year)
        }
        EmploymentMode::Freelancer => {
            if input.blue_return_650k {
                th.blue_return_etax_deduction_yen
                    .min(input.annual_gross_yen)
            } else {
                0
            }
        }
    };
    let total_income_yen = input.annual_gross_yen.saturating_sub(earned_deduction_yen);
    let ideco_annual_yen = input.ideco_monthly_yen * 12;
    let basic_it_yen = basic_deduction_income_tax_with(rules, total_income_yen, input.tax_year);
    let basic_rt_yen = basic_deduction_resident_tax_with(rules, total_income_yen);
    let (spouse_it_yen, spouse_rt_yen) =
        spouse_deduction_with(rules, input.has_spouse, total_income_yen);
    let dependent_it_yen = u64::from(input.dependents) * th.dependent_deduction_income_tax_yen;
    let dependent_rt_yen = u64::from(input.dependents) * th.dependent_deduction_resident_tax_yen;

    TaxDeductions {
        earned_deduction_yen,
        total_income_yen,
        ideco_annual_yen,
        basic_it_yen,
        basic_rt_yen,
        spouse_it_yen,
        spouse_rt_yen,
        dependent_it_yen,
        dependent_rt_yen,
    }
}

pub(crate) fn income_tax_bracket(taxable_yen: u64) -> (f64, u64) {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return (0.0, 0);
    };
    income_tax_bracket_with(rules, taxable_yen)
}

fn income_tax_bracket_with(
    rules: &crate::rules::CalculatorRules,
    taxable_yen: u64,
) -> (f64, u64) {
    if taxable_yen == 0 {
        return (0.0, 0);
    }
    for b in &rules.take_home.income_tax_brackets {
        if b.max_inclusive_yen.is_none_or(|cap| taxable_yen <= cap) {
            return (b.rate, b.deduction_yen);
        }
    }
    (0.0, 0)
}

pub(crate) fn compute_furusato_caps(
    resident_income_levy_yen: u64,
    marginal_rate: f64,
) -> (u64, u64, u64) {
    let Ok(rules) = crate::rules::try_calculator_rules() else {
        return (0, 0, 0);
    };
    compute_furusato_caps_with(rules, resident_income_levy_yen, marginal_rate)
}

fn compute_furusato_caps_with(
    rules: &crate::rules::CalculatorRules,
    resident_income_levy_yen: u64,
    marginal_rate: f64,
) -> (u64, u64, u64) {
    if resident_income_levy_yen == 0 {
        return (0, 0, 0);
    }
    let fn_rules = &rules.furusato;
    let th_rules = &rules.take_home;
    let denom = fn_rules.formula_base_offset - marginal_rate * th_rules.income_tax_surtax_multiplier;
    let hard_cap = ((resident_income_levy_yen as f64) * fn_rules.resident_levy_cap_ratio / denom
        + (fn_rules.self_burden_yen as f64))
        .floor() as u64;
    let unit = fn_rules.safe_round_unit_yen.max(1);
    let safe_cap = (hard_cap.saturating_sub(fn_rules.safe_buffer_yen) / unit) * unit;
    let net_cost = if hard_cap > fn_rules.self_burden_yen {
        fn_rules.self_burden_yen
    } else {
        0
    };
    (safe_cap, hard_cap, net_cost)
}

fn compute_taxes(
    ded: &TaxDeductions,
    social_yen: u64,
    input: &TakeHomeInput,
    rules: &crate::rules::CalculatorRules,
) -> TaxResult {
    let th = &rules.take_home;
    let rt = &th.resident_tax;
    let it_deductions = social_yen
        .saturating_add(ded.ideco_annual_yen)
        .saturating_add(ded.basic_it_yen)
        .saturating_add(ded.spouse_it_yen)
        .saturating_add(ded.dependent_it_yen);
    let taxable_income_it_yen =
        (ded.total_income_yen.saturating_sub(it_deductions) / 1_000) * 1_000;
    let (marginal_rate, bracket_sub) = income_tax_bracket_with(rules, taxable_income_it_yen);
    let base_tax = ((taxable_income_it_yen as f64) * marginal_rate - (bracket_sub as f64)).max(0.0);
    let income_tax_yen = (base_tax * th.income_tax_surtax_multiplier).floor() as u64;

    let rt_deductions = social_yen
        .saturating_add(ded.ideco_annual_yen)
        .saturating_add(ded.basic_rt_yen)
        .saturating_add(ded.spouse_rt_yen)
        .saturating_add(ded.dependent_rt_yen);
    let taxable_income_rt_yen =
        (ded.total_income_yen.saturating_sub(rt_deductions) / 1_000) * 1_000;
    let resident_income_levy_yen =
        ((taxable_income_rt_yen as f64) * rt.income_levy_rate).floor() as u64;

    let non_taxable_floor = rt.non_taxable_single_floor_yen
        + u64::from(input.has_spouse) * rt.non_taxable_dependent_step_yen
        + u64::from(input.dependents) * rt.non_taxable_dependent_step_yen;
    let resident_per_capita_yen =
        if ded.total_income_yen <= non_taxable_floor && resident_income_levy_yen == 0 {
            0
        } else {
            rt.per_capita_yen
        };
    let resident_tax_yen = resident_income_levy_yen + resident_per_capita_yen;

    let (furusato_safe_cap_yen, furusato_hard_cap_yen, furusato_net_cost_yen) =
        compute_furusato_caps_with(rules, resident_income_levy_yen, marginal_rate);

    TaxResult {
        income_tax_yen,
        marginal_rate,
        taxable_income_it_yen,
        resident_income_levy_yen,
        resident_per_capita_yen,
        resident_tax_yen,
        taxable_income_rt_yen,
        furusato_safe_cap_yen,
        furusato_hard_cap_yen,
        furusato_net_cost_yen,
    }
}

fn round_one_decimal(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

fn compute_ratio_bars(gross: u64, total_tax: u64, social: u64) -> (f64, f64, f64) {
    if gross == 0 {
        return (0.0, 0.0, 0.0);
    }
    let total_ded = total_tax.saturating_add(social);
    if total_ded >= gross {
        let tax_pct = round_one_decimal((total_tax as f64 / total_ded as f64) * 100.0);
        let social_pct = round_one_decimal((100.0 - tax_pct).max(0.0));
        return (0.0, tax_pct, social_pct);
    }
    let tax_pct = round_one_decimal((total_tax as f64 / gross as f64) * 100.0);
    let social_pct = round_one_decimal((social as f64 / gross as f64) * 100.0);
    let net_pct = round_one_decimal((100.0 - tax_pct - social_pct).max(0.0));
    (net_pct, tax_pct, social_pct)
}

fn build_verdict(
    input: &TakeHomeInput,
    annual_net_yen: u64,
    total_deductions_yen: u64,
    eff_pct: f64,
) -> Value {
    let monthly_net = (annual_net_yen as f64 / 12.0).round() as u64;
    let tone = if total_deductions_yen > input.annual_gross_yen {
        "critical"
    } else if eff_pct > 35.0 {
        "high"
    } else if eff_pct > 25.0 {
        "elevated"
    } else {
        "low"
    };
    let headline = format!(
        "Estimated annual take-home: ¥{} (¥{}/mo, {eff_pct:.1}% effective deduction)",
        format_yen(annual_net_yen),
        format_yen(monthly_net)
    );
    let detail = if input.first_year_in_japan {
        "Includes Year-2 annualized Resident Tax in steady-state net pay so June billing won't blindside you (Year-1 paycheck Resident Tax is ¥0)."
    } else if input.employment_mode == EmploymentMode::Freelancer {
        "Freelancer estimate uses Kanto benchmark NHI and statutory National Pension; verify exact municipal NHI/tax rates with your city office."
    } else {
        "Calculated with 2026/2025 Income Tax brackets, Resident Tax, and Kanto Kyokai Kenpo / Kosei Nenkin caps."
    };
    json!({
        "tone": tone,
        "headline": headline,
        "detail": detail,
    })
}

fn build_warnings(
    input: &TakeHomeInput,
    tax: &TaxResult,
    total_deductions_yen: u64,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if input.first_year_in_japan {
        warnings.push(format!(
            "First-year Resident Tax lag: Municipal Resident Tax (住民税) is billed in arrears starting June of your second year in Japan. Your Year-1 paycheck withholding is ¥0, while the Year-2 annualized estimate shown here is ¥{}/yr.",
            format_yen(tax.resident_tax_yen)
        ));
    }
    if input.employment_mode == EmploymentMode::Freelancer {
        warnings.push(
            "Freelancer NHI & tax note: National Health Insurance varies by ward/city — verify exact municipal NHI/tax rates with your city office. Because sole proprietors file Kakutei Shinkoku, declare Furusato Nozei on your annual return rather than using One-Stop Exception forms."
                .to_string(),
        );
        warnings.push(
            "Individual Enterprise Tax (個人事業税) not modeled: Most statutory sole-proprietor trades owe ~5% prefectural enterprise tax on business income over ¥2,900,000/yr (before Blue Return deduction) — verify trade status with your prefectural tax office."
                .to_string(),
        );
        if input.blue_return_650k {
            warnings.push(
                "Blue Return ¥650,000 e-Tax requirement: Claiming the full ¥650,000 deduction requires double-entry bookkeeping AND e-Tax filing (or approved electronic ledger); paper Blue Return filing is capped at ¥550,000."
                    .to_string(),
            );
        }
    } else {
        if input.bonus_annual_yen > 0 {
            warnings.push(
                "Bonus social insurance caps applied: Health/Nursing/Child Support cap at ¥5,730,000/yr bonus; Kosei Nenkin caps at ¥1,500,000 per bonus payment (up to ¥4,500,000/yr)."
                    .to_string(),
            );
        }
        if input.ideco_monthly_yen > 0 {
            warnings.push(
                "Employee iDeCo cap note: Employees without a corporate pension may contribute up to ¥23,000/mo; if enrolled in a corporate DB/DC pension plan, statutory limits drop to ¥20,000/mo (DC-only) or ¥12,000/mo (with DB) — verify your company plan limit."
                    .to_string(),
            );
        }
    }
    if input.dependents > 0 {
        warnings.push(
            "Dependents age tiers: Only dependents aged 16+ qualify for the modeled ¥380,000 Income Tax / ¥330,000 Resident Tax deduction. Children aged 0–15 receive ¥0 tax deduction (replaced by Child Allowance), while ages 19–22 qualify for ¥630,000 Income Tax / ¥450,000 Resident Tax deductions."
                .to_string(),
        );
    }
    if input.tax_year == 2026 {
        warnings.push(
            "2026 Income Tax & FY2026 social rules active: uses 2026 Income Tax brackets, ¥1,040,000 Basic Deduction (<=¥4.89M net income), ¥740,000 minimum Employment Income Deduction, Apr 2026 Child & Childcare Support (0.115% employee), FY2026 Kyokai Kenpo rates, and 0.50% Employment Insurance. Resident Tax timing note: FY2026 Resident Tax (billed June 2026 on 2025 income) uses the ¥650,000 minimum Employment Income Deduction, while the ¥740,000 minimum starts in FY2027 Resident Tax (on 2026 income)."
                .to_string(),
        );
    } else {
        warnings.push(
            "2025 Income Tax & FY2025 comparison mode: uses 2025 Income Tax brackets and Basic/Employment Deductions (¥950k max basic, ¥650k min employment — matching FY2026 Resident Tax on 2025 income), FY2025 Kyokai Kenpo rates, ¥17,510/mo National Pension, and 0.55% Employment Insurance."
                .to_string(),
        );
    }
    if total_deductions_yen > input.annual_gross_yen {
        warnings.push(
            "Estimated fixed social insurance premiums exceed entered gross income; low-income residents can apply at city hall or the pension office for National Pension exemption (免除) or NHI reductions (軽減)."
                .to_string(),
        );
    }
    warnings.push(
        "Verify current withholding, municipal NHI/tax rates, and deduction eligibility directly with your employer payroll desk, NTA, or city office."
            .to_string(),
    );
    warnings
}

fn build_related_guides(mode: EmploymentMode) -> Vec<Value> {
    let mut guides = vec![
        json!({
            "slug": "taxes-kakutei-shinkoku-banking-kanto",
            "title": "Income Tax (Kakutei Shinkoku), Resident Tax, Asset Reporting & Banking Basics in Kanto"
        }),
        json!({
            "slug": "furusato-nozei-medical-deductions-gift-tax-kanto",
            "title": "Hometown Tax (Furusato Nozei), Medical Expense Deductions, Overseas Dependents & Gift/Inheritance Tax"
        }),
        json!({
            "slug": "nisa-ideco-pensions-retirement-kanto",
            "title": "New NISA, iDeCo Retirement Accounts, Public Pensions & Social Security Treaties in Japan"
        }),
    ];
    if mode == EmploymentMode::Freelancer {
        guides.push(json!({
            "slug": "freelancing-sole-proprietor-kk-gk-kanto",
            "title": "Freelancing (Sole Proprietor), Blue Tax Return, Invoice System & Starting a Company in Kanto"
        }));
    }
    guides
}

fn build_furusato_guide(input: &TakeHomeInput, tax: &TaxResult) -> Value {
    let mut notes = vec![
        "Safe cap adds a ¥4,000 buffer below the statutory formula cap and rounds down to ¥1,000 to protect against small deduction shifts.".to_string(),
        "Actual limits shift with housing-loan credits (住宅ローン控除), medical deductions, iDeCo, and dependents — verify before donating.".to_string(),
    ];
    if input.employment_mode == EmploymentMode::Freelancer {
        notes.push(
            "As a freelancer filing Kakutei Shinkoku by Mar 15, include donation receipts on your tax return (do not rely on One-Stop forms)."
                .to_string(),
        );
    }
    json!({
        "safe_cap_yen": tax.furusato_safe_cap_yen,
        "hard_cap_yen": tax.furusato_hard_cap_yen,
        "net_self_burden_yen": tax.furusato_net_cost_yen,
        "marginal_income_tax_rate_pct": round_one_decimal(tax.marginal_rate * 100.0),
        "resident_tax_income_levy_yen": tax.resident_income_levy_yen,
        "one_stop_deadline": "January 10 of the following year (employees only, <= 5 municipalities, no Kakutei Shinkoku)",
        "kakutei_shinkoku_deadline": "March 15 of the following year (required for >= 6 municipalities or freelancers)",
        "notes": notes,
    })
}

fn build_breakdown_rows(
    input: &TakeHomeInput,
    tax: &TaxResult,
    social: SocialInsuranceBreakdown,
) -> Vec<Value> {
    let rt_label = if input.first_year_in_japan {
        "Resident Tax (Year-2 Annualized Est.)"
    } else {
        "Resident Tax (Income Levy + Per-Capita)"
    };
    let rt_suffix = if input.first_year_in_japan {
        " — Year-1 is ¥0; kicks in June Year 2"
    } else {
        ""
    };
    let mut rows = vec![
        breakdown_row(
            "National Income Tax (+2.1% Surtax)",
            "所得税・復興特別所得税",
            tax.income_tax_yen,
            format!(
                "{} Income Tax marginal bracket {:.0}% on ¥{} taxable income (×1.021 surtax)",
                input.tax_year,
                tax.marginal_rate * 100.0,
                format_yen(tax.taxable_income_it_yen)
            ),
        ),
        breakdown_row(
            rt_label,
            "住民税（所得割10%＋均等割・森林環境税）",
            tax.resident_tax_yen,
            format!(
                "10% of ¥{} taxable income (¥{}) + ¥{} per-capita{rt_suffix}",
                format_yen(tax.taxable_income_rt_yen),
                format_yen(tax.resident_income_levy_yen),
                format_yen(tax.resident_per_capita_yen),
            ),
        ),
    ];
    rows.extend(social.rows);
    rows
}

fn build_inputs_json(input: &TakeHomeInput) -> Value {
    json!({
        "annual_gross_yen": input.annual_gross_yen,
        "bonus_annual_yen": input.bonus_annual_yen,
        "prefecture": input.prefecture.as_str(),
        "employment_mode": input.employment_mode.as_str(),
        "age_40_to_64": input.age_40_to_64,
        "dependents": input.dependents,
        "has_spouse": input.has_spouse,
        "ideco_monthly_yen": input.ideco_monthly_yen,
        "blue_return_650k": input.blue_return_650k,
        "first_year_in_japan": input.first_year_in_japan,
        "tax_year": input.tax_year,
    })
}

/// Calculate Japan 2025/2026 Income Tax, Resident Tax, social insurance, take-home pay, and Furusato Nozei cap.
pub fn calculate_take_home(body: &Value) -> ApiResult<Value> {
    let rules = crate::rules::calculator_rules_api()?;
    let input = parse_inputs(body, rules)?;
    let ded = compute_deductions(&input, rules);
    let social = match input.employment_mode {
        EmploymentMode::Employee => compute_employee_social(&input, rules),
        EmploymentMode::Freelancer => {
            compute_freelancer_social(&input, ded.total_income_yen, rules)
        }
    };
    let tax = compute_taxes(&ded, social.total_yen, &input, rules);

    let total_tax = tax.income_tax_yen.saturating_add(tax.resident_tax_yen);
    let total_deductions_yen = total_tax.saturating_add(social.total_yen);
    let annual_net_yen = input.annual_gross_yen.saturating_sub(total_deductions_yen);
    let monthly_net_yen = (annual_net_yen as f64 / 12.0).round() as u64;
    let effective_deduction_pct = if input.annual_gross_yen == 0 {
        0.0
    } else {
        round_one_decimal((total_deductions_yen as f64 / input.annual_gross_yen as f64) * 100.0)
            .min(100.0)
    };
    let (net_pct, tax_pct, social_pct) =
        compute_ratio_bars(input.annual_gross_yen, total_tax, social.total_yen);

    let warnings = build_warnings(&input, &tax, total_deductions_yen);
    let social_total = social.total_yen;
    let breakdown = build_breakdown_rows(&input, &tax, social);

    Ok(json!({
        "tool": "take-home",
        "inputs": build_inputs_json(&input),
        "summary": {
            "annual_gross_yen": input.annual_gross_yen,
            "annual_net_yen": annual_net_yen,
            "monthly_net_yen": monthly_net_yen,
            "effective_deduction_pct": effective_deduction_pct,
            "total_deductions_yen": total_deductions_yen,
            "income_tax_yen": tax.income_tax_yen,
            "resident_tax_yen": tax.resident_tax_yen,
            "social_insurance_yen": social_total,
            "furusato_safe_cap_yen": tax.furusato_safe_cap_yen,
            "furusato_hard_cap_yen": tax.furusato_hard_cap_yen,
            "furusato_net_cost_yen": tax.furusato_net_cost_yen,
        },
        "deductions_applied": {
            "earned_income_deduction_yen": ded.earned_deduction_yen,
            "total_income_yen": ded.total_income_yen,
            "basic_deduction_it_yen": ded.basic_it_yen,
            "basic_deduction_rt_yen": ded.basic_rt_yen,
            "spouse_deduction_it_yen": ded.spouse_it_yen,
            "dependent_deduction_it_yen": ded.dependent_it_yen,
            "ideco_annual_yen": ded.ideco_annual_yen,
            "social_insurance_deduction_yen": social_total,
        },
        "ratio_bars": { "net_pct": net_pct, "tax_pct": tax_pct, "social_pct": social_pct },
        "verdict": build_verdict(&input, annual_net_yen, total_deductions_yen, effective_deduction_pct),
        "breakdown": breakdown,
        "furusato_guide": build_furusato_guide(&input, &tax),
        "warnings": warnings,
        "related_guides": build_related_guides(input.employment_mode),
        "official_sources": crate::rules::CalculatorRules::sources_to_json(&rules.take_home.official_sources),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::is_authoritative_url;

    #[test]
    fn default_five_million_tokyo_fy2026_employee_matches_statutory_math() {
        let res = calculate_take_home(&json!({})).unwrap();
        let summary = &res["summary"];

        assert_eq!(summary["annual_gross_yen"], 5_000_000);
        // Social: 4.925% (246,250) + 0.115% (5,750) + 9.15% (457,500) + 0.50% (25,000) = 734,500
        assert_eq!(summary["social_insurance_yen"], 734_500);
        // FY2026 Basic = 1,040,000, Employment = 1,440,000 -> total_income = 3,560,000
        // Taxable IT = 3,560,000 - 734,500 - 1,040,000 = 1,785,500 -> 1,785,000 @ 5% * 1.021 = 91,124
        assert_eq!(summary["income_tax_yen"], 91_124);
        // Taxable RT = 3,560,000 - 734,500 - 430,000 = 2,395,500 -> 2,395,000 -> 239,500 + 5,000
        assert_eq!(summary["resident_tax_yen"], 244_500);
        assert_eq!(summary["total_deductions_yen"], 1_070_124);
        assert_eq!(summary["annual_net_yen"], 3_929_876);
        assert_eq!(summary["furusato_hard_cap_yen"], 58_422);
        assert_eq!(summary["furusato_safe_cap_yen"], 54_000);
        assert_eq!(summary["furusato_net_cost_yen"], 2_000);

        let ratio = &res["ratio_bars"];
        let sum = ratio["net_pct"].as_f64().unwrap()
            + ratio["tax_pct"].as_f64().unwrap()
            + ratio["social_pct"].as_f64().unwrap();
        assert!((sum - 100.0).abs() < 0.25);
    }

    #[test]
    fn fy2026_vs_fy2025_reduces_income_tax_and_adds_child_support() {
        let fy26 = calculate_take_home(&json!({ "annual_gross_yen": 5_000_000, "tax_year": 2026 }))
            .unwrap();
        let fy25 = calculate_take_home(&json!({ "annual_gross_yen": 5_000_000, "tax_year": 2025 }))
            .unwrap();

        // FY2025 Basic Deduction for 3,560,000 is 680,000 (vs 1,040,000 in FY2026)
        assert_eq!(
            fy25["deductions_applied"]["basic_deduction_it_yen"],
            680_000
        );
        assert_eq!(
            fy26["deductions_applied"]["basic_deduction_it_yen"],
            1_040_000
        );
        assert!(
            fy26["summary"]["income_tax_yen"].as_u64().unwrap()
                < fy25["summary"]["income_tax_yen"].as_u64().unwrap()
        );

        // FY2026 includes 0.115% Child Support whereas FY2025 does not
        assert!(fy26["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["label"] == "Child & Childcare Support"));
        assert!(!fy25["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["label"] == "Child & Childcare Support"));
    }

    #[test]
    fn fy2026_tax_free_ceiling_at_1780k_has_zero_income_tax() {
        let res = calculate_take_home(&json!({
            "annual_gross_yen": 1_780_000,
            "tax_year": 2026
        }))
        .unwrap();
        assert_eq!(
            res["deductions_applied"]["earned_income_deduction_yen"],
            740_000
        );
        assert_eq!(
            res["deductions_applied"]["basic_deduction_it_yen"],
            1_040_000
        );
        assert_eq!(res["summary"]["income_tax_yen"], 0);
    }

    #[test]
    fn high_earner_hits_kosei_nenkin_and_kenpo_smr_caps_and_bonus_caps() {
        let high_no_bonus = calculate_take_home(&json!({
            "annual_gross_yen": 20_000_000,
            "prefecture": "kanagawa",
            "age_40_to_64": true
        }))
        .unwrap();
        // Monthly = 1,666,667 -> Pension SMR capped at 650,000/mo * 12 * 9.15% = 713,700
        // Health SMR capped at 1,390,000/mo * 12 = 16,680,000
        let pension_row = high_no_bonus["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["label"].as_str().unwrap().contains("Kosei Nenkin"))
            .unwrap();
        assert_eq!(pension_row["annual_yen"], 713_700);
        assert!(high_no_bonus["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["label"].as_str().unwrap().contains("Nursing Care")));

        // Splitting 20M into 12M salary + 8M bonus hits 5.73M health bonus cap & 4.5M pension bonus cap
        let with_bonus = calculate_take_home(&json!({
            "annual_gross_yen": 20_000_000,
            "bonus_annual_yen": 8_000_000,
            "prefecture": "saitama"
        }))
        .unwrap();
        assert!(with_bonus["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("5,730,000")));
    }

    #[test]
    fn freelancer_mode_uses_national_pension_blue_return_and_city_office_disclaimer() {
        let res = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "employment_mode": "freelancer",
            "blue_return_650k": true,
            "ideco_monthly_yen": 68_000,
            "tax_year": 2026
        }))
        .unwrap();
        assert_eq!(
            res["deductions_applied"]["earned_income_deduction_yen"],
            650_000
        );
        assert_eq!(res["deductions_applied"]["ideco_annual_yen"], 68_000 * 12);
        let pension_row = res["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["label"].as_str().unwrap().contains("National Pension"))
            .unwrap();
        assert_eq!(pension_row["annual_yen"], 17_920 * 12);
        let warnings_joined = res["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            warnings_joined.contains("verify exact municipal NHI/tax rates with your city office")
        );
    }

    #[test]
    fn first_year_and_dependents_and_furusato_behave_accurately() {
        let single = calculate_take_home(&json!({
            "annual_gross_yen": 7_000_000,
            "first_year_in_japan": true
        }))
        .unwrap();
        let with_family = calculate_take_home(&json!({
            "annual_gross_yen": 7_000_000,
            "has_spouse": true,
            "dependents": 2
        }))
        .unwrap();
        assert!(single["warnings"].as_array().unwrap().iter().any(|w| w
            .as_str()
            .unwrap()
            .contains("Year-1 paycheck withholding is ¥0")));
        assert!(single["summary"]["resident_tax_yen"].as_u64().unwrap() > 0);
        assert!(
            with_family["summary"]["income_tax_yen"].as_u64().unwrap()
                < single["summary"]["income_tax_yen"].as_u64().unwrap()
        );
        assert!(
            with_family["summary"]["furusato_safe_cap_yen"]
                .as_u64()
                .unwrap()
                < single["summary"]["furusato_safe_cap_yen"].as_u64().unwrap()
        );
    }

    #[test]
    fn validation_rejects_out_of_range_and_invalid_enums_and_all_sources_are_authoritative() {
        assert!(calculate_take_home(&json!({ "annual_gross_yen": 0 })).is_err());
        assert!(calculate_take_home(&json!({ "annual_gross_yen": 500_000_001 })).is_err());
        assert!(calculate_take_home(&json!({ "annual_gross_yen": -100 })).is_err());
        assert!(calculate_take_home(&json!({ "prefecture": "hokkaido" })).is_err());
        let osaka = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "prefecture": "osaka",
            "tax_year": 2026
        }))
        .unwrap();
        let kyoto = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "prefecture": "kyoto",
            "tax_year": 2026
        }))
        .unwrap();
        let hyogo = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "prefecture": "hyogo",
            "tax_year": 2026
        }))
        .unwrap();
        assert!(
            kyoto["summary"]["social_insurance_yen"].as_u64().unwrap()
                < hyogo["summary"]["social_insurance_yen"].as_u64().unwrap()
        );
        assert!(
            hyogo["summary"]["social_insurance_yen"].as_u64().unwrap()
                < osaka["summary"]["social_insurance_yen"].as_u64().unwrap()
        );
        assert!(calculate_take_home(&json!({ "employment_mode": "director" })).is_err());
        assert!(calculate_take_home(&json!({ "tax_year": 2024 })).is_err());

        let ok = calculate_take_home(&json!({})).unwrap();
        for src in ok["official_sources"].as_array().unwrap() {
            let url = src["url"].as_str().unwrap();
            assert!(is_authoritative_url(url), "Unapproved URL: {url}");
        }
        let breakdown_sum: u64 = ok["breakdown"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["annual_yen"].as_u64())
            .sum();
        assert_eq!(
            breakdown_sum,
            ok["summary"]["total_deductions_yen"].as_u64().unwrap()
        );
    }

    #[test]
    fn kanto_prefectures_apply_distinct_kenpo_rates_and_string_forms_parse() {
        let chiba = calculate_take_home(&json!({
            "annual_gross_yen": "6,000,000",
            "prefecture": "chiba",
            "tax_year": "2026"
        }))
        .unwrap();
        let kanagawa = calculate_take_home(&json!({
            "annual_gross_yen": "6000000",
            "prefecture": "kanagawa",
            "tax_year": "2026"
        }))
        .unwrap();
        assert!(
            chiba["summary"]["social_insurance_yen"].as_u64().unwrap()
                < kanagawa["summary"]["social_insurance_yen"]
                    .as_u64()
                    .unwrap()
        );
    }

    #[test]
    fn rejects_negative_or_invalid_dependents_and_ideco_and_enforces_employee_cap() {
        for bad in [
            json!({ "dependents": "-3" }),
            json!({ "dependents": -3 }),
            json!({ "dependents": 16 }),
            json!({ "dependents": "2.5" }),
            json!({ "ideco_monthly_yen": "-20000" }),
            json!({ "ideco_monthly_yen": -20000 }),
            json!({ "ideco_monthly_yen": "20000abc" }),
            json!({ "employment_mode": "employee", "ideco_monthly_yen": 25_000 }),
            json!({ "ideco_monthly_yen": 68_000 }),
        ] {
            let err = calculate_take_home(&bad).unwrap_err();
            assert_eq!(err.status, 400, "Expected 400 for {bad}");
        }

        let emp_ideco = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "employment_mode": "employee",
            "ideco_monthly_yen": 23_000,
            "dependents": 1
        }))
        .unwrap();
        assert_eq!(emp_ideco["deductions_applied"]["ideco_annual_yen"], 276_000);
        let emp_warnings = emp_ideco["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(emp_warnings.contains("¥20,000"));
        assert!(emp_warnings.contains("¥12,000"));
        assert!(emp_warnings.contains("aged 16+"));
        assert!(emp_warnings.contains("0–15"));
        assert!(emp_warnings.contains("19–22"));
        assert!(emp_warnings.contains("FY2027"));
        assert!(emp_warnings.contains("¥650,000"));
        assert!(emp_ideco["verdict"]["detail"]
            .as_str()
            .unwrap()
            .contains("2026/2025 Income Tax brackets"));

        let free = calculate_take_home(&json!({
            "annual_gross_yen": 6_000_000,
            "employment_mode": "freelancer",
            "blue_return_650k": true,
            "ideco_monthly_yen": 68_000
        }))
        .unwrap();
        let free_warnings = free["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(free_warnings.contains("個人事業税"));
        assert!(free_warnings.contains("¥2,900,000"));
        assert!(free_warnings.contains("e-Tax"));
        assert!(free_warnings.contains("¥550,000"));
    }
}
