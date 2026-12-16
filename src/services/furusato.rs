use serde_json::{json, Value};

use crate::error::{ApiError, ApiResult};
use crate::services::salary_tax::{
    basic_deduction_income_tax, basic_deduction_resident_tax, compute_furusato_caps,
    employment_income_deduction, estimate_social_insurance_yen, income_tax_bracket,
    is_present_non_empty, parse_tax_year, parse_validated_u64,
    spouse_deduction, EmploymentMode, Prefecture,
};
use crate::services::tools::{format_yen, parse_bool, parse_str};

const MAX_YEN: u64 = 500_000_000;
const MAX_EMPLOYEE_IDECO_MONTHLY: u64 = 23_000;
const MAX_IDECO_MONTHLY: u64 = 68_000;
const MAX_DEPENDENTS: u32 = 15;
const MAX_MUNICIPALITIES: u32 = 50;
const ONE_STOP_SALARY_CEILING_YEN: u64 = 20_000_000;
const ONE_STOP_OTHER_INCOME_CEILING_YEN: u64 = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FurusatoMode {
    Quick,
    Gensen,
}

impl FurusatoMode {
    fn parse(raw: Option<&str>) -> ApiResult<Self> {
        match raw.unwrap_or("quick").trim().to_ascii_lowercase().as_str() {
            "quick" | "salary" | "estimate" => Ok(Self::Quick),
            "gensen" | "slip" | "gensen_choshuhyo" | "exact" => Ok(Self::Gensen),
            _ => Err(ApiError::bad_request(
                "Invalid mode. Use 'quick' or 'gensen'.",
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Gensen => "gensen",
        }
    }
}

#[derive(Debug, Clone)]
struct FurusatoInput {
    mode: FurusatoMode,
    // Quick mode
    annual_salary_yen: u64,
    bonus_annual_yen: u64,
    prefecture: Prefecture,
    employment_mode: EmploymentMode,
    has_spouse: bool,
    dependents: u32,
    age_40_to_64: bool,
    blue_return_650k: bool,
    tax_year: u32,
    ideco_monthly_yen: u64,
    // Gensen slip mode (源泉徴収票 Boxes 1-4)
    slip_gross_yen: u64,
    slip_after_earned_yen: u64,
    slip_total_deductions_yen: u64,
    slip_mortgage_credit_yen: u64,
    slip_gross_provided: bool,
    // Shared cap modifiers & tracker
    mortgage_credit_yen: u64,
    mortgage_year_1: bool,
    medical_expenses_yen: u64,
    insurance_deduction_yen: u64,
    other_income_yen: u64,
    already_donated_yen: u64,
    municipalities_count: u32,
}

#[derive(Debug, Clone)]
struct CapEval {
    safe_cap_yen: u64,
    hard_cap_yen: u64,
    net_cost_yen: u64,
    marginal_rate: f64,
    income_tax_yen: u64,
    taxable_income_it_yen: u64,
    raw_rt_levy_yen: u64,
    resident_income_levy_yen: u64,
    rt_mortgage_reduction_yen: u64,
    medical_deduction_yen: u64,
    effective_mortgage_yen: u64,
    total_income_for_thresholds_yen: u64,
}

#[derive(Debug, Clone, Copy)]
struct Modifiers {
    ideco_monthly_yen: u64,
    medical_expenses_yen: u64,
    insurance_deduction_yen: u64,
    mortgage_credit_yen: u64,
    slip_mortgage_credit_yen: u64,
    other_income_yen: u64,
}

fn parse_dependents(body: &Value) -> ApiResult<u32> {
    let raw = parse_validated_u64(body, "dependents", 0, 0, u64::from(MAX_DEPENDENTS))?;
    Ok(raw as u32)
}

fn parse_municipalities(body: &Value) -> ApiResult<u32> {
    let key = if is_present_non_empty(body, "municipalities_count") {
        "municipalities_count"
    } else {
        "towns_count"
    };
    if !is_present_non_empty(body, key) {
        return Ok(0);
    }
    if let Some(s) = body.get(key).and_then(Value::as_str) {
        if s.trim() == "6+" {
            return Ok(6);
        }
    }
    let val = parse_validated_u64(body, key, 0, 0, u64::from(MAX_MUNICIPALITIES))?;
    Ok(val as u32)
}

fn parse_inputs(body: &Value) -> ApiResult<FurusatoInput> {
    let mode = FurusatoMode::parse(parse_str(body, "mode"))?;
    let tax_year = parse_tax_year(body)?;
    let pref_raw = parse_str(body, "prefecture")
        .or_else(|| parse_str(body, "pref"))
        .unwrap_or("tokyo");
    let prefecture = Prefecture::parse(pref_raw)?;
    let emp_raw = parse_str(body, "employment_mode").unwrap_or("employee");
    let employment_mode = EmploymentMode::parse(emp_raw)?;
    let has_spouse = parse_bool(body, "has_spouse", false);
    let dependents = parse_dependents(body)?;
    let age_40_to_64 = parse_bool(body, "age_40_to_64", false);
    let blue_return_650k = parse_bool(body, "blue_return_650k", false);

    let max_ideco = match employment_mode {
        EmploymentMode::Employee => MAX_EMPLOYEE_IDECO_MONTHLY,
        EmploymentMode::Freelancer => MAX_IDECO_MONTHLY,
    };
    let ideco_monthly_yen = parse_validated_u64(body, "ideco_monthly_yen", 0, 0, max_ideco)?;

    // Quick salary inputs
    let has_salary = is_present_non_empty(body, "annual_salary_yen");
    let has_gross = is_present_non_empty(body, "annual_gross_yen");
    let has_bonus = is_present_non_empty(body, "bonus_annual_yen");

    let (annual_salary_yen, bonus_annual_yen) = if has_salary {
        let sal = parse_validated_u64(body, "annual_salary_yen", 5_000_000, 1, MAX_YEN)?;
        let bon = parse_validated_u64(body, "bonus_annual_yen", 0, 0, MAX_YEN)?;
        let total = sal.checked_add(bon).ok_or_else(|| {
            ApiError::bad_request("annual_salary_yen + bonus_annual_yen exceeds limit.")
        })?;
        if total > MAX_YEN {
            return Err(ApiError::bad_request(
                "Total annual salary and bonus cannot exceed ¥500,000,000.",
            ));
        }
        (sal, bon)
    } else if has_gross {
        let gross = parse_validated_u64(body, "annual_gross_yen", 5_000_000, 1, MAX_YEN)?;
        let bon = parse_validated_u64(body, "bonus_annual_yen", 0, 0, gross)?;
        (gross.saturating_sub(bon), bon)
    } else if has_bonus {
        let bon = parse_validated_u64(body, "bonus_annual_yen", 0, 0, MAX_YEN)?;
        if bon == 0 {
            return Err(ApiError::bad_request(
                "Enter an annual salary (annual_salary_yen) above ¥0.",
            ));
        }
        (0, bon)
    } else {
        (5_000_000, 0)
    };

    // Gensen slip inputs (源泉徴収票)
    let has_slip_gross = is_present_non_empty(body, "slip_gross_yen");
    let has_slip_after = is_present_non_empty(body, "slip_after_earned_yen");
    let slip_gross_yen = if has_slip_gross {
        parse_validated_u64(body, "slip_gross_yen", 0, 1, MAX_YEN)?
    } else {
        0
    };
    let slip_after_earned_yen = if has_slip_after {
        parse_validated_u64(body, "slip_after_earned_yen", 0, 1, MAX_YEN)?
    } else if has_slip_gross {
        let ded = employment_income_deduction(slip_gross_yen, tax_year);
        slip_gross_yen.saturating_sub(ded)
    } else if mode == FurusatoMode::Gensen {
        return Err(ApiError::bad_request(
            "Enter Box 1 (Gross pay) or Box 2 (Income after earned deduction) from your Gensen Choshuhyo.",
        ));
    } else {
        0
    };
    if has_slip_gross && has_slip_after && slip_after_earned_yen > slip_gross_yen {
        return Err(ApiError::bad_request(
            "Gensen Box 2 (Income after deduction) cannot exceed Box 1 (Gross pay).",
        ));
    }

    let slip_total_deductions_yen =
        parse_validated_u64(body, "slip_total_deductions_yen", 0, 0, MAX_YEN)?;
    let slip_mortgage_credit_yen =
        parse_validated_u64(body, "slip_mortgage_credit_yen", 0, 0, 2_000_000)?;

    // Shared cap modifiers & tracker
    let mortgage_credit_yen = parse_validated_u64(body, "mortgage_credit_yen", 0, 0, 2_000_000)?;
    let mortgage_year_1 = parse_bool(body, "mortgage_year_1", false);
    let medical_expenses_yen = parse_validated_u64(body, "medical_expenses_yen", 0, 0, MAX_YEN)?;
    let insurance_deduction_yen =
        parse_validated_u64(body, "insurance_deduction_yen", 0, 0, 170_000)?;
    let other_income_yen = parse_validated_u64(body, "other_income_yen", 0, 0, MAX_YEN)?;
    let already_donated_yen = parse_validated_u64(body, "already_donated_yen", 0, 0, MAX_YEN)?;
    let municipalities_count = parse_municipalities(body)?;

    Ok(FurusatoInput {
        mode,
        annual_salary_yen,
        bonus_annual_yen,
        prefecture,
        employment_mode,
        has_spouse,
        dependents,
        age_40_to_64,
        blue_return_650k,
        tax_year,
        ideco_monthly_yen,
        slip_gross_yen,
        slip_after_earned_yen,
        slip_total_deductions_yen,
        slip_mortgage_credit_yen,
        slip_gross_provided: has_slip_gross,
        mortgage_credit_yen,
        mortgage_year_1,
        medical_expenses_yen,
        insurance_deduction_yen,
        other_income_yen,
        already_donated_yen,
        municipalities_count,
    })
}

fn evaluate_caps(input: &FurusatoInput, mods: Modifiers) -> CapEval {
    let med_threshold = |total_income: u64| -> u64 {
        let five_pct = total_income / 20;
        100_000u64.min(five_pct)
    };
    let ins_it = mods.insurance_deduction_yen.min(170_000);
    let ins_rt = mods.insurance_deduction_yen.min(95_000);

    let (taxable_it, taxable_rt, total_income, med_ded, effective_mortgage) = match input.mode {
        FurusatoMode::Gensen => {
            let total_inc = input
                .slip_after_earned_yen
                .saturating_add(mods.other_income_yen);
            let med_ded = mods
                .medical_expenses_yen
                .saturating_sub(med_threshold(total_inc))
                .min(2_000_000);

            // Employer Box 3 baked in salary-only IT basic/spouse deductions.
            // Reconcile deduction cliffs if other_income_yen > 0 alongside IT->RT gaps,
            // using signed math before clamping at 0 so Box 3 > Box 2 is not overstated.
            let slip_basic_it =
                basic_deduction_income_tax(input.slip_after_earned_yen, input.tax_year);
            let actual_basic_it = basic_deduction_income_tax(total_inc, input.tax_year);
            let actual_basic_rt = basic_deduction_resident_tax(total_inc);
            let (slip_sp_it, _) = spouse_deduction(input.has_spouse, input.slip_after_earned_yen);
            let (actual_sp_it, actual_sp_rt) = spouse_deduction(input.has_spouse, total_inc);

            let slip_net_signed = i128::from(input.slip_after_earned_yen)
                - i128::from(input.slip_total_deductions_yen);
            let it_cliff_add = (i128::from(slip_basic_it) - i128::from(actual_basic_it))
                + (i128::from(slip_sp_it) - i128::from(actual_sp_it));
            let rt_diff = (i128::from(slip_basic_it) - i128::from(actual_basic_rt))
                + (i128::from(slip_sp_it) - i128::from(actual_sp_rt))
                + i128::from(input.dependents) * 50_000;

            let it_net = (slip_net_signed
                + i128::from(mods.other_income_yen)
                + it_cliff_add
                - i128::from(med_ded)
                - i128::from(ins_it))
            .max(0) as u64;
            let rt_net = (slip_net_signed
                + i128::from(mods.other_income_yen)
                + rt_diff
                - i128::from(med_ded)
                - i128::from(ins_rt))
            .max(0) as u64;

            let eff_mort = mods.slip_mortgage_credit_yen.max(mods.mortgage_credit_yen);
            (
                (it_net / 1_000) * 1_000,
                (rt_net / 1_000) * 1_000,
                total_inc,
                med_ded,
                eff_mort,
            )
        }
        FurusatoMode::Quick => {
            let gross = input
                .annual_salary_yen
                .saturating_add(input.bonus_annual_yen);
            let earned_ded = match input.employment_mode {
                EmploymentMode::Employee => employment_income_deduction(gross, input.tax_year),
                EmploymentMode::Freelancer => {
                    if input.blue_return_650k {
                        650_000u64.min(gross)
                    } else {
                        0
                    }
                }
            };
            let salary_net = gross.saturating_sub(earned_ded);
            let total_inc = salary_net.saturating_add(mods.other_income_yen);
            let med_ded = mods
                .medical_expenses_yen
                .saturating_sub(med_threshold(total_inc))
                .min(2_000_000);

            let social_yen = estimate_social_insurance_yen(
                gross,
                input.bonus_annual_yen,
                input.prefecture,
                input.employment_mode,
                input.age_40_to_64,
                input.blue_return_650k,
                input.tax_year,
            );
            let ideco_annual = mods.ideco_monthly_yen * 12;
            let basic_it = basic_deduction_income_tax(total_inc, input.tax_year);
            let basic_rt = basic_deduction_resident_tax(total_inc);
            let (sp_it, sp_rt) = spouse_deduction(input.has_spouse, total_inc);
            let dep_it = u64::from(input.dependents) * 380_000;
            let dep_rt = u64::from(input.dependents) * 330_000;

            let it_deds = social_yen
                .saturating_add(ideco_annual)
                .saturating_add(basic_it)
                .saturating_add(sp_it)
                .saturating_add(dep_it)
                .saturating_add(med_ded)
                .saturating_add(ins_it);
            let rt_deds = social_yen
                .saturating_add(ideco_annual)
                .saturating_add(basic_rt)
                .saturating_add(sp_rt)
                .saturating_add(dep_rt)
                .saturating_add(med_ded)
                .saturating_add(ins_rt);

            (
                (total_inc.saturating_sub(it_deds) / 1_000) * 1_000,
                (total_inc.saturating_sub(rt_deds) / 1_000) * 1_000,
                total_inc,
                med_ded,
                mods.mortgage_credit_yen,
            )
        }
    };

    let (marginal_rate, bracket_sub) = income_tax_bracket(taxable_it);
    let base_it = ((taxable_it as f64) * marginal_rate - (bracket_sub as f64)).max(0.0);
    let base_it_yen = base_it.floor() as u64;
    let income_tax_yen = (base_it * 1.021).floor() as u64;
    let raw_rt_levy_yen = ((taxable_rt as f64) * 0.10).floor() as u64;

    // Unused mortgage credit spills into Resident Tax income levy up to min(5% RT taxable, ¥97,500)
    // measured against Income Tax before the 2.1% reconstruction surtax.
    let unused_mortgage = effective_mortgage.saturating_sub(base_it_yen);
    let rt_credit_cap = ((taxable_rt as f64) * 0.05).floor().min(97_500.0) as u64;
    let rt_mortgage_reduction_yen = unused_mortgage.min(rt_credit_cap);
    let resident_income_levy_yen = raw_rt_levy_yen.saturating_sub(rt_mortgage_reduction_yen);

    let (safe_cap_yen, hard_cap_yen, net_cost_yen) =
        compute_furusato_caps(resident_income_levy_yen, marginal_rate);

    CapEval {
        safe_cap_yen,
        hard_cap_yen,
        net_cost_yen,
        marginal_rate,
        income_tax_yen,
        taxable_income_it_yen: taxable_it,
        raw_rt_levy_yen,
        resident_income_levy_yen,
        rt_mortgage_reduction_yen,
        medical_deduction_yen: med_ded,
        effective_mortgage_yen: effective_mortgage,
        total_income_for_thresholds_yen: total_income,
    }
}

fn build_waterfall(input: &FurusatoInput, final_eval: &CapEval) -> Vec<Value> {
    let base_mods = Modifiers {
        ideco_monthly_yen: 0,
        medical_expenses_yen: 0,
        insurance_deduction_yen: 0,
        mortgage_credit_yen: 0,
        slip_mortgage_credit_yen: 0,
        other_income_yen: 0,
    };
    let step0 = evaluate_caps(input, base_mods);
    let step_ideco = evaluate_caps(
        input,
        Modifiers {
            ideco_monthly_yen: input.ideco_monthly_yen,
            ..base_mods
        },
    );
    let step_med_ins = evaluate_caps(
        input,
        Modifiers {
            ideco_monthly_yen: input.ideco_monthly_yen,
            medical_expenses_yen: input.medical_expenses_yen,
            insurance_deduction_yen: input.insurance_deduction_yen,
            ..base_mods
        },
    );
    let step_mort = evaluate_caps(
        input,
        Modifiers {
            ideco_monthly_yen: input.ideco_monthly_yen,
            medical_expenses_yen: input.medical_expenses_yen,
            insurance_deduction_yen: input.insurance_deduction_yen,
            mortgage_credit_yen: input.mortgage_credit_yen,
            slip_mortgage_credit_yen: input.slip_mortgage_credit_yen,
            other_income_yen: 0,
        },
    );

    let base_label = match input.mode {
        FurusatoMode::Quick => "Base salary & household",
        FurusatoMode::Gensen => "From Gensen Box 2 − Box 3",
    };
    let mut rows = vec![json!({
        "code": "base",
        "kind": "base",
        "label": base_label,
        "delta_yen": step0.safe_cap_yen as i64,
    })];

    if input.mode == FurusatoMode::Quick && input.ideco_monthly_yen > 0 {
        rows.push(json!({
            "code": "ideco",
            "kind": "modifier",
            "label": format!("iDeCo (¥{}/yr)", format_yen(input.ideco_monthly_yen * 12)),
            "delta_yen": (step_ideco.safe_cap_yen as i64) - (step0.safe_cap_yen as i64),
        }));
    }
    if input.medical_expenses_yen > 0 || input.insurance_deduction_yen > 0 {
        rows.push(json!({
            "code": "med_ins",
            "kind": "modifier",
            "label": "Medical & insurance deductions",
            "delta_yen": (step_med_ins.safe_cap_yen as i64) - (step_ideco.safe_cap_yen as i64),
        }));
    }
    if final_eval.effective_mortgage_yen > 0 {
        rows.push(json!({
            "code": "mortgage",
            "kind": "modifier",
            "label": "Mortgage tax credit spillover",
            "delta_yen": (step_mort.safe_cap_yen as i64) - (step_med_ins.safe_cap_yen as i64),
        }));
    }
    if input.other_income_yen > 0 {
        rows.push(json!({
            "code": "other_income",
            "kind": "modifier",
            "label": format!("RSUs / stock / side income (+¥{})", format_yen(input.other_income_yen)),
            "delta_yen": (final_eval.safe_cap_yen as i64) - (step_mort.safe_cap_yen as i64),
        }));
    }

    rows
}

fn build_official_sources() -> Vec<Value> {
    vec![
        json!({
            "title": "MIC: Furusato Nozei Official Overview Portal",
            "url": "https://www.soumu.go.jp/main_sosiki/jichi_zeisei/czaisei/czaisei_seido/furusato/about/",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "MIC: Furusato Nozei Deduction Formula & One-Stop Rules",
            "url": "https://www.soumu.go.jp/main_sosiki/jichi_zeisei/czaisei/czaisei_seido/furusato/mechanism/deduction.html",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "National Tax Agency (NTA): Salaried Employees Required to File (No. 1900 — ¥20M & ¥200k Rules)",
            "url": "https://www.nta.go.jp/taxes/shiraberu/taxanswer/shotoku/1900.htm",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "National Tax Agency (NTA): Employment Income Deduction (No. 1410)",
            "url": "https://www.nta.go.jp/taxes/shiraberu/taxanswer/shotoku/1410.htm",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "National Tax Agency (NTA): Basic Deduction Reform (No. 1199)",
            "url": "https://www.nta.go.jp/taxes/shiraberu/taxanswer/shotoku/1199.htm",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "National Tax Agency (NTA): Medical Expense Deduction (No. 1120)",
            "url": "https://www.nta.go.jp/taxes/shiraberu/taxanswer/shotoku/1120.htm",
            "authority_type": "national_gov"
        }),
        json!({
            "title": "National Tax Agency (NTA): Housing Loan Tax Credit Overview (No. 1213)",
            "url": "https://www.nta.go.jp/taxes/shiraberu/taxanswer/shotoku/1213.htm",
            "authority_type": "national_gov"
        }),
    ]
}

/// Calculate dedicated Furusato Nozei annual ceiling, remaining donation room, and One-Stop eligibility.
pub fn calculate_furusato_limit(body: &Value) -> ApiResult<Value> {
    let input = parse_inputs(body)?;
    let eval = evaluate_caps(&input, Modifiers {
        ideco_monthly_yen: input.ideco_monthly_yen,
        medical_expenses_yen: input.medical_expenses_yen,
        insurance_deduction_yen: input.insurance_deduction_yen,
        mortgage_credit_yen: input.mortgage_credit_yen,
        slip_mortgage_credit_yen: input.slip_mortgage_credit_yen,
        other_income_yen: input.other_income_yen,
    });

    let annual_salary_gross = match input.mode {
        FurusatoMode::Quick => input
            .annual_salary_yen
            .saturating_add(input.bonus_annual_yen),
        FurusatoMode::Gensen => {
            if input.slip_gross_provided {
                input.slip_gross_yen
            } else if input.slip_after_earned_yen >= 18_050_000 {
                input.slip_after_earned_yen.saturating_add(1_950_000)
            } else {
                input.slip_after_earned_yen
            }
        }
    };
    let salary_over_20m = match input.mode {
        FurusatoMode::Quick => {
            input.employment_mode == EmploymentMode::Employee
                && annual_salary_gross > ONE_STOP_SALARY_CEILING_YEN
        }
        FurusatoMode::Gensen => {
            if input.slip_gross_provided {
                input.slip_gross_yen > ONE_STOP_SALARY_CEILING_YEN
            } else {
                input.slip_after_earned_yen > 18_050_000
            }
        }
    };

    let remaining_safe_yen = eval.safe_cap_yen.saturating_sub(input.already_donated_yen);
    let over_hard_cap_yen = input.already_donated_yen.saturating_sub(eval.hard_cap_yen);
    let safety_buffer_yen = eval.hard_cap_yen.saturating_sub(eval.safe_cap_yen);

    // One-Stop eligibility checks (NTA No. 1900 & MIC Furusato Rules)
    let mut kakutei_reasons = Vec::new();
    let mut reason_codes = Vec::new();
    if salary_over_20m {
        reason_codes.push("salary_over_20m");
        kakutei_reasons.push(
            "Annual salary exceeds ¥20,000,000 (employer Year-End Adjustment unavailable under NTA No. 1900)",
        );
    }
    if input.mode == FurusatoMode::Quick && input.employment_mode == EmploymentMode::Freelancer {
        reason_codes.push("freelancer");
        kakutei_reasons.push("Freelance / sole proprietor income requires Kakutei Shinkoku");
    }
    if input.municipalities_count >= 6 {
        reason_codes.push("over_5_towns");
        kakutei_reasons.push("Donating to 6 or more municipalities exceeds the 5-town One-Stop cap");
    }
    if input.mortgage_year_1 {
        reason_codes.push("mortgage_year_1");
        kakutei_reasons.push(
            "First-year mortgage tax credit requires Kakutei Shinkoku and voids One-Stop forms",
        );
    }
    if eval.medical_deduction_yen > 0 {
        reason_codes.push("medical_deduction");
        kakutei_reasons.push("Claiming medical expense deductions requires Kakutei Shinkoku");
    }
    if input.other_income_yen > ONE_STOP_OTHER_INCOME_CEILING_YEN {
        reason_codes.push("other_income_over_200k");
        kakutei_reasons.push("Non-salary / RSU / side income exceeds ¥200,000 (NTA No. 1900)");
    }

    let one_stop_eligible = kakutei_reasons.is_empty();
    let filing_path = if one_stop_eligible {
        "one_stop_ok"
    } else {
        "kakutei_required"
    };
    let filing_deadline = if one_stop_eligible {
        "January 10 of the following year"
    } else {
        "March 15 of the following year"
    };
    let towns_remaining = 5u32.saturating_sub(input.municipalities_count);

    let mut warnings = Vec::new();
    if input.mode == FurusatoMode::Gensen && !input.slip_gross_provided {
        warnings.push(
            "Gensen Box 1 (Gross pay) was omitted — enter Box 1 directly to verify the ¥20,000,000 One-Stop salary cutoff accurately."
                .to_string(),
        );
    }
    if eval.effective_mortgage_yen > 0 {
        if eval.rt_mortgage_reduction_yen > 0 {
            warnings.push(format!(
                "Mortgage credit spillover applied: ¥{} unused Income Tax credit reduced your Resident Tax levy (up to 5% / ¥97,500 cap; pre-2021 contracts may qualify for a ¥136,500 cap). Verify on your June Resident Tax notice.",
                format_yen(eval.rt_mortgage_reduction_yen)
            ));
        } else {
            warnings.push(
                "Your Income Tax absorbed your full mortgage credit without spilling into Resident Tax, so your Furusato ceiling was not reduced by mortgage spillover."
                    .to_string(),
            );
        }
    }
    if input.other_income_yen > 0 && input.other_income_yen <= ONE_STOP_OTHER_INCOME_CEILING_YEN {
        warnings.push(
            "Non-salary income is ¥200,000 or less: remember that overseas-parent RSUs/equity without Japanese withholding generally require Kakutei Shinkoku, and filing for any reason cancels the ¥200,000 omission rule."
                .to_string(),
        );
    }
    if input.medical_expenses_yen > 0 && eval.medical_deduction_yen == 0 {
        let min_threshold = 100_000u64.min(eval.total_income_for_thresholds_yen / 20);
        warnings.push(format!(
            "Entered medical expenses (¥{}) did not exceed your ¥{} self-pay floor under NTA No. 1120, so ¥0 medical deduction was applied.",
            format_yen(input.medical_expenses_yen),
            format_yen(min_threshold)
        ));
    }
    if over_hard_cap_yen > 0 {
        warnings.push(format!(
            "Entered donations exceed the estimated statutory ceiling by ¥{}: excess amounts are treated as ordinary donations and increase out-of-pocket cost above ¥2,000.",
            format_yen(over_hard_cap_yen)
        ));
    }
    warnings.push(
        "Verify current deduction rules, special resident tax notices, and filing requirements with the NTA, your employer payroll desk, or city hall before donating."
            .to_string(),
    );

    let waterfall = build_waterfall(&input, &eval);
    let tone = if over_hard_cap_yen > 0 {
        "vermilion"
    } else if !one_stop_eligible {
        "amber"
    } else {
        "sage"
    };
    let headline = if over_hard_cap_yen > 0 {
        format!(
            "Over statutory ceiling by ¥{}",
            format_yen(over_hard_cap_yen)
        )
    } else if remaining_safe_yen > 0 {
        format!(
            "You can safely donate ¥{} more before Dec 31",
            format_yen(remaining_safe_yen)
        )
    } else {
        format!(
            "Right at your safe annual cap (¥{})",
            format_yen(eval.safe_cap_yen)
        )
    };

    Ok(json!({
        "tool": "furusato",
        "mode": input.mode.as_str(),
        "inputs": {
            "mode": input.mode.as_str(),
            "annual_salary_yen": input.annual_salary_yen,
            "bonus_annual_yen": input.bonus_annual_yen,
            "annual_gross_yen": annual_salary_gross,
            "prefecture": input.prefecture.as_str(),
            "employment_mode": input.employment_mode.as_str(),
            "has_spouse": input.has_spouse,
            "dependents": input.dependents,
            "age_40_to_64": input.age_40_to_64,
            "blue_return_650k": input.blue_return_650k,
            "tax_year": input.tax_year,
            "ideco_monthly_yen": input.ideco_monthly_yen,
            "slip_gross_yen": if input.slip_gross_provided {
                json!(input.slip_gross_yen)
            } else {
                Value::Null
            },
            "slip_gross_provided": input.slip_gross_provided,
            "slip_after_earned_yen": input.slip_after_earned_yen,
            "slip_total_deductions_yen": input.slip_total_deductions_yen,
            "slip_mortgage_credit_yen": input.slip_mortgage_credit_yen,
            "mortgage_credit_yen": input.mortgage_credit_yen,
            "mortgage_year_1": input.mortgage_year_1,
            "medical_expenses_yen": input.medical_expenses_yen,
            "insurance_deduction_yen": input.insurance_deduction_yen,
            "other_income_yen": input.other_income_yen,
            "already_donated_yen": input.already_donated_yen,
            "municipalities_count": input.municipalities_count,
        },
        "summary": {
            "safe_cap_yen": eval.safe_cap_yen,
            "hard_cap_yen": eval.hard_cap_yen,
            "safety_buffer_yen": safety_buffer_yen,
            "already_donated_yen": input.already_donated_yen,
            "remaining_safe_yen": remaining_safe_yen,
            "over_hard_cap_yen": over_hard_cap_yen,
            "net_cost_yen": eval.net_cost_yen,
            "marginal_tax_rate_pct": (eval.marginal_rate * 100.0).round(),
            "income_tax_yen": eval.income_tax_yen,
            "taxable_income_it_yen": eval.taxable_income_it_yen,
            "raw_resident_income_levy_yen": eval.raw_rt_levy_yen,
            "resident_income_levy_after_credit_yen": eval.resident_income_levy_yen,
            "rt_mortgage_reduction_yen": eval.rt_mortgage_reduction_yen,
            "medical_deduction_yen": eval.medical_deduction_yen,
            "tone": tone,
            "headline": headline,
        },
        "filing": {
            "path": filing_path,
            "one_stop_eligible": one_stop_eligible,
            "deadline": filing_deadline,
            "municipalities_count": input.municipalities_count,
            "towns_remaining": towns_remaining,
            "salary_over_20m": salary_over_20m,
            "reason_codes": reason_codes,
            "reasons": kakutei_reasons,
        },
        "waterfall": waterfall,
        "warnings": warnings,
        "related_guides": [
            {
                "slug": "furusato-nozei-medical-deductions-gift-tax-kanto",
                "title": "Hometown Tax (Furusato Nozei), Medical Expense Deductions, Overseas Dependents & Gift/Inheritance Tax"
            },
            {
                "slug": "taxes-kakutei-shinkoku-banking-kanto",
                "title": "Income Tax (Kakutei Shinkoku), Resident Tax, Asset Reporting & Banking Basics in Kanto"
            },
            {
                "slug": "nisa-ideco-pensions-retirement-kanto",
                "title": "New NISA, iDeCo Retirement Accounts, Public Pensions & Social Security Treaties in Japan"
            }
        ],
        "official_sources": build_official_sources(),
    }))
}

#[cfg(test)]
mod tests {
    use super::calculate_furusato_limit;
    use crate::services::salary_tax::calculate_take_home;
    use serde_json::json;

    #[test]
    fn quick_mode_matches_take_home_engine_when_modifiers_are_zero() {
        let th = calculate_take_home(&json!({
            "annual_gross_yen": 8_000_000,
            "prefecture": "tokyo",
            "employment_mode": "employee",
            "tax_year": 2026
        }))
        .unwrap();
        let fu = calculate_furusato_limit(&json!({
            "mode": "quick",
            "annual_salary_yen": 8_000_000,
            "bonus_annual_yen": 0,
            "prefecture": "tokyo",
            "employment_mode": "employee",
            "tax_year": 2026
        }))
        .unwrap();

        assert_eq!(
            fu["summary"]["safe_cap_yen"],
            th["summary"]["furusato_safe_cap_yen"]
        );
        assert_eq!(
            fu["summary"]["hard_cap_yen"],
            th["summary"]["furusato_hard_cap_yen"]
        );
        assert_eq!(fu["inputs"]["ideco_monthly_yen"], 0);
        assert_eq!(fu["filing"]["one_stop_eligible"], true);
    }

    #[test]
    fn high_salary_over_20m_disqualifies_one_stop_in_both_modes() {
        let quick = calculate_furusato_limit(&json!({
            "mode": "quick",
            "annual_salary_yen": "18,000,000",
            "bonus_annual_yen": "6,000,000",
            "municipalities_count": 2,
            "already_donated_yen": "150,000"
        }))
        .unwrap();
        assert_eq!(quick["filing"]["one_stop_eligible"], false);
        assert_eq!(quick["filing"]["path"], "kakutei_required");
        assert_eq!(quick["filing"]["salary_over_20m"], true);
        assert!(quick["filing"]["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "salary_over_20m"));
        assert!(quick["summary"]["remaining_safe_yen"].as_u64().unwrap() > 0);

        let gensen = calculate_furusato_limit(&json!({
            "mode": "gensen",
            "slip_gross_yen": "24,000,000",
            "slip_after_earned_yen": "22,050,000",
            "slip_total_deductions_yen": "2,100,000",
            "municipalities_count": 1
        }))
        .unwrap();
        assert_eq!(gensen["filing"]["one_stop_eligible"], false);
        assert_eq!(gensen["filing"]["salary_over_20m"], true);
    }

    #[test]
    fn gensen_mortgage_spillover_reduces_cap_and_triggers_kakutei_on_year_1() {
        let no_mort = calculate_furusato_limit(&json!({
            "mode": "gensen",
            "slip_gross_yen": "6,000,000",
            "slip_after_earned_yen": "4,360,000",
            "slip_total_deductions_yen": "1,600,000",
            "slip_mortgage_credit_yen": "0"
        }))
        .unwrap();
        let high_mort = calculate_furusato_limit(&json!({
            "mode": "gensen",
            "slip_gross_yen": "6,000,000",
            "slip_after_earned_yen": "4,360,000",
            "slip_total_deductions_yen": "1,600,000",
            "slip_mortgage_credit_yen": "350,000",
            "mortgage_year_1": true
        }))
        .unwrap();

        assert!(
            high_mort["summary"]["rt_mortgage_reduction_yen"]
                .as_u64()
                .unwrap()
                > 0
        );
        assert!(
            high_mort["summary"]["safe_cap_yen"].as_u64().unwrap()
                < no_mort["summary"]["safe_cap_yen"].as_u64().unwrap()
        );
        assert_eq!(high_mort["filing"]["one_stop_eligible"], false);
        assert!(high_mort["filing"]["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "mortgage_year_1"));
    }

    #[test]
    fn medical_rsu_and_towns_tracking_work_accurately() {
        let base = calculate_furusato_limit(&json!({
            "mode": "quick",
            "annual_salary_yen": 10_000_000
        }))
        .unwrap();
        let with_rsu = calculate_furusato_limit(&json!({
            "mode": "quick",
            "annual_salary_yen": 10_000_000,
            "other_income_yen": 3_000_000,
            "medical_expenses_yen": 280_000,
            "already_donated_yen": 100_000,
            "municipalities_count": 4
        }))
        .unwrap();

        assert!(
            with_rsu["summary"]["safe_cap_yen"].as_u64().unwrap()
                > base["summary"]["safe_cap_yen"].as_u64().unwrap()
        );
        assert_eq!(with_rsu["filing"]["one_stop_eligible"], false);
        let codes = with_rsu["filing"]["reason_codes"].as_array().unwrap();
        assert!(codes.iter().any(|c| c == "other_income_over_200k"));
        assert!(codes.iter().any(|c| c == "medical_deduction"));
        assert_eq!(with_rsu["summary"]["medical_deduction_yen"], 180_000);

        let six_towns = calculate_furusato_limit(&json!({
            "mode": "quick",
            "annual_salary_yen": 7_000_000,
            "municipalities_count": 6,
            "already_donated_yen": 500_000
        }))
        .unwrap();
        assert_eq!(six_towns["filing"]["one_stop_eligible"], false);
        assert_eq!(six_towns["summary"]["remaining_safe_yen"], 0);
        assert!(six_towns["summary"]["over_hard_cap_yen"].as_u64().unwrap() > 0);
    }

    #[test]
    fn rejects_invalid_or_inconsistent_inputs() {
        assert!(calculate_furusato_limit(&json!({
            "annual_salary_yen": "-500"
        }))
        .is_err());
        assert!(calculate_furusato_limit(&json!({
            "annual_salary_yen": "5_000_000"
        }))
        .is_err());
        assert!(calculate_furusato_limit(&json!({
            "mode": "gensen"
        }))
        .is_err());
        assert!(calculate_furusato_limit(&json!({
            "mode": "gensen",
            "slip_gross_yen": 5_000_000,
            "slip_after_earned_yen": 6_000_000
        }))
        .is_err());
    }
}
