use serde::{Deserialize, Serialize};

use crate::models::Guide;

/// Household profile decrypted strictly client-side (never sent in plaintext to the server).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalHouseholdProfile {
    #[serde(default)]
    pub prefecture: Option<String>,
    #[serde(default)]
    pub municipality: Option<String>,
    #[serde(default)]
    pub neighborhood: Option<String>,
    #[serde(default)]
    pub resident_type: Option<String>,
    #[serde(default)]
    pub years_in_japan: Option<u32>,
    #[serde(default)]
    pub child_ages: Vec<u32>,
    #[serde(default)]
    pub expecting_child: bool,
    #[serde(default)]
    pub homeowner: bool,
    #[serde(default)]
    pub planning_solar_or_renovation: bool,
    #[serde(default)]
    pub freelance_or_business: bool,
    #[serde(default)]
    pub owns_car_or_converting_license: bool,
    #[serde(default)]
    pub planning_to_leave_japan: bool,
    #[serde(default)]
    pub interests: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchedGuide {
    pub slug: String,
    pub title: String,
    pub category: String,
    pub score: u32,
    pub reasons: Vec<String>,
    pub local_search_hints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalMatchReport {
    pub alerts: Vec<String>,
    pub matched_guides: Vec<MatchedGuide>,
}

/// Runs 100% locally against public guides JSON and a client-decrypted household profile.
/// Zero PII leaves the user's machine.
pub fn match_guides_locally(profile: &LocalHouseholdProfile, guides: &[Guide]) -> LocalMatchReport {
    let mut alerts = Vec::new();
    let pref = profile
        .prefecture
        .as_deref()
        .map(|s| s.trim().to_lowercase());
    let mun = profile
        .municipality
        .as_deref()
        .map(|s| s.trim().to_lowercase());
    let rt = profile
        .resident_type
        .as_deref()
        .map(|s| s.trim().to_lowercase());

    if let Some(yrs) = profile.years_in_japan {
        if yrs >= 5 {
            alerts.push(
                "Year 6+ Tax Residency Threshold: Check NTA Permanent Tax Resident worldwide income rules and >¥50M Overseas Asset Report (Kokugai Zaisan Chosho)."
                    .to_string(),
            );
        }
    }
    if rt.as_deref() == Some("permanent_resident") || rt.as_deref() == Some("spouse_visa") {
        alerts.push(
            "Table 2 Visa Tax Notice: Permanent Residents and Spouse Visa holders are Unlimited Gift/Inheritance Taxpayers on worldwide transfers >¥1.1M/year."
                .to_string(),
        );
    }
    if profile.child_ages.iter().any(|&a| a <= 5) {
        alerts.push(
            "Early Childcare Window: Check municipal April Hoikuen Ichiji Senko deadlines (Oct-Nov) and TMG/municipal babysitter hourly subsidies."
                .to_string(),
        );
    }
    if profile.planning_solar_or_renovation {
        alerts.push(
            "CRITICAL Sequencing Trap (Kofu Kettei Mae Chakko): Never sign a binding solar/battery/renovation contract before Cool Net Tokyo or municipal pre-application approval."
                .to_string(),
        );
    }

    let mut matched = Vec::new();

    for g in guides {
        let mut score: u32 = 0;
        let mut reasons = Vec::new();

        if let Some(ref p) = pref {
            if g.scope.prefectures.iter().any(|gp| gp.to_lowercase() == *p) {
                score += 10;
                reasons.push(format!("Covers prefecture: {p}"));
            }
        }
        if let Some(ref m) = mun {
            if g.scope.municipalities.iter().any(|gm| gm.to_lowercase() == *m) {
                score += 25;
                reasons.push(format!("Includes worked example for {m}"));
            }
        }
        if let Some(ref r) = rt {
            if g.scope.resident_types.iter().any(|gr| gr.to_lowercase() == *r) {
                score += 10;
                reasons.push(format!("Applicable to resident status: {r}"));
            }
        }

        let has_preschool = profile.child_ages.iter().any(|&a| a <= 5);
        let has_school_age = profile.child_ages.iter().any(|&a| (6..=15).contains(&a));

        if has_preschool
            && (g.topics.iter().any(|t| matches!(t.as_str(), "daycare" | "babysitters" | "childcare" | "hoikuen")))
        {
            score += 40;
            reasons.push("Matches preschool-aged child in household".to_string());
        }
        if has_school_age && g.topics.iter().any(|t| matches!(t.as_str(), "schools" | "education" | "gakudo")) {
            score += 40;
            reasons.push("Matches school-aged child in household".to_string());
        }
        if profile.expecting_child && g.topics.iter().any(|t| matches!(t.as_str(), "pregnancy" | "childbirth")) {
            score += 45;
            reasons.push("Matches expecting parents lifecycle".to_string());
        }
        if profile.homeowner && g.scope.life_stages.iter().any(|ls| ls == "homeowner") {
            score += 30;
            reasons.push("Relevant to Kanto homeowners".to_string());
        }
        if profile.planning_solar_or_renovation
            && g.topics.iter().any(|t| matches!(t.as_str(), "solar" | "renovations" | "subsidies"))
        {
            score += 45;
            reasons.push("Matches solar / eco-renovation subsidy planning".to_string());
        }
        if profile.freelance_or_business
            && g.topics.iter().any(|t| matches!(t.as_str(), "freelancing" | "business" | "taxes"))
        {
            score += 35;
            reasons.push("Matches freelance / incorporation workflow".to_string());
        }
        if profile.owns_car_or_converting_license
            && g.topics.iter().any(|t| matches!(t.as_str(), "driving" | "cars" | "shaken"))
        {
            score += 40;
            reasons.push("Matches driving license conversion / car ownership".to_string());
        }
        if profile.planning_to_leave_japan
            && g.scope.life_stages.iter().any(|ls| ls == "leaving_japan")
        {
            score += 45;
            reasons.push("Matches permanent departure planning".to_string());
        }

        for interest in &profile.interests {
            let il = interest.trim().to_lowercase();
            if il.is_empty() {
                continue;
            }
            if g.topics.iter().any(|t| t.to_lowercase().contains(&il))
                || g.slug.to_lowercase().contains(&il)
                || g.category.to_lowercase().contains(&il)
            {
                score += 35;
                reasons.push(format!("Matches interest: {il}"));
            }
        }

        if score >= 20 {
            let mun_prefix = profile
                .municipality
                .as_deref()
                .or(profile.neighborhood.as_deref())
                .unwrap_or("市区町村");
            let local_search_hints: Vec<String> = g
                .japanese_terms
                .iter()
                .take(3)
                .map(|t| format!("{mun_prefix} {}", t.search_query))
                .collect();

            matched.push(MatchedGuide {
                slug: g.slug.clone(),
                title: g.title.clone(),
                category: g.category.clone(),
                score,
                reasons,
                local_search_hints,
            });
        }
    }

    matched.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.slug.cmp(&b.slug)));
    LocalMatchReport {
        alerts,
        matched_guides: matched,
    }
}
