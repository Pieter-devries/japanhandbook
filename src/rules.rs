use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::content::read_content_file;
use crate::error::{ApiError, ApiResult};

#[derive(Debug, Clone, Deserialize)]
pub struct OfficialSource {
    pub title: String,
    pub url: String,
    pub authority_type: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaxBracket {
    pub max_inclusive_yen: Option<u64>,
    pub rate: f64,
    pub deduction_yen: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EarnedBracket {
    pub max_inclusive_yen: u64,
    pub rate: f64,
    pub offset_yen: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeductionTier {
    pub max_inclusive_yen: u64,
    pub deduction_yen: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResidentTaxRules {
    pub income_levy_rate: f64,
    pub per_capita_yen: u64,
    pub non_taxable_single_floor_yen: u64,
    pub non_taxable_dependent_step_yen: u64,
    pub basic_deduction_tiers: Vec<DeductionTier>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpouseDeductionTier {
    pub max_inclusive_yen: u64,
    pub income_tax_yen: u64,
    pub resident_tax_yen: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpouseDeductionRules {
    pub max_eligible_total_income_yen: u64,
    pub tiers: Vec<SpouseDeductionTier>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SocialInsuranceCaps {
    pub health_smr_monthly_cap_yen: f64,
    pub health_bonus_annual_cap_yen: f64,
    pub pension_smr_monthly_cap_yen: f64,
    pub pension_bonus_annual_cap_yen: f64,
    pub kosei_nenkin_employee_rate: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FreelancerNhiBenchmark {
    pub assessable_basic_deduction_yen: u64,
    pub medical_support_rate: f64,
    pub medical_support_base_yen: f64,
    pub medical_support_cap_yen: f64,
    pub care_rate: f64,
    pub care_base_yen: f64,
    pub care_cap_yen: f64,
    pub total_nhi_cap_yen: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaxYearRules {
    pub employment_deduction_min_yen: u64,
    pub employment_deduction_min_cutoff_yen: u64,
    pub basic_deduction_income_tax_tiers: Vec<DeductionTier>,
    pub child_support_employee_rate: f64,
    pub nursing_care_employee_rate: f64,
    pub employment_insurance_employee_rate: f64,
    pub national_pension_monthly_yen: u64,
    pub kyokai_kenpo_employee_rates: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TakeHomeRules {
    pub supported_tax_years: Vec<u32>,
    pub income_tax_surtax_multiplier: f64,
    pub income_tax_brackets: Vec<TaxBracket>,
    pub employment_income_deduction_brackets: Vec<EarnedBracket>,
    pub employment_income_deduction_cap_yen: u64,
    pub resident_tax: ResidentTaxRules,
    pub spouse_deduction: SpouseDeductionRules,
    pub dependent_deduction_income_tax_yen: u64,
    pub dependent_deduction_resident_tax_yen: u64,
    pub blue_return_etax_deduction_yen: u64,
    pub ideco_employee_monthly_cap_yen: u64,
    pub ideco_freelancer_monthly_cap_yen: u64,
    pub social_insurance_caps: SocialInsuranceCaps,
    pub freelancer_nhi_benchmark: FreelancerNhiBenchmark,
    pub years: BTreeMap<String, TaxYearRules>,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FurusatoRules {
    pub self_burden_yen: u64,
    pub resident_levy_cap_ratio: f64,
    pub formula_base_offset: f64,
    pub safe_buffer_yen: u64,
    pub safe_round_unit_yen: u64,
    pub one_stop_max_municipalities: u32,
    pub one_stop_salary_ceiling_yen: u64,
    pub one_stop_other_income_ceiling_yen: u64,
    pub medical_floor_yen: u64,
    pub medical_income_divisor: u64,
    pub medical_deduction_cap_yen: u64,
    pub insurance_deduction_it_cap_yen: u64,
    pub insurance_deduction_rt_cap_yen: u64,
    pub mortgage_rt_spillover_rate: f64,
    pub mortgage_rt_spillover_cap_yen: u64,
    pub gensen_dependent_it_rt_diff_yen: i128,
    pub gensen_max_earned_deduction_threshold_yen: u64,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrPointsRules {
    pub hsp_fast_track_1y_points: u32,
    pub hsp_fast_track_3y_points: u32,
    pub hsp_fast_track_1y_years: f64,
    pub hsp_fast_track_3y_years: f64,
    pub hsp_salary_floor_yen: u64,
    pub min_visa_length_years: u32,
    pub standard_pr_years_in_japan: f64,
    pub standard_pr_work_visa_years: f64,
    pub spouse_pr_marriage_years: f64,
    pub spouse_pr_years_in_japan: f64,
    pub jlpt_n1_points: u32,
    pub jlpt_n2_points: u32,
    pub japan_uni_points: u32,
    pub top_world_uni_points: u32,
    pub license_points_each: u32,
    pub license_max_count: u32,
    pub research_points_research_track: u32,
    pub research_points_other_track: u32,
    pub innovation_bonus_points: u32,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaxResidencyRules {
    pub npr_max_months_in_10y: u32,
    pub overseas_asset_report_threshold_yen: u64,
    pub assets_liabilities_assets_only_threshold_yen: u64,
    pub assets_liabilities_income_threshold_yen: u64,
    pub assets_liabilities_paired_assets_threshold_yen: u64,
    pub exit_tax_securities_threshold_yen: u64,
    pub exit_tax_table2_years_threshold: f64,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MoveOutRules {
    pub wallpaper_depreciation_months: u32,
    pub wallpaper_residual_yen: u64,
    pub small_claims_limit_yen: u64,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MoveInRules {
    pub consumption_tax_multiplier: f64,
    pub brokerage_default_months: f64,
    pub brokerage_max_months_with_consent: f64,
    pub ur_deposit_months: u64,
    pub affordability_comfortable_pct: f64,
    pub affordability_tight_pct: f64,
    pub official_sources: Vec<OfficialSource>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScamCheckRules {
    pub cooling_off_standard_days: u32,
    pub cooling_off_mlm_business_days: u32,
    pub telecom_initial_cancel_days: u32,
    pub construction_license_threshold_yen: u64,
    pub probation_notice_exempt_days: u32,
    pub dismissal_notice_days: u32,
    pub consumer_hotline: String,
    pub official_sources_core: Vec<OfficialSource>,
    pub official_sources_by_category: HashMap<String, Vec<OfficialSource>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CalculatorRules {
    pub schema_version: u32,
    pub verified_at: String,
    pub default_tax_year: u32,
    pub take_home: TakeHomeRules,
    pub furusato: FurusatoRules,
    pub pr_points: PrPointsRules,
    pub tax_residency: TaxResidencyRules,
    pub moveout_cost: MoveOutRules,
    pub movein_cost: MoveInRules,
    pub scam_check: ScamCheckRules,
}

impl CalculatorRules {
    pub fn year_rules(&self, tax_year: u32) -> Option<&TaxYearRules> {
        let key = tax_year.to_string();
        self.take_home
            .years
            .get(&key)
            .or_else(|| self.take_home.years.get(&self.default_tax_year.to_string()))
            .or_else(|| self.take_home.years.values().next())
    }

    pub fn kenpo_employee_rate(&self, prefecture: &str, tax_year: u32) -> f64 {
        let key = prefecture.trim().to_ascii_lowercase();
        self.year_rules(tax_year)
            .and_then(|y| y.kyokai_kenpo_employee_rates.get(&key).copied())
            .unwrap_or(0.0)
    }

    pub fn fy2026_kenpo_rate_labels(&self, prefecture: &str) -> (String, String) {
        let key = prefecture.trim().to_ascii_lowercase();
        let Some(emp_rate) = self
            .year_rules(2026)
            .and_then(|y| y.kyokai_kenpo_employee_rates.get(&key).copied())
        else {
            return ("—".to_string(), String::new());
        };
        let emp = format!("{:.3}%", emp_rate * 100.0);
        let total = format!("{:.2}% total", emp_rate * 200.0);
        (emp, total)
    }

    pub fn max_basic_deduction_yen(&self, tax_year: u32) -> u64 {
        self.year_rules(tax_year)
            .and_then(|y| y.basic_deduction_income_tax_tiers.first())
            .map_or(0, |t| t.deduction_yen)
    }

    pub fn sources_to_json(sources: &[OfficialSource]) -> Vec<Value> {
        sources
            .iter()
            .map(|s| {
                json!({
                    "title": s.title,
                    "url": s.url,
                    "authority_type": s.authority_type,
                })
            })
            .collect()
    }

    pub fn all_official_sources(&self) -> Vec<(&'static str, &OfficialSource)> {
        let mut out = Vec::new();
        for src in &self.take_home.official_sources {
            out.push(("take-home", src));
        }
        for src in &self.furusato.official_sources {
            out.push(("furusato", src));
        }
        for src in &self.pr_points.official_sources {
            out.push(("pr-points", src));
        }
        for src in &self.tax_residency.official_sources {
            out.push(("tax-residency", src));
        }
        for src in &self.moveout_cost.official_sources {
            out.push(("moveout-cost", src));
        }
        for src in &self.movein_cost.official_sources {
            out.push(("movein-cost", src));
        }
        for src in &self.scam_check.official_sources_core {
            out.push(("scam-check", src));
        }
        for sources in self.scam_check.official_sources_by_category.values() {
            for src in sources {
                out.push(("scam-check", src));
            }
        }
        out
    }
}

pub fn try_load_calculator_rules() -> Result<CalculatorRules, String> {
    let raw = read_content_file("data_sources/calculator_rules.json")
        .map_err(|e| format!("Failed to read data_sources/calculator_rules.json: {e}"))?;
    let parsed: CalculatorRules = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid data_sources/calculator_rules.json: {e}"))?;
    if !parsed
        .take_home
        .years
        .contains_key(&parsed.default_tax_year.to_string())
    {
        return Err(format!(
            "calculator_rules.json missing default_tax_year {}",
            parsed.default_tax_year
        ));
    }
    for year in &parsed.take_home.supported_tax_years {
        let Some(year_rules) = parsed.take_home.years.get(&year.to_string()) else {
            return Err(format!(
                "calculator_rules.json missing supported tax year {year}"
            ));
        };
        if year_rules.basic_deduction_income_tax_tiers.is_empty() {
            return Err(format!(
                "calculator_rules.json year {year} basic_deduction_income_tax_tiers must be non-empty"
            ));
        }
    }
    if parsed.take_home.income_tax_brackets.is_empty()
        || parsed.take_home.employment_income_deduction_brackets.is_empty()
        || parsed.take_home.resident_tax.basic_deduction_tiers.is_empty()
        || parsed.take_home.spouse_deduction.tiers.is_empty()
    {
        return Err("calculator_rules.json take_home bracket tables must be non-empty".to_string());
    }
    Ok(parsed)
}

pub fn try_calculator_rules() -> Result<&'static CalculatorRules, String> {
    static RULES: OnceLock<Result<CalculatorRules, String>> = OnceLock::new();
    RULES
        .get_or_init(try_load_calculator_rules)
        .as_ref()
        .map_err(Clone::clone)
}

pub fn calculator_rules_api() -> ApiResult<&'static CalculatorRules> {
    try_calculator_rules().map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::citations::is_authoritative_url;

    #[test]
    fn loads_calculator_rules_with_authoritative_sources() {
        let rules = try_load_calculator_rules().expect("calculator_rules.json must load cleanly");
        assert!(rules.schema_version >= 1);
        assert!(rules.take_home.supported_tax_years.contains(&2026));
        assert!(rules.take_home.supported_tax_years.contains(&2025));

        let (emp, tot) = rules.fy2026_kenpo_rate_labels("Tokyo");
        assert_eq!(emp, "4.925%");
        assert_eq!(tot, "9.85% total");
        assert_eq!(rules.max_basic_deduction_yen(2026), 1_040_000);

        let all = rules.all_official_sources();
        assert!(all.len() >= 30);
        for (tool, src) in all {
            assert!(
                is_authoritative_url(&src.url),
                "Non-authoritative source URL for {tool}: {}",
                src.url
            );
        }
    }
}
