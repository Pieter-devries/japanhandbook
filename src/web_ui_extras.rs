use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use crate::error::ApiResult;
use crate::i18n::{self, ReaderLang};
use crate::web_ui::{
    checked_attr, domain_meta, esc, form_bool, form_val, format_int_commas, format_yen_ui,
    human_date, layout_with_desc, selected_attr, url_enc, ViewerSession,
};

fn guide_title_index() -> &'static HashMap<String, String> {
    static INDEX: OnceLock<HashMap<String, String>> = OnceLock::new();
    INDEX.get_or_init(|| {
        crate::seeds::all_kanto_guides()
            .into_iter()
            .map(|g| (g.slug, g.title))
            .collect()
    })
}

fn title_case_slug(slug: &str) -> String {
    slug.split('-')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn resolve_guide_title(slug: &str, lang: ReaderLang) -> String {
    if lang != ReaderLang::En {
        if let Some((title, _)) = i18n::localized_guide_title_summary(slug, lang) {
            return title.to_string();
        }
    }
    guide_title_index()
        .get(slug)
        .cloned()
        .unwrap_or_else(|| title_case_slug(slug))
}

fn resolve_packet_title(slug: &str, lang: ReaderLang) -> String {
    if lang != ReaderLang::En {
        if let Some(title) = i18n::localized_packet_title(slug, lang) {
            return title.to_string();
        }
    }
    crate::packets::find_packet(slug)
        .map(|p| p.title.clone())
        .unwrap_or_else(|| title_case_slug(slug))
}

fn resolve_tool_title(slug: &str, lang: ReaderLang) -> String {
    if lang != ReaderLang::En {
        if let Some((title, _)) = i18n::localized_tool_title_summary(slug, lang) {
            return title.to_string();
        }
    }
    match slug {
        "furusato" => "Furusato Nozei limit & remaining room calculator".to_string(),
        "take-home" => "Take-home pay calculator".to_string(),
        "movein-cost" => "Move-in cost estimator".to_string(),
        "moveout-cost" => "Move-out cost estimator".to_string(),
        "pr-points" => "PR & HSP points calculator".to_string(),
        "tax-residency" => "5-year tax residency checker".to_string(),
        "loan-finder" => "Loan finder & rate comparator".to_string(),
        "mail-decoder" => "Japanese mail decoder".to_string(),
        "medicine-checker" => "Medicine import checker".to_string(),
        "form-helper" => "Wareki & paper-form helper".to_string(),
        _ => title_case_slug(slug),
    }
}

fn build_query_url(base: &str, params: &[(&str, &str)]) -> String {
    let mut qs = String::new();
    for &(k, v) in params {
        if v.is_empty() || v == "all" {
            continue;
        }
        if !qs.is_empty() {
            qs.push_str("&amp;");
        }
        qs.push_str(k);
        qs.push('=');
        qs.push_str(&url_enc(v));
    }
    if qs.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{qs}")
    }
}

fn str_at<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn u64_at(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn f64_at(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn yen_from_val(v: &Value, key: &str) -> String {
    let raw = v
        .get(key)
        .and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_u64().and_then(|u| i64::try_from(u).ok()))
        })
        .unwrap_or(0);
    format_yen_ui(raw)
}

fn render_error_banner(error: Option<&str>) -> String {
    let Some(msg) = error.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let heading = match i18n::current_reader_lang() {
        ReaderLang::Ja => "入力内容をご確認ください",
        ReaderLang::ZhHans => "请检查您的输入内容",
        ReaderLang::En => "Please check your entries",
    };
    format!(
        r#"<div class="error-summary" role="alert"><h2>{heading}</h2><p>{}</p></div>"#,
        esc(msg)
    )
}

fn render_verdict(eyebrow: &str, tone: &str, headline: &str, detail: &str) -> String {
    let cls = match tone {
        "low" | "elevated" | "high" | "critical" => tone,
        _ => "elevated",
    };
    format!(
        r#"<div class="verdict verdict-{cls}">
        <span class="verdict-eyebrow">{eyebrow}</span>
        <h2 class="verdict-title">{headline}</h2>
        <p class="verdict-body">{detail}</p>
      </div>"#,
        eyebrow = esc(eyebrow),
        headline = esc(headline),
        detail = esc(detail),
    )
}

fn render_ratio_bars(title: &str, rows: &[(&str, f64, &str)]) -> String {
    let mut inner = String::new();
    for &(label, pct, cls) in rows {
        let clamped = pct.clamp(0.0, 100.0);
        inner.push_str(&format!(
            r#"<div class="ratio-row">
              <div class="ratio-head"><span>{}</span><strong>{clamped:.1}%</strong></div>
              <progress class="ratio-progress {cls}" max="100" value="{clamped:.1}">{clamped:.1}%</progress>
            </div>"#,
            esc(label),
        ));
    }
    format!(
        r#"<section class="result-section">
        <h2>{title}</h2>
        <div class="ratio-bars">{inner}</div>
      </section>"#,
        title = esc(title),
    )
}

fn render_warnings(warnings: Option<&Vec<Value>>) -> String {
    let Some(items) = warnings else {
        return String::new();
    };
    let mut out = String::new();
    for item in items {
        if let Some(txt) = item.as_str() {
            out.push_str(&format!(
                r#"<div class="notice notice-amber">{}</div>"#,
                esc(txt)
            ));
        }
    }
    out
}

fn render_related_guides(guides: Option<&Vec<Value>>) -> String {
    let Some(items) = guides else {
        return String::new();
    };
    let lang = i18n::current_reader_lang();
    let topic_lbl = match lang {
        ReaderLang::Ja => "ガイド",
        ReaderLang::ZhHans => "指南",
        ReaderLang::En => "Guide",
    };
    let sec_title = match lang {
        ReaderLang::Ja => "関連ガイド",
        ReaderLang::ZhHans => "相关指南",
        ReaderLang::En => "Related guides",
    };
    let mut cards = String::new();
    for g in items {
        let slug = str_at(g, "slug");
        if slug.is_empty() {
            continue;
        }
        let title = if lang != ReaderLang::En {
            i18n::localized_guide_title_summary(slug, lang)
                .map(|(t, _)| t)
                .unwrap_or_else(|| str_at(g, "title"))
        } else {
            str_at(g, "title")
        };
        let book_icon = crate::web_ui::GUIDE_BOOK_ICON_SM;
        cards.push_str(&format!(
            r#"<a class="related-card" href="/guides/{}">
              <span class="related-card-topic">{book_icon}{topic_lbl}</span>
              <strong class="related-card-title">{}</strong>
            </a>"#,
            url_enc(slug),
            esc(title),
        ));
    }
    if cards.is_empty() {
        return String::new();
    }
    format!(
        r#"<section class="result-section">
        <h2>{sec_title}</h2>
        <div class="related-grid">{cards}</div>
      </section>"#
    )
}

fn render_sources_disclosure_with_titles(
    label: &str,
    sources: Option<&Vec<Value>>,
    localized_titles: Option<&[String]>,
) -> String {
    let Some(items) = sources else {
        return String::new();
    };
    let mut list = String::new();
    for (idx, src) in items.iter().enumerate() {
        let url = str_at(src, "url");
        let title = localized_titles
            .and_then(|arr| arr.get(idx))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| str_at(src, "title"));
        if url.is_empty() {
            continue;
        }
        list.push_str(&format!(
            r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{}</a></div>"#,
            esc(url),
            esc(title),
        ));
    }
    if list.is_empty() {
        return String::new();
    }
    format!(
        r#"<details class="disclosure">
        <summary>{}</summary>
        <div>{list}</div>
      </details>"#,
        esc(label),
    )
}

fn render_sources_disclosure(label: &str, sources: Option<&Vec<Value>>) -> String {
    render_sources_disclosure_with_titles(label, sources, None)
}

fn render_phone_cell(phone: &str) -> String {
    let trimmed = phone.trim();
    if trimmed.is_empty() {
        return r#"<span class="meta">&mdash;</span>"#.to_string();
    }
    let tel: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '#'))
        .collect();
    if tel.len() >= 3 {
        format!(
            r#"<a class="desk-phone" href="tel:{}">{}</a>"#,
            esc(&tel),
            esc(trimmed)
        )
    } else {
        esc(trimmed)
    }
}

fn rel_nofollow_if_query(href: &str) -> &'static str {
    if href.contains('?') {
        r#" rel="nofollow""#
    } else {
        ""
    }
}

fn render_chips(chips: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for &(label, href) in chips {
        let rel = rel_nofollow_if_query(href);
        out.push_str(&format!(
            r#"<a class="chip" href="{}"{rel}>{}</a>"#,
            esc(href),
            esc(label),
        ));
    }
    format!(r#"<div class="suggestion-chips no-print">{out}</div>"#)
}

// 1. Take-Home Pay & Furusato Nozei Calculator (/tools/take-home)

fn take_home_kenpo_label(prefecture: &str) -> String {
    match crate::rules::try_calculator_rules() {
        Ok(rules) => rules.fy2026_kenpo_rate_labels(prefecture).0,
        Err(_) => "—".to_string(),
    }
}

fn take_home_basic_deduction_yen(tax_year: u32) -> u64 {
    crate::rules::try_calculator_rules()
        .map_or(0, |rules| rules.max_basic_deduction_yen(tax_year))
}

fn t(lang: ReaderLang, key: &str, en: &str) -> String {
    esc(i18n::tool_text(lang, key, en))
}

fn t_term(lang: ReaderLang, key: &str, en: &str, ja_term: &str) -> String {
    let escaped = esc(i18n::tool_text(lang, key, en));
    let term_html = if lang == ReaderLang::Ja {
        esc(ja_term)
    } else {
        format!(r#"<span lang="ja">{}</span>"#, esc(ja_term))
    };
    escaped.replace("{term}", &term_html)
}

fn render_take_home_form(src: Option<&Value>) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let gross = crate::web_ui::form_val_preserving_empty(src, "annual_gross_yen", "5000000");
    let bonus = form_val(src, "bonus_annual_yen", "0");
    let default_pref = if src.is_none() {
        crate::areas::current_reader_city()
            .map(|a| a.prefecture.to_ascii_lowercase())
            .unwrap_or_else(|| "tokyo".to_string())
    } else {
        "tokyo".to_string()
    };
    let pref_from_src = form_val(src, "prefecture", "");
    let pref = if !pref_from_src.is_empty() {
        pref_from_src
    } else {
        form_val(src, "pref", &default_pref)
    }
    .to_ascii_lowercase();
    let mode = form_val(src, "employment_mode", "employee").to_ascii_lowercase();
    let tax_year = form_val(src, "tax_year", "2026");
    let ideco = form_val(src, "ideco_monthly_yen", "0");
    let deps = form_val(src, "dependents", "0");
    let blue_ret = form_bool(src, "blue_return_650k", true);
    let age_40_64 = form_bool(src, "age_40_to_64", false);
    let has_spouse = form_bool(src, "has_spouse", false);
    let first_year = form_bool(src, "first_year_in_japan", false);

    let open_adv = bonus != "0"
        || ideco != "0"
        || deps != "0"
        || tax_year == "2025"
        || !blue_ret
        || age_40_64
        || has_spouse
        || first_year;
    let adv_open = if open_adv { " open" } else { "" };

    let basic_yen_2026 = take_home_basic_deduction_yen(2026);
    let th_y26_basic_k = format_int_commas(&(basic_yen_2026 / 1_000).to_string());
    let th_y26_basic_man = format_int_commas(&(basic_yen_2026 / 10_000).to_string());
    let pref_opt = |key: &str, en_tpl: &str, slug: &str| {
        t(lang, key, en_tpl).replace("{rate}", &esc(&take_home_kenpo_label(slug)))
    };

    format!(
        r#"<form method="GET" action="/tools/take-home" class="flow-form" autocomplete="off" data-form-type="other">
        <div class="field-row">
          <div class="field">
            <label for="th-gross">{gross_label}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="th-gross" name="annual_gross_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{gross}" required />
            </div>
            <p class="field-hint">{gross_hint}</p>
          </div>
          <div class="field">
            <label for="th-pref">{pref_label}</label>
            <select id="th-pref" name="prefecture">
              <option value="tokyo"{p_tyo}>{opt_tyo}</option>
              <option value="kanagawa"{p_kng}>{opt_kng}</option>
              <option value="saitama"{p_sai}>{opt_sai}</option>
              <option value="chiba"{p_chb}>{opt_chb}</option>
              <option value="osaka"{p_osa}>{opt_osa}</option>
              <option value="kyoto"{p_kyo}>{opt_kyo}</option>
              <option value="hyogo"{p_hyo}>{opt_hyo}</option>
            </select>
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{regime_legend}</legend>
          <div class="calc-option-grid">
            <label class="option-card"><input type="radio" name="employment_mode" value="employee"{m_emp} /><span class="option-text"><strong>{emp_title}</strong><small>{emp_desc}</small></span></label>
            <label class="option-card"><input type="radio" name="employment_mode" value="freelancer"{m_free} /><span class="option-text"><strong>{free_title}</strong><small>{free_desc}</small></span></label>
          </div>
        </fieldset>

        <details class="disclosure"{adv_open}>
          <summary>{adv_summary}</summary>
          <div class="stack">
            <div class="field-row">
              <div class="field">
                <label for="th-bonus">{bonus_label}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="th-bonus" name="bonus_annual_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{bonus}" />
                </div>
              </div>
              <div class="field">
                <label for="th-year">{year_label}</label>
                <select id="th-year" name="tax_year">
                  <option value="2026"{y_26}>{opt_2026}</option>
                  <option value="2025"{y_25}>{opt_2025}</option>
                </select>
              </div>
            </div>

            <div class="field-row">
              <div class="field">
                <label for="th-ideco">{ideco_label}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="th-ideco" name="ideco_monthly_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{ideco}" />
                </div>
                <p class="field-hint">{ideco_hint}</p>
              </div>
              <div class="field">
                <label for="th-deps">{deps_label}</label>
                <input id="th-deps" name="dependents" type="number" min="0" max="15" step="1" value="{deps}" />
                <p class="field-hint">{deps_hint}</p>
              </div>
            </div>

            <div class="field">
              <label for="th-blue">{blue_label}</label>
              <select id="th-blue" name="blue_return_650k">
                <option value="true"{br_t}>{blue_yes}</option>
                <option value="false"{br_f}>{blue_no}</option>
              </select>
            </div>

            <div class="calc-check-grid">
              <label class="option-card"><input type="checkbox" name="age_40_to_64" value="true"{chk_40} /><span class="option-text">{chk_40_lbl}</span></label>
              <label class="option-card"><input type="checkbox" name="has_spouse" value="true"{chk_sp} /><span class="option-text">{chk_sp_lbl}</span></label>
              <label class="option-card"><input type="checkbox" name="first_year_in_japan" value="true"{chk_y1} /><span class="option-text">{chk_y1_lbl}</span></label>
            </div>
          </div>
        </details>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/take-home">{reset_lbl}</a>
        </div>
      </form>"#,
        gross_label = t(lang, "takehome.gross_label", "Annual gross compensation (¥ JPY)"),
        gross_hint = t(lang, "takehome.gross_hint", "Total salary + bonuses (or annual business net profit for freelancers)."),
        pref_label = t(lang, "takehome.pref_label", "Prefecture (FY2026 Kyokai Kenpo rate)"),
        opt_tyo = pref_opt("takehome.pref_tyo_tpl", "Tokyo (Kanto, FY2026: {rate} health)", "tokyo"),
        opt_kng = pref_opt("takehome.pref_kng_tpl", "Kanagawa (Kanto, FY2026: {rate} health)", "kanagawa"),
        opt_sai = pref_opt("takehome.pref_sai_tpl", "Saitama (Kanto, FY2026: {rate} health)", "saitama"),
        opt_chb = pref_opt("takehome.pref_chb_tpl", "Chiba (Kanto, FY2026: {rate} health)", "chiba"),
        opt_osa = pref_opt("takehome.pref_osa_tpl", "Osaka (Kansai, FY2026: {rate} health)", "osaka"),
        opt_kyo = pref_opt("takehome.pref_kyo_tpl", "Kyoto (Kansai, FY2026: {rate} health)", "kyoto"),
        opt_hyo = pref_opt("takehome.pref_hyo_tpl", "Hyogo (Kansai, FY2026: {rate} health)", "hyogo"),
        regime_legend = t(lang, "takehome.regime_legend", "Insurance & tax regime"),
        emp_title = t(lang, "takehome.emp_title", "Company employee (Shakai Hoken)"),
        emp_desc = t(lang, "takehome.emp_desc", "Employer splits Kyokai Kenpo health & Kosei Nenkin pension 50/50"),
        free_title = t(lang, "takehome.free_title", "Freelancer / sole proprietor"),
        free_desc = t(lang, "takehome.free_desc", "Municipal NHI benchmark + National Pension + optional Blue Return"),
        adv_summary = t(lang, "takehome.adv_summary", "Adjust bonus, deductions, age 40–64 & Year-1 status (optional)"),
        bonus_label = t(lang, "takehome.bonus_label", "Annual bonus portion (¥ JPY, included in gross)"),
        year_label = t(lang, "takehome.year_label", "Tax rule year"),
        opt_2026 = t(lang, "takehome.year_2026_tpl", "2026 (¥{k}k Basic Deduction + Child Support)")
            .replace("{k}", &esc(&th_y26_basic_k))
            .replace("{man}", &esc(&th_y26_basic_man)),
        opt_2025 = t(lang, "takehome.year_2025", "2025 (comparison mode)"),
        ideco_label = t(lang, "takehome.ideco_label", "Monthly iDeCo contribution (employee max ¥23,000 / freelancer ¥68,000)"),
        ideco_hint = t(lang, "takehome.ideco_hint", "Employee limit is ¥23,000/mo max (¥20,000 or ¥12,000 with a corporate pension); freelancers may contribute up to ¥68,000/mo."),
        deps_label = t(lang, "takehome.deps_label", "Qualifying dependents (aged 16+)"),
        deps_hint = t(lang, "takehome.deps_hint", "Children aged 0–15 receive ¥0 tax deduction (replaced by Child Allowance); ages 19–22 qualify for ¥630,000 (verify age tiers)."),
        blue_label = t(lang, "takehome.blue_label", "Blue Return e-Tax deduction (freelancers)"),
        blue_yes = t(lang, "takehome.blue_yes_tpl", "Yes: ¥650,000 Blue Return ({term})").replace("{term}", "青色申告"),
        blue_no = t(lang, "takehome.blue_no", "No: White Return / ¥0"),
        chk_40_lbl = t(lang, "takehome.chk_40_64", "Aged 40–64 (adds Nursing Care / Kaigo insurance)"),
        chk_sp_lbl = t(lang, "takehome.chk_spouse", "Qualifying spouse deduction"),
        chk_y1_lbl = t(lang, "takehome.chk_year1", "First year in Japan (Year-1 paycheck Resident Tax is ¥0; billed June Year 2)"),
        submit_lbl = esc(ui.extras_take_home_btn),
        reset_lbl = esc(ui.reset_btn),
        gross = esc(&format_int_commas(&gross)),
        bonus = esc(&format_int_commas(&bonus)),
        p_tyo = selected_attr(pref == "tokyo"),
        p_kng = selected_attr(pref == "kanagawa"),
        p_sai = selected_attr(pref == "saitama"),
        p_chb = selected_attr(pref == "chiba"),
        p_osa = selected_attr(pref == "osaka"),
        p_kyo = selected_attr(pref == "kyoto"),
        p_hyo = selected_attr(pref == "hyogo"),
        m_emp = checked_attr(mode != "freelancer"),
        m_free = checked_attr(mode == "freelancer"),
        adv_open = adv_open,
        y_26 = selected_attr(tax_year != "2025"),
        y_25 = selected_attr(tax_year == "2025"),
        ideco = esc(&format_int_commas(&ideco)),
        deps = esc(&deps),
        br_t = selected_attr(blue_ret),
        br_f = selected_attr(!blue_ret),
        chk_40 = checked_attr(age_40_64),
        chk_sp = checked_attr(has_spouse),
        chk_y1 = checked_attr(first_year),
    )
}

fn render_take_home_breakdown(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let per_yr = t(lang, "common.per_yr_suffix", "/yr");
    let per_mo = t(lang, "common.per_mo_suffix", "/mo");
    let mut rows_html = String::new();
    if let Some(arr) = res.get("breakdown").and_then(Value::as_array) {
        for r in arr {
            let label = str_at(r, "label");
            let jp = str_at(r, "japanese_label");
            let note = str_at(r, "rate_note");
            let ann = yen_from_val(r, "annual_yen");
            let mo = yen_from_val(r, "monthly_yen");
            let jp_html = if jp.trim().is_empty() || jp.trim() == label.trim() {
                String::new()
            } else {
                format!(r#" <span class="meta" lang="ja">{}</span>"#, esc(jp))
            };
            rows_html.push_str(&format!(
                r#"<div class="breakdown-row">
                  <div>
                    <strong>{label}</strong>{jp_html}
                    <div class="meta">{note}</div>
                  </div>
                  <span><strong>{ann}</strong>{per_yr} <span class="meta">({mo}{per_mo})</span></span>
                </div>"#,
                label = esc(label),
                note = esc(note),
                ann = esc(&ann),
                mo = esc(&mo),
            ));
        }
    }
    let heading = t(lang, "takehome.breakdown_heading", "Annual & monthly tax and insurance breakdown");
    format!(
        r#"<section class="result-section">
        <h2>{heading}</h2>
        <div class="breakdown-list">{rows_html}</div>
      </section>"#
    )
}

fn render_furusato_panel(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let fg = &res["furusato_guide"];
    let safe = yen_from_val(fg, "safe_cap_yen");
    let hard = yen_from_val(fg, "hard_cap_yen");
    let cost = yen_from_val(fg, "net_self_burden_yen");
    let marginal = f64_at(fg, "marginal_income_tax_rate_pct");
    let one_stop = str_at(fg, "one_stop_deadline");
    let kakutei = str_at(fg, "kakutei_shinkoku_deadline");

    let mut notes_html = String::new();
    if let Some(notes) = fg.get("notes").and_then(Value::as_array) {
        for n in notes {
            if let Some(s) = n.as_str() {
                notes_html.push_str(&format!(r#"<li>{}</li>"#, esc(s)));
            }
        }
    }

    format!(
        r#"<section class="result-section">
        <div class="panel stack">
          <div class="panel-head">
            <h2>{heading}</h2>
            <a class="meta-link" href="/tools/furusato">{cta}</a>
          </div>
          <div class="breakdown-list">
            <div class="breakdown-row"><div><strong>{safe_title}</strong><div class="meta">{safe_meta}</div></div><span><strong>{safe}</strong></span></div>
            <div class="breakdown-row"><div><strong>{hard_title}</strong><div class="meta">{hard_meta}</div></div><span>{hard}</span></div>
            <div class="breakdown-row"><div><strong>{burden_title}</strong><div class="meta">{burden_meta}</div></div><span>{cost}</span></div>
            <div class="breakdown-row"><div><strong>{onestop_title}</strong><div class="meta">{one_stop}</div></div><span class="pill">{onestop_pill}</span></div>
            <div class="breakdown-row"><div><strong>{kakutei_title}</strong><div class="meta">{kakutei}</div></div><span class="pill">{kakutei_pill}</span></div>
          </div>
          <ul class="advice-list">{notes_html}</ul>
        </div>
      </section>"#,
        heading = t(lang, "takehome.furusato_heading", "Furusato Nozei donation allowance"),
        cta = t(lang, "takehome.furusato_cta", "Have a Gensen slip, mortgage credit, or RSUs? Open dedicated Furusato calculator →"),
        safe_title = t(lang, "takehome.furusato_safe_title", "Recommended safe cap"),
        safe_meta = t(lang, "takehome.furusato_safe_meta", "Includes ¥4,000 buffer rounded down to ¥1,000"),
        hard_title = t(lang, "takehome.furusato_hard_title", "Statutory formula ceiling"),
        hard_meta = t(lang, "takehome.furusato_hard_meta_tpl", "Marginal income tax bracket: {pct}% (+2.1% surtax)")
            .replace("{pct}", &format!("{marginal:.1}")),
        burden_title = t(lang, "takehome.furusato_burden_title", "Self-paid net cost"),
        burden_meta = t(lang, "takehome.furusato_burden_meta", "Applies when total stays within your ceiling"),
        onestop_title = t(lang, "takehome.furusato_onestop_title", "One-Stop Exception deadline"),
        onestop_pill = t(lang, "takehome.furusato_onestop_pill", "Employees ≤5 towns"),
        kakutei_title = t(lang, "takehome.furusato_kakutei_title", "Kakutei Shinkoku deadline"),
        kakutei_pill = t(lang, "takehome.furusato_kakutei_pill", "Tax return filers"),
        safe = esc(&safe),
        hard = esc(&hard),
        cost = esc(&cost),
        one_stop = esc(one_stop),
        kakutei = esc(kakutei),
    )
}

fn render_take_home_result(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let v = &res["verdict"];
    let verdict_html = render_verdict(
        i18n::tool_text(lang, "takehome.verdict_eyebrow", "Estimated take-home pay"),
        str_at(v, "tone"),
        str_at(v, "headline"),
        str_at(v, "detail"),
    );

    let s = &res["summary"];
    let mo_net = u64_at(s, "monthly_net_yen");
    let mo_net_str = yen_from_val(s, "monthly_net_yen");
    let ann_net_str = yen_from_val(s, "annual_net_yen");
    let eff_pct = f64_at(s, "effective_deduction_pct");
    let furusato_str = yen_from_val(s, "furusato_safe_cap_yen");

    let stats_html = format!(
        r#"<div class="calc-stat-grid">
        <div class="calc-stat"><span class="calc-stat-value">{mo_net}</span><span class="calc-stat-label">{lbl_mo}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{ann_net}</span><span class="calc-stat-label">{lbl_ann}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{eff_pct:.1}%</span><span class="calc-stat-label">{lbl_eff}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{furusato}</span><span class="calc-stat-label">{lbl_fur}</span></div>
      </div>"#,
        mo_net = esc(&mo_net_str),
        ann_net = esc(&ann_net_str),
        furusato = esc(&furusato_str),
        lbl_mo = t(lang, "takehome.stat_monthly", "Monthly net (est.)"),
        lbl_ann = t(lang, "takehome.stat_annual", "Annual take-home"),
        lbl_eff = t(lang, "takehome.stat_eff", "Total tax & social"),
        lbl_fur = t(lang, "takehome.stat_furusato", "Safe Furusato cap"),
    );

    let rb = &res["ratio_bars"];
    let ratio_html = render_ratio_bars(
        i18n::tool_text(lang, "takehome.ratio_heading", "Where every yen of gross pay goes"),
        &[
            (
                i18n::tool_text(lang, "takehome.ratio_net", "Net take-home pay"),
                f64_at(rb, "net_pct"),
                "ratio-net",
            ),
            (
                i18n::tool_text(lang, "takehome.ratio_tax", "Income & resident taxes"),
                f64_at(rb, "tax_pct"),
                "ratio-tax",
            ),
            (
                i18n::tool_text(
                    lang,
                    "takehome.ratio_social",
                    "Health, pension & employment insurance",
                ),
                f64_at(rb, "social_pct"),
                "ratio-social",
            ),
        ],
    );

    let ded = &res["deductions_applied"];
    let ded_html = format!(
        r#"<details class="disclosure">
        <summary>{ded_summary}</summary>
        <div class="breakdown-list">
          <div class="breakdown-row"><div><strong>{ded_earned}</strong></div><span>{v_earned}</span></div>
          <div class="breakdown-row"><div><strong>{ded_total}</strong></div><span>{v_total}</span></div>
          <div class="breakdown-row"><div><strong>{ded_basic}</strong></div><span>{v_bit} / {v_brt}</span></div>
          <div class="breakdown-row"><div><strong>{ded_soc}</strong></div><span>{v_soc}</span></div>
          <div class="breakdown-row"><div><strong>{ded_ideco}</strong></div><span>{v_ideco}</span></div>
          <div class="breakdown-row"><div><strong>{ded_sp_dep}</strong></div><span>{v_sp} + {v_dep}</span></div>
        </div>
      </details>"#,
        ded_summary = t(lang, "takehome.ded_summary", "Deductions applied in this calculation"),
        ded_earned = t(lang, "takehome.ded_earned", "Earned income / Blue Return deduction"),
        ded_total = t(lang, "takehome.ded_total_inc", "Net income after earned deduction"),
        ded_basic = t(lang, "takehome.ded_basic", "Basic deduction (Income Tax / Resident Tax)"),
        ded_soc = t(lang, "takehome.ded_social", "Social insurance deduction"),
        ded_ideco = t(lang, "takehome.ded_ideco", "iDeCo annual deduction"),
        ded_sp_dep = t(lang, "takehome.ded_spouse_dep", "Spouse + dependent deductions (IT)"),
        v_earned = esc(&yen_from_val(ded, "earned_income_deduction_yen")),
        v_total = esc(&yen_from_val(ded, "total_income_yen")),
        v_bit = esc(&yen_from_val(ded, "basic_deduction_it_yen")),
        v_brt = esc(&yen_from_val(ded, "basic_deduction_rt_yen")),
        v_soc = esc(&yen_from_val(ded, "social_insurance_deduction_yen")),
        v_ideco = esc(&yen_from_val(ded, "ideco_annual_yen")),
        v_sp = esc(&yen_from_val(ded, "spouse_deduction_it_yen")),
        v_dep = esc(&yen_from_val(ded, "dependent_deduction_it_yen")),
    );

    let handoff_title = t(lang, "takehome.handoff_title_tpl", "House hunting on {amount}/month?")
        .replace("{amount}", &esc(&mo_net_str));
    let handoff_body = t(
        lang,
        "takehome.handoff_body",
        "Check apartment move-in cash, Art. 46 0.5-month brokerage limits, and rent affordability.",
    );
    let calc_icon = crate::web_ui::CTA_ICON_CALC;
    let handoff_cta = format!(
        r#"<a class="cta-card" href="/tools/movein-cost?monthly_net_income_yen={mo_net}">
        <span class="cta-card-icon" aria-hidden="true">{calc_icon}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{handoff_title}</span>
          <span class="cta-card-body">{handoff_body}</span>
        </span>
      </a>"#,
    );

    format!(
        "{verdict_html}{stats_html}{ratio_html}{}{}{}{ded_html}{handoff_cta}{}{}",
        render_warnings(res.get("warnings").and_then(Value::as_array)),
        render_take_home_breakdown(res),
        render_furusato_panel(res),
        render_related_guides(res.get("related_guides").and_then(Value::as_array)),
        render_sources_disclosure(
            i18n::tool_text(
                lang,
                "takehome.sources_summary",
                "Official NTA, Kyokai Kenpo & pension sources",
            ),
            res.get("official_sources").and_then(Value::as_array)
        ),
    )
}

pub fn render_take_home_page(
    prefill: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let chips = match lang {
        ReaderLang::Ja => render_chips(&[
            (
                "年収500万円・東京都・会社員",
                "/tools/take-home?annual_gross_yen=5000000&prefecture=tokyo&employment_mode=employee",
            ),
            (
                "年収800万円・神奈川県・来日1年目",
                "/tools/take-home?annual_gross_yen=8000000&prefecture=kanagawa&first_year_in_japan=true",
            ),
            (
                "年収600万円・フリーランス＋iDeCo",
                "/tools/take-home?annual_gross_yen=6000000&prefecture=tokyo&employment_mode=freelancer&blue_return_650k=true&ideco_monthly_yen=68000",
            ),
            (
                "年収1,200万円・埼玉県・配偶者あり",
                "/tools/take-home?annual_gross_yen=12000000&prefecture=saitama&has_spouse=true",
            ),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            (
                "年薪 500 万日元・东京・上班族",
                "/tools/take-home?annual_gross_yen=5000000&prefecture=tokyo&employment_mode=employee",
            ),
            (
                "年薪 800 万日元・神奈川・来日第 1 年",
                "/tools/take-home?annual_gross_yen=8000000&prefecture=kanagawa&first_year_in_japan=true",
            ),
            (
                "年薪 600 万日元・自由职业 + iDeCo",
                "/tools/take-home?annual_gross_yen=6000000&prefecture=tokyo&employment_mode=freelancer&blue_return_650k=true&ideco_monthly_yen=68000",
            ),
            (
                "年薪 1,200 万日元・埼玉・有配偶",
                "/tools/take-home?annual_gross_yen=12000000&prefecture=saitama&has_spouse=true",
            ),
        ]),
        _ => render_chips(&[
            (
                "¥5M Tokyo employee",
                "/tools/take-home?annual_gross_yen=5000000&prefecture=tokyo&employment_mode=employee",
            ),
            (
                "¥8M Kanagawa + 1st year",
                "/tools/take-home?annual_gross_yen=8000000&prefecture=kanagawa&first_year_in_japan=true",
            ),
            (
                "¥6M Freelancer + iDeCo",
                "/tools/take-home?annual_gross_yen=6000000&prefecture=tokyo&employment_mode=freelancer&blue_return_650k=true&ideco_monthly_yen=68000",
            ),
            (
                "¥12M Saitama + spouse",
                "/tools/take-home?annual_gross_yen=12000000&prefecture=saitama&has_spouse=true",
            ),
        ]),
    };
    let (page_title, page_lead) = i18n::localized_tool_title_summary("take-home", lang).unwrap_or((
        "Take-home pay & Furusato Nozei calculator",
        "Estimate 2026/2025 net salary, Year-2 Resident Tax impact, social insurance caps, and safe Furusato Nozei limits.",
    ));
    let src = result.and_then(|r| r.get("inputs")).or(prefill);
    let err_html = render_error_banner(error);
    let form_html = render_take_home_form(src);
    let has_result = result.is_some();
    let split_cls = if has_result {
        " calc-workspace-split"
    } else {
        ""
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{} &darr;</a></div></div>"##,
            render_take_home_result(res),
            t(lang, "common.edit_inputs", "Edit inputs"),
        ),
        None => String::new(),
    };

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>
      {chips}
      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}
        <div class="calc-form-pane panel" id="edit-inputs">{form_html}</div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
    );

    Ok(crate::web_ui::layout_with_desc(
        page_title,
        "tools",
        "",
        "",
        viewer,
        Some(page_lead),
        &body,
    ))
}

// 1B. Dedicated Furusato Nozei Limit & Remaining Room Calculator (/tools/furusato)

fn build_furusato_url(mode: &str, lang: ReaderLang, extra: &[(&str, &str)]) -> String {
    let mut params: Vec<(&str, &str)> = Vec::new();
    if mode == "gensen" {
        params.push(("mode", "gensen"));
    }
    params.extend_from_slice(extra);
    if lang != ReaderLang::En {
        params.push(("lang", lang.code()));
    }
    if params.is_empty() {
        "/tools/furusato".to_string()
    } else {
        let qs: Vec<String> = params
            .iter()
            .map(|(k, v)| format!("{}={}", url_enc(k), url_enc(v)))
            .collect();
        format!("/tools/furusato?{}", qs.join("&"))
    }
}

fn render_furusato_form(prefill: Option<&Value>, result: Option<&Value>) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let src = result.and_then(|r| r.get("inputs")).or(prefill);

    let mode_raw = form_val(src, "mode", "quick").to_ascii_lowercase();
    let is_gensen = matches!(
        mode_raw.as_str(),
        "gensen" | "slip" | "gensen_choshuhyo" | "exact"
    );
    let mode_val = if is_gensen { "gensen" } else { "quick" };

    let sal_present = src.is_some_and(|v| v.get("annual_salary_yen").is_some());
    let gross_present = src.is_some_and(|v| v.get("annual_gross_yen").is_some());
    let salary_raw = if sal_present {
        crate::web_ui::form_val_preserving_empty(src, "annual_salary_yen", "7500000")
    } else if gross_present {
        crate::web_ui::form_val_preserving_empty(src, "annual_gross_yen", "7500000")
    } else {
        "7500000".to_string()
    };
    let bonus_raw = form_val(src, "bonus_annual_yen", "0");
    let default_pref = crate::areas::current_reader_city()
        .map(|a| a.prefecture.to_ascii_lowercase())
        .unwrap_or_else(|| "tokyo".to_string());
    let pref_from_src = form_val(src, "prefecture", "");
    let pref = if !pref_from_src.is_empty() {
        pref_from_src
    } else {
        form_val(src, "pref", &default_pref)
    }
    .to_ascii_lowercase();
    let emp_mode = form_val(src, "employment_mode", "employee").to_ascii_lowercase();
    let tax_year = form_val(src, "tax_year", "2026");

    let ideco_raw = form_val(src, "ideco_monthly_yen", "0");
    let deps_raw = form_val(src, "dependents", "0");
    let has_spouse = form_bool(src, "has_spouse", false);
    let age_40_to_64 = form_bool(src, "age_40_to_64", false);
    let blue_ret = form_bool(src, "blue_return_650k", false);

    // Gensen slip boxes default to readable example values when opening blank ?mode=gensen tab,
    // while preserving explicit cleared/partial submissions on validation errors.
    let slip_submitted = src.is_some_and(|v| {
        [
            "slip_gross_yen",
            "slip_after_earned_yen",
            "slip_total_deductions_yen",
            "slip_mortgage_credit_yen",
        ]
        .iter()
        .any(|k| v.get(k).is_some())
    });
    let slip_gross = if slip_submitted {
        crate::web_ui::form_val_preserving_empty(src, "slip_gross_yen", "")
    } else {
        "9500000".to_string()
    };
    let slip_after = if slip_submitted {
        crate::web_ui::form_val_preserving_empty(src, "slip_after_earned_yen", "")
    } else {
        "7550000".to_string()
    };
    let slip_ded = if slip_submitted {
        crate::web_ui::form_val_preserving_empty(src, "slip_total_deductions_yen", "")
    } else {
        "1820000".to_string()
    };
    let slip_mort = if slip_submitted {
        crate::web_ui::form_val_preserving_empty(src, "slip_mortgage_credit_yen", "")
    } else {
        "0".to_string()
    };

    let mort_credit = form_val(src, "mortgage_credit_yen", "0");
    let mort_year1 = form_bool(src, "mortgage_year_1", false);
    let medical = form_val(src, "medical_expenses_yen", "0");
    let insurance = form_val(src, "insurance_deduction_yen", "0");
    let other_inc = form_val(src, "other_income_yen", "0");

    let donated = form_val(src, "already_donated_yen", "0");
    let towns_str = form_val(src, "municipalities_count", "0");
    let towns_num: u32 = if towns_str == "6+" {
        6
    } else {
        towns_str.trim().parse::<u32>().unwrap_or(0)
    };

    let open_adv = mort_credit != "0"
        || ideco_raw != "0"
        || medical != "0"
        || insurance != "0"
        || other_inc != "0"
        || mort_year1
        || tax_year == "2025"
        || age_40_to_64
        || blue_ret
        || has_spouse
        || deps_raw != "0";
    let adv_open = if open_adv { " open" } else { "" };

    let (
        sal_lbl,
        bon_lbl,
        pref_lbl,
        work_lbl,
        emp_opt,
        free_opt,
        slip_title,
        slip_sub,
        b1_jp,
        b1_en,
        b2_jp,
        b2_en,
        b3_jp,
        b3_en,
        b4_jp,
        b4_en,
        donated_lbl,
        towns_lbl,
        drawer_title,
        show_lbl,
        hide_lbl,
        mort_lbl,
        ideco_lbl,
        med_lbl,
        rsu_lbl,
        ins_lbl,
        mort_y1_lbl,
        spouse_lbl,
        deps_lbl,
        age40_lbl,
        blue_lbl,
        year_lbl,
    ) = match lang {
        ReaderLang::Ja => (
            "年間給与（基本給・年俸 ¥）",
            "年間賞与（ボーナス ¥）",
            "都道府県（協会けんぽ料率）",
            "働き方",
            "会社員（給与所得）",
            "個人事業主・フリーランス",
            "源泉徴収票の4つの数字（番号どおりに入力）",
            "12月配布の源泉徴収票と照合",
            "支払金額",
            "年収総額",
            "給与所得控除後の金額",
            "給与所得",
            "所得控除の額の合計額",
            "控除合計",
            "住宅借入金等特別控除の額",
            "住宅ローン控除",
            "今年の寄附済み額（¥）",
            "今年の寄附先自治体数（同一自治体は1つ）",
            "控除・追加収入の調整（住宅ローン・医療費・RSU・iDeCo）",
            "開く",
            "閉じる",
            "住宅ローン控除 年間控除額（¥）",
            "毎月の iDeCo 掛金（¥/月）",
            "年間の医療費（10万円超が対象 ¥）",
            "RSU・株式譲渡・副業所得（¥）",
            "生命・地震保険料控除（¥）",
            "住宅ローン控除の1年目（確定申告が必須）",
            "配偶者控除の対象配偶者あり",
            "扶養親族（16歳以上）の人数",
            "40〜64歳（介護保険料を加算）",
            "青色申告特別控除（65万円）を適用",
            "税制年度",
        ),
        ReaderLang::ZhHans => (
            "年度基本工资（¥ 日元）",
            "年度奖金（¥ 日元）",
            "都道府县（协会健保费率）",
            "工作身份",
            "公司职员（薪资所得）",
            "自由职业 / 个体户",
            "源泉征收票四栏对照（按编号填入）",
            "核对年底发放的源泉征收票",
            "支払金額",
            "税前总收入",
            "給与所得控除後の金額",
            "扣除后所得",
            "所得控除の額の合計額",
            "所得扣除合计",
            "住宅借入金等特別控除の額",
            "房贷税收抵免",
            "今年已捐赠金额（¥）",
            "今年已捐自治体数量（同市町村重复捐赠只算 1 个）",
            "可选调整项（房贷抵免・医疗费・股票期权・iDeCo）",
            "展开",
            "收起",
            "房贷年度税收抵免额（¥）",
            "每月 iDeCo 缴存额（¥/月）",
            "全年自付医疗费（超出 10 万部分可抵扣 ¥）",
            "RSU 股权 / 投资 / 副业所得（¥）",
            "人寿与地震保险扣除额（¥）",
            "首次申报房贷税收抵免（须确定申告，一站式特例失效）",
            "适用配偶税收扣除",
            "符合条件抚养亲属人数（16 岁以上）",
            "40–64 岁（计入看护保险费）",
            "适用蓝色申告 65 万日元扣除",
            "税制年度",
        ),
        ReaderLang::En => (
            "Annual base salary (¥ JPY)",
            "Annual bonus (¥ JPY)",
            "Prefecture (Kyokai Kenpo rate)",
            "Work status",
            "Employee (Shakai Hoken)",
            "Freelancer / Sole Proprietor",
            "Visual Gensen Choshuhyo Finder (給与所得の源泉徴収票)",
            "Match numbered boxes 1–4 on your December withholding slip",
            "支払金額",
            "Gross pay",
            "給与所得控除後の金額",
            "After earned ded.",
            "所得控除の額の合計額",
            "Total deductions",
            "住宅借入金等特別控除の額",
            "Mortgage credit",
            "Already donated this year (¥)",
            "Municipalities donated to this year (same town twice counts as 1)",
            "Optional adjustments (Mortgage credit, Medical, RSUs, iDeCo)",
            "Show",
            "Hide",
            "Annual Mortgage Credit (住宅ローン控除 ¥)",
            "Monthly iDeCo contribution (¥/mo)",
            "Annual Medical Expenses (医療費控除対象 ¥)",
            "RSUs / Stock / Side Income (¥)",
            "Life / Earthquake Insurance Deduction (¥)",
            "First year claiming a mortgage credit (requires Kakutei Shinkoku, voids One-Stop)",
            "Qualifying spouse deduction",
            "Qualifying dependents (aged 16+)",
            "Aged 40–64 (adds Nursing Care insurance)",
            "Blue Return ¥650k e-Tax deduction",
            "Tax rule year",
        ),
    };

    let form_action = if lang == ReaderLang::En {
        "/tools/furusato#result".to_string()
    } else {
        format!("/tools/furusato?lang={}#result", url_enc(lang.code()))
    };
    let reset_href = build_furusato_url(mode_val, lang, &[]);

    let r_tyo = take_home_kenpo_label("tokyo");
    let r_kng = take_home_kenpo_label("kanagawa");
    let r_sai = take_home_kenpo_label("saitama");
    let r_chb = take_home_kenpo_label("chiba");
    let r_osa = take_home_kenpo_label("osaka");
    let r_kyo = take_home_kenpo_label("kyoto");
    let r_hyo = take_home_kenpo_label("hyogo");
    let b26 = take_home_basic_deduction_yen(2026);
    let b26_man = b26 / 10_000;
    let b26_k = format_int_commas(&(b26 / 1_000).to_string());

    let (p_tyo_lbl, p_kng_lbl, p_sai_lbl, p_chb_lbl, p_osa_lbl, p_kyo_lbl, p_hyo_lbl, y26_opt, y25_opt) = match lang {
        ReaderLang::Ja => (
            format!("東京都 ({r_tyo})"),
            format!("神奈川県 ({r_kng})"),
            format!("埼玉県 ({r_sai})"),
            format!("千葉県 ({r_chb})"),
            format!("大阪府 ({r_osa})"),
            format!("京都府 ({r_kyo})"),
            format!("兵庫県 ({r_hyo})"),
            format!("2026年 (基礎控除{b26_man}万円)"),
            "2025年",
        ),
        ReaderLang::ZhHans => (
            format!("东京都 ({r_tyo})"),
            format!("神奈川县 ({r_kng})"),
            format!("埼玉县 ({r_sai})"),
            format!("千叶县 ({r_chb})"),
            format!("大阪府 ({r_osa})"),
            format!("京都府 ({r_kyo})"),
            format!("兵库县 ({r_hyo})"),
            format!("2026 年 (基础扣除 {b26_man} 万日元)"),
            "2025 年",
        ),
        ReaderLang::En => (
            format!("Tokyo ({r_tyo})"),
            format!("Kanagawa ({r_kng})"),
            format!("Saitama ({r_sai})"),
            format!("Chiba ({r_chb})"),
            format!("Osaka ({r_osa})"),
            format!("Kyoto ({r_kyo})"),
            format!("Hyogo ({r_hyo})"),
            format!("2026 (¥{b26_k}k Basic Ded.)"),
            "2025",
        ),
    };

    let mode_specific_fields = if is_gensen {
        format!(
            r#"<div class="fn-slip-panel">
          <div class="fn-slip-head">
            <span class="fn-slip-head-title">{slip_title}</span>
            <span class="fn-slip-head-sub">{slip_sub}</span>
          </div>
          <div class="fn-slip-map" aria-hidden="true">
            <div class="fn-slip-box fn-slip-box-1">
              <div class="fn-slip-box-head"><span class="fn-slip-num fn-slip-num-1">1</span><span class="fn-slip-jp" lang="ja">{b1_jp}</span></div>
              <div class="fn-slip-en">{b1_en}</div>
            </div>
            <div class="fn-slip-box fn-slip-box-2">
              <div class="fn-slip-box-head"><span class="fn-slip-num fn-slip-num-2">2</span><span class="fn-slip-jp" lang="ja">{b2_jp}</span></div>
              <div class="fn-slip-en">{b2_en}</div>
            </div>
            <div class="fn-slip-box fn-slip-box-3">
              <div class="fn-slip-box-head"><span class="fn-slip-num fn-slip-num-3">3</span><span class="fn-slip-jp" lang="ja">{b3_jp}</span></div>
              <div class="fn-slip-en">{b3_en}</div>
            </div>
            <div class="fn-slip-box fn-slip-box-4">
              <div class="fn-slip-box-head"><span class="fn-slip-num fn-slip-num-4">4</span><span class="fn-slip-jp" lang="ja">{b4_jp}</span></div>
              <div class="fn-slip-en">{b4_en}</div>
            </div>
          </div>
          <div class="field-row">
            <div class="field">
              <label for="fn-box1" class="fn-slip-label"><span class="fn-slip-num fn-slip-num-1">1</span><span><span lang="ja">{b1_jp}</span> ({b1_en})</span></label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="fn-box1" name="slip_gross_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{sg}" />
              </div>
            </div>
            <div class="field">
              <label for="fn-box2" class="fn-slip-label"><span class="fn-slip-num fn-slip-num-2">2</span><span><span lang="ja">{b2_jp}</span> ({b2_en})</span></label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="fn-box2" name="slip_after_earned_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{sa}" required />
              </div>
            </div>
          </div>
          <div class="field-row">
            <div class="field">
              <label for="fn-box3" class="fn-slip-label"><span class="fn-slip-num fn-slip-num-3">3</span><span><span lang="ja">{b3_jp}</span> ({b3_en})</span></label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="fn-box3" name="slip_total_deductions_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{sd}" required />
              </div>
            </div>
            <div class="field">
              <label for="fn-box4" class="fn-slip-label"><span class="fn-slip-num fn-slip-num-4">4</span><span><span lang="ja">{b4_jp}</span> ({b4_en})</span></label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="fn-box4" name="slip_mortgage_credit_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{sm}" />
              </div>
            </div>
          </div>
        </div>"#,
            slip_title = esc(slip_title),
            slip_sub = esc(slip_sub),
            b1_jp = esc(b1_jp),
            b1_en = esc(b1_en),
            b2_jp = esc(b2_jp),
            b2_en = esc(b2_en),
            b3_jp = esc(b3_jp),
            b3_en = esc(b3_en),
            b4_jp = esc(b4_jp),
            b4_en = esc(b4_en),
            sg = esc(&format_int_commas(&slip_gross)),
            sa = esc(&format_int_commas(&slip_after)),
            sd = esc(&format_int_commas(&slip_ded)),
            sm = esc(&format_int_commas(&slip_mort)),
        )
    } else {
        format!(
            r#"<div class="field-row">
          <div class="field">
            <label for="fn-salary">{sal_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="fn-salary" name="annual_salary_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{sal}" required />
            </div>
          </div>
          <div class="field">
            <label for="fn-bonus">{bon_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="fn-bonus" name="bonus_annual_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{bon}" />
            </div>
          </div>
        </div>
        <div class="field-row">
          <fieldset class="question">
            <legend class="question-legend">{work_lbl}</legend>
            <div class="choice-pill-group">
              <label class="choice-pill"><input type="radio" name="employment_mode" value="employee"{emp_chk} /><span>{emp_opt}</span></label>
              <label class="choice-pill"><input type="radio" name="employment_mode" value="freelancer"{free_chk} /><span>{free_opt}</span></label>
            </div>
          </fieldset>
          <div class="field">
            <label for="fn-pref">{pref_lbl}</label>
            <select id="fn-pref" name="prefecture">
              <option value="tokyo"{p_tyo}>{p_tyo_lbl}</option>
              <option value="kanagawa"{p_kng}>{p_kng_lbl}</option>
              <option value="saitama"{p_sai}>{p_sai_lbl}</option>
              <option value="chiba"{p_chb}>{p_chb_lbl}</option>
              <option value="osaka"{p_osa}>{p_osa_lbl}</option>
              <option value="kyoto"{p_kyo}>{p_kyo_lbl}</option>
              <option value="hyogo"{p_hyo}>{p_hyo_lbl}</option>
            </select>
          </div>
        </div>"#,
            sal_lbl = esc(sal_lbl),
            bon_lbl = esc(bon_lbl),
            work_lbl = esc(work_lbl),
            emp_opt = esc(emp_opt),
            free_opt = esc(free_opt),
            pref_lbl = esc(pref_lbl),
            sal = esc(&format_int_commas(&salary_raw)),
            bon = esc(&format_int_commas(&bonus_raw)),
            emp_chk = checked_attr(emp_mode != "freelancer"),
            free_chk = checked_attr(emp_mode == "freelancer"),
            p_tyo = selected_attr(pref == "tokyo"),
            p_kng = selected_attr(pref == "kanagawa"),
            p_sai = selected_attr(pref == "saitama"),
            p_chb = selected_attr(pref == "chiba"),
            p_osa = selected_attr(pref == "osaka"),
            p_kyo = selected_attr(pref == "kyoto"),
            p_hyo = selected_attr(pref == "hyogo"),
            p_tyo_lbl = esc(&p_tyo_lbl),
            p_kng_lbl = esc(&p_kng_lbl),
            p_sai_lbl = esc(&p_sai_lbl),
            p_chb_lbl = esc(&p_chb_lbl),
            p_osa_lbl = esc(&p_osa_lbl),
            p_kyo_lbl = esc(&p_kyo_lbl),
            p_hyo_lbl = esc(&p_hyo_lbl),
        )
    };

    let mut town_pills = String::new();
    for (val, label, active) in [
        ("0", "0", towns_num == 0),
        ("1", "1", towns_num == 1),
        ("2", "2", towns_num == 2),
        ("3", "3", towns_num == 3),
        ("4", "4", towns_num == 4),
        ("5", "5", towns_num == 5),
        ("6", "6+", towns_num >= 6),
    ] {
        town_pills.push_str(&format!(
            r#"<label class="choice-pill"><input type="radio" name="municipalities_count" value="{val}"{} /><span>{label}</span></label>"#,
            checked_attr(active),
        ));
    }

    let quick_extra_drawer_fields = if is_gensen {
        String::new()
    } else {
        format!(
            r#"<div class="field-row">
              <div class="field">
                <label for="fn-mort">{mort_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="fn-mort" name="mortgage_credit_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{mort}" />
                </div>
              </div>
              <div class="field">
                <label for="fn-ideco">{ideco_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="fn-ideco" name="ideco_monthly_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{ideco}" />
                </div>
              </div>
            </div>
            <div class="field-row">
              <div class="field">
                <label for="fn-year">{year_lbl}</label>
                <select id="fn-year" name="tax_year">
                  <option value="2026"{y26}>{y26_opt}</option>
                  <option value="2025"{y25}>{y25_opt}</option>
                </select>
              </div>
              <div class="field">
                <label for="fn-deps">{deps_lbl}</label>
                <input id="fn-deps" name="dependents" type="number" min="0" max="15" step="1" value="{deps}" />
              </div>
            </div>
            <div class="calc-check-grid">
              <label class="option-card"><input type="checkbox" name="has_spouse" value="true"{sp_chk} /><span class="option-text">{spouse_lbl}</span></label>
              <label class="option-card"><input type="checkbox" name="age_40_to_64" value="true"{a40_chk} /><span class="option-text">{age40_lbl}</span></label>
              <label class="option-card"><input type="checkbox" name="blue_return_650k" value="true"{br_chk} /><span class="option-text">{blue_lbl}</span></label>
            </div>"#,
            mort_lbl = esc(mort_lbl),
            ideco_lbl = esc(ideco_lbl),
            year_lbl = esc(year_lbl),
            deps_lbl = esc(deps_lbl),
            spouse_lbl = esc(spouse_lbl),
            age40_lbl = esc(age40_lbl),
            blue_lbl = esc(blue_lbl),
            mort = esc(&format_int_commas(&mort_credit)),
            ideco = esc(&format_int_commas(&ideco_raw)),
            y26 = selected_attr(tax_year != "2025"),
            y25 = selected_attr(tax_year == "2025"),
            y26_opt = esc(&y26_opt),
            y25_opt = esc(y25_opt),
            deps = esc(&deps_raw),
            sp_chk = checked_attr(has_spouse),
            a40_chk = checked_attr(age_40_to_64),
            br_chk = checked_attr(blue_ret),
        )
    };

    let gensen_household_row = if is_gensen {
        format!(
            r#"<div class="field-row">
              <div class="field">
                <label for="fn-year">{year_lbl}</label>
                <select id="fn-year" name="tax_year">
                  <option value="2026"{y26}>{y26_opt}</option>
                  <option value="2025"{y25}>{y25_opt}</option>
                </select>
              </div>
              <div class="field">
                <label for="fn-deps">{deps_lbl}</label>
                <input id="fn-deps" name="dependents" type="number" min="0" max="15" step="1" value="{deps}" />
              </div>
            </div>
            <div class="calc-check-grid">
              <label class="option-card"><input type="checkbox" name="has_spouse" value="true"{sp_chk} /><span class="option-text">{spouse_lbl}</span></label>
            </div>"#,
            year_lbl = esc(year_lbl),
            deps_lbl = esc(deps_lbl),
            spouse_lbl = esc(spouse_lbl),
            y26 = selected_attr(tax_year != "2025"),
            y25 = selected_attr(tax_year == "2025"),
            y26_opt = esc(&y26_opt),
            y25_opt = esc(y25_opt),
            deps = esc(&deps_raw),
            sp_chk = checked_attr(has_spouse),
        )
    } else {
        String::new()
    };

    format!(
        r#"<form method="POST" action="{form_action}" class="flow-form" autocomplete="off" data-form-type="other">
        <input type="hidden" name="mode" value="{mode_val}" />
        {mode_specific_fields}
        <div class="field-row">
          <div class="field">
            <label for="fn-donated">{donated_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="fn-donated" name="already_donated_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{donated}" />
            </div>
          </div>
          <fieldset class="question">
            <legend class="question-legend">{towns_lbl}</legend>
            <div class="choice-pill-group">{town_pills}</div>
          </fieldset>
        </div>

        <details class="fn-drawer"{adv_open}>
          <summary class="fn-drawer-summary">
            <span class="fn-drawer-title">{drawer_title}</span>
            <span class="fn-drawer-toggle">
              <span class="fn-lbl-closed">{show_lbl}</span>
              <span class="fn-lbl-open">{hide_lbl}</span>
              <svg class="fn-drawer-chevron" viewBox="0 0 20 20" fill="currentColor" aria-hidden="true"><path fill-rule="evenodd" d="M5.23 7.21a.75.75 0 011.06.02L10 11.168l3.71-3.938a.75.75 0 111.08 1.04l-4.25 4.5a.75.75 0 01-1.08 0l-4.25-4.5a.75.75 0 01.02-1.06z" clip-rule="evenodd" /></svg>
            </span>
          </summary>
          <div class="fn-drawer-body">
            {quick_extra_drawer_fields}
            {gensen_household_row}
            <div class="field-row">
              <div class="field">
                <label for="fn-med">{med_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="fn-med" name="medical_expenses_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{med}" />
                </div>
              </div>
              <div class="field">
                <label for="fn-rsu">{rsu_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="fn-rsu" name="other_income_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{rsu}" />
                </div>
              </div>
            </div>
            <div class="field">
              <label for="fn-ins">{ins_lbl}</label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="fn-ins" name="insurance_deduction_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{ins}" />
              </div>
            </div>
            <label class="option-card"><input type="checkbox" name="mortgage_year_1" value="true"{mort_y1_chk} /><span class="option-text">{mort_y1_lbl}</span></label>
          </div>
        </details>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-block btn-lg">{submit_lbl}</button>
          <a class="back-link" href="{reset_href}">{reset_lbl}</a>
        </div>
      </form>"#,
        form_action = esc(&form_action),
        donated_lbl = esc(donated_lbl),
        donated = esc(&format_int_commas(&donated)),
        towns_lbl = esc(towns_lbl),
        drawer_title = esc(drawer_title),
        show_lbl = esc(show_lbl),
        hide_lbl = esc(hide_lbl),
        med_lbl = esc(med_lbl),
        med = esc(&format_int_commas(&medical)),
        rsu_lbl = esc(rsu_lbl),
        rsu = esc(&format_int_commas(&other_inc)),
        ins_lbl = esc(ins_lbl),
        ins = esc(&format_int_commas(&insurance)),
        mort_y1_lbl = esc(mort_y1_lbl),
        mort_y1_chk = checked_attr(mort_year1),
        submit_lbl = esc(ui.extras_furusato_btn),
        reset_href = esc(&reset_href),
        reset_lbl = esc(ui.reset_btn),
    )
}

fn render_furusato_result(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let s = &res["summary"];
    let f = &res["filing"];

    let hard_cap = u64_at(s, "hard_cap_yen");
    let donated = u64_at(s, "already_donated_yen");
    let remaining = u64_at(s, "remaining_safe_yen");
    let over_hard = u64_at(s, "over_hard_cap_yen");
    let net_cost = u64_at(s, "net_cost_yen");
    let marginal = f64_at(s, "marginal_tax_rate_pct");

    let safe_str = yen_from_val(s, "safe_cap_yen");
    let hard_str = yen_from_val(s, "hard_cap_yen");
    let donated_str = yen_from_val(s, "already_donated_yen");
    let rem_str = yen_from_val(s, "remaining_safe_yen");
    let over_str = yen_from_val(s, "over_hard_cap_yen");
    let buf_str = yen_from_val(s, "safety_buffer_yen");
    let cost_str = yen_from_val(s, "net_cost_yen");

    let max_prog = hard_cap.max(donated).max(1);
    let val_prog = donated.min(max_prog);
    let pct_prog = ((val_prog as f64) / (max_prog as f64) * 100.0).round() as u64;

    let one_stop_ok = f
        .get("one_stop_eligible")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let towns_used = f
        .get("municipalities_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let towns_left = f
        .get("towns_remaining")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let localized_reason_for = |code: &str| -> Option<&'static str> {
        match (lang, code) {
            (ReaderLang::Ja, "salary_over_20m") => {
                Some("年収が2,000万円を超えているため（国税庁No.1900・年末調整対象外）")
            }
            (ReaderLang::Ja, "freelancer") => {
                Some("個人事業主・フリーランス所得は確定申告が必要なため")
            }
            (ReaderLang::Ja, "over_5_towns") => {
                Some("寄附先が6自治体以上でワンストップ上限（5自治体）を超えるため")
            }
            (ReaderLang::Ja, "mortgage_year_1") => {
                Some("住宅ローン控除の1年目は確定申告が必須なため")
            }
            (ReaderLang::Ja, "medical_deduction") => {
                Some("医療費控除の適用には確定申告が必要なため")
            }
            (ReaderLang::Ja, "other_income_over_200k") => {
                Some("給与以外の所得（RSU・副業等）が20万円を超えているため（国税庁No.1900）")
            }
            (ReaderLang::ZhHans, "salary_over_20m") => {
                Some("年薪超过 2,000 万日元（按国税厅第 1900 号规定不适用年底调整）")
            }
            (ReaderLang::ZhHans, "freelancer") => Some("自由职业或个体营业所得须办理确定申告"),
            (ReaderLang::ZhHans, "over_5_towns") => Some("年度捐赠自治体达到 6 个及以上，超出 5 个限制"),
            (ReaderLang::ZhHans, "mortgage_year_1") => Some("首次申报房贷税收抵免须办理确定申告"),
            (ReaderLang::ZhHans, "medical_deduction") => Some("申报医疗费扣除须办理确定申告"),
            (ReaderLang::ZhHans, "other_income_over_200k") => {
                Some("薪资以外所得（RSU 股票、副业等）超过 20 万日元（国税厅第 1900 号）")
            }
            _ => None,
        }
    };
    let en_reasons = f.get("reasons").and_then(Value::as_array);
    let reason_codes = f.get("reason_codes").and_then(Value::as_array);
    let sep = match lang {
        ReaderLang::Ja | ReaderLang::ZhHans => "・",
        ReaderLang::En => "; ",
    };
    let mut reasons_str = String::new();
    if lang != ReaderLang::En {
        if let Some(codes) = reason_codes {
            for (idx, c) in codes.iter().enumerate() {
                let piece = c.as_str().and_then(localized_reason_for).or_else(|| {
                    en_reasons
                        .and_then(|arr| arr.get(idx))
                        .and_then(Value::as_str)
                });
                if let Some(txt) = piece {
                    if !reasons_str.is_empty() {
                        reasons_str.push_str(sep);
                    }
                    reasons_str.push_str(txt);
                }
            }
        }
    }
    if reasons_str.is_empty() {
        if let Some(arr) = en_reasons {
            for r in arr {
                if let Some(txt) = r.as_str() {
                    if !reasons_str.is_empty() {
                        reasons_str.push_str("; ");
                    }
                    reasons_str.push_str(txt);
                }
            }
        }
    }

    let (
        hero_eyebrow,
        hero_sub,
        cap_lbl,
        cap_note,
        lbl_donated,
        lbl_ceil,
        lbl_left,
        lbl_buf,
        wf_title,
        wf_total_lbl,
        cta_form_title,
        cta_form_body,
        cta_th_title,
        cta_th_body,
        src_title,
    ) = match lang {
        ReaderLang::Ja => (
            "安全寄附残り枠",
            if over_hard > 0 {
                format!("法定上限を {over_str} 上回っています")
            } else if remaining > 0 {
                format!("12月31日までにあと {rem_str} 安全に寄附できます")
            } else {
                format!("安全上限額（{safe_str}）に到達しています")
            },
            "安全年間上限",
            format!("実質自己負担 {cost_str}"),
            format!("寄附済み: {donated_str}"),
            format!("法定上限: {hard_str}"),
            format!("残り安全枠 {rem_str}"),
            format!("安全余裕 {buf_str}"),
            "上限額の内訳",
            "安全年間上限（¥4,000余裕含む）",
            "ワンストップ特例申請書の記入ガイド",
            "1月10日必着の申請書欄とマイナンバー記入ポイントを確認します。",
            "手取り給与・住民税全体の内訳を見る",
            "社会保険料や2年目の住民税も含めて手取り全体を確認します。",
            "総務省・国税庁の一次出典",
        ),
        ReaderLang::ZhHans => (
            "今年安全剩余可捐额度",
            if over_hard > 0 {
                format!("已超出法定上限 {over_str}")
            } else if remaining > 0 {
                format!("12 月 31 日前还可安全捐赠 {rem_str}")
            } else {
                format!("已达到安全年度上限（{safe_str}）")
            },
            "安全年度上限",
            format!("实际自付 {cost_str}"),
            format!("已捐赠：{donated_str}"),
            format!("法定上限：{hard_str}"),
            format!("剩余安全额度 {rem_str}"),
            format!("安全缓冲 {buf_str}"),
            "上限构成明细",
            "推荐安全上限（已预留 ¥4,000 缓冲）",
            "一站式特例申请表填写助手",
            "查看 1 月 10 日前寄送的一站式特例申请表各栏填写示范。",
            "查看完整税后工资与住民税明细",
            "连同社会保险、所得税与第二年住民税一起测算全年到手收入。",
            "总务省与国税厅官方来源",
        ),
        ReaderLang::En => (
            "Safe remaining room",
            if over_hard > 0 {
                format!("Pause donations: {over_str} above estimated statutory ceiling")
            } else if remaining > 0 {
                format!("You can safely donate {rem_str} more before Dec 31")
            } else {
                format!("Right at your safe annual cap ({safe_str})")
            },
            "Safe annual cap",
            format!("{cost_str} net cost"),
            format!("Donated: {donated_str}"),
            format!("Statutory ceiling: {hard_str}"),
            format!("Safe room left ({rem_str})"),
            format!("Safety buffer ({buf_str})"),
            "How your cap is calculated",
            "Recommended safe cap (incl. ¥4,000 buffer)",
            "Furusato One-Stop form guide",
            "Walk through every kanji box before the January 10 submission deadline.",
            "Compare against full take-home pay",
            "Check Kyokai Kenpo, Kosei Nenkin, Child Support, and Year-2 Resident Tax.",
            "Official MIC & NTA primary sources",
        ),
    };

    let verdict_html = if over_hard > 0 {
        let (title, badge, body) = match lang {
            ReaderLang::Ja => (
                format!("法定上限を {over_str} 超過"),
                "自己負担 ¥2,000超",
                format!("寄附合計が推計法定上限（{hard_str}）を超えると超過分は全額控除対象外になります。{}", if !one_stop_ok { format!(" あわせて確定申告が必要です（{reasons_str}）。") } else { String::new() }),
            ),
            ReaderLang::ZhHans => (
                format!("超出法定上限 {over_str}"),
                "自付成本超 ¥2,000",
                format!("捐赠总额超过估算上限（{hard_str}）的部分无法享受全额税额抵扣。{}", if !one_stop_ok { format!(" 同时须办理确定申告（{reasons_str}）。") } else { String::new() }),
            ),
            ReaderLang::En => (
                format!("Over statutory ceiling by {over_str}"),
                "Costs > ¥2,000",
                format!("Donations above {hard_str} no longer receive full tax credit.{}", if !one_stop_ok { format!(" Kakutei Shinkoku is also required ({reasons_str}).") } else { String::new() }),
            ),
        };
        format!(
            r#"<div class="fn-verdict fn-verdict-vermilion">
              <div class="fn-verdict-head"><span class="fn-verdict-title">{title}</span><span class="fn-verdict-badge">{badge}</span></div>
              <p class="fn-verdict-body">{body}</p>
            </div>"#,
            title = esc(&title),
            badge = esc(badge),
            body = esc(&body),
        )
    } else if !one_stop_ok {
        let (title, badge, body) = match lang {
            ReaderLang::Ja => (
                "確定申告が必要（ワンストップ特例不可）",
                "3月15日まで",
                format!("理由：{reasons_str}。確定申告を行うとワンストップ申請はすべて無効になるため、全寄附分の受領証明書を申告書に含めてください。"),
            ),
            ReaderLang::ZhHans => (
                "必须办理确定申告（无法使用一站式特例）",
                "3 月 15 日前",
                format!("触发原因：{reasons_str}。提交确定申告后此前寄出的一站式特例申请将全部作废，须在确定申告中重新填入全部捐赠凭据。"),
            ),
            ReaderLang::En => (
                "Kakutei Shinkoku required (One-Stop N/A)",
                "File by Mar 15",
                format!("Triggered by: {reasons_str}. Any One-Stop applications are voided when filing; declare every donation receipt on your tax return."),
            ),
        };
        format!(
            r#"<div class="fn-verdict fn-verdict-amber">
              <div class="fn-verdict-head"><span class="fn-verdict-title">{title}</span><span class="fn-verdict-badge">{badge}</span></div>
              <p class="fn-verdict-body">{body}</p>
            </div>"#,
            title = esc(title),
            badge = esc(badge),
            body = esc(&body),
        )
    } else {
        let (title, badge, body) = match lang {
            ReaderLang::Ja => (
                "ワンストップ特例が利用可能",
                format!("残り {towns_left}/5自治体 · 1月10日必着"),
                format!("現在の寄附先：{towns_used}自治体。年間5自治体以内（同一自治体への複数回寄附は1つカウント）かつ医療費控除等で確定申告をしない場合は1月10日必着で特例申請できます。"),
            ),
            ReaderLang::ZhHans => (
                "可使用一站式特例免申告",
                format!("剩余 {towns_left}/5 个名额 · 1 月 10 日前"),
                format!("当前已捐 {towns_used} 个自治体。全年合计不超过 5 个自治体（同市町村多次捐赠计 1 个）且无需确定申告时，在 1 月 10 日前提交特例申请即可。"),
            ),
            ReaderLang::En => (
                "One-Stop Exception OK",
                format!("{towns_left} of 5 towns left · Jan 10"),
                format!("Donated to {towns_used} municipality(ies) with salary ≤ ¥20,000,000. Keep total towns ≤ 5 (same town twice counts as 1) and submit One-Stop by Jan 10."),
            ),
        };
        format!(
            r#"<div class="fn-verdict fn-verdict-sage">
              <div class="fn-verdict-head"><span class="fn-verdict-title">{title}</span><span class="fn-verdict-badge">{badge}</span></div>
              <p class="fn-verdict-body">{body}</p>
            </div>"#,
            title = esc(title),
            badge = esc(&badge),
            body = esc(&body),
        )
    };

    let is_gensen_res = res["mode"].as_str() == Some("gensen");
    let ideco_yr = format_yen_ui(u64_at(&res["inputs"], "ideco_monthly_yen") as i64 * 12);
    let other_inc_str = format_yen_ui(u64_at(&res["inputs"], "other_income_yen") as i64);
    let mut waterfall_rows = String::new();
    if let Some(arr) = res.get("waterfall").and_then(Value::as_array) {
        for item in arr {
            let code = str_at(item, "code");
            let en_lbl = str_at(item, "label");
            let lbl = match (lang, code) {
                (ReaderLang::Ja, "base") => {
                    if is_gensen_res {
                        "源泉徴収票(2)−(3)の基本上限".to_string()
                    } else {
                        "給与・世帯の基本上限".to_string()
                    }
                }
                (ReaderLang::Ja, "ideco") => format!("iDeCo（年額{ideco_yr}）"),
                (ReaderLang::Ja, "med_ins") => "医療費・保険料控除の調整".to_string(),
                (ReaderLang::Ja, "mortgage") => "住宅ローン控除の住民税繰越".to_string(),
                (ReaderLang::Ja, "other_income") => format!("RSU・株式・副業所得（+{other_inc_str}）"),
                (ReaderLang::ZhHans, "base") => {
                    if is_gensen_res {
                        "源泉征收票 (2)−(3) 基础上限".to_string()
                    } else {
                        "薪资与家庭基础上限".to_string()
                    }
                }
                (ReaderLang::ZhHans, "ideco") => format!("iDeCo 养老金（年缴 {ideco_yr}）"),
                (ReaderLang::ZhHans, "med_ins") => "医疗费与保险扣除调整".to_string(),
                (ReaderLang::ZhHans, "mortgage") => "房贷税收抵免住民税结转".to_string(),
                (ReaderLang::ZhHans, "other_income") => {
                    format!("RSU 股票 / 副业所得（+{other_inc_str}）")
                }
                _ => en_lbl.to_string(),
            };
            let kind = str_at(item, "kind");
            let delta = item.get("delta_yen").and_then(Value::as_i64).unwrap_or(0);
            let (cls, val_str) = if kind == "base" {
                ("fn-delta-base", format_yen_ui(delta))
            } else if delta >= 0 {
                ("fn-delta-pos", format!("+{}", format_yen_ui(delta)))
            } else {
                ("fn-delta-neg", format!("-{}", format_yen_ui(delta.abs())))
            };
            waterfall_rows.push_str(&format!(
                r#"<div class="breakdown-row"><div><span>{lbl}</span></div><span class="{cls}">{val_str}</span></div>"#,
                lbl = esc(&lbl),
                val_str = esc(&val_str),
            ));
        }
    }
    let _ = net_cost;

    let marginal_badge = match lang {
        ReaderLang::Ja => format!("所得税率 {marginal:.0}%"),
        ReaderLang::ZhHans => format!("所得税率 {marginal:.0}%"),
        ReaderLang::En => format!("IT {marginal:.0}%"),
    };

    let hero_html = format!(
        r#"<div class="fn-hero-card">
        <div class="fn-hero-top">
          <div>
            <div class="fn-hero-eyebrow">{hero_eyebrow}</div>
            <div class="fn-hero-amount">{rem_str}</div>
            <div class="fn-hero-sub">{hero_sub}</div>
          </div>
          <div class="fn-hero-cap-box">
            <div class="fn-hero-cap-lbl">{cap_lbl}</div>
            <div class="fn-hero-cap-val">{safe_str}</div>
            <div class="fn-hero-cap-note">{cap_note}</div>
          </div>
        </div>
        <div class="fn-meter-wrap">
          <div class="fn-meter-head">
            <span><strong>{lbl_donated}</strong></span>
            <span><strong>{lbl_ceil}</strong></span>
          </div>
          <progress class="fn-meter-progress" max="{max_prog}" value="{val_prog}">{pct_prog}%</progress>
          <div class="fn-meter-legend">
            <span><span class="fn-dot fn-dot-indigo"></span>{lbl_donated}</span>
            <span><span class="fn-dot fn-dot-sage"></span>{lbl_left}</span>
            <span><span class="fn-dot fn-dot-amber"></span>{lbl_buf}</span>
          </div>
        </div>
        {verdict_html}
      </div>"#,
        hero_eyebrow = esc(hero_eyebrow),
        rem_str = esc(&rem_str),
        hero_sub = esc(&hero_sub),
        cap_lbl = esc(cap_lbl),
        safe_str = esc(&safe_str),
        cap_note = esc(&cap_note),
        lbl_donated = esc(&lbl_donated),
        lbl_ceil = esc(&lbl_ceil),
        lbl_left = esc(&lbl_left),
        lbl_buf = esc(&lbl_buf),
    );

    let waterfall_panel = format!(
        r#"<section class="result-section">
        <div class="panel stack">
          <div class="panel-head">
            <h2>{wf_title}</h2>
            <span class="meta">{marginal_badge}</span>
          </div>
          <div class="breakdown-list">
            {waterfall_rows}
            <div class="breakdown-row"><div><strong>{wf_total_lbl}</strong></div><span class="fn-delta-base"><strong>{safe_str}</strong></span></div>
          </div>
        </div>
      </section>"#,
        wf_title = esc(wf_title),
        marginal_badge = esc(&marginal_badge),
        wf_total_lbl = esc(wf_total_lbl),
        safe_str = esc(&safe_str),
    );

    let form_helper_href = if lang == ReaderLang::En {
        "/tools/form-helper?form=furusato-one-stop".to_string()
    } else {
        format!(
            "/tools/form-helper?form=furusato-one-stop&lang={}",
            url_enc(lang.code())
        )
    };
    let take_home_href = if lang == ReaderLang::En {
        "/tools/take-home".to_string()
    } else {
        format!("/tools/take-home?lang={}", url_enc(lang.code()))
    };
    let form_icon = crate::web_ui::CTA_ICON_FORM;
    let calc_icon = crate::web_ui::CTA_ICON_CALC;
    let handoffs = format!(
        r#"<a class="cta-card" href="{form_helper_href}">
        <span class="cta-card-icon" aria-hidden="true">{form_icon}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{cta_form_title}</span>
          <span class="cta-card-body">{cta_form_body}</span>
        </span>
      </a>
      <a class="cta-card" href="{take_home_href}">
        <span class="cta-card-icon" aria-hidden="true">{calc_icon}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{cta_th_title}</span>
          <span class="cta-card-body">{cta_th_body}</span>
        </span>
      </a>"#,
        form_helper_href = esc(&form_helper_href),
        take_home_href = esc(&take_home_href),
        cta_form_title = esc(cta_form_title),
        cta_form_body = esc(cta_form_body),
        cta_th_title = esc(cta_th_title),
        cta_th_body = esc(cta_th_body),
    );

    format!(
        "{hero_html}{waterfall_panel}{}{handoffs}{}{}",
        render_warnings(res.get("warnings").and_then(Value::as_array)),
        render_related_guides(res.get("related_guides").and_then(Value::as_array)),
        render_sources_disclosure(
            src_title,
            res.get("official_sources").and_then(Value::as_array)
        ),
    )
}

pub fn render_furusato_page(
    prefill: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let src = result.and_then(|r| r.get("inputs")).or(prefill);
    let mode_raw = form_val(src, "mode", "quick").to_ascii_lowercase();
    let is_gensen = matches!(
        mode_raw.as_str(),
        "gensen" | "slip" | "gensen_choshuhyo" | "exact"
    );

    let quick_href = build_furusato_url("quick", lang, &[]);
    let gensen_href = build_furusato_url("gensen", lang, &[]);

    let (quick_tab_lbl, gensen_tab_lbl) = match lang {
        ReaderLang::Ja => ("給与から簡易試算", "源泉徴収票で精密試算"),
        ReaderLang::ZhHans => ("按薪资快速估算", "源泉征收票精确计算"),
        ReaderLang::En => ("Quick Estimate", "Exact Gensen Slip (源泉徴収票)"),
    };

    let c1 = build_furusato_url("quick", lang, &[("annual_salary_yen", "7500000"), ("bonus_annual_yen", "2000000"), ("already_donated_yen", "50000"), ("municipalities_count", "3")]);
    let c2 = build_furusato_url("quick", lang, &[("annual_salary_yen", "18000000"), ("bonus_annual_yen", "6000000"), ("already_donated_yen", "150000"), ("municipalities_count", "2")]);
    let c3 = build_furusato_url("gensen", lang, &[("slip_gross_yen", "9500000"), ("slip_after_earned_yen", "7550000"), ("slip_total_deductions_yen", "1820000"), ("slip_mortgage_credit_yen", "140000"), ("already_donated_yen", "50000"), ("municipalities_count", "3")]);
    let c4 = build_furusato_url("quick", lang, &[("annual_salary_yen", "10000000"), ("bonus_annual_yen", "2500000"), ("other_income_yen", "3500000"), ("medical_expenses_yen", "280000"), ("ideco_monthly_yen", "23000"), ("already_donated_yen", "120000"), ("municipalities_count", "4")]);

    let chips = match lang {
        ReaderLang::Ja => render_chips(&[
            ("年収950万円・5万円寄附済み", &c1),
            ("年収2,400万円（ワンストップ不可）", &c2),
            ("源泉徴収票＋住宅ローン控除", &c3),
            ("RSU＋医療費控除", &c4),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            ("年薪 950 万 + 已捐 5 万", &c1),
            ("年薪 2,400 万（须确定申告）", &c2),
            ("源泉征收票 + 房贷抵免", &c3),
            ("RSU 股票 + 医疗费扣除", &c4),
        ]),
        ReaderLang::En => render_chips(&[
            ("¥9.5M + ¥50k done", &c1),
            ("High salary ¥24M (No One-Stop)", &c2),
            ("Gensen slip + mortgage", &c3),
            ("RSUs + medical", &c4),
        ]),
    };

    let (page_title, page_lead) = i18n::localized_tool_title_summary("furusato", lang).unwrap_or((
        "Furusato Nozei limit & remaining room calculator",
        "Calculate your 2026/2025 safe annual limit, remaining room after donations already made, and One-Stop vs. Kakutei Shinkoku eligibility.",
    ));
    let err_html = render_error_banner(error);
    let form_html = render_furusato_form(prefill, result);
    let split_cls = if result.is_some() {
        " calc-workspace-split"
    } else {
        ""
    };
    let edit_jump_lbl = match lang {
        ReaderLang::Ja => "入力を修正 &darr;",
        ReaderLang::ZhHans => "修改输入 &darr;",
        ReaderLang::En => "Edit inputs &darr;",
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{edit_jump_lbl}</a></div></div>"##,
            render_furusato_result(res)
        ),
        None => String::new(),
    };

    let q_cls = if !is_gensen {
        "fn-mode-tab fn-mode-tab-active"
    } else {
        "fn-mode-tab"
    };
    let g_cls = if is_gensen {
        "fn-mode-tab fn-mode-tab-active"
    } else {
        "fn-mode-tab"
    };

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
        <div class="fn-mode-tabs no-print" role="navigation" aria-label="{aria_calc_mode}">
          <a class="{q_cls}" href="{quick_href}">{quick_tab_lbl}</a>
          <a class="{g_cls}" href="{gensen_href}">{gensen_tab_lbl}</a>
        </div>
      </div>
      {chips}
      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}
        <div class="calc-form-pane panel" id="edit-inputs">{form_html}</div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        aria_calc_mode = esc(ui.aria_calc_mode),
        quick_href = esc(&quick_href),
        quick_tab_lbl = esc(quick_tab_lbl),
        gensen_href = esc(&gensen_href),
        gensen_tab_lbl = esc(gensen_tab_lbl),
    );

    Ok(crate::web_ui::layout_with_desc(
        page_title,
        "tools",
        "",
        "",
        viewer,
        Some(page_lead),
        &body,
    ))
}

// 2. Apartment Move-In Cost & Affordability Estimator (/tools/movein-cost)

fn render_movein_form(prefill: Option<&Value>, result: Option<&Value>) -> String {
    let base = result.and_then(|r| r.get("inputs")).or(prefill);
    let rent = crate::web_ui::form_val_preserving_empty(base, "monthly_rent_yen", "120000");
    let mgmt = form_val(base, "management_fee_yen", "8000");
    let lease = form_val(base, "lease_type", "standard").to_ascii_lowercase();
    let net_inc = form_val(base, "monthly_net_income_yen", "");

    // Keep lease-dependent defaults empty unless explicitly supplied so switching lease types
    // (e.g. Standard -> UR) uses UR's "4 Zeros" defaults instead of triggering false mismatch flags.
    let shikikin = form_val(prefill, "shikikin_months", "");
    let reikin = form_val(prefill, "reikin_months", "");
    let brokerage = form_val(prefill, "brokerage_months", "");
    let consent = form_bool(base, "brokerage_prior_consent", false);
    let guarantor = form_val(prefill, "guarantor_pct", "");
    let move_day = form_val(base, "move_in_day", "1");
    let fire = form_val(prefill, "fire_insurance_yen", "");
    let lock = form_val(prefill, "lock_change_yen", "");
    let disinfect = form_val(prefill, "disinfection_fee_yen", "");
    let support24 = form_val(prefill, "support_24h_yen", "");
    let doc_fee = form_val(prefill, "document_fee_yen", "");

    let open_adv = !shikikin.is_empty()
        || !reikin.is_empty()
        || !brokerage.is_empty()
        || consent
        || !guarantor.is_empty()
        || move_day != "1"
        || !fire.is_empty()
        || !lock.is_empty()
        || !disinfect.is_empty()
        || !support24.is_empty()
        || !doc_fee.is_empty();
    let adv_open = if open_adv { " open" } else { "" };

    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    format!(
        r#"<form method="GET" action="/tools/movein-cost" class="flow-form" autocomplete="off" data-form-type="other">
        <div class="field-row">
          <div class="field">
            <label for="mi-rent">{rent_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mi-rent" name="monthly_rent_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{rent}" required />
            </div>
          </div>
          <div class="field">
            <label for="mi-mgmt">{mgmt_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mi-mgmt" name="management_fee_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{mgmt}" />
            </div>
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{lease_legend}</legend>
          <div class="calc-option-grid calc-option-grid-3">
            <label class="option-card"><input type="radio" name="lease_type" value="standard"{l_std} /><span class="option-text"><strong>{lease_std_title}</strong><small>{lease_std_desc}</small></span></label>
            <label class="option-card"><input type="radio" name="lease_type" value="ur"{l_ur} /><span class="option-text"><strong>{lease_ur_title}</strong><small>{lease_ur_desc}</small></span></label>
            <label class="option-card"><input type="radio" name="lease_type" value="sharehouse"{l_sh} /><span class="option-text"><strong>{lease_sh_title}</strong><small>{lease_sh_desc}</small></span></label>
          </div>
        </fieldset>

        <div class="field">
          <label for="mi-net">{net_lbl}</label>
          <div class="input-affix">
            <span>&yen;</span>
            <input id="mi-net" name="monthly_net_income_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{net_inc}" placeholder="{net_ph}" />
          </div>
          <p class="field-hint">{net_hint}</p>
        </div>

        <details class="disclosure"{adv_open}>
          <summary>{adv_summary}</summary>
          <div class="stack">
            <p class="meta">{adv_meta}</p>
            <div class="field-row">
              <div class="field">
                <label for="mi-shiki">{shiki_lbl}</label>
                <input id="mi-shiki" name="shikikin_months" type="number" min="0" max="12" step="any" value="{shikikin}" placeholder="{shiki_ph}" />
              </div>
              <div class="field">
                <label for="mi-rei">{rei_lbl}</label>
                <input id="mi-rei" name="reikin_months" type="number" min="0" max="12" step="any" value="{reikin}" placeholder="{rei_ph}" />
              </div>
            </div>

            <div class="field-row">
              <div class="field">
                <label for="mi-brok">{brok_lbl}</label>
                <input id="mi-brok" name="brokerage_months" type="number" min="0" max="12" step="any" value="{brokerage}" placeholder="{brok_ph}" />
              </div>
              <div class="field">
                <label for="mi-guar">{guar_lbl}</label>
                <input id="mi-guar" name="guarantor_pct" type="number" min="0" max="200" step="1" value="{guarantor}" placeholder="{guar_ph}" />
              </div>
            </div>

            <label class="option-card"><input type="checkbox" name="brokerage_prior_consent" value="true"{chk_con} /><span class="option-text">{consent_lbl}</span></label>

            <div class="field-row">
              <div class="field">
                <label for="mi-day">{day_lbl}</label>
                <input id="mi-day" name="move_in_day" type="number" min="1" max="31" step="1" value="{move_day}" />
              </div>
              <div class="field">
                <label for="mi-fire">{fire_lbl}</label>
                <input id="mi-fire" name="fire_insurance_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{fire}" placeholder="{fire_ph}" />
              </div>
            </div>

            <div class="field-row">
              <div class="field">
                <label for="mi-lock">{lock_lbl}</label>
                <input id="mi-lock" name="lock_change_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{lock}" placeholder="{lock_ph}" />
              </div>
              <div class="field">
                <label for="mi-dis">{dis_lbl}</label>
                <input id="mi-dis" name="disinfection_fee_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{disinfect}" placeholder="{dis_ph}" />
              </div>
            </div>

            <div class="field-row">
              <div class="field">
                <label for="mi-sup">{sup_lbl}</label>
                <input id="mi-sup" name="support_24h_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{support24}" placeholder="{sup_ph}" />
              </div>
              <div class="field">
                <label for="mi-doc">{doc_lbl}</label>
                <input id="mi-doc" name="document_fee_yen" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{doc_fee}" placeholder="{doc_ph}" />
              </div>
            </div>
          </div>
        </details>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/movein-cost">{reset_lbl}</a>
        </div>
      </form>"#,
        rent_lbl = t(lang, "movein.rent_label", "Monthly base rent (¥ JPY)"),
        mgmt_lbl = t_term(lang, "movein.mgmt_tpl", "Monthly management / common fee ({term})", "管理費"),
        lease_legend = t(lang, "movein.lease_legend", "Lease type"),
        lease_std_title = t(lang, "movein.lease_std_title", "Standard private rental"),
        lease_std_desc = t(lang, "movein.lease_std_desc", "Defaults: 1 mo deposit, 1 mo key money, 0.5 mo + tax broker, 50% guarantor"),
        lease_ur_title = t(lang, "movein.lease_ur_title", "UR Housing (“4 Zeros”)"),
        lease_ur_desc = t(lang, "movein.lease_ur_desc", "Defaults: 2 mo refundable deposit, ¥0 key money, ¥0 brokerage, ¥0 guarantor"),
        lease_sh_title = t(lang, "movein.lease_sh_title", "Sharehouse"),
        lease_sh_desc = t(lang, "movein.lease_sh_desc", "Defaults: ¥0 deposit/reikin/brokerage; first month rent + fee only"),
        net_lbl = t(lang, "movein.net_label", "Your monthly net take-home pay (optional, ¥ JPY)"),
        net_ph = t(lang, "movein.net_ph", "e.g. 327,000 (auto-filled from Take-Home calculator)"),
        net_hint = t(lang, "movein.net_hint", "Checks rent-to-net-income ratio (≤25% comfortable, 25–33% tight, >33% strained)."),
        adv_summary = t(lang, "movein.adv_summary", "Customize quoted fees, brokerage cap & optional agency add-ons"),
        adv_meta = t(lang, "movein.adv_meta", "Leave any override blank to apply standard defaults for your chosen lease type."),
        shiki_lbl = t_term(lang, "movein.shiki_tpl", "Security deposit ({term}, months)", "敷金"),
        shiki_ph = t(lang, "movein.shiki_ph", "Auto (1.0 std / 2.0 UR / 0 share)"),
        rei_lbl = t_term(lang, "movein.rei_tpl", "Key money ({term}, months)", "礼金"),
        rei_ph = t(lang, "movein.rei_ph", "Auto (1.0 std / 0 UR)"),
        brok_lbl = t_term(lang, "movein.brok_tpl", "Brokerage fee ({term}, months before 10% tax)", "仲介手数料"),
        brok_ph = t(lang, "movein.brok_ph", "Auto (0.5 std / 0 UR)"),
        guar_lbl = t(lang, "movein.guar_label", "Guarantor initial fee (% of monthly total)"),
        guar_ph = t(lang, "movein.guar_ph", "Auto (50% std / 0% UR)"),
        consent_lbl = t(lang, "movein.consent_label", "I signed explicit prior consent before engaging the broker for >0.5 month brokerage"),
        day_lbl = t(lang, "movein.day_label", "Move-in day of month (1–31)"),
        fire_lbl = t(lang, "movein.fire_label", "Fire / renter’s insurance (¥ JPY)"),
        fire_ph = t(lang, "movein.fire_ph", "Auto (¥18,000 / ¥0 share)"),
        lock_lbl = t(lang, "movein.lock_label", "Lock replacement fee (¥ JPY)"),
        lock_ph = t(lang, "movein.lock_ph", "Auto (¥22,000 std / ¥0 UR)"),
        dis_lbl = t(lang, "movein.dis_label", "Disinfection / pest spray add-on (¥ JPY)"),
        dis_ph = t(lang, "movein.dis_ph", "0 (challenge optional upsells)"),
        sup_lbl = t(lang, "movein.sup_label", "24h hotline / support add-on (¥ JPY)"),
        sup_ph = t(lang, "movein.sup_ph", "0 (optional upsell)"),
        doc_lbl = t(lang, "movein.doc_label", "Admin / document fee (¥ JPY)"),
        doc_ph = t(lang, "movein.doc_ph", "0 (check against Art. 46 cap)"),
        submit_lbl = esc(ui.extras_movein_btn),
        reset_lbl = esc(ui.reset_btn),
        rent = esc(&format_int_commas(&rent)),
        mgmt = esc(&format_int_commas(&mgmt)),
        l_std = checked_attr(lease != "ur" && lease != "sharehouse"),
        l_ur = checked_attr(lease == "ur"),
        l_sh = checked_attr(lease == "sharehouse"),
        net_inc = esc(&format_int_commas(&net_inc)),
        adv_open = adv_open,
        shikikin = esc(&shikikin),
        reikin = esc(&reikin),
        brokerage = esc(&brokerage),
        guarantor = esc(&guarantor),
        chk_con = checked_attr(consent),
        move_day = esc(&move_day),
        fire = esc(&format_int_commas(&fire)),
        lock = esc(&format_int_commas(&lock)),
        disinfect = esc(&format_int_commas(&disinfect)),
        support24 = esc(&format_int_commas(&support24)),
        doc_fee = esc(&format_int_commas(&doc_fee)),
    )
}

fn render_movein_flags_and_affordability(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let mut out = String::new();
    if let Some(aff) = res.get("affordability").filter(|v| !v.is_null()) {
        let status = str_at(aff, "status");
        let notice_cls = match status {
            "comfortable" => "notice-sage",
            "strained" => "notice-vermilion",
            _ => "notice-amber",
        };
        let ratio = f64_at(aff, "rent_to_income_pct");
        let up_mo = f64_at(aff, "upfront_months_of_net_income");
        let summary = str_at(aff, "summary");
        let aff_head = t(
            lang,
            "movein.aff_tpl",
            "Affordability check ({ratio}% of monthly net · {up_mo} months of net cash upfront):",
        )
        .replace("{ratio}", &format!("{ratio:.1}"))
        .replace("{up_mo}", &format!("{up_mo:.1}"));
        let aff_sep = if lang == ReaderLang::ZhHans { "" } else { " " };
        out.push_str(&format!(
            r#"<div class="notice {notice_cls}">
              <div><strong>{aff_head}</strong>{aff_sep}{}</div>
            </div>"#,
            esc(summary),
        ));
    }

    if let Some(flags) = res.get("red_flags").and_then(Value::as_array) {
        if !flags.is_empty() {
            let flags_h = t(lang, "movein.flags_heading", "Contract & fee red flags");
            let audit_cta = t(lang, "movein.flags_audit_cta", "Audit full quote in Scam Check →");
            out.push_str(&format!(
                r#"<section class="result-section"><h2>{flags_h}</h2>"#
            ));
            for f in flags {
                let sev = str_at(f, "severity");
                let sev_cls = match sev {
                    "critical" | "high" | "elevated" | "low" => sev,
                    _ => "elevated",
                };
                let sev_lbl = match sev_cls {
                    "critical" => t(lang, "scam.result.status_critical", "critical"),
                    "high" => t(lang, "scam.result.status_warning", "high"),
                    "elevated" => t(lang, "scam.result.status_warning", "elevated"),
                    _ => t(lang, "scam.result.status_ok", "low"),
                };
                out.push_str(&format!(
                    r#"<div class="flag-card {sev_cls}">
                      <div><span class="flag-title">{}</span><span class="pill">{sev_lbl}</span></div>
                      <p>{}</p>
                    </div>"#,
                    esc(str_at(f, "title")),
                    esc(str_at(f, "detail")),
                ));
            }
            out.push_str(&format!(
                r#"<p><a class="btn btn-secondary btn-sm" href="/scam-check?situation=real-estate-fees">{audit_cta}</a></p></section>"#
            ));
        }
    }
    out
}

fn render_movein_breakdown_and_templates(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let badge_refund = t(lang, "movein.badge_refund", "Refundable");
    let badge_prepaid = t(lang, "movein.badge_prepaid", "Prepaid rent");
    let badge_sunk = t(lang, "movein.badge_sunk", "Sunk fee");
    let mut rows_html = String::new();
    if let Some(arr) = res.get("breakdown").and_then(Value::as_array) {
        for r in arr {
            let cat = str_at(r, "category");
            let badge = match cat {
                "refundable" => format!(r#"<span class="pill pill-sage">{badge_refund}</span>"#),
                "prepaid" => format!(r#"<span class="pill pill-indigo">{badge_prepaid}</span>"#),
                _ => format!(r#"<span class="pill pill-amber">{badge_sunk}</span>"#),
            };
            let label = str_at(r, "label");
            let jp = str_at(r, "japanese_label");
            let jp_html = if jp.trim().is_empty() || jp.trim() == label.trim() {
                String::new()
            } else {
                format!(r#" <span class="meta" lang="ja">{}</span>"#, esc(jp))
            };
            rows_html.push_str(&format!(
                r#"<div class="breakdown-row">
                  <div>
                    <strong>{}</strong>{jp_html} {badge}
                    <div class="meta">{}</div>
                  </div>
                  <span><strong>{}</strong></span>
                </div>"#,
                esc(label),
                esc(str_at(r, "note")),
                esc(&yen_from_val(r, "amount_yen")),
            ));
        }
    }

    let msg_ja = str_at(res, "negotiation_message_ja");
    let msg_en = str_at(res, "negotiation_message_en");

    let mut steps_html = String::new();
    if let Some(steps) = res.get("next_steps").and_then(Value::as_array) {
        for s in steps {
            if let Some(txt) = s.as_str() {
                steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
            }
        }
    }

    format!(
        r#"<section class="result-section">
        <h2>{breakdown_h}</h2>
        <div class="breakdown-list">{rows_html}</div>
      </section>
      <section class="result-section">
        <h2>{neg_h}</h2>
        <div class="notice-template">
          <div class="notice-template-head"><span>{neg_head}</span><span class="pill">{neg_pill}</span></div>
          <textarea class="notice-template-text" readonly rows="8" lang="ja" aria-label="{aria_neg}">{msg_ja}</textarea>
        </div>
        <details class="disclosure">
          <summary>{neg_en_sum}</summary>
          <div><pre class="playbook-pre">{msg_en}</pre></div>
        </details>
      </section>
      <section class="result-section">
        <h2>{what_next}</h2>
        <ol class="steps-list">{steps_html}</ol>
      </section>"#,
        breakdown_h = t(lang, "movein.breakdown_heading", "Itemized upfront breakdown"),
        neg_h = t(lang, "movein.neg_heading", "Send this fee-check message to the leasing agent"),
        neg_head = t(lang, "movein.neg_head", "Japanese message ready to copy & send"),
        neg_pill = t(lang, "movein.neg_pill", "Art. 46 check"),
        neg_en_sum = t(lang, "movein.neg_en_summary", "English translation of this message"),
        what_next = t(lang, "common.what_next", "What to do next"),
        aria_neg = esc(ui.aria_jp_negotiation_msg),
        msg_ja = esc(msg_ja),
        msg_en = esc(msg_en),
    )
}

fn render_movein_result(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let v = &res["verdict"];
    let verdict_html = render_verdict(
        i18n::tool_text(lang, "movein.verdict_eyebrow", "Estimated move-in cash"),
        str_at(v, "tone"),
        str_at(v, "headline"),
        str_at(v, "detail"),
    );
    let s = &res["summary"];
    let mult_str = format!("{:.2}", f64_at(s, "rent_multiplier"));
    let total_lbl = t(lang, "movein.stat_total_tpl", "Total upfront cash ({mult}× rent)")
        .replace("{mult}", &mult_str);
    let stats_html = format!(
        r#"<div class="calc-stat-grid">
        <div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{total_lbl}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{lbl_refund}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{lbl_sunk}</span></div>
        <div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{lbl_ur}</span></div>
      </div>"#,
        esc(&yen_from_val(s, "total_upfront_yen")),
        esc(&yen_from_val(s, "refundable_yen")),
        esc(&yen_from_val(s, "sunk_fees_yen")),
        esc(&yen_from_val(s, "ur_four_zeros_savings_yen")),
        lbl_refund = t(lang, "movein.stat_refund", "Refundable deposit"),
        lbl_sunk = t(lang, "movein.stat_sunk", "Non-refundable sunk fees"),
        lbl_ur = t(lang, "movein.stat_ur_save", "Potential UR 4-Zeros savings"),
    );

    let rb = &res["ratio_bars"];
    let ratio_html = render_ratio_bars(
        i18n::tool_text(
            lang,
            "movein.ratio_heading",
            "Upfront cash split: refundable vs. prepaid vs. sunk fees",
        ),
        &[
            (
                i18n::tool_text(
                    lang,
                    "movein.ratio_refund",
                    "Refundable security deposit (Shikikin)",
                ),
                f64_at(rb, "refundable_pct"),
                "ratio-refund",
            ),
            (
                i18n::tool_text(
                    lang,
                    "movein.ratio_prepaid",
                    "Prepaid rent & management fee",
                ),
                f64_at(rb, "prepaid_pct"),
                "ratio-prepaid",
            ),
            (
                i18n::tool_text(
                    lang,
                    "movein.ratio_sunk",
                    "Sunk fees (key money, broker, guarantor, insurance, add-ons)",
                ),
                f64_at(rb, "sunk_pct"),
                "ratio-sunk",
            ),
        ],
    );

    let cross_links = format!(
        r#"<div class="cluster no-print">
      <a class="btn btn-secondary btn-sm" href="/tools/moveout-cost">{}</a>
      <a class="btn btn-secondary btn-sm" href="/areas/compare">{}</a>
    </div>"#,
        t(lang, "movein.link_moveout", "Check move-out deposit rules →"),
        t(lang, "movein.link_compare", "Compare wards →"),
    );

    format!(
        "{verdict_html}{stats_html}{ratio_html}{}{}{}{}{cross_links}{}{}",
        render_movein_flags_and_affordability(res),
        render_warnings(res.get("warnings").and_then(Value::as_array)),
        render_movein_breakdown_and_templates(res),
        "",
        render_related_guides(res.get("related_guides").and_then(Value::as_array)),
        render_sources_disclosure(
            i18n::tool_text(
                lang,
                "movein.sources_summary",
                "Official MLIT & UR Housing sources",
            ),
            res.get("official_sources").and_then(Value::as_array)
        ),
    )
}

pub fn render_movein_cost_page(
    prefill: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let chips = match lang {
        ReaderLang::Ja => render_chips(&[
            (
                "一般賃貸 1LDK（家賃15万円）",
                "/tools/movein-cost?monthly_rent_yen=150000&management_fee_yen=10000&lease_type=standard",
            ),
            (
                "UR賃貸「4つのナシ」（家賃14万円）",
                "/tools/movein-cost?monthly_rent_yen=140000&management_fee_yen=8000&lease_type=ur",
            ),
            (
                "仲介手数料1ヶ月＋付帯費用の診断",
                "/tools/movein-cost?monthly_rent_yen=120000&management_fee_yen=8000&lease_type=standard&brokerage_months=1.0&disinfection_fee_yen=22000&document_fee_yen=11000",
            ),
            (
                "シェアハウス（家賃8.5万円）",
                "/tools/movein-cost?monthly_rent_yen=85000&management_fee_yen=0&lease_type=sharehouse",
            ),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            (
                "普通租赁 1LDK（月租 15 万）",
                "/tools/movein-cost?monthly_rent_yen=150000&management_fee_yen=10000&lease_type=standard",
            ),
            (
                "UR 租赁“四免”（月租 14 万）",
                "/tools/movein-cost?monthly_rent_yen=140000&management_fee_yen=8000&lease_type=ur",
            ),
            (
                "核查 1 个月中介费与附加费",
                "/tools/movein-cost?monthly_rent_yen=120000&management_fee_yen=8000&lease_type=standard&brokerage_months=1.0&disinfection_fee_yen=22000&document_fee_yen=11000",
            ),
            (
                "合租公寓（月租 8.5 万）",
                "/tools/movein-cost?monthly_rent_yen=85000&management_fee_yen=0&lease_type=sharehouse",
            ),
        ]),
        _ => render_chips(&[
            (
                "Standard 1LDK (¥150k)",
                "/tools/movein-cost?monthly_rent_yen=150000&management_fee_yen=10000&lease_type=standard",
            ),
            (
                "UR '4 Zeros' (¥140k)",
                "/tools/movein-cost?monthly_rent_yen=140000&management_fee_yen=8000&lease_type=ur",
            ),
            (
                "Audit 1-mo broker + upsells",
                "/tools/movein-cost?monthly_rent_yen=120000&management_fee_yen=8000&lease_type=standard&brokerage_months=1.0&disinfection_fee_yen=22000&document_fee_yen=11000",
            ),
            (
                "Sharehouse (¥85k)",
                "/tools/movein-cost?monthly_rent_yen=85000&management_fee_yen=0&lease_type=sharehouse",
            ),
        ]),
    };
    let (page_title, page_lead) = i18n::localized_tool_title_summary("movein-cost", lang).unwrap_or((
        "Apartment move-in cost & affordability estimator",
        "Break down upfront move-in cash, check Real Estate Brokerage Act Art. 46 limits, and compare private leases against UR Housing.",
    ));
    let err_html = render_error_banner(error);
    let form_html = render_movein_form(prefill, result);
    let has_result = result.is_some();
    let split_cls = if has_result {
        " calc-workspace-split"
    } else {
        ""
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{} &darr;</a></div></div>"##,
            render_movein_result(res),
            t(lang, "common.edit_inputs", "Edit inputs"),
        ),
        None => String::new(),
    };

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>
      {chips}
      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}
        <div class="calc-form-pane panel" id="edit-inputs">{form_html}</div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
    );

    Ok(crate::web_ui::layout_with_desc(
        page_title,
        "tools",
        "",
        "",
        viewer,
        Some(page_lead),
        &body,
    ))
}

// 3. Japanese Mail & Notice Decoder (/tools/mail-decoder)

fn render_mail_detail(item: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_mail_dataset(lang);
    let id = str_at(item, "id");
    let tr = ds.and_then(|d| d.items.get(id));

    let urgency = str_at(item, "urgency");
    let urgency_label = tr
        .map(|t| t.urgency_label.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "urgency_label"));
    let title = tr
        .map(|t| t.title.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "title"));
    let ja_title = str_at(item, "japanese_title");
    let headline = if ja_title.trim().is_empty()
        || title.trim() == ja_title.trim()
        || (lang == ReaderLang::Ja && title.contains(ja_title.trim()))
    {
        title.to_string()
    } else if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
        format!("{title}（{ja_title}）")
    } else {
        format!("{title} ({ja_title})")
    };
    let summary = tr
        .map(|t| t.summary.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "summary"));
    let verdict = render_verdict(urgency_label, urgency, &headline, summary);

    let mut anatomy_html = String::new();
    if let Some(fields) = item.get("paper_anatomy").and_then(Value::as_array) {
        for (idx, f) in fields.iter().enumerate() {
            let f_tr = tr.and_then(|t| t.paper_anatomy.get(idx));
            let label = f_tr
                .map(|x| x.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(f, "english"));
            let check = f_tr
                .map(|x| x.meaning.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(f, "what_to_check"));
            anatomy_html.push_str(&format!(
                r#"<div class="paper-field">
                  <div class="paper-field-jp" lang="ja">{} <span class="meta">({})</span></div>
                  <strong>{}</strong>
                  <p class="meta">{}</p>
                </div>"#,
                esc(str_at(f, "japanese")),
                esc(str_at(f, "reading")),
                esc(label),
                esc(check),
            ));
        }
    }

    let mut steps_html = String::new();
    if let Some(tr_steps) = tr.filter(|t| !t.action_steps.is_empty()).map(|t| &t.action_steps) {
        for txt in tr_steps {
            steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
        }
    } else if let Some(steps) = item.get("action_steps").and_then(Value::as_array) {
        for s in steps {
            if let Some(txt) = s.as_str() {
                steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
            }
        }
    }

    let mut watch_html = String::new();
    if let Some(w_tr) = tr.map(|t| t.watch_out.as_str()).filter(|s| !s.trim().is_empty()) {
        watch_html.push_str(&format!(
            r#"<div class="trap-card"><span class="trap-body">{}</span></div>"#,
            esc(w_tr),
        ));
    } else if let Some(ws) = item.get("watch_out").and_then(Value::as_array) {
        for w in ws {
            if let Some(txt) = w.as_str() {
                watch_html.push_str(&format!(
                    r#"<div class="trap-card"><span class="trap-body">{}</span></div>"#,
                    esc(txt),
                ));
            }
        }
    }

    let mut links_html = String::new();
    if let Some(sit) = item.get("scam_check_situation").and_then(Value::as_str) {
        let lbl = match lang {
            ReaderLang::Ja => "契約・詐欺チェックで確認",
            ReaderLang::ZhHans => "前往防骗自查核对",
            ReaderLang::En => "Check in Scam Check",
        };
        links_html.push_str(&format!(
            r#"<a class="btn btn-secondary btn-sm" href="/scam-check?situation={}">{lbl} &rarr;</a>"#,
            url_enc(sit),
        ));
    }
    if let Some(cf) = item.get("related_calendar_filter").and_then(Value::as_str) {
        let lbl = match lang {
            ReaderLang::Ja => "関連する法定締切",
            ReaderLang::ZhHans => "相关法定截止日期",
            ReaderLang::En => "Calendar deadlines",
        };
        links_html.push_str(&format!(
            r#"<a class="btn btn-secondary btn-sm" href="/calendar?filter={}">{lbl} &rarr;</a>"#,
            url_enc(cf),
        ));
    }
    if let Some(pkts) = item.get("related_packet_slugs").and_then(Value::as_array) {
        for p in pkts {
            if let Some(slug) = p.as_str() {
                let p_title = resolve_packet_title(slug, lang);
                links_html.push_str(&format!(
                    r#"<a class="btn btn-secondary btn-sm" href="/packets/{}">{} &rarr;</a>"#,
                    url_enc(slug),
                    esc(&p_title),
                ));
            }
        }
    }
    if let Some(guides) = item.get("related_guide_slugs").and_then(Value::as_array) {
        for g in guides {
            if let Some(slug) = g.as_str() {
                let g_title = resolve_guide_title(slug, lang);
                links_html.push_str(&format!(
                    r#"<a class="chip" href="/guides/{}">{}</a>"#,
                    url_enc(slug),
                    esc(&g_title),
                ));
            }
        }
    }

    let sources_lbl = match lang {
        ReaderLang::Ja => "この通知の公式情報源",
        ReaderLang::ZhHans => "该信件的官方来源",
        ReaderLang::En => "Official sources for this notice",
    };
    let sources = render_sources_disclosure_with_titles(
        sources_lbl,
        item.get("citations").and_then(Value::as_array),
        tr.map(|t| t.citation_titles.as_slice()),
    );

    let sender = tr
        .map(|t| t.sender.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "sender"));
    let deadline = tr
        .map(|t| t.typical_deadline.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "typical_deadline"));
    let verify = tr
        .map(|t| t.verification_rule.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(item, "verification_rule"));
    let clues_owned: String = tr
        .filter(|t| !t.envelope_clues.is_empty())
        .map(|t| t.envelope_clues.join(" "))
        .unwrap_or_else(|| str_at(item, "envelope_clues").to_string());

    let (lbl_ja, lbl_sender, lbl_deadline, lbl_verify, lbl_clues, h_anatomy, h_steps, lbl_phrase) =
        match lang {
            ReaderLang::Ja => (
                "書類・通知の正式名称",
                "主な差出人",
                "対応・納付の目安期限",
                "正規通知の見分け方",
                "封筒・はがきの特徴：",
                "書類のチェックポイント（項目別）",
                "取るべき対応ステップ",
                "窓口・電話で伝える日本語フレーズ",
            ),
            ReaderLang::ZhHans => (
                "日语正式名称",
                "常见寄件方",
                "常见处理期限",
                "真伪核验方法",
                "信封与单据特征：",
                "单据关键字段解析",
                "分步处理流程",
                "窗口或电话沟通日语",
            ),
            ReaderLang::En => (
                "Japanese title",
                "Typical sender",
                "Typical deadline",
                "How to verify",
                "Envelope &amp; slip clues:",
                "Paper anatomy: fields to check",
                "Step-by-step action",
                "Say or show at the counter / phone",
            ),
        };
    let cp_en_html = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
        String::new()
    } else {
        format!(
            r#"<div class="phrase-romaji">{}</div>"#,
            esc(str_at(item, "counter_phrase_en"))
        )
    };
    let title_meta_html = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
        format!(
            r#"<span class="meta" lang="ja">{}</span>"#,
            esc(str_at(item, "reading"))
        )
    } else {
        format!(
            r#"<span class="meta" lang="ja">{} &middot; {}</span>"#,
            esc(str_at(item, "reading")),
            esc(str_at(item, "romaji"))
        )
    };

    format!(
        r#"<article class="panel stack" id="decoded">
        {verdict}
        <div class="fact-strip">
          <div class="fact-item"><span class="fact-label">{lbl_ja}</span><span class="fact-value" lang="ja">{ja}</span>{title_meta_html}</div>
          <div class="fact-item"><span class="fact-label">{lbl_sender}</span><span class="fact-value">{sender}</span></div>
          <div class="fact-item"><span class="fact-label">{lbl_deadline}</span><span class="fact-value">{deadline}</span></div>
          <div class="fact-item"><span class="fact-label">{lbl_verify}</span><span class="fact-value">{verify}</span></div>
        </div>
        <div class="notice"><div><strong>{lbl_clues}</strong> {clues}</div></div>
        <section>
          <h2>{h_anatomy}</h2>
          <div class="paper-anatomy">{anatomy_html}</div>
        </section>
        <section>
          <h2>{h_steps}</h2>
          <ol class="steps-list">{steps_html}</ol>
        </section>
        {watch_html}
        <div class="phrase-card">
          <span class="phrase-situation">{lbl_phrase}</span>
          <p class="phrase-jp" lang="ja">「{cp_ja}」</p>
          <div class="phrase-reading" lang="ja">{cp_read}</div>
          {cp_en_html}
        </div>
        <div class="cluster no-print">{links_html}</div>
        {sources}
      </article>"#,
        ja = esc(ja_title),
        sender = esc(sender),
        deadline = esc(deadline),
        verify = esc(verify),
        clues = esc(&clues_owned),
        cp_ja = esc(str_at(item, "counter_phrase_ja")),
        cp_read = esc(str_at(item, "counter_phrase_reading")),
    )
}

fn render_mail_cards(payload: &Value, q: &str, cat: &str, urg: &str) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_mail_dataset(lang);
    let Some(items) = payload.get("items").and_then(Value::as_array) else {
        return String::new();
    };
    if items.is_empty() {
        let (msg, btn) = match lang {
            ReaderLang::Ja => (
                "該当する郵便物・通知が見つかりませんでした。「督促状」「年金」「不在票」などのキーワードでお試しください。",
                "すべての通知を表示",
            ),
            ReaderLang::ZhHans => (
                "未找到匹配的日语信件。请尝试更宽泛的关键词，如“督促状”、“年金”或“不在票”。",
                "显示全部通知",
            ),
            ReaderLang::En => (
                "No matching mail notices found. Try broader words like \u{201c}red envelope\u{201d}, \u{201c}pension\u{201d}, or \u{201c}不在票\u{201d}.",
                "Show all notices",
            ),
        };
        return format!(
            r#"<div class="empty-state"><p>{}</p><a class="btn btn-secondary btn-sm" href="/tools/mail-decoder">{}</a></div>"#,
            esc(msg),
            esc(btn)
        );
    }

    let mut suffix = String::new();
    if !cat.is_empty() && cat != "all" {
        suffix.push_str(&format!("&amp;category={}", url_enc(cat)));
    }
    if !urg.is_empty() && urg != "all" {
        suffix.push_str(&format!("&amp;urgency={}", url_enc(urg)));
    }
    if !q.is_empty() {
        suffix.push_str(&format!("&amp;q={}", url_enc(q)));
    }

    let selected_id = payload
        .get("selected_item")
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut cards = String::new();
    for item in items {
        let id = str_at(item, "id");
        let tr = ds.and_then(|d| d.items.get(id));
        let urgency = str_at(item, "urgency");
        let u_cls = match urgency {
            "critical" => "urgency-pill-critical",
            "high" => "urgency-pill-high",
            "elevated" => "urgency-pill-elevated",
            _ => "urgency-pill-low",
        };
        let active_cls = if id == selected_id { " active" } else { "" };
        let title = tr
            .map(|t| t.title.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| str_at(item, "title"));
        let u_label = tr
            .map(|t| t.urgency_label.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| str_at(item, "urgency_label"));
        let clues_owned: String = tr
            .filter(|t| !t.envelope_clues.is_empty())
            .map(|t| t.envelope_clues.join(" "))
            .unwrap_or_else(|| str_at(item, "envelope_clues").to_string());
        let sender = tr
            .map(|t| t.sender.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| str_at(item, "sender"));
        let deadline = tr
            .map(|t| t.typical_deadline.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| str_at(item, "typical_deadline"));
        let jp_raw = str_at(item, "japanese_title");
        let mail_jp_html = if jp_raw.trim().is_empty() || jp_raw.trim() == title.trim() {
            String::new()
        } else {
            format!(r#"<div class="mail-card-jp" lang="ja">{}</div>"#, esc(jp_raw))
        };
        cards.push_str(&format!(
            r#"<a class="mail-card{active_cls}" href="/tools/mail-decoder?doc={id}{suffix}#decoded" rel="nofollow">
              <div class="mail-card-top">
                <strong class="mail-card-title">{title}</strong>
                <span class="pill {u_cls}">{u_label}</span>
              </div>
              {mail_jp_html}
              <p class="mail-card-clues">{clues}</p>
              <span class="mail-card-meta">{sender} &middot; {deadline}</span>
            </a>"#,
            id = url_enc(id),
            title = esc(title),
            u_label = esc(u_label),
            mail_jp_html = mail_jp_html,
            clues = esc(&clues_owned),
            sender = esc(sender),
            deadline = esc(deadline),
        ));
    }
    format!(r#"<div class="mail-grid">{cards}</div>"#)
}

pub fn render_mail_decoder_page(
    payload: &Value,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let ds = i18n::localized_mail_dataset(lang);
    let safety = ds
        .map(|d| d.safety_notice.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(payload, "safety_notice"));
    let q = str_at(payload, "query");
    let cat = str_at(payload, "category");
    let urg = str_at(payload, "urgency");
    let total = u64_at(payload, "total");
    let total_cat = u64_at(payload, "total_catalog");
    let has_filter =
        !q.is_empty() || (!cat.is_empty() && cat != "all") || (!urg.is_empty() && urg != "all");

    let all_href = build_query_url("/tools/mail-decoder", &[("q", q)]);
    let all_rel = rel_nofollow_if_query(&all_href);
    let mut cat_chips = format!(
        r#"<a class="filter-chip{}" href="{all_href}"{all_rel}>{all_lbl} ({total_cat})</a>"#,
        if (cat == "all" || cat.is_empty()) && (urg == "all" || urg.is_empty()) {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        all_lbl = esc(ui.filter_all),
    );
    let next_urg = if urg == "urgent" { "all" } else { "urgent" };
    let urg_href = build_query_url(
        "/tools/mail-decoder",
        &[("category", cat), ("urgency", next_urg), ("q", q)],
    );
    let urg_rel = rel_nofollow_if_query(&urg_href);
    cat_chips.push_str(&format!(
        r#"<a class="filter-chip{}" href="{urg_href}"{urg_rel}>{}</a>"#,
        if urg == "urgent" {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        match lang {
            ReaderLang::ZhHans => "紧急 / 逾期通知",
            ReaderLang::Ja => "緊急・期限超過",
            ReaderLang::En => "Urgent / overdue",
        },
    ));
    if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
        for c in cats {
            let cid = str_at(c, "id");
            let is_active = cat == cid;
            let active = if is_active {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let next_cat = if is_active { "all" } else { cid };
            let href = build_query_url(
                "/tools/mail-decoder",
                &[("category", next_cat), ("urgency", urg), ("q", q)],
            );
            let rel = rel_nofollow_if_query(&href);
            let cat_lbl = ds
                .and_then(|d| d.categories.get(cid))
                .map(|x| x.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(c, "label"));
            cat_chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="{href}"{rel}>{} ({})</a>"#,
                esc(cat_lbl),
                u64_at(c, "count"),
            ));
        }
    }
    if has_filter {
        cat_chips.push_str(&format!(
            r#"<a class="filter-reset-link" href="/tools/mail-decoder">{}</a>"#,
            esc(ui.filter_reset),
        ));
    }

    let triage_chips = match lang {
        ReaderLang::Ja => render_chips(&[
            ("督促状・赤黄封筒", "/tools/mail-decoder?q=red+envelope"),
            ("不在連絡票（不在票）", "/tools/mail-decoder?q=fuzaihyo"),
            ("NHKからの封筒", "/tools/mail-decoder?q=NHK"),
            (
                "マイナカード通知書",
                "/tools/mail-decoder?doc=maina-card-envelope-notice#decoded",
            ),
            ("ねんきん定期便", "/tools/mail-decoder?q=nenkin"),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            ("红黄催缴信封（督促状）", "/tools/mail-decoder?q=red+envelope"),
            ("投递未达单（不在票）", "/tools/mail-decoder?q=fuzaihyo"),
            ("NHK 催收信封", "/tools/mail-decoder?q=NHK"),
            (
                "个人番号卡通知书",
                "/tools/mail-decoder?doc=maina-card-envelope-notice#decoded",
            ),
            ("年金定期便明信片", "/tools/mail-decoder?q=nenkin"),
        ]),
        _ => render_chips(&[
            (
                "Red / yellow notice (督促状)",
                "/tools/mail-decoder?q=red+envelope",
            ),
            ("Missed delivery (不在票)", "/tools/mail-decoder?q=fuzaihyo"),
            ("NHK envelope", "/tools/mail-decoder?q=NHK"),
            (
                "Maina Card notice (通知書)",
                "/tools/mail-decoder?doc=maina-card-envelope-notice#decoded",
            ),
            (
                "Pension postcard (ねんきん定期便)",
                "/tools/mail-decoder?q=nenkin",
            ),
        ]),
    };

    let cat_hidden = if cat != "all" && !cat.is_empty() {
        format!(
            r#"<input type="hidden" name="category" value="{}" />"#,
            esc(cat)
        )
    } else {
        String::new()
    };
    let urg_hidden = if urg != "all" && !urg.is_empty() {
        format!(
            r#"<input type="hidden" name="urgency" value="{}" />"#,
            esc(urg)
        )
    } else {
        String::new()
    };
    let clear_q_link = if !q.is_empty() {
        let cleared_href =
            build_query_url("/tools/mail-decoder", &[("category", cat), ("urgency", urg)]);
        let clear_rel = rel_nofollow_if_query(&cleared_href);
        format!(
            r#"<a class="filter-reset-link" href="{cleared_href}"{clear_rel}>{}</a>"#,
            esc(ui.reset_btn),
        )
    } else {
        String::new()
    };

    let selected_html = payload
        .get("selected_item")
        .filter(|v| !v.is_null())
        .map_or_else(String::new, render_mail_detail);

    let err_html = render_error_banner(error);
    let cards_html = render_mail_cards(payload, q, cat, urg);
    let (page_title, _) = i18n::localized_tool_title_summary("mail-decoder", lang)
        .unwrap_or(("Japanese mail & notice decoder", ""));
    let lead_text = match lang {
        ReaderLang::ZhHans => format!(
            "安全识别市区役所信函、税单、投递未达通知与诈骗明信片。当前显示 {total} / {total_cat} 类常见信件。"
        ),
        ReaderLang::Ja => format!(
            "役所からの封筒、税金納付書、不在連絡票、架空請求ハガキを安全に見分けます。全 {total_cat} 件中 {total} 件を表示中。"
        ),
        ReaderLang::En => format!(
            "Identify official city hall letters, tax bills, delivery slips, and scam postcards safely. Showing {total} of {total_cat} cataloged notices."
        ),
    };
    let privacy_lbl = match lang {
        ReaderLang::Ja => "プライバシー注意：",
        ReaderLang::ZhHans => "隐私提示：",
        ReaderLang::En => "Privacy rule:",
    };
    let search_ph = match lang {
        ReaderLang::Ja => "例：督促状、通知書、マイナカード、不在票、NHK、ねんきん",
        ReaderLang::ZhHans => "例如：督促状、通知書、マイナカード、不在票、NHK",
        ReaderLang::En => "e.g. 督促状, 通知書, マイナカード, red envelope, fuzaihyo, NHK",
    };

    let mut mail_datalist = String::from(r#"<datalist id="mail-suggest">"#);
    for item in crate::services::mail_decoder::all_mail_items() {
        mail_datalist.push_str(&format!(
            r#"<option value="{}"></option>"#,
            esc(&item.japanese_title)
        ));
        if lang == ReaderLang::En {
            mail_datalist.push_str(&format!(r#"<option value="{}"></option>"#, esc(&item.title)));
        }
    }
    mail_datalist.push_str("</datalist>");

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>

      <div class="notice notice-amber"><div><strong>{privacy_lbl}</strong> {safety}</div></div>
      {err_html}

      <form method="GET" action="/tools/mail-decoder" class="search-input-wrap search-touch-only">
        {cat_hidden}
        {urg_hidden}
        <input name="q" class="search-input" type="search" value="{q_val}" placeholder="{search_ph}" autocomplete="off" aria-label="{aria_mail_search}" />
        <button type="submit" class="btn btn-primary">{decode_btn}</button>
        {clear_q_link}
      </form>
      <form method="GET" action="/tools/mail-decoder" class="search-input-wrap search-desktop-only">
        {cat_hidden}
        {urg_hidden}
        <input name="q" class="search-input" type="search" list="mail-suggest" value="{q_val}" placeholder="{search_ph}" autocomplete="off" aria-label="{aria_mail_search}" />
        <button type="submit" class="btn btn-primary">{decode_btn}</button>
        {clear_q_link}
      </form>
      {mail_datalist}
      {triage_chips}
      <nav class="filter-bar" aria-label="{aria_mail_filter_cat}">{cat_chips}</nav>
      {selected_html}
      {cards_html}
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        lead_text = esc(&lead_text),
        aria_mail_search = esc(ui.aria_mail_search),
        aria_mail_filter_cat = esc(ui.aria_mail_filter_cat),
        decode_btn = esc(ui.extras_decode_btn),
        safety = esc(safety),
        search_ph = esc(search_ph),
        q_val = esc(q),
    );

    Ok(crate::web_ui::layout_with_desc(
        page_title,
        "tools",
        "",
        "",
        viewer,
        Some(&lead_text),
        &body,
    ))
}

// 4. Bilingual Bureaucracy Phrasebook (/phrases)

fn render_phrase_filters(payload: &Value, q: &str, active_cat: &str) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let total = u64_at(payload, "total");
    let all_count = payload
        .get("all_query_count")
        .and_then(Value::as_u64)
        .unwrap_or(total);
    let q_suffix = if q.is_empty() {
        String::new()
    } else {
        format!("&amp;q={}", url_enc(q))
    };

    let mut chips = format!(
        r#"<a class="filter-chip{}" href="/phrases{}">{all_lbl} ({all_count})</a>"#,
        if active_cat == "all" {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        if q.is_empty() {
            String::new()
        } else {
            format!("?q={}", url_enc(q))
        },
        all_lbl = esc(ui.filter_all),
    );

    if let Some(sits) = payload.get("situations").and_then(Value::as_array) {
        for s in sits {
            let sid = str_at(s, "id");
            let active = if active_cat == sid {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="/phrases?category={}{q_suffix}">{} ({})</a>"#,
                url_enc(sid),
                esc(str_at(s, "label")),
                u64_at(s, "count"),
            ));
        }
    }

    if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
        for c in cats {
            let cid = str_at(c, "id");
            let active = if active_cat == cid {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let c_label = i18n::localized_domain_label(cid, lang, str_at(c, "label"));
            chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="/phrases?category={}{q_suffix}">{} ({})</a>"#,
                url_enc(cid),
                esc(c_label),
                u64_at(c, "count"),
            ));
        }
    }

    if !q.is_empty() || (!active_cat.is_empty() && active_cat != "all") {
        chips.push_str(&format!(
            r#"<a class="filter-reset-link" href="/phrases">{}</a>"#,
            esc(ui.filter_reset),
        ));
    }

    format!(
        r#"<nav class="filter-bar" aria-label="{}">{chips}</nav>"#,
        esc(ui.aria_phrase_filter)
    )
}

pub fn render_phrases_page(payload: &Value, viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let total = u64_at(payload, "total");
    let filtered = u64_at(payload, "filtered_total");
    let q = str_at(payload, "query");
    let cat = str_at(payload, "category");
    let filters_html = render_phrase_filters(payload, q, cat);

    let cat_hidden = if cat != "all" && !cat.is_empty() {
        format!(
            r#"<input type="hidden" name="category" value="{}" />"#,
            esc(cat)
        )
    } else {
        String::new()
    };

    let mut cards = String::new();
    if let Some(arr) = payload.get("phrases").and_then(Value::as_array) {
        for p in arr {
            let g_slug = str_at(p, "guide_slug");
            let term_idx = p.get("term_index").and_then(Value::as_u64).map(|u| u as usize);
            let tr = p.get("translations").and_then(|t| t.get(lang.code()));
            let guide_term_meaning = if !g_slug.is_empty() {
                term_idx.and_then(|idx| {
                    i18n::localized_guide_content(g_slug, lang)
                        .and_then(|gt| gt.term_meanings.get(idx))
                        .map(String::as_str)
                        .filter(|s| !s.trim().is_empty())
                })
            } else {
                None
            };
            let meaning = guide_term_meaning
                .or_else(|| {
                    tr.and_then(|v| v.get("meaning"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                })
                .unwrap_or_else(|| str_at(p, "english"));
            let cp_meaning = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
                tr.and_then(|v| v.get("counter_phrase_meaning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("")
            } else {
                tr.and_then(|v| v.get("counter_phrase_meaning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| str_at(p, "counter_phrase_english"))
            };
            let cp_en_html = if cp_meaning.trim().is_empty() {
                String::new()
            } else {
                format!(
                    r#"<p class="term-phrase-en">&ldquo;{}&rdquo;</p>"#,
                    esc(cp_meaning)
                )
            };
            let reading_html = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
                format!(
                    r#"<div class="term-reading"><span lang="ja">{}</span></div>"#,
                    esc(str_at(p, "reading"))
                )
            } else {
                format!(
                    r#"<div class="term-reading"><span lang="ja">{}</span> &middot; {}</div>"#,
                    esc(str_at(p, "reading")),
                    esc(str_at(p, "romaji"))
                )
            };
            let cat_id = str_at(p, "category");
            let cat_label = i18n::localized_domain_label(cat_id, lang, str_at(p, "category_label"));
            let c_url_raw = str_at(p, "counter_url");
            let c_url_from = format!("{c_url_raw}?from=phrases");
            cards.push_str(&format!(
                r#"<div class="term-card">
                  <div class="term-head">
                    <div>
                      <div class="term-kanji" lang="ja">{kanji}</div>
                      <div class="term-english">{en}</div>
                      {reading_html}
                    </div>
                    <span class="pill">{cat_label}</span>
                  </div>
                  <div class="term-phrase">
                    <p class="term-phrase-jp" lang="ja">「{cp_ja}」</p>
                    {cp_en_html}
                  </div>
                  <div class="phrase-actions no-print">
                    <a class="btn btn-secondary btn-sm" href="{c_url}">{show_counter} &rarr;</a>
                    <a class="btn btn-ghost btn-sm" href="{g_url}">{guide_lbl} &rarr;</a>
                  </div>
                </div>"#,
                kanji = esc(str_at(p, "kanji")),
                en = esc(meaning),
                cat_label = esc(cat_label),
                cp_ja = esc(str_at(p, "counter_phrase")),
                c_url = esc(&c_url_from),
                show_counter = esc(ui.guide_show_at_counter),
                g_url = esc(str_at(p, "guide_url")),
                guide_lbl = esc(ui.nav_guides),
            ));
        }
    }

    let grid_html = if cards.is_empty() {
        format!(
            r#"<div class="empty-state"><p>{empty_msg}</p><a class="btn btn-secondary btn-sm" href="/phrases">{show_all_lbl}</a></div>"#,
            empty_msg = match lang {
                ReaderLang::ZhHans => "未找到匹配的日语短语。",
                ReaderLang::Ja => "該当する日本語フレーズが見つかりませんでした。",
                ReaderLang::En => "No matching phrases found.",
            },
            show_all_lbl = match lang {
                ReaderLang::ZhHans => format!("显示全部 {total} 条短语"),
                ReaderLang::Ja => format!("全 {total} 件のフレーズを表示"),
                ReaderLang::En => format!("Show all {total} phrases"),
            },
        )
    } else {
        format!(r#"<div class="phrase-grid">{cards}</div>"#)
    };

    let lead_text = match lang {
        ReaderLang::ZhHans => format!(
            "当前显示 {filtered} / {total} 条已核实的日本役所与生活实用词汇。可打印为两栏速查表，或点击任意词条打开全屏窗口出示卡。"
        ),
        ReaderLang::Ja => format!(
            "ガイド全体から抽出した公式窓口フレーズ（全 {total} 語中 {filtered} 語を表示中）。2段組みで印刷でき、カードをタップすると窓口で見せられる全画面表示になります。"
        ),
        ReaderLang::En => format!(
            "Showing {filtered} of {total} verified Japanese bureaucracy terms across all guides. Print this page as a compact 2-column reference sheet or tap any card for a full-screen counter sign."
        ),
    };

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="eyebrow">{eyebrow}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>

      <form method="GET" action="/phrases" class="search-input-wrap no-print">
        {cat_hidden}
        <input name="q" class="search-input" type="search" value="{q_val}" placeholder="{phrase_ph}" autocomplete="off" aria-label="{aria_search}" />
        <button type="submit" class="btn btn-primary">{search_btn}</button>
      </form>

      {filters_html}
      {grid_html}
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        eyebrow = esc(ui.extras_phrases_eyebrow),
        page_title = esc(ui.extras_phrases_title),
        lead_text = esc(&lead_text),
        aria_search = esc(ui.aria_phrase_search),
        search_btn = esc(ui.search_btn),
        phrase_ph = match lang {
            ReaderLang::Ja => "漢字・ひらがな・英語・ローマ字で検索（例：住民票、敷金、保育園）",
            ReaderLang::ZhHans => "搜索汉字、假名、英文或罗马音（例如：住民票、敷金、保育園）",
            ReaderLang::En => "Search English, kanji, kana, or romaji (e.g. juminhyo, deposit, daycare)",
        },
        q_val = esc(q),
    );

    let meta_desc = match lang {
        ReaderLang::ZhHans => format!(
            "检索 {total} 条已核实的日本役所、医院、租房与税务高频实用日语词汇，含汉字、假名与中文释义，支持双栏打印与全屏窗口出示卡。"
        ),
        ReaderLang::Ja => format!(
            "役所・病院・賃貸・税務の現場で使う公式日本語フレーズ・専門用語{total}語を検索。読み方付き一覧の印刷や窓口で見せられる全画面カードに対応。"
        ),
        ReaderLang::En => format!(
            "Search {total} verified Japanese bureaucracy phrases and city-hall terms with kanji, kana, romaji, printable 2-column sheets, and counter flashcards."
        ),
    };

    Ok(layout_with_desc(
        ui.extras_phrases_title,
        "tools",
        "",
        "",
        viewer,
        Some(&meta_desc),
        &body,
    ))
}

// 5. Resident Calendar & Deadlines (.ics) (/calendar)

fn month_name(m: u64, lang: ReaderLang) -> &'static str {
    match (m, lang) {
        (1, ReaderLang::Ja | ReaderLang::ZhHans) => "1月",
        (2, ReaderLang::Ja | ReaderLang::ZhHans) => "2月",
        (3, ReaderLang::Ja | ReaderLang::ZhHans) => "3月",
        (4, ReaderLang::Ja | ReaderLang::ZhHans) => "4月",
        (5, ReaderLang::Ja | ReaderLang::ZhHans) => "5月",
        (6, ReaderLang::Ja | ReaderLang::ZhHans) => "6月",
        (7, ReaderLang::Ja | ReaderLang::ZhHans) => "7月",
        (8, ReaderLang::Ja | ReaderLang::ZhHans) => "8月",
        (9, ReaderLang::Ja | ReaderLang::ZhHans) => "9月",
        (10, ReaderLang::Ja | ReaderLang::ZhHans) => "10月",
        (11, ReaderLang::Ja | ReaderLang::ZhHans) => "11月",
        (12, ReaderLang::Ja | ReaderLang::ZhHans) => "12月",
        (_, ReaderLang::Ja) => "スケジュール",
        (_, ReaderLang::ZhHans) => "日程",
        (1, ReaderLang::En) => "January",
        (2, ReaderLang::En) => "February",
        (3, ReaderLang::En) => "March",
        (4, ReaderLang::En) => "April",
        (5, ReaderLang::En) => "May",
        (6, ReaderLang::En) => "June",
        (7, ReaderLang::En) => "July",
        (8, ReaderLang::En) => "August",
        (9, ReaderLang::En) => "September",
        (10, ReaderLang::En) => "October",
        (11, ReaderLang::En) => "November",
        (12, ReaderLang::En) => "December",
        (_, ReaderLang::En) => "Schedule",
    }
}

fn render_deadline_card(d: &Value, event_date: Option<&str>) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_deadlines_dataset(lang);
    let id = str_at(d, "id");
    let tr = ds.and_then(|x| x.deadlines.get(id));
    let kind = str_at(d, "kind");
    let cat_id = str_at(d, "category");
    let cat_label = ds
        .and_then(|x| x.categories.get(cat_id))
        .map(|c| c.label.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(cat_id);
    let date_label = tr
        .map(|t| t.date_label.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(d, "date_label"));
    let title = tr
        .map(|t| t.title.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(d, "title"));
    let trigger = tr
        .map(|t| t.trigger.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(d, "trigger"));
    let summary = tr
        .map(|t| t.summary.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(d, "summary"));
    let watch_out = tr
        .map(|t| t.watch_out.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| str_at(d, "watch_out"));

    let ics_action = if kind == "annual" {
        format!(
            r#"<a class="btn btn-secondary btn-sm ics-btn no-print" href="/calendar/event/{}.ics">+ .ics</a>"#,
            url_enc(id),
        )
    } else if let Some(ed) = event_date.map(str::trim).filter(|s| !s.is_empty()) {
        format!(
            r#"<a class="btn btn-secondary btn-sm ics-btn no-print" href="/calendar/event/{}.ics?date={}">+ {ed} .ics</a>"#,
            url_enc(id),
            url_enc(ed),
            ed = esc(ed),
        )
    } else {
        let hint = match lang {
            ReaderLang::Ja => "上の入力欄に基準日を入れると日付入りの .ics を出力できます",
            ReaderLang::ZhHans => "在上方输入触发日期即可生成带具体日期的 .ics",
            ReaderLang::En => "Enter your trigger or target date above for a dated .ics",
        };
        format!(r#"<span class="meta no-print">{hint}</span>"#)
    };

    let mut steps = String::new();
    if let Some(tr_steps) = tr.filter(|t| !t.action_steps.is_empty()).map(|t| &t.action_steps) {
        for txt in tr_steps {
            steps.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
        }
    } else if let Some(arr) = d.get("action_steps").and_then(Value::as_array) {
        for s in arr {
            if let Some(txt) = s.as_str() {
                steps.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
            }
        }
    }

    let mut refs = String::new();
    if let Some(gs) = d.get("related_guide_slugs").and_then(Value::as_array) {
        for g in gs {
            if let Some(slug) = g.as_str() {
                let g_title = resolve_guide_title(slug, lang);
                refs.push_str(&format!(
                    r#"<a class="chip" href="/guides/{}">{}</a>"#,
                    url_enc(slug),
                    esc(&g_title),
                ));
            }
        }
    }
    if let Some(ps) = d.get("related_packet_slugs").and_then(Value::as_array) {
        for p in ps {
            if let Some(slug) = p.as_str() {
                let p_title = resolve_packet_title(slug, lang);
                refs.push_str(&format!(
                    r#"<a class="chip" href="/packets/{}">{}</a>"#,
                    url_enc(slug),
                    esc(&p_title),
                ));
            }
        }
    }
    if let Some(ts) = d.get("related_tool_slugs").and_then(Value::as_array) {
        for t in ts {
            if let Some(slug) = t.as_str() {
                let t_title = resolve_tool_title(slug, lang);
                refs.push_str(&format!(
                    r#"<a class="chip" href="/tools/{}">{}</a>"#,
                    url_enc(slug),
                    esc(&t_title),
                ));
            }
        }
    }

    let src_lbl = match lang {
        ReaderLang::Ja => "公式出典",
        ReaderLang::ZhHans => "官方来源",
        ReaderLang::En => "Official source",
    };
    let sources = render_sources_disclosure_with_titles(
        src_lbl,
        d.get("citations").and_then(Value::as_array),
        tr.map(|t| t.citation_titles.as_slice()),
    );
    let (applies_lbl, watch_lbl) = match lang {
        ReaderLang::Ja => ("対象となるケース：", "注意点"),
        ReaderLang::ZhHans => ("适用情形：", "注意事项"),
        ReaderLang::En => ("Applies when:", "Watch out"),
    };

    format!(
        r#"<article class="deadline-card" id="{id_esc}">
          <div class="deadline-head">
            <div class="cluster">
              <span class="pill pill-indigo">{date_label}</span>
              <span class="pill">{cat}</span>
            </div>
            {ics_action}
          </div>
          <h3>{title}</h3>
          {deadline_jp_html}
          <p class="meta"><strong>{applies_lbl}</strong> {trigger}</p>
          <p>{summary}</p>
          <div class="trap-card"><strong class="trap-title">{watch_lbl}</strong><span class="trap-body">{watch_out}</span></div>
          <ol class="steps-list">{steps}</ol>
          <div class="cluster no-print">{refs}</div>
          {sources}
        </article>"#,
        id_esc = esc(id),
        date_label = esc(date_label),
        cat = esc(cat_label),
        title = esc(title),
        deadline_jp_html = if lang == ReaderLang::En {
            format!(
                r#"<div class="domain-jp" lang="ja">{}</div>"#,
                esc(str_at(d, "japanese_title"))
            )
        } else {
            String::new()
        },
        trigger = esc(trigger),
        summary = esc(summary),
        watch_out = esc(watch_out),
    )
}

fn render_calendar_sections(payload: &Value, event_date: Option<&str>) -> String {
    let lang = i18n::current_reader_lang();
    let Some(arr) = payload.get("deadlines").and_then(Value::as_array) else {
        return String::new();
    };
    if arr.is_empty() {
        let (msg, btn) = match lang {
            ReaderLang::Ja => ("条件に一致する手続き締切が見つかりませんでした。", "絞り込みをリセット"),
            ReaderLang::ZhHans => ("未找到匹配的截止日期。", "重置筛选条件"),
            ReaderLang::En => ("No matching deadlines found.", "Reset calendar filters"),
        };
        return format!(
            r#"<div class="empty-state"><p>{msg}</p><a class="btn btn-secondary btn-sm" href="/calendar">{btn}</a></div>"#
        );
    }

    let mut life_cards = String::new();
    let mut annual_by_month: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
    for d in arr {
        if str_at(d, "kind") == "life_event" {
            life_cards.push_str(&render_deadline_card(d, event_date));
        } else {
            let m = u64_at(d, "month");
            annual_by_month
                .entry(if m == 0 { 1 } else { m })
                .or_default()
                .push(d);
        }
    }

    let mut out = String::new();
    if !life_cards.is_empty() {
        let (h2, sub) = match lang {
            ReaderLang::Ja => (
                "ライフイベント基準の法定締切",
                "引越し・出産・転職・契約などから逆算する期限",
            ),
            ReaderLang::ZhHans => (
                "人生事件触发的法定时限",
                "因搬家、生育、换工作或签约触发的倒计时",
            ),
            ReaderLang::En => (
                "Life-event trigger deadlines",
                "Countdowns triggered by moving, childbirth, job change, or contracts",
            ),
        };
        out.push_str(&format!(
            r#"<section class="stack">
              <div class="section-header">
                <h2>{h2}</h2>
                <span class="meta">{sub}</span>
              </div>
              <div class="calendar-timeline">{life_cards}</div>
            </section>"#
        ));
    }

    if !annual_by_month.is_empty() {
        let mut months_html = String::new();
        for (m, items) in &annual_by_month {
            let mut m_cards = String::new();
            for item in items {
                m_cards.push_str(&render_deadline_card(item, event_date));
            }
            months_html.push_str(&format!(
                r#"<div class="calendar-month-group">
                  <h3 class="calendar-month-title">{}</h3>
                  <div class="calendar-timeline">{m_cards}</div>
                </div>"#,
                month_name(*m, lang),
            ));
        }
        let (h2, sub) = match lang {
            ReaderLang::Ja => (
                "毎年の法定カレンダー（1月〜12月）",
                "7日前リマインダー付きで .ics 一括登録が可能",
            ),
            ReaderLang::ZhHans => (
                "年度固定法定日历（1月–12月）",
                "导出的 .ics 文件均含提前 7 天提醒",
            ),
            ReaderLang::En => (
                "Annual statutory calendar (Jan\u{2013}Dec)",
                "Recurring deadlines included in .ics export with 7-day reminders",
            ),
        };
        out.push_str(&format!(
            r#"<section class="stack">
              <div class="section-header">
                <h2>{h2}</h2>
                <span class="meta">{sub}</span>
              </div>
              {months_html}
            </section>"#
        ));
    }
    out
}

pub fn render_calendar_page(
    payload: &Value,
    event_date: Option<&str>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let cat = str_at(payload, "category");
    let kind = str_at(payload, "kind");
    let q = str_at(payload, "query");
    let ed_val = event_date.unwrap_or("");
    let total = u64_at(payload, "total");
    let total_cat = u64_at(payload, "total_catalog");
    let ann_cnt = u64_at(payload, "annual_count");
    let life_cnt = u64_at(payload, "life_event_count");
    let all_kind_cnt = payload
        .get("all_kind_count")
        .and_then(Value::as_u64)
        .unwrap_or(ann_cnt + life_cnt);
    let effective_error = error.or_else(|| payload.get("error").and_then(Value::as_str));
    let err_html = render_error_banner(effective_error);

    let ics_href = if !cat.is_empty() && cat != "all" {
        format!("/calendar.ics?filter={}", url_enc(cat))
    } else {
        "/calendar.ics".to_string()
    };
    let ics_cta_label = if kind == "life_event" {
        ui.extras_calendar_dl_annual_note
    } else {
        ui.extras_calendar_dl_annual
    };

    let mut extra_params = String::new();
    if !q.is_empty() {
        extra_params.push_str(&format!("&amp;q={}", url_enc(q)));
    }
    if !ed_val.is_empty() {
        extra_params.push_str(&format!("&amp;event_date={}", url_enc(ed_val)));
    }
    let kind_param = if !kind.is_empty() && kind != "all" {
        format!("&amp;kind={}", url_enc(kind))
    } else {
        String::new()
    };
    let combined_qs = format!("{kind_param}{extra_params}");
    let all_qs = if combined_qs.is_empty() {
        String::new()
    } else {
        format!("?{}", combined_qs.trim_start_matches("&amp;"))
    };

    let mut chips = format!(
        r#"<a class="filter-chip{}" href="/calendar{all_qs}">{all_lbl} ({total_cat})</a>"#,
        if cat == "all" {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        all_lbl = esc(ui.filter_all),
    );
    let cal_ds = i18n::localized_deadlines_dataset(lang);
    if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
        for c in cats {
            let cid = str_at(c, "id");
            let active = if cat == cid {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let cat_lbl = cal_ds
                .and_then(|d| d.categories.get(cid))
                .map(|x| x.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(c, "label"));
            chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="/calendar?filter={}{kind_param}{extra_params}">{} ({})</a>"#,
                url_enc(cid),
                esc(cat_lbl),
                u64_at(c, "count"),
            ));
        }
    }

    let filter_param = if !cat.is_empty() && cat != "all" {
        format!("&amp;filter={}", url_enc(cat))
    } else {
        String::new()
    };
    let cat_hidden = if !cat.is_empty() && cat != "all" {
        format!(
            r#"<input type="hidden" name="filter" value="{}" />"#,
            esc(cat)
        )
    } else {
        String::new()
    };
    let kind_hidden = if !kind.is_empty() && kind != "all" {
        format!(
            r#"<input type="hidden" name="kind" value="{}" />"#,
            esc(kind)
        )
    } else {
        String::new()
    };

    let sections_html = render_calendar_sections(payload, event_date);
    let lead_text = match lang {
        ReaderLang::ZhHans => format!(
            "当前显示 {total} / {total_cat} 项税务、签证、保育园、租房与车辆法定时限。可将年度固定日期直接导出至 Apple、Google 或 Outlook 日历。"
        ),
        ReaderLang::Ja => format!(
            "税金・ビザ・保育園・住まい・車の法定手続き締切（全 {total_cat} 件中 {total} 件を表示中）。毎年の固定期限を Apple・Google・Outlook カレンダーへ直接登録できます。"
        ),
        ReaderLang::En => format!(
            "Showing {total} of {total_cat} tax, visa, daycare, housing, and vehicle deadlines. Export annual dates directly to Apple, Google, or Outlook Calendar."
        ),
    };

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="eyebrow">{eyebrow}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>
      {err_html}

      <div class="cluster no-print">
        <a class="btn btn-primary" href="{ics_href}">{ics_cta_label}</a>
        <div class="segmented" role="group" aria-label="{aria_cal_type}">
          <a class="{k_all}"{a_all} href="/calendar?kind=all{filter_param}{extra_params}">{lbl_all} ({all_kind_cnt})</a>
          <a class="{k_ann}"{a_ann} href="/calendar?kind=annual{filter_param}{extra_params}">{lbl_ann} ({ann_cnt})</a>
          <a class="{k_life}"{a_life} href="/calendar?kind=life_event{filter_param}{extra_params}">{lbl_life} ({life_cnt})</a>
        </div>
      </div>

      <form method="GET" action="/calendar" class="calendar-date-form panel no-print" autocomplete="off" data-form-type="other">
        {cat_hidden}
        {kind_hidden}
        <div class="field-row">
          <div class="field">
            <label for="cal-q">{cal_q_lbl}</label>
            <input id="cal-q" name="q" type="search" value="{q_val}" placeholder="{cal_q_ph}" />
          </div>
          <div class="field">
            <label for="cal-ed">{cal_ed_lbl}</label>
            <input id="cal-ed" name="event_date" type="date" value="{ed_esc}" />
          </div>
        </div>
        <div class="form-actions">
          <button type="submit" class="btn btn-secondary">{apply_btn}</button>
          <a class="back-link" href="/calendar">{reset_btn}</a>
        </div>
      </form>

      <nav class="filter-bar" aria-label="{aria_cal_filter}">{chips}</nav>
      {sections_html}
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        aria_cal_type = esc(ui.aria_deadline_type),
        aria_cal_filter = esc(ui.aria_cal_filter_cat),
        eyebrow = esc(ui.extras_calendar_eyebrow),
        page_title = esc(ui.extras_calendar_title),
        lead_text = esc(&lead_text),
        ics_href = esc(&ics_href),
        ics_cta_label = esc(ics_cta_label),
        k_all = if kind == "all" { "active" } else { "" },
        a_all = if kind == "all" { r#" aria-current="page""# } else { "" },
        k_ann = if kind == "annual" { "active" } else { "" },
        a_ann = if kind == "annual" { r#" aria-current="page""# } else { "" },
        k_life = if kind == "life_event" { "active" } else { "" },
        a_life = if kind == "life_event" { r#" aria-current="page""# } else { "" },
        lbl_all = esc(ui.extras_calendar_all),
        lbl_ann = esc(ui.extras_calendar_annual),
        lbl_life = esc(ui.extras_calendar_life_events),
        apply_btn = esc(ui.extras_calendar_apply_btn),
        reset_btn = esc(ui.reset_btn),
        cal_q_lbl = match lang {
            ReaderLang::Ja => "キーワードで締切を絞り込む",
            ReaderLang::ZhHans => "按关键词筛选截止日期",
            ReaderLang::En => "Filter deadlines by keyword",
        },
        cal_q_ph = match lang {
            ReaderLang::Ja => "例：確定申告、保育園、14日、車検",
            ReaderLang::ZhHans => "例如：確定申告、保育園、14天、車検",
            ReaderLang::En => "e.g. kakutei, hoikuen, 14 days, shaken",
        },
        cal_ed_lbl = match lang {
            ReaderLang::Ja => "基準日を入力（更新満了日・引越し日・出生日など）",
            ReaderLang::ZhHans => "输入触发或目标日期（如签证到期日、搬家日、出生日）",
            ReaderLang::En => "Enter trigger or target date (e.g. expiry date for renewals, departure date for moving out, birth date for baby)",
        },
        q_val = esc(q),
        ed_esc = esc(ed_val),
    );

    Ok(layout_with_desc(
        ui.extras_calendar_title,
        "tools",
        "",
        "",
        viewer,
        Some(&lead_text),
        &body,
    ))
}

// 6. Stateless "My Japan Checklist" (/checklist)

fn profile_has_age_bucket(profile: &Value, min_age: u64, max_age: u64) -> bool {
    profile
        .get("child_ages")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_u64)
                .any(|a| (min_age..=max_age).contains(&a))
        })
}

fn profile_has_interest(profile: &Value, token: &str) -> bool {
    profile
        .get("interests")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|s| s.eq_ignore_ascii_case(token))
        })
}

fn render_checklist_form(profile: &Value, has_profile: bool) -> String {
    let lang = i18n::current_reader_lang();
    let mut pref_owned = str_at(profile, "prefecture").to_string();
    let mut mun_owned = str_at(profile, "municipality").to_string();
    if !has_profile && pref_owned.is_empty() && mun_owned.is_empty() {
        if let Some(saved) = crate::areas::current_reader_city() {
            pref_owned = saved.prefecture.to_ascii_lowercase();
            mun_owned = saved.slug.clone();
        }
    }
    let pref = pref_owned.as_str();
    let mun = mun_owned.as_str();
    let rt = str_at(profile, "resident_type");
    let yrs = profile
        .get("years_in_japan")
        .and_then(Value::as_u64)
        .map_or_else(String::new, |y| y.to_string());
    let has_pre = profile_has_age_bucket(profile, 0, 5);
    let has_school = profile_has_age_bucket(profile, 6, 18);

    let pref_choices = match lang {
        ReaderLang::Ja => [
            ("", "全国・全エリア"),
            ("tokyo", "東京都"),
            ("kanagawa", "神奈川県"),
            ("saitama", "埼玉県"),
            ("chiba", "千葉県"),
            ("osaka", "大阪府"),
            ("kyoto", "京都府"),
            ("hyogo", "兵庫県"),
        ],
        ReaderLang::ZhHans => [
            ("", "全国 / 全部区域"),
            ("tokyo", "东京都"),
            ("kanagawa", "神奈川县"),
            ("saitama", "埼玉县"),
            ("chiba", "千叶县"),
            ("osaka", "大阪府"),
            ("kyoto", "京都府"),
            ("hyogo", "兵库县"),
        ],
        ReaderLang::En => [
            ("", "Any region"),
            ("tokyo", "Tokyo"),
            ("kanagawa", "Kanagawa"),
            ("saitama", "Saitama"),
            ("chiba", "Chiba"),
            ("osaka", "Osaka"),
            ("kyoto", "Kyoto"),
            ("hyogo", "Hyogo"),
        ],
    };
    let pref_known = matches!(
        pref,
        "tokyo" | "kanagawa" | "saitama" | "chiba" | "osaka" | "kyoto" | "hyogo"
    );
    let mut pref_pills = String::new();
    for (val, label) in pref_choices {
        let checked = if val.is_empty() { !pref_known } else { pref == val };
        pref_pills.push_str(&format!(
            r#"<label class="choice-pill"><input type="radio" name="pref" value="{val}"{chk} /><span>{label}</span></label>"#,
            val = esc(val),
            chk = checked_attr(checked),
            label = esc(label),
        ));
    }

    let all_areas = crate::areas::all_areas();
    let mun_known = all_areas.iter().any(|a| a.slug == mun);
    let any_mun_lbl = match lang {
        ReaderLang::Ja => "指定なし／一覧外",
        ReaderLang::ZhHans => "不限／未列出",
        ReaderLang::En => "Any / not listed",
    };
    let mut mun_pills = format!(
        r#"<label class="choice-pill mun-opt mun-opt-any"><input type="radio" name="mun" value=""{chk} /><span>{any_mun_lbl}</span></label>"#,
        chk = checked_attr(!mun_known),
    );
    for a in all_areas {
        let pref_slug = a.prefecture.to_ascii_lowercase();
        let pref_class = match pref_slug.as_str() {
            "tokyo" => "mun-opt-tokyo",
            "kanagawa" => "mun-opt-kanagawa",
            "saitama" => "mun-opt-saitama",
            "chiba" => "mun-opt-chiba",
            "osaka" => "mun-opt-osaka",
            "kyoto" => "mun-opt-kyoto",
            "hyogo" => "mun-opt-hyogo",
            _ => "mun-opt-any",
        };
        let tr = i18n::localized_area_content(&a.slug, lang);
        let a_name = pick_str(tr.map(|t| t.name.as_str()), &a.name);
        let a_pref = pick_str(
            tr.map(|t| t.prefecture.as_str()),
            crate::web_ui::localized_prefecture_label(&a.prefecture, lang),
        );
        mun_pills.push_str(&format!(
            r#"<label class="choice-pill mun-opt {pref_class}"><input type="radio" name="mun" value="{slug}"{chk} /><span>{name}</span><span class="mun-pref">&middot; {pref}</span></label>"#,
            pref_class = pref_class,
            slug = esc(&a.slug),
            chk = checked_attr(mun == a.slug),
            name = esc(a_name),
            pref = esc(a_pref),
        ));
    }

    let interest_choices = match lang {
        ReaderLang::Ja => [
            ("moving", "引越し・住民登録"),
            ("banking", "銀行口座・クレジットカード"),
            ("taxes", "税金・確定申告"),
            ("furusato", "ふるさと納税"),
            ("visa", "ビザ・永住権計画"),
            ("daycare", "保育園・子育て"),
            ("solar", "太陽光・住宅補助金"),
            ("housing", "賃貸・住まい"),
            ("mail", "郵便物・公的納付書"),
        ],
        ReaderLang::ZhHans => [
            ("moving", "搬家与住民登记"),
            ("banking", "银行开户与信用卡"),
            ("taxes", "税务与确定申告"),
            ("furusato", "故乡纳税"),
            ("visa", "签证与永住规划"),
            ("daycare", "保育园与育儿"),
            ("solar", "光伏与住宅补贴"),
            ("housing", "租房与住房"),
            ("mail", "日语信件与缴税单"),
        ],
        _ => [
            ("moving", "Moving / registration"),
            ("banking", "Banking & cards"),
            ("taxes", "Taxes & Kakutei Shinkoku"),
            ("furusato", "Furusato Nozei"),
            ("visa", "Visa / PR planning"),
            ("daycare", "Daycare & childcare"),
            ("solar", "Solar & home subsidies"),
            ("housing", "Renting & housing"),
            ("mail", "Japanese mail & bills"),
        ],
    };
    let mut interest_html = String::new();
    for (val, label) in interest_choices {
        interest_html.push_str(&format!(
            r#"<label class="option-card"><input type="checkbox" name="interests" value="{val}"{chk} /><span class="option-text">{label}</span></label>"#,
            val = esc(val),
            chk = checked_attr(profile_has_interest(profile, val)),
            label = esc(label),
        ));
    }

    let (
        lg_pref,
        lg_mun,
        hint_mun,
        lbl_rt,
        lbl_yrs,
        lg_hh,
        lg_int,
        btn_build,
        btn_clear,
    ) = match lang {
        ReaderLang::Ja => (
            "都道府県",
            "市区町村（任意）",
            "上で都道府県を選ぶと該当エリアの自治体のみ表示されます。",
            "在留資格・ビザ区分",
            "日本での居住年数",
            "世帯構成・ライフイベント",
            "優先して表示したいテーマ",
            "マイチェックリストを作成",
            "クリア",
        ),
        ReaderLang::ZhHans => (
            "都道府县",
            "市区町村（可选）",
            "先在上方选择都道府县，下方将仅显示该地区对应的市区役所。",
            "在留资格与签证类别",
            "在日居住年数",
            "家庭成员与人生阶段",
            "优先展示的主题",
            "生成我的清单",
            "清空重置",
        ),
        _ => (
            "Prefecture",
            "Ward / city (optional)",
            "Choose a prefecture above to show only cities in that area.",
            "Visa / residency group",
            "Years lived in Japan",
            "Household &amp; life events",
            "Topics you want prioritized",
            "Build my checklist",
            "Clear",
        ),
    };
    let (opt_sel, opt_w, opt_hsp, opt_sp, opt_pr, opt_lt, opt_st) = match lang {
        ReaderLang::Ja => (
            "在留資格を選択",
            "就労ビザ（技術・人文知識・国際業務 等）",
            "高度専門職（HSP）",
            "日本人の配偶者等／永住者の配偶者等",
            "永住者（PR）",
            "定住者",
            "留学ビザ",
        ),
        ReaderLang::ZhHans => (
            "请选择在留资格",
            "工作签证（技术・人文知识・国际业务等）",
            "高度专门职签证（HSP）",
            "日本人配偶 / 永住者配偶",
            "永住者（PR）",
            "定住者",
            "留学签证",
        ),
        _ => (
            "Select visa status",
            "Work visa (Engineer / Specialist / etc.)",
            "Highly Skilled Professional (HSP)",
            "Spouse of Japanese National / PR",
            "Permanent Resident (PR)",
            "Long-Term Resident",
            "Student visa",
        ),
    };
    let (hh1, hh2, hh3, hh4, hh5, hh6, hh7, hh8) = match lang {
        ReaderLang::Ja => (
            "出産予定・妊娠中",
            "未就学児（0〜5歳）",
            "小学生・中学生（6〜15歳）",
            "持ち家／住宅購入を検討中",
            "太陽光・蓄電池・省エネリフォーム予定",
            "フリーランス・個人事業主・起業",
            "外国免許切替／自動車所有",
            "帰国・海外転出を予定",
        ),
        ReaderLang::ZhHans => (
            "怀孕 / 备孕迎接新生儿",
            "学龄前儿童（0～5 岁）",
            "中小学阶段子女（6～15 岁）",
            "自住房业主 / 计划购房",
            "计划安装光伏 / 蓄电池或节能装修",
            "自由职业 / 个体户 / 创业",
            "外国驾照换领 / 购车养车",
            "计划离日回国 / 迁出海外",
        ),
        _ => (
            "Expecting a baby",
            "Preschool child (ages 0&ndash;5)",
            "School-age child (ages 6&ndash;15)",
            "Homeowner / buying",
            "Planning solar / battery / eco-renovation",
            "Freelancer / sole proprietor / startup",
            "Converting license / owning a car",
            "Planning to leave Japan",
        ),
    };

    format!(
        r#"<form method="GET" action="/checklist" class="flow-form checklist-form" autocomplete="off" data-form-type="other">
        <fieldset class="question">
          <legend class="question-legend">{lg_pref}</legend>
          <div class="choice-pill-group">{pref_pills}</div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{lg_mun}</legend>
          <p class="question-hint">{hint_mun}</p>
          <div class="choice-pill-group">{mun_pills}</div>
        </fieldset>

        <div class="field-row">
          <div class="field">
            <label for="cl-rt">{lbl_rt}</label>
            <select id="cl-rt" name="rt">
              <option value="">{opt_sel}</option>
              <option value="work_visa"{r_work}>{opt_w}</option>
              <option value="hsp_visa"{r_hsp}>{opt_hsp}</option>
              <option value="spouse_visa"{r_sp}>{opt_sp}</option>
              <option value="permanent_resident"{r_pr}>{opt_pr}</option>
              <option value="long_term_resident"{r_lt}>{opt_lt}</option>
              <option value="student_visa"{r_st}>{opt_st}</option>
            </select>
          </div>
          <div class="field">
            <label for="cl-yrs">{lbl_yrs}</label>
            <input id="cl-yrs" name="yrs" type="number" min="0" max="80" step="1" value="{yrs}" placeholder="e.g. 1, 4, 6" />
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{lg_hh}</legend>
          <div class="option-list option-list-2">
            <label class="option-card"><input type="checkbox" name="expecting_child" value="true"{chk_exp} /><span class="option-text">{hh1}</span></label>
            <label class="option-card"><input type="checkbox" name="child_ages" value="2"{chk_pre} /><span class="option-text">{hh2}</span></label>
            <label class="option-card"><input type="checkbox" name="child_ages" value="8"{chk_sch} /><span class="option-text">{hh3}</span></label>
            <label class="option-card"><input type="checkbox" name="homeowner" value="true"{chk_home} /><span class="option-text">{hh4}</span></label>
            <label class="option-card"><input type="checkbox" name="planning_solar_or_renovation" value="true"{chk_sol} /><span class="option-text">{hh5}</span></label>
            <label class="option-card"><input type="checkbox" name="freelance_or_business" value="true"{chk_free} /><span class="option-text">{hh6}</span></label>
            <label class="option-card"><input type="checkbox" name="owns_car_or_converting_license" value="true"{chk_car} /><span class="option-text">{hh7}</span></label>
            <label class="option-card"><input type="checkbox" name="planning_to_leave_japan" value="true"{chk_lv} /><span class="option-text">{hh8}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{lg_int}</legend>
          <div class="option-list option-list-2">{interest_html}</div>
        </fieldset>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{btn_build}</button>
          <a class="back-link" href="/checklist">{btn_clear}</a>
        </div>
      </form>"#,
        r_work = selected_attr(rt == "work_visa"),
        r_hsp = selected_attr(rt == "hsp_visa"),
        r_sp = selected_attr(rt == "spouse_visa"),
        r_pr = selected_attr(rt == "permanent_resident"),
        r_lt = selected_attr(rt == "long_term_resident"),
        r_st = selected_attr(rt == "student_visa"),
        yrs = esc(&yrs),
        chk_exp = checked_attr(form_bool(Some(profile), "expecting_child", false)),
        chk_pre = checked_attr(has_pre),
        chk_sch = checked_attr(has_school),
        chk_home = checked_attr(form_bool(Some(profile), "homeowner", false)),
        chk_sol = checked_attr(form_bool(
            Some(profile),
            "planning_solar_or_renovation",
            false
        )),
        chk_free = checked_attr(form_bool(Some(profile), "freelance_or_business", false)),
        chk_car = checked_attr(form_bool(
            Some(profile),
            "owns_car_or_converting_license",
            false
        )),
        chk_lv = checked_attr(form_bool(Some(profile), "planning_to_leave_japan", false)),
    )
}

fn render_checklist_guides_and_deadlines(payload: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let cal_ds = i18n::localized_deadlines_dataset(lang);
    let mut urgent_html = String::new();
    if let Some(deadlines) = payload.get("urgent_deadlines").and_then(Value::as_array) {
        for d in deadlines {
            let did = str_at(d, "id");
            let d_tr = cal_ds.and_then(|ds| ds.deadlines.get(did));
            let cat_id = str_at(d, "category");
            let cat_lbl = cal_ds
                .and_then(|ds| ds.categories.get(cat_id))
                .map(|c| c.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(cat_id);
            let date_lbl = pick_str(d_tr.map(|t| t.date_label.as_str()), str_at(d, "date_label"));
            let title = pick_str(d_tr.map(|t| t.title.as_str()), str_at(d, "title"));
            let summary = pick_str(d_tr.map(|t| t.summary.as_str()), str_at(d, "summary"));
            let watch_out = pick_str(d_tr.map(|t| t.watch_out.as_str()), str_at(d, "watch_out"));
            let (set_date_lbl, watch_lbl, cal_lbl) = match lang {
                ReaderLang::Ja => ("基準日設定＆.ics", "注意点：", "カレンダー"),
                ReaderLang::ZhHans => ("设置日期与 .ics", "注意事项：", "日历"),
                ReaderLang::En => ("Set date &amp; .ics", "Watch out:", "Calendar"),
            };
            let ics_action = if str_at(d, "kind") == "life_event" {
                format!(
                    r#"<a class="btn btn-secondary btn-sm ics-btn no-print" href="{}">{set_date_lbl}</a>"#,
                    esc(str_at(d, "calendar_url")),
                )
            } else {
                format!(
                    r#"<a class="btn btn-secondary btn-sm ics-btn no-print" href="{}">+ .ics</a>"#,
                    esc(str_at(d, "ics_url")),
                )
            };
            urgent_html.push_str(&format!(
                r#"<div class="checklist-card">
                  <div class="deadline-head">
                    <div class="cluster"><span class="pill pill-amber">{}</span><span class="pill">{}</span></div>
                    {ics_action}
                  </div>
                  <label class="bring-item"><input type="checkbox" /><span><strong>{}</strong>: {}</span></label>
                  <p class="meta"><strong>{watch_lbl}</strong> {} <a href="{}">{cal_lbl} &rarr;</a></p>
                </div>"#,
                esc(date_lbl),
                esc(cat_lbl),
                esc(title),
                esc(summary),
                esc(watch_out),
                esc(str_at(d, "calendar_url")),
            ));
        }
    }

    let mut guide_items = String::new();
    if let Some(guides) = payload.get("matched_guides").and_then(Value::as_array) {
        for g in guides {
            let mut reasons_str = String::new();
            if let Some(rs) = g.get("reasons").and_then(Value::as_array) {
                let parts: Vec<&str> = rs.iter().filter_map(Value::as_str).collect();
                reasons_str = parts.join(" · ");
            }
            let mut hint_pills = String::new();
            if let Some(items) = g.get("local_search_items").and_then(Value::as_array) {
                for item in items {
                    let q = str_at(item, "query");
                    let url = str_at(item, "search_url");
                    let sub = str_at(item, "subtitle");
                    if !q.is_empty() && !url.is_empty() {
                        hint_pills.push_str(&crate::web_ui::render_clickable_search_chip(
                            q,
                            url,
                            (!sub.is_empty()).then_some(sub),
                        ));
                    }
                }
            } else if let Some(hints) = g.get("local_search_hints").and_then(Value::as_array) {
                for h in hints {
                    if let Some(hs) = h.as_str() {
                        let url = crate::web_ui::google_search_url_for_query(hs);
                        hint_pills.push_str(&crate::web_ui::render_clickable_search_chip(
                            hs, &url, None,
                        ));
                    }
                }
            }
            let lang = i18n::current_reader_lang();
            let cat_slug = str_at(g, "category");
            let (dom_en, _) = domain_meta(cat_slug);
            let dom = i18n::localized_domain_label(cat_slug, lang, dom_en);
            let g_slug = str_at(g, "slug");
            let (g_title, g_summary) = if lang != ReaderLang::En && !g_slug.is_empty() {
                i18n::localized_guide_title_summary(g_slug, lang)
                    .unwrap_or((str_at(g, "title"), str_at(g, "summary")))
            } else {
                (str_at(g, "title"), str_at(g, "summary"))
            };
            guide_items.push_str(&format!(
                r#"<div class="checklist-card">
                  <div class="checklist-item-row">
                    <label class="checklist-check"><input type="checkbox" aria-label="{aria_mark}: {title}" /></label>
                    <div class="checklist-item-body">
                      <strong><a href="{url}">{title}</a></strong> <span class="pill">{dom}</span>
                      <div class="meta">{summary}</div>
                    </div>
                  </div>
                  <div class="checklist-reasons meta">Why matched: {reasons}</div>
                  <div class="search-hints search-chip-list">{hint_pills}</div>
                </div>"#,
                aria_mark = esc(i18n::ui(lang).aria_mark_complete_prefix),
                url = esc(str_at(g, "url")),
                title = esc(g_title),
                dom = esc(dom),
                summary = esc(g_summary),
                reasons = esc(&reasons_str),
            ));
        }
    }

    let mut out = String::new();
    let (h_urgent, h_guides) = match lang {
        ReaderLang::Ja => (
            "優先度の高い窓口手続き・法定締切",
            "世帯条件に合うガイド＆自治体検索キーワード",
        ),
        ReaderLang::ZhHans => (
            "优先办理窗口与法定时限",
            "定制生活指南与役所日语搜索词",
        ),
        ReaderLang::En => (
            "Urgent windows &amp; statutory deadlines",
            "Tailored guides &amp; city-hall search terms",
        ),
    };
    if !urgent_html.is_empty() {
        out.push_str(&format!(
            r#"<section class="stack">
              <h2>{h_urgent}</h2>
              <div class="checklist-grid">{urgent_html}</div>
            </section>"#
        ));
    }
    if !guide_items.is_empty() {
        out.push_str(&format!(
            r#"<section class="stack">
              <h2>{h_guides}</h2>
              <div class="checklist-grid">{guide_items}</div>
            </section>"#
        ));
    }
    out
}

fn render_checklist_results(payload: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut alerts_html = String::new();
    if let Some(alerts) = payload.get("alerts").and_then(Value::as_array) {
        let alert_lbl = match lang {
            ReaderLang::Ja => "重要な注意点：",
            ReaderLang::ZhHans => "优先提醒：",
            ReaderLang::En => "Priority alert:",
        };
        for a in alerts {
            if let Some(txt) = a.as_str() {
                alerts_html.push_str(&format!(
                    r#"<div class="notice notice-amber"><div><strong>{alert_lbl}</strong> {}</div></div>"#,
                    esc(txt),
                ));
            }
        }
    }

    let hub_html = payload
        .get("local_area_hub")
        .filter(|v| !v.is_null())
        .map_or_else(String::new, |hub| {
            let slug = str_at(hub, "slug");
            let tr = i18n::localized_area_content(slug, lang);
            let ch = &hub["city_hall"];
            let en = &hub["english_support"];
            let pref = pick_str(
                tr.map(|t| t.prefecture.as_str()),
                crate::web_ui::localized_prefecture_label(str_at(hub, "prefecture"), lang),
            );
            let ch_name = pick_str(tr.map(|t| t.city_hall_name.as_str()), str_at(ch, "name"));
            let ch_addr = pick_str(tr.map(|t| t.city_hall_address.as_str()), str_at(ch, "address"));
            let ch_hours = pick_str(tr.map(|t| t.city_hall_hours.as_str()), str_at(ch, "hours"));
            let en_name = pick_str(tr.map(|t| t.english_support_name.as_str()), str_at(en, "name"));
            let en_det = pick_str(tr.map(|t| t.english_support_details.as_str()), str_at(en, "details"));
            let office_lbl = match lang {
                ReaderLang::Ja => "お住まいの市区町村役所",
                ReaderLang::ZhHans => "您所在市区役所",
                ReaderLang::En => "Your local office",
            };
            format!(
                r#"<div class="desk-grid">
                  <div class="desk-card">
                    <span class="desk-title">{office_lbl} &middot; {}</span>
                    <p class="desk-row"><strong>{}</strong>{}</p>
                    <p class="desk-row">{}</p>
                    <p class="desk-row">{}</p>
                    <div class="cluster no-print">
                      {}
                      <a class="btn btn-secondary btn-sm" href="{}">{hub_lbl} &rarr;</a>
                      <a class="btn btn-ghost btn-sm" href="{}">{cmp_lbl} &rarr;</a>
                    </div>
                  </div>
                  <div class="desk-card">
                    <span class="desk-title">{en_lbl}</span>
                    <p class="desk-row"><strong>{}</strong></p>
                    <p class="desk-row">{}</p>
                    {}
                  </div>
                </div>"#,
                esc(pref),
                esc(ch_name),
                if lang == ReaderLang::En {
                    format!(r#" (<span lang="ja">{}</span>)"#, esc(str_at(hub, "japanese_name")))
                } else {
                    String::new()
                },
                esc(ch_addr),
                esc(ch_hours),
                render_phone_cell(str_at(ch, "phone")),
                esc(str_at(hub, "url")),
                esc(str_at(hub, "compare_url")),
                esc(en_name),
                esc(en_det),
                render_phone_cell(str_at(en, "phone")),
                hub_lbl = esc(ui.city_desk_area_hub),
                cmp_lbl = esc(ui.footer_link_compare),
                en_lbl = esc(ui.areas_english_support),
            )
        });

    let mut pkt_cards = String::new();
    if let Some(pkts) = payload.get("recommended_packets").and_then(Value::as_array) {
        for p in pkts {
            let p_slug = str_at(p, "slug");
            let p_tr = i18n::localized_packet_content(p_slug, lang);
            let title = pick_str(
                p_tr.map(|t| t.title.as_str())
                    .or_else(|| i18n::localized_packet_title(p_slug, lang)),
                str_at(p, "title"),
            );
            let where_to_go = pick_str(p_tr.map(|t| t.where_to_go.as_str()), str_at(p, "where_to_go"));
            let deadline = pick_str(p_tr.map(|t| t.deadline.as_str()), str_at(p, "deadline"));
            let jp_title = if lang == ReaderLang::En {
                str_at(p, "japanese_title")
            } else {
                ""
            };
            pkt_cards.push_str(&crate::web_ui_visuals::render_packet_card(
                str_at(p, "url"),
                p_slug,
                title,
                jp_title,
                where_to_go,
                deadline,
            ));
        }
    }
    let pkts_h2 = match lang {
        ReaderLang::Ja => "役所窓口へ持参するチェックシート",
        ReaderLang::ZhHans => "带去市区役所的窗口办事清单",
        ReaderLang::En => "Counter packets to bring to City Hall",
    };
    let pkts_html = if pkt_cards.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="stack"><h2>{pkts_h2}</h2><div class="packet-grid">{pkt_cards}</div></section>"#
        )
    };

    let mut tool_cards = String::new();
    if let Some(tools) = payload.get("recommended_tools").and_then(Value::as_array) {
        for t in tools {
            let path = str_at(t, "path");
            let slug = path
                .strip_prefix("/tools/")
                .unwrap_or_else(|| path.trim_start_matches('/'));
            let (title, desc) = if lang != ReaderLang::En && !slug.is_empty() {
                i18n::localized_tool_title_summary(slug, lang)
                    .unwrap_or((str_at(t, "title"), str_at(t, "reason")))
            } else {
                (str_at(t, "title"), str_at(t, "reason"))
            };
            tool_cards.push_str(&crate::web_ui_visuals::render_tool_card(
                path, slug, title, desc,
            ));
        }
    }
    let tools_h2 = match lang {
        ReaderLang::Ja => "おすすめの計算・確認ツール",
        ReaderLang::ZhHans => "推荐计算器与查询工具",
        ReaderLang::En => "Recommended calculators &amp; checkers",
    };
    let tools_html = if tool_cards.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="stack"><h2>{tools_h2}</h2><div class="tool-grid">{tool_cards}</div></section>"#
        )
    };

    let stateless_note = match lang {
        ReaderLang::Ja => "このURLをブックマークするか、ブラウザの印刷／PDF保存機能で保管できます。",
        ReaderLang::ZhHans => "可收藏此链接，或使用浏览器“打印 / 另存为 PDF”保存清单。",
        ReaderLang::En => "Bookmark this URL to keep your checklist, or use Print / Save as PDF.",
    };
    format!(
        r#"<div class="notice notice-sage no-print"><div>{stateless_note}</div></div>
        {alerts_html}
        {hub_html}
        {}
        {pkts_html}
        {tools_html}"#,
        render_checklist_guides_and_deadlines(payload),
    )
}

pub fn render_checklist_page(
    payload: &Value,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let has_profile = payload
        .get("has_profile")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let profile = &payload["profile"];
    let err_html = render_error_banner(error);
    let form_html = render_checklist_form(profile, has_profile);

    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let chips = match lang {
        ReaderLang::Ja => render_chips(&[
            (
                "世田谷区へ引越し直後",
                "/checklist?pref=tokyo&mun=setagaya-ku&yrs=0&interests=moving,banking,mail",
            ),
            (
                "港区で出産予定",
                "/checklist?pref=tokyo&mun=minato-ku&expecting_child=true&interests=daycare",
            ),
            (
                "持ち家＋太陽光補助金",
                "/checklist?pref=tokyo&homeowner=true&planning_solar_or_renovation=true",
            ),
            (
                "滞在6年目以降・永住権＆税金",
                "/checklist?rt=work_visa&yrs=6&interests=taxes,visa",
            ),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            (
                "刚搬到世田谷区",
                "/checklist?pref=tokyo&mun=setagaya-ku&yrs=0&interests=moving,banking,mail",
            ),
            (
                "在港区迎接新生儿",
                "/checklist?pref=tokyo&mun=minato-ku&expecting_child=true&interests=daycare",
            ),
            (
                "自住房 + 光伏补贴",
                "/checklist?pref=tokyo&homeowner=true&planning_solar_or_renovation=true",
            ),
            (
                "来日第 6 年+・永住与税务",
                "/checklist?rt=work_visa&yrs=6&interests=taxes,visa",
            ),
        ]),
        _ => render_chips(&[
            (
                "Just moved to Setagaya",
                "/checklist?pref=tokyo&mun=setagaya-ku&yrs=0&interests=moving,banking,mail",
            ),
            (
                "Expecting baby in Minato",
                "/checklist?pref=tokyo&mun=minato-ku&expecting_child=true&interests=daycare",
            ),
            (
                "Homeowner + solar subsidies",
                "/checklist?pref=tokyo&homeowner=true&planning_solar_or_renovation=true",
            ),
            (
                "Year 6+ PR & taxes",
                "/checklist?rt=work_visa&yrs=6&interests=taxes,visa",
            ),
        ]),
    };
    let main_html = if has_profile {
        format!(
            r##"<div class="checklist-profile-bar no-print">
              <a class="btn btn-secondary btn-sm" href="#profile-form">{edit_lbl}</a>
              <a class="filter-reset-link" href="/checklist">{start_over_lbl}</a>
            </div>
            {results}
            <details class="disclosure no-print" id="profile-form">
              <summary>{edit_lbl}</summary>
              <div>{form_html}</div>
            </details>"##,
            edit_lbl = esc(ui.extras_checklist_edit_profile),
            start_over_lbl = esc(ui.extras_checklist_start_over),
            results = render_checklist_results(payload),
        )
    } else {
        format!(r#"{chips}{form_html}"#)
    };

    let lead_text = match lang {
        ReaderLang::ZhHans => {
            "按您的居住市区与家庭情况匹配日本官方指南、法定时限、役所窗口清单与计算器。"
        }
        ReaderLang::Ja => {
            "お住まいの市区町村と世帯状況に合わせて、公式ガイド・優先締切・役所窓口シート・計算ツールを抽出します。"
        }
        ReaderLang::En => {
            "Match official guides, statutory deadlines, City Hall counter packets, and calculators to your household."
        }
    };

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="eyebrow">{eyebrow}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>
      {err_html}
      {main_html}
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        eyebrow = esc(ui.extras_checklist_eyebrow),
        page_title = esc(ui.extras_checklist_title),
        lead_text = esc(lead_text),
    );

    Ok(layout_with_desc(
        ui.extras_checklist_title,
        "tools",
        "",
        "",
        viewer,
        Some(lead_text),
        &body,
    ))
}

// 7. Side-by-Side Ward Comparison (/areas/compare)

fn render_compare_picker(options: &[Value], active: &[String]) -> String {
    let lang = i18n::current_reader_lang();
    let none_lbl = match lang {
        ReaderLang::Ja => "なし（2自治体を比較）",
        ReaderLang::ZhHans => "无（对比 2 个市区）",
        ReaderLang::En => "None (2 wards)",
    };
    let slot = |idx: usize, default_none: bool| -> String {
        let cur = active.get(idx).map(String::as_str).unwrap_or("");
        let mut opts = if default_none {
            format!(
                r#"<option value=""{}>{none_lbl}</option>"#,
                selected_attr(cur.is_empty())
            )
        } else {
            String::new()
        };
        for o in options {
            let slug = str_at(o, "slug");
            let tr = i18n::localized_area_content(slug, lang);
            let name = tr
                .map(|t| t.name.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(o, "name"));
            let pref = tr
                .map(|t| t.prefecture.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| crate::web_ui::localized_prefecture_label(str_at(o, "prefecture"), lang));
            opts.push_str(&format!(
                r#"<option value="{}"{}>{}: {}</option>"#,
                esc(slug),
                selected_attr(cur == slug),
                esc(name),
                esc(pref),
            ));
        }
        opts
    };

    let opt_a = slot(0, false);
    let opt_b = slot(1, false);
    let opt_c = slot(2, true);
    let (lbl_a, lbl_b, lbl_c, btn_cmp, btn_all) = match lang {
        ReaderLang::Ja => (
            "市区町村 A",
            "市区町村 B",
            "3つ目の自治体（任意）",
            "比較する",
            "登録自治体をすべて比較",
        ),
        ReaderLang::ZhHans => (
            "市区 A",
            "市区 B",
            "第三个市区（选填）",
            "开始对比",
            "对比全部已收录市区",
        ),
        ReaderLang::En => (
            "Ward / city A",
            "Ward / city B",
            "Third ward (optional)",
            "Compare areas",
            "View all hubs",
        ),
    };

    format!(
        r#"<form method="GET" action="/areas/compare" class="compare-picker panel no-print">
        <div class="field-row">
          <div class="field">
            <label for="cmp-a">{lbl_a}</label>
            <select id="cmp-a" name="a">{opt_a}</select>
          </div>
          <div class="field">
            <label for="cmp-b">{lbl_b}</label>
            <select id="cmp-b" name="b">{opt_b}</select>
          </div>
          <div class="field">
            <label for="cmp-c">{lbl_c}</label>
            <select id="cmp-c" name="c">{opt_c}</select>
          </div>
        </div>
        <div class="form-actions">
          <button type="submit" class="btn btn-primary">{btn_cmp}</button>
          <a class="btn btn-secondary btn-sm" href="/areas/compare?slugs=all">{btn_all}</a>
        </div>
      </form>"#
    )
}

fn collect_compare_topics(areas: &[Value]) -> Vec<String> {
    let mut topics = Vec::new();
    for area in areas {
        if let Some(hs) = area.get("highlights").and_then(Value::as_array) {
            for h in hs {
                let topic = str_at(h, "topic");
                if !topic.is_empty() && !topics.iter().any(|t| t == topic) {
                    topics.push(topic.to_string());
                }
            }
        }
    }
    topics
}

fn find_highlight_localized<'a>(
    area: &'a Value,
    topic: &str,
    area_tr: Option<&'a i18n::AreaContentTranslation>,
) -> Option<(&'a str, &'a str)> {
    let hs = area.get("highlights").and_then(Value::as_array)?;
    for (idx, h) in hs.iter().enumerate() {
        if str_at(h, "topic") == topic {
            let sum = area_tr
                .and_then(|t| t.highlights.get(idx))
                .map(|x| x.summary.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(h, "summary"));
            return Some((sum, str_at(h, "guide_slug")));
        }
    }
    None
}

fn localized_topic_heading<'a>(
    areas: &[Value],
    topic: &'a str,
    lang: ReaderLang,
) -> &'a str {
    if lang == ReaderLang::En {
        return topic;
    }
    for a in areas {
        let slug = str_at(a, "slug");
        let Some(tr) = i18n::localized_area_content(slug, lang) else {
            continue;
        };
        if let Some(hs) = a.get("highlights").and_then(Value::as_array) {
            for (idx, h) in hs.iter().enumerate() {
                if str_at(h, "topic") == topic {
                    if let Some(lbl) = tr
                        .highlights
                        .get(idx)
                        .map(|x| x.topic.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        return lbl;
                    }
                }
            }
        }
    }
    topic
}

fn render_compare_tag_slice(items: &[String], warn: bool) -> String {
    if items.is_empty() {
        return String::new();
    }
    let cls = if warn {
        "compare-tag compare-tag-warn"
    } else {
        "compare-tag"
    };
    let mut out = String::from(r#"<div class="compare-tags">"#);
    for s in items {
        out.push_str(&format!(r#"<span class="{cls}">{}</span>"#, esc(s)));
    }
    out.push_str("</div>");
    out
}

fn render_compare_tag_list(arr: Option<&Vec<Value>>, warn: bool) -> String {
    let Some(items) = arr else {
        return String::new();
    };
    let strs: Vec<String> = items
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    render_compare_tag_slice(&strs, warn)
}

fn render_compare_guide_link(area: &Value, topic: &str, slug: &str, lang: ReaderLang) -> String {
    let lbl = match lang {
        ReaderLang::Ja => "詳しいガイド",
        ReaderLang::ZhHans => "查看完整指南",
        ReaderLang::En => "Full guide",
    };
    match find_highlight_localized(area, topic, None) {
        Some((_, gslug)) => format!(
            r#"<a class="meta-link" href="/guides/{}?city={}">{lbl} &rarr;</a>"#,
            url_enc(gslug),
            url_enc(slug),
        ),
        None => String::new(),
    }
}

fn pick_str<'a>(localized: Option<&'a str>, fallback: &'a str) -> &'a str {
    localized.filter(|s| !s.trim().is_empty()).unwrap_or(fallback)
}

fn render_compare_mobile(areas: &[Value], topics: &[String]) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut cards = String::new();

    let mut structure = String::new();
    let mut hall = String::new();
    let mut english = String::new();
    let mut kenpo = String::new();
    let mut daycare = String::new();
    let mut solar = String::new();
    let mut trash = String::new();
    let mut hazards = String::new();

    let (lbl_hub, lbl_chk, lbl_th, lbl_wk_yes, lbl_wk_no, lbl_full_guide, lbl_see_area) =
        match lang {
            ReaderLang::Ja => (
                "エリア詳細",
                "チェックリスト作成",
                "手取り給与シミュレーター",
                "休日・夜間窓口あり",
                "平日のみ",
                "詳しいガイド",
                "エリア詳細ページを参照",
            ),
            ReaderLang::ZhHans => (
                "区域主页",
                "生成清单",
                "税后薪资计算器",
                "含周末/夜间窗口",
                "仅限工作日",
                "查看完整指南",
                "见区域详情页",
            ),
            ReaderLang::En => (
                "Full ward hub",
                "Build checklist",
                "Take-home calculator",
                "Weekend / evening counter",
                "Weekdays only",
                "Full guide",
                "See area detail page",
            ),
        };

    for a in areas {
        let slug = str_at(a, "slug");
        let tr = i18n::localized_area_content(slug, lang);
        let name = pick_str(tr.map(|t| t.name.as_str()), str_at(a, "name"));
        let pref_en = str_at(a, "prefecture");
        let pref = pick_str(
            tr.map(|t| t.prefecture.as_str()),
            crate::web_ui::localized_prefecture_label(pref_en, lang),
        );
        let cf = &a["compare_facts"];
        let cf_tr = tr.map(|t| &t.compare_facts);
        let ch = &a["city_hall"];
        let en = &a["english_support"];
        let wk = a
            .get("weekend_or_evening_counter")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let wk_pill = if wk {
            format!(r#"<span class="pill pill-sage">{lbl_wk_yes}</span>"#)
        } else {
            format!(r#"<span class="pill">{lbl_wk_no}</span>"#)
        };
        let pref_l = pref_en.to_ascii_lowercase();
        let kenpo_tot = str_at(a, "fy2026_kenpo_total_pct");
        let kenpo_tot_disp = match lang {
            ReaderLang::Ja => kenpo_tot.replace(" total", "（労使合計）"),
            ReaderLang::ZhHans => kenpo_tot.replace(" total", "（劳资合计）"),
            ReaderLang::En => kenpo_tot.to_string(),
        };

        structure.push_str(&format!(
            r#"<div class="compare-cell">
              <div class="area-card-top"><strong><a href="/areas/{slug}">{name}</a></strong><span class="pill">{pref}</span></div>
              <div class="compare-metric">{struc}</div>
              <div class="compare-sub">{office}</div>
              {moving_link}
              <a class="meta-link" href="/areas/{slug}">{lbl_hub} &rarr;</a>
              <a class="meta-link" href="/checklist?pref={pref_l}&amp;mun={slug}">{lbl_chk} &rarr;</a>
            </div>"#,
            slug = url_enc(slug),
            name = esc(name),
            pref = esc(pref),
            struc = esc(pick_str(cf_tr.map(|c| c.structure.as_str()), str_at(cf, "structure"))),
            office = esc(pick_str(cf_tr.map(|c| c.registration_office.as_str()), str_at(cf, "registration_office"))),
            moving_link = render_compare_guide_link(a, "Moving & Ward Office", slug, lang),
            pref_l = url_enc(&pref_l),
        ));
        hall.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              <div class="compare-metric">{wd}</div>
              {wk_pill}
              <div class="compare-sub">{extra}</div>
              <div>{phone}</div>
            </div>"#,
            name = esc(name),
            wd = esc(pick_str(cf_tr.map(|c| c.weekday_hours.as_str()), str_at(cf, "weekday_hours"))),
            extra = esc(pick_str(cf_tr.map(|c| c.extra_hours.as_str()), str_at(cf, "extra_hours"))),
            phone = render_phone_cell(str_at(ch, "phone")),
        ));
        english.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              <div class="compare-metric">{tier}</div>
              <div class="compare-sub">{sched}</div>
              <div>{phone}</div>
            </div>"#,
            name = esc(name),
            tier = esc(pick_str(cf_tr.map(|c| c.english_tier.as_str()), str_at(cf, "english_tier"))),
            sched = esc(pick_str(cf_tr.map(|c| c.english_schedule.as_str()), str_at(cf, "english_schedule"))),
            phone = render_phone_cell(str_at(en, "phone")),
        ));
        kenpo.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              <div class="compare-metric">{emp}</div>
              <div class="compare-sub">{pref} · {tot}</div>
              <a class="meta-link" href="/tools/take-home?prefecture={pref_l}">{lbl_th} &rarr;</a>
            </div>"#,
            name = esc(name),
            emp = esc(str_at(a, "fy2026_kenpo_employee_pct")),
            pref = esc(pref),
            tot = esc(&kenpo_tot_disp),
            pref_l = url_enc(&pref_l),
        ));
        let daycare_tags_html = cf_tr
            .filter(|c| !c.daycare_tags.is_empty())
            .map(|c| render_compare_tag_slice(&c.daycare_tags, false))
            .unwrap_or_else(|| {
                render_compare_tag_list(cf.get("daycare_tags").and_then(Value::as_array), false)
            });
        daycare.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              {daycare_tags_html}
              <div class="compare-sub">{note}</div>
              {guide_link}
            </div>"#,
            name = esc(name),
            note = esc(pick_str(cf_tr.map(|c| c.daycare_note.as_str()), str_at(cf, "daycare_note"))),
            guide_link = render_compare_guide_link(a, "Daycare & Babysitters", slug, lang),
        ));
        solar.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              <div class="compare-metric">{stack}</div>
              <div class="compare-sub">{items}</div>
              {guide_link}
            </div>"#,
            name = esc(name),
            stack = esc(pick_str(cf_tr.map(|c| c.solar_stacking.as_str()), str_at(cf, "solar_stacking"))),
            items = esc(pick_str(cf_tr.map(|c| c.solar_items.as_str()), str_at(cf, "solar_items"))),
            guide_link = render_compare_guide_link(a, "Solar & Eco Subsidies", slug, lang),
        ));
        trash.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              <div class="compare-metric">{bags}</div>
              <div class="compare-sub">{note}</div>
              {guide_link}
            </div>"#,
            name = esc(name),
            bags = esc(pick_str(cf_tr.map(|c| c.trash_bags.as_str()), str_at(cf, "trash_bags"))),
            note = esc(pick_str(cf_tr.map(|c| c.trash_note.as_str()), str_at(cf, "trash_note"))),
            guide_link = render_compare_guide_link(a, "Garbage & Oversized Trash", slug, lang),
        ));
        let hazard_tags_html = cf_tr
            .filter(|c| !c.hazards.is_empty())
            .map(|c| render_compare_tag_slice(&c.hazards, true))
            .unwrap_or_else(|| {
                render_compare_tag_list(cf.get("hazards").and_then(Value::as_array), true)
            });
        hazards.push_str(&format!(
            r#"<div class="compare-cell">
              <strong>{name}</strong>
              {hazard_tags_html}
              <div class="compare-sub">{note}</div>
              {guide_link}
            </div>"#,
            name = esc(name),
            note = esc(pick_str(cf_tr.map(|c| c.hazard_note.as_str()), str_at(cf, "hazard_note"))),
            guide_link = render_compare_guide_link(a, "Disaster & Evacuation", slug, lang),
        ));
    }

    let (h_struc, h_hall, h_en, h_kenpo, h_daycare, h_solar, h_trash, h_haz) = match lang {
        ReaderLang::Ja => (
            "行政区分・届出窓口",
            "役所開庁時間・休日夜間窓口",
            "多言語・外国人相談窓口",
            "2026年度 協会けんぽ健康保険料率（本人負担）",
            "保育園・子育て支援",
            "太陽光・蓄電池補助金の併用",
            "指定ごみ袋・粗大ごみ",
            "主な災害ハザード傾向",
        ),
        ReaderLang::ZhHans => (
            "行政结构与登记窗口",
            "役所办公及周末/夜间窗口",
            "外语咨询窗口",
            "FY2026 协会健保费率（个人负担）",
            "保育园与育儿支持",
            "光伏与储能补贴叠加",
            "指定垃圾袋与粗大垃圾",
            "主要灾害风险",
        ),
        ReaderLang::En => (
            "Structure &amp; registration office",
            "City hall &amp; weekend/evening hours",
            "English consultation desk",
            "FY2026 Kyokai Kenpo health rate (employee)",
            "Daycare &amp; childcare support",
            "Solar &amp; battery subsidy stacking",
            "Garbage bags &amp; Sodai Gomi",
            "Primary hazard profile",
        ),
    };

    cards.push_str(&format!(
        r#"<div class="compare-card"><h2>{h_struc}</h2><div class="compare-card-grid">{structure}</div></div>
        <div class="compare-card"><h2>{h_hall}</h2><div class="compare-card-grid">{hall}</div></div>
        <div class="compare-card"><h2>{h_en}</h2><div class="compare-card-grid">{english}</div></div>
        <div class="compare-card"><h2>{h_kenpo}</h2><div class="compare-card-grid">{kenpo}</div></div>
        <div class="compare-card"><h2>{h_daycare}</h2><div class="compare-card-grid">{daycare}</div></div>
        <div class="compare-card"><h2>{h_solar}</h2><div class="compare-card-grid">{solar}</div></div>
        <div class="compare-card"><h2>{h_trash}</h2><div class="compare-card-grid">{trash}</div></div>
        <div class="compare-card"><h2>{h_haz}</h2><div class="compare-card-grid">{hazards}</div></div>"#
    ));

    let mut detail_cards = String::new();
    for topic in topics {
        let mut cells = String::new();
        for a in areas {
            let slug = str_at(a, "slug");
            let tr = i18n::localized_area_content(slug, lang);
            let name = pick_str(tr.map(|t| t.name.as_str()), str_at(a, "name"));
            let body = match find_highlight_localized(a, topic, tr) {
                Some((sum, gslug)) => format!(
                    r#"<p class="meta">{}</p><a class="meta-link" href="/guides/{}?city={}">{lbl_full_guide} &rarr;</a>"#,
                    esc(sum),
                    url_enc(gslug),
                    url_enc(slug),
                ),
                None => format!(r#"<p class="meta">{lbl_see_area}</p>"#),
            };
            cells.push_str(&format!(
                r#"<div class="compare-cell"><strong>{}</strong>{body}</div>"#,
                esc(name),
            ));
        }
        let topic_lbl = localized_topic_heading(areas, topic, lang);
        detail_cards.push_str(&format!(
            r#"<div class="compare-card"><h2>{}</h2><div class="compare-card-grid">{cells}</div></div>"#,
            esc(topic_lbl),
        ));
    }

    let notes_summary = match lang {
        ReaderLang::Ja => format!("地域別の詳細メモ＆ガイドリンク（全 {} トピック）", topics.len()),
        ReaderLang::ZhHans => format!("详细本地说明与指南链接（{} 个主题）", topics.len()),
        ReaderLang::En => format!("Detailed local notes &amp; guide links ({} topics)", topics.len()),
    };
    let _ = ui;
    let notes_drawer = if detail_cards.is_empty() {
        String::new()
    } else {
        format!(
            r#"<details class="compare-notes">
              <summary class="compare-notes-summary">{notes_summary}</summary>
              <div class="compare-notes-body stack">{detail_cards}</div>
            </details>"#,
        )
    };

    format!(r#"<div class="compare-mobile stack">{cards}{notes_drawer}</div>"#)
}

fn render_compare_desktop(areas: &[Value], topics: &[String]) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut head_cols = String::new();
    let mut struc_cols = String::new();
    let mut wd_cols = String::new();
    let mut wk_cols = String::new();
    let mut en_cols = String::new();
    let mut kenpo_cols = String::new();
    let mut daycare_cols = String::new();
    let mut solar_cols = String::new();
    let mut trash_cols = String::new();
    let mut hazard_cols = String::new();
    let mut act_cols = String::new();

    let (lbl_hub, lbl_chk, lbl_th, lbl_wk_yes, lbl_wk_no, lbl_full_guide) = match lang {
        ReaderLang::Ja => (
            "エリア詳細",
            "チェックリスト作成",
            "手取り給与シミュレーター",
            "休日・夜間窓口あり",
            "平日のみ",
            "詳しいガイド",
        ),
        ReaderLang::ZhHans => (
            "区域主页",
            "生成清单",
            "税后薪资计算器",
            "含周末/夜间窗口",
            "仅限工作日",
            "查看完整指南",
        ),
        ReaderLang::En => (
            "Full ward hub",
            "Build checklist",
            "Take-home calculator",
            "Weekend / evening hours",
            "Weekdays only",
            "Full guide",
        ),
    };

    for a in areas {
        let slug = str_at(a, "slug");
        let tr = i18n::localized_area_content(slug, lang);
        let name = pick_str(tr.map(|t| t.name.as_str()), str_at(a, "name"));
        let pref_en = str_at(a, "prefecture");
        let pref = pick_str(
            tr.map(|t| t.prefecture.as_str()),
            crate::web_ui::localized_prefecture_label(pref_en, lang),
        );
        let pref_l = pref_en.to_ascii_lowercase();
        let cf = &a["compare_facts"];
        let cf_tr = tr.map(|t| &t.compare_facts);
        let ch = &a["city_hall"];
        let en = &a["english_support"];
        let wk = a
            .get("weekend_or_evening_counter")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let kenpo_tot = str_at(a, "fy2026_kenpo_total_pct");
        let kenpo_tot_disp = match lang {
            ReaderLang::Ja => kenpo_tot.replace(" total", "（労使合計）"),
            ReaderLang::ZhHans => kenpo_tot.replace(" total", "（劳资合计）"),
            ReaderLang::En => kenpo_tot.to_string(),
        };
        let sub_html = if lang == ReaderLang::En {
            format!(r#"<div class="meta" lang="ja">{}</div>"#, esc(str_at(a, "japanese_name")))
        } else {
            String::new()
        };

        head_cols.push_str(&format!(
            r#"<th scope="col"><a href="/areas/{slug}">{name}</a>{sub_html}<span class="pill">{pref}</span></th>"#,
            slug = url_enc(slug),
            name = esc(name),
            sub_html = sub_html,
            pref = esc(pref),
        ));
        struc_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div><div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.structure.as_str()), str_at(cf, "structure"))),
            esc(pick_str(cf_tr.map(|c| c.registration_office.as_str()), str_at(cf, "registration_office"))),
            render_compare_guide_link(a, "Moving & Ward Office", slug, lang),
        ));
        wd_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.weekday_hours.as_str()), str_at(cf, "weekday_hours"))),
            render_phone_cell(str_at(ch, "phone")),
        ));
        wk_cols.push_str(&format!(
            r#"<td>{}<div class="compare-sub">{}</div></td>"#,
            if wk {
                format!(r#"<span class="pill pill-sage">{lbl_wk_yes}</span>"#)
            } else {
                format!(r#"<span class="pill">{lbl_wk_no}</span>"#)
            },
            esc(pick_str(cf_tr.map(|c| c.extra_hours.as_str()), str_at(cf, "extra_hours"))),
        ));
        en_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div><div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.english_tier.as_str()), str_at(cf, "english_tier"))),
            esc(pick_str(cf_tr.map(|c| c.english_schedule.as_str()), str_at(cf, "english_schedule"))),
            render_phone_cell(str_at(en, "phone")),
        ));
        kenpo_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div><div class="compare-sub">{} · {}</div><a class="meta-link" href="/tools/take-home?prefecture={}">{lbl_th} &rarr;</a></td>"#,
            esc(str_at(a, "fy2026_kenpo_employee_pct")),
            esc(pref),
            esc(&kenpo_tot_disp),
            url_enc(&pref_l),
        ));
        let daycare_tags_html = cf_tr
            .filter(|c| !c.daycare_tags.is_empty())
            .map(|c| render_compare_tag_slice(&c.daycare_tags, false))
            .unwrap_or_else(|| {
                render_compare_tag_list(cf.get("daycare_tags").and_then(Value::as_array), false)
            });
        daycare_cols.push_str(&format!(
            r#"<td>{daycare_tags_html}<div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.daycare_note.as_str()), str_at(cf, "daycare_note"))),
            render_compare_guide_link(a, "Daycare & Babysitters", slug, lang),
        ));
        solar_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div><div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.solar_stacking.as_str()), str_at(cf, "solar_stacking"))),
            esc(pick_str(cf_tr.map(|c| c.solar_items.as_str()), str_at(cf, "solar_items"))),
            render_compare_guide_link(a, "Solar & Eco Subsidies", slug, lang),
        ));
        trash_cols.push_str(&format!(
            r#"<td><div class="compare-metric">{}</div><div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.trash_bags.as_str()), str_at(cf, "trash_bags"))),
            esc(pick_str(cf_tr.map(|c| c.trash_note.as_str()), str_at(cf, "trash_note"))),
            render_compare_guide_link(a, "Garbage & Oversized Trash", slug, lang),
        ));
        let hazard_tags_html = cf_tr
            .filter(|c| !c.hazards.is_empty())
            .map(|c| render_compare_tag_slice(&c.hazards, true))
            .unwrap_or_else(|| {
                render_compare_tag_list(cf.get("hazards").and_then(Value::as_array), true)
            });
        hazard_cols.push_str(&format!(
            r#"<td>{hazard_tags_html}<div class="compare-sub">{}</div>{}</td>"#,
            esc(pick_str(cf_tr.map(|c| c.hazard_note.as_str()), str_at(cf, "hazard_note"))),
            render_compare_guide_link(a, "Disaster & Evacuation", slug, lang),
        ));
        act_cols.push_str(&format!(
            r#"<td><div class="stack-sm"><a class="btn btn-secondary btn-sm" href="/checklist?pref={pref_l}&amp;mun={slug}">{lbl_chk} &rarr;</a><a class="meta-link" href="/areas/{slug}">{lbl_hub} &rarr;</a><a class="meta-link" href="/set-city?city={slug}&amp;next=%2Fareas%2F{slug}" rel="nofollow">{set_lbl}</a><span class="meta">{chk_pre} <time datetime="{ver_iso}">{ver_date}</time></span></div></td>"#,
            ver_iso = esc(str_at(a, "last_verified_at")),
            ver_date = esc(&human_date(str_at(a, "last_verified_at"))),
            pref_l = url_enc(&pref_l),
            slug = url_enc(slug),
            set_lbl = esc(ui.areas_set_city),
            chk_pre = esc(ui.checked_prefix),
        ));
    }

    let mut overview_cols = String::new();
    for a in areas {
        let slug = str_at(a, "slug");
        let tr = i18n::localized_area_content(slug, lang);
        let summary = pick_str(tr.map(|t| t.summary.as_str()), str_at(a, "summary"));
        overview_cols.push_str(&format!(r#"<td><p>{}</p></td>"#, esc(summary)));
    }
    let overview_lbl = match lang {
        ReaderLang::Ja => "概要",
        ReaderLang::ZhHans => "概览",
        ReaderLang::En => "Overview",
    };
    let mut topic_rows = format!(r#"<tr><th scope="row">{overview_lbl}</th>{overview_cols}</tr>"#);
    for topic in topics {
        let mut cols = String::new();
        for a in areas {
            let slug = str_at(a, "slug");
            let tr = i18n::localized_area_content(slug, lang);
            let cell = match find_highlight_localized(a, topic, tr) {
                Some((sum, gslug)) => format!(
                    r#"<td><p>{}</p><a class="meta-link" href="/guides/{}?city={}">{lbl_full_guide} &rarr;</a></td>"#,
                    esc(sum),
                    url_enc(gslug),
                    url_enc(slug),
                ),
                None => r#"<td><span class="meta">&mdash;</span></td>"#.to_string(),
            };
            cols.push_str(&cell);
        }
        let topic_lbl = localized_topic_heading(areas, topic, lang);
        topic_rows.push_str(&format!(
            r#"<tr><th scope="row">{}</th>{cols}</tr>"#,
            esc(topic_lbl),
        ));
    }

    let (
        th_glance,
        r_struc,
        r_wd,
        r_wk,
        r_en,
        r_kenpo,
        r_daycare,
        r_solar,
        r_trash,
        r_haz,
        r_act,
        th_details,
    ) = match lang {
        ReaderLang::Ja => (
            "要点比較",
            "行政区分・窓口",
            "平日開庁時間",
            "休日・夜間窓口",
            "多言語サポート",
            "2026年度 健康保険料率",
            "保育園・子育て",
            "太陽光・蓄電池補助",
            "ごみ袋・粗大ごみ",
            "主な災害ハザード",
            "アクション・確認日",
            "地域別の詳細",
        ),
        ReaderLang::ZhHans => (
            "核心指标",
            "行政结构与窗口",
            "工作日办公时间",
            "周末/夜间窗口",
            "外语支持",
            "FY2026 健保费率",
            "保育园与育儿",
            "光伏与储能补贴",
            "垃圾袋与粗大垃圾",
            "主要灾害风险",
            "快捷操作与状态",
            "本地详情",
        ),
        ReaderLang::En => (
            "At a glance",
            "Structure &amp; office",
            "Weekday hours",
            "Weekend / evening counter",
            "English support",
            "FY2026 health rate",
            "Daycare &amp; childcare",
            "Solar &amp; battery grants",
            "Trash &amp; Sodai Gomi",
            "Primary hazards",
            "Actions &amp; status",
            "Local details",
        ),
    };
    let notes_summary = match lang {
        ReaderLang::Ja => format!("地域別の詳細メモ＆ガイドリンク（全 {} トピック）", topics.len()),
        ReaderLang::ZhHans => format!("详细本地说明与指南链接（{} 个主题）", topics.len()),
        ReaderLang::En => format!("Detailed local notes &amp; guide links ({} topics)", topics.len()),
    };

    format!(
        r#"<div class="compare-desktop stack">
        <div class="compare-table-wrap">
          <table class="compare-table">
            <thead><tr><th scope="col">{th_glance}</th>{head_cols}</tr></thead>
            <tbody>
              <tr><th scope="row">{r_struc}</th>{struc_cols}</tr>
              <tr><th scope="row">{r_wd}</th>{wd_cols}</tr>
              <tr><th scope="row">{r_wk}</th>{wk_cols}</tr>
              <tr><th scope="row">{r_en}</th>{en_cols}</tr>
              <tr><th scope="row">{r_kenpo}</th>{kenpo_cols}</tr>
              <tr><th scope="row">{r_daycare}</th>{daycare_cols}</tr>
              <tr><th scope="row">{r_solar}</th>{solar_cols}</tr>
              <tr><th scope="row">{r_trash}</th>{trash_cols}</tr>
              <tr><th scope="row">{r_haz}</th>{hazard_cols}</tr>
              <tr><th scope="row">{r_act}</th>{act_cols}</tr>
            </tbody>
          </table>
        </div>
        <details class="compare-notes">
          <summary class="compare-notes-summary">{notes_summary}</summary>
          <div class="compare-notes-body">
            <div class="compare-table-wrap">
              <table class="compare-table">
                <thead><tr><th scope="col">{th_details}</th>{head_cols}</tr></thead>
                <tbody>{topic_rows}</tbody>
              </table>
            </div>
          </div>
        </details>
      </div>"#,
    )
}

pub fn render_areas_compare_page(
    comparison: &Value,
    selected_slugs: &[String],
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let options = comparison
        .get("all_areas_options")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let areas = comparison
        .get("areas")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let effective_slugs: Vec<String> = if selected_slugs.is_empty() {
        comparison
            .get("selected_slugs")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        selected_slugs.to_vec()
    };

    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let err_html = render_error_banner(error);
    let picker_html = render_compare_picker(options, &effective_slugs);
    let chips = match lang {
        ReaderLang::Ja => render_chips(&[
            ("世田谷区 vs 港区", "/areas/compare?a=setagaya-ku&b=minato-ku"),
            ("大阪市 vs 京都市 vs 神戸市", "/areas/compare?a=osaka-shi&b=kyoto-shi&c=kobe-shi"),
            ("港区 vs 大阪市", "/areas/compare?a=minato-ku&b=osaka-shi"),
            ("横浜市 vs 川崎市", "/areas/compare?a=yokohama-shi&b=kawasaki-shi"),
            (
                "世田谷区 vs 横浜市 vs さいたま市",
                "/areas/compare?a=setagaya-ku&b=yokohama-shi&c=saitama-shi",
            ),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            ("世田谷区 vs 港区", "/areas/compare?a=setagaya-ku&b=minato-ku"),
            ("大阪市 vs 京都市 vs 神户市", "/areas/compare?a=osaka-shi&b=kyoto-shi&c=kobe-shi"),
            ("港区 vs 大阪市", "/areas/compare?a=minato-ku&b=osaka-shi"),
            ("横滨市 vs 川崎市", "/areas/compare?a=yokohama-shi&b=kawasaki-shi"),
        ]),
        _ => render_chips(&[
            (
                "Setagaya vs Minato",
                "/areas/compare?a=setagaya-ku&b=minato-ku",
            ),
            (
                "Osaka vs Kyoto vs Kobe",
                "/areas/compare?a=osaka-shi&b=kyoto-shi&c=kobe-shi",
            ),
            (
                "Minato vs Osaka",
                "/areas/compare?a=minato-ku&b=osaka-shi",
            ),
            (
                "Yokohama vs Kawasaki",
                "/areas/compare?a=yokohama-shi&b=kawasaki-shi",
            ),
            (
                "Setagaya vs Yokohama vs Saitama",
                "/areas/compare?a=setagaya-ku&b=yokohama-shi&c=saitama-shi",
            ),
        ]),
    };

    let topics = collect_compare_topics(areas);
    let mobile_html = if areas.is_empty() {
        String::new()
    } else {
        render_compare_mobile(areas, &topics)
    };
    let desktop_html = if areas.is_empty() {
        String::new()
    } else {
        render_compare_desktop(areas, &topics)
    };
    let lead_text = match lang {
        ReaderLang::ZhHans => {
            "横向对比各市区役所办公时间、周末/夜间窗口、外语咨询、保育园政策、光伏补贴、垃圾分类与防灾信息。"
        }
        ReaderLang::Ja => {
            "各自治体の役所開庁時間、休日・夜間窓口、多言語相談、協会けんぽ料率、保育園、太陽光補助金、ごみ分別、ハザード傾向を横並びで比較できます。"
        }
        ReaderLang::En => {
            "Compare city hall hours, weekend/evening counters, English desks, daycare, solar subsidies, trash rules, and hazard profiles side by side."
        }
    };

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/areas">&larr; {back_areas}</a>
      <div class="page-header">
        <p class="eyebrow">{eyebrow}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>
      {chips}
      {err_html}
      {picker_html}
      {mobile_html}
      {desktop_html}
    </section>"#,
        back_areas = esc(ui.extras_compare_back),
        eyebrow = esc(ui.extras_compare_eyebrow),
        page_title = esc(ui.extras_compare_title),
        lead_text = esc(lead_text),
    );

    Ok(layout_with_desc(
        ui.extras_compare_title,
        "areas",
        "",
        "",
        viewer,
        Some(lead_text),
        &body,
    ))
}

// 8. Japan Medicine & Prescription Import Checker (/tools/medicine-checker)

fn medicine_verdict_style(verdict: &str, lang: ReaderLang) -> (&'static str, &'static str, &'static str) {
    let ds_label = i18n::localized_medicine_dataset(lang)
        .and_then(|d| d.verdicts.get(verdict))
        .map(|v| v.label.as_str())
        .filter(|s| !s.trim().is_empty());
    let (tone, pill, en_lbl) = match verdict {
        "prohibited" => ("critical", "urgency-pill-critical", "Strictly prohibited"),
        "advance_permit_required" => ("high", "urgency-pill-high", "Advance NCD permit"),
        "psychotropic_limit" => ("elevated", "urgency-pill-elevated", "Psychotropic cap"),
        "general_rx_one_month" => ("low", "urgency-pill-low", "General Rx (<=1 mo)"),
        _ => ("low", "urgency-pill-low", "General OTC (<=2 mo)"),
    };
    (tone, pill, ds_label.unwrap_or(en_lbl))
}

fn render_medicine_detail(entry: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_medicine_dataset(lang);
    let id = str_at(entry, "id");
    let tr = ds.and_then(|d| d.entries.get(id));
    let verdict = str_at(entry, "verdict");
    let (tone, _, v_label) = medicine_verdict_style(verdict, lang);
    let brands: Vec<&str> = entry
        .get("brand_names")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let brands_str = if brands.is_empty() {
        "—".to_string()
    } else {
        brands.join(", ")
    };

    let limit_summary = pick_str(tr.map(|t| t.limit_summary.as_str()), str_at(entry, "limit_summary"));
    let action_required = pick_str(tr.map(|t| t.action_required.as_str()), str_at(entry, "action_required"));
    let watch_out = pick_str(tr.map(|t| t.watch_out.as_str()), str_at(entry, "watch_out"));

    let headline = if lang == ReaderLang::Ja {
        format!(
            "{}（{}）",
            str_at(entry, "japanese_name"),
            str_at(entry, "generic_name")
        )
    } else {
        format!(
            "{} ({})",
            str_at(entry, "generic_name"),
            str_at(entry, "japanese_name")
        )
    };
    let verdict_html = render_verdict(v_label, tone, &headline, limit_summary);

    let portal_url = str_at(entry, "official_portal_url");
    let portal_label = match (portal_url.contains("ncd.mhlw.go.jp"), lang) {
        (true, ReaderLang::Ja) => "厚生労働省・麻薬取締部（NCD）公式ページを開く",
        (false, ReaderLang::Ja) => "厚生労働省・輸入確認証（薬監証明）申請ページを開く",
        (true, ReaderLang::ZhHans) => "打开厚劳省麻药取缔部 (NCD) 官网",
        (false, ReaderLang::ZhHans) => "打开厚劳省输入确认书申请入口",
        (true, ReaderLang::En) => "Open MHLW Narcotics Control Department (NCD)",
        (false, ReaderLang::En) => "Open MHLW Yunyu Kakunin-sho Portal",
    };
    let guide_slug = str_at(entry, "related_guide_slug");
    let src_lbl = match lang {
        ReaderLang::Ja => "この医薬品の公式情報源（厚生労働省・麻薬取締部）",
        ReaderLang::ZhHans => "该药品的厚生劳动省与 NCD 官方来源",
        ReaderLang::En => "Official MHLW & NCD sources for this medication",
    };
    let sources = render_sources_disclosure_with_titles(
        src_lbl,
        entry.get("citations").and_then(Value::as_array),
        tr.map(|t| t.citation_titles.as_slice()),
    );
    let (l_gen, l_brand, l_jp, l_cat, l_act, l_watch, l_guide) = match lang {
        ReaderLang::Ja => (
            "一般名（有効成分）",
            "主な商品名・ブランド名",
            "日本語名称",
            "規制区分",
            "渡航前に行うべき手続き：",
            "注意点：",
            "日本の医薬品持ち込み完全ガイドを読む",
        ),
        ReaderLang::ZhHans => (
            "通用成分名",
            "常见商品名",
            "日语名称",
            "监管分类",
            "赴日前必做事项：",
            "注意事项：",
            "阅读完整日本携药入境指南",
        ),
        ReaderLang::En => (
            "Generic name",
            "Common brand names",
            "Japanese name",
            "Rule category",
            "What to do before flying:",
            "Watch out:",
            "Read full Japan medication guide",
        ),
    };

    format!(
        r#"<article class="panel stack" id="med-detail">
        {verdict_html}
        <div class="fact-strip">
          <div class="fact-item"><span class="fact-label">{l_gen}</span><span class="fact-value">{generic}</span></div>
          <div class="fact-item"><span class="fact-label">{l_brand}</span><span class="fact-value">{brands}</span></div>
          <div class="fact-item"><span class="fact-label">{l_jp}</span><span class="fact-value" lang="ja">{jp}</span></div>
          <div class="fact-item"><span class="fact-label">{l_cat}</span><span class="fact-value">{v_label}</span></div>
        </div>
        <div class="detail-callout-grid">
          <div class="notice notice-sage"><div><strong>{l_act}</strong> {action}</div></div>
          <div class="trap-card"><span class="trap-body"><strong>{l_watch}</strong> {watch}</span></div>
        </div>
        <div class="cluster no-print">
          <a class="btn btn-primary btn-sm" href="{portal}" target="_blank" rel="noopener">{portal_label} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="/guides/{guide_enc}">{l_guide} &rarr;</a>
        </div>
        {sources}
      </article>"#,
        generic = esc(str_at(entry, "generic_name")),
        brands = esc(&brands_str),
        jp = esc(str_at(entry, "japanese_name")),
        v_label = esc(v_label),
        action = esc(action_required),
        watch = esc(watch_out),
        portal = esc(portal_url),
        portal_label = esc(portal_label),
        guide_enc = url_enc(guide_slug),
    )
}

fn render_medicine_cards(payload: &Value, q: &str, cat: &str, verdict: &str) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_medicine_dataset(lang);
    let Some(entries) = payload.get("entries").and_then(Value::as_array) else {
        return String::new();
    };
    if entries.is_empty() {
        let (msg, btn) = match lang {
            ReaderLang::Ja => (
                "該当する医薬品が見つかりませんでした。有効成分名（例：メチルフェニデート、プソイドエフェドリン、ゾルピデム等）で再検索し、渡航前に必ず厚生労働省・麻薬取締部の最新成分表をご確認ください。",
                "すべての医薬品を表示",
            ),
            ReaderLang::ZhHans => (
                "未找到匹配的药品。请尝试通用有效成分名（如 methylphenidate、pseudoephedrine、zolpidem），并在出行前核对厚劳省最新列表。",
                "显示全部药品",
            ),
            ReaderLang::En => (
                "No matching medications found in our 47-item index. Try the active generic ingredient name (e.g. \u{201c}methylphenidate\u{201d}, \u{201c}pseudoephedrine\u{201d}, or \u{201c}zolpidem\u{201d}), and always verify current MHLW NCD ingredient tables before traveling.",
                "Show all medications",
            ),
        };
        return format!(
            r#"<div class="empty-state"><p>{}</p><a class="btn btn-secondary btn-sm" href="/tools/medicine-checker">{}</a></div>"#,
            esc(msg),
            esc(btn)
        );
    }

    let mut suffix = String::new();
    if !cat.is_empty() && cat != "all" {
        suffix.push_str(&format!("&amp;category={}", url_enc(cat)));
    }
    if !verdict.is_empty() && verdict != "all" {
        suffix.push_str(&format!("&amp;verdict={}", url_enc(verdict)));
    }
    if !q.is_empty() {
        suffix.push_str(&format!("&amp;q={}", url_enc(q)));
    }

    let selected_id = payload
        .get("selected_entry")
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let brand_prefix = match lang {
        ReaderLang::Ja => "主な商品名：",
        ReaderLang::ZhHans => "常见商品名：",
        ReaderLang::En => "Brands: ",
    };

    let mut cards = String::new();
    for entry in entries {
        let id = str_at(entry, "id");
        let tr = ds.and_then(|d| d.entries.get(id));
        let v = str_at(entry, "verdict");
        let (_, pill_cls, v_label) = medicine_verdict_style(v, lang);
        let brands: Vec<&str> = entry
            .get("brand_names")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let active_cls = if id == selected_id { " active" } else { "" };
        let limit = pick_str(tr.map(|t| t.limit_summary.as_str()), str_at(entry, "limit_summary"));
        let card_title = if lang == ReaderLang::Ja {
            str_at(entry, "japanese_name")
        } else {
            str_at(entry, "generic_name")
        };
        let card_sub = if lang == ReaderLang::Ja {
            str_at(entry, "generic_name")
        } else {
            str_at(entry, "japanese_name")
        };

        let card_sub_lang = if lang == ReaderLang::Ja { "en" } else { "ja" };

        cards.push_str(&format!(
            r#"<a class="mail-card{active_cls}" href="/tools/medicine-checker?med={id}{suffix}#med-detail" rel="nofollow">
              <div class="mail-card-top">
                <strong class="mail-card-title">{card_title}</strong>
                <span class="pill {pill_cls}">{v_label}</span>
              </div>
              <div class="med-brands">{brand_prefix}{brands}</div>
              <div class="mail-card-jp" lang="{card_sub_lang}">{card_sub}</div>
              <p class="mail-card-clues">{limit}</p>
            </a>"#,
            id = url_enc(id),
            card_title = esc(card_title),
            v_label = esc(v_label),
            brands = esc(&brands.join(", ")),
            card_sub = esc(card_sub),
            limit = esc(limit),
        ));
    }
    format!(r#"<div class="mail-grid">{cards}</div>"#)
}

pub fn render_medicine_checker_page(
    payload: &Value,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let ds = i18n::localized_medicine_dataset(lang);
    let q = str_at(payload, "query");
    let cat = str_at(payload, "category");
    let verdict = str_at(payload, "verdict");
    let total = u64_at(payload, "total");
    let total_cat = u64_at(payload, "total_catalog");
    let disclaimer = pick_str(ds.map(|d| d.disclaimer.as_str()), str_at(payload, "disclaimer"));
    let portals = &payload["portals"];
    let has_filter = !q.is_empty()
        || (!cat.is_empty() && cat != "all")
        || (!verdict.is_empty() && verdict != "all");

    let all_href = build_query_url("/tools/medicine-checker", &[("q", q)]);
    let all_rel = rel_nofollow_if_query(&all_href);
    let mut verdict_chips = format!(
        r#"<a class="filter-chip{}" href="{all_href}"{all_rel}>{all_lbl} ({total_cat})</a>"#,
        if (cat == "all" || cat.is_empty()) && (verdict == "all" || verdict.is_empty()) {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        all_lbl = esc(ui.filter_all),
    );
    if let Some(vs) = payload.get("verdicts").and_then(Value::as_array) {
        for v in vs {
            let vid = str_at(v, "id");
            let is_active = verdict == vid;
            let active = if is_active {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let next_v = if is_active { "all" } else { vid };
            let href = build_query_url(
                "/tools/medicine-checker",
                &[("verdict", next_v), ("category", cat), ("q", q)],
            );
            let rel = rel_nofollow_if_query(&href);
            let v_lbl = ds
                .and_then(|d| d.verdicts.get(vid))
                .map(|x| x.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(v, "label"));
            verdict_chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="{href}"{rel}>{} ({})</a>"#,
                esc(v_lbl),
                u64_at(v, "count"),
            ));
        }
    }
    if has_filter {
        verdict_chips.push_str(&format!(
            r#"<a class="filter-reset-link" href="/tools/medicine-checker">{}</a>"#,
            esc(ui.filter_reset),
        ));
    }

    let mut cat_chips = String::new();
    if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
        for c in cats {
            let cid = str_at(c, "id");
            let is_active = cat == cid;
            let active = if is_active {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let next_c = if is_active { "all" } else { cid };
            let href = build_query_url(
                "/tools/medicine-checker",
                &[("category", next_c), ("verdict", verdict), ("q", q)],
            );
            let rel = rel_nofollow_if_query(&href);
            let c_lbl = ds
                .and_then(|d| d.categories.get(cid))
                .map(|x| x.label.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(c, "label"));
            cat_chips.push_str(&format!(
                r#"<a class="filter-chip{active}" href="{href}"{rel}>{} ({})</a>"#,
                esc(c_lbl),
                u64_at(c, "count"),
            ));
        }
    }

    let quick_chips = match lang {
        ReaderLang::Ja => render_chips(&[
            ("アデロール（持ち込み厳禁）", "/tools/medicine-checker?q=Adderall"),
            ("ビバンセ（NCD事前許可）", "/tools/medicine-checker?q=Vyvanse"),
            ("コンサータ（上限2.16g）", "/tools/medicine-checker?q=Concerta"),
            ("マイスリー／ゾルピデム", "/tools/medicine-checker?q=Ambien"),
            ("スダフェド（10%超規制）", "/tools/medicine-checker?q=Sudafed"),
            ("ヴィックス吸入器（米国版）", "/tools/medicine-checker?q=Vicks"),
            ("メラトニン", "/tools/medicine-checker?q=Melatonin"),
            ("インスリン・エピペン", "/tools/medicine-checker?category=devices-other"),
        ]),
        ReaderLang::ZhHans => render_chips(&[
            ("阿德拉 Adderall（严禁入境）", "/tools/medicine-checker?q=Adderall"),
            ("维万斯 Vyvanse（须事前许可）", "/tools/medicine-checker?q=Vyvanse"),
            ("专注达 Concerta（上限 2.16g）", "/tools/medicine-checker?q=Concerta"),
            ("思诺思 / 唑吡坦", "/tools/medicine-checker?q=Ambien"),
            ("伪麻黄碱 Sudafed（超 10% 管制）", "/tools/medicine-checker?q=Sudafed"),
            ("Vicks 吸入器（美版）", "/tools/medicine-checker?q=Vicks"),
            ("褪黑素 Melatonin", "/tools/medicine-checker?q=Melatonin"),
            ("胰岛素 / 肾上腺素笔", "/tools/medicine-checker?category=devices-other"),
        ]),
        _ => render_chips(&[
            ("Adderall (Banned)", "/tools/medicine-checker?q=Adderall"),
            ("Vyvanse (NCD Permit)", "/tools/medicine-checker?q=Vyvanse"),
            ("Concerta (2.16g Cap)", "/tools/medicine-checker?q=Concerta"),
            ("Ambien / Zolpidem", "/tools/medicine-checker?q=Ambien"),
            ("Sudafed (>10% rule)", "/tools/medicine-checker?q=Sudafed"),
            ("Vicks Inhaler", "/tools/medicine-checker?q=Vicks"),
            ("Melatonin", "/tools/medicine-checker?q=Melatonin"),
            ("Insulin / EpiPen", "/tools/medicine-checker?category=devices-other"),
        ]),
    };

    let cat_hidden = if cat != "all" && !cat.is_empty() {
        format!(
            r#"<input type="hidden" name="category" value="{}" />"#,
            esc(cat)
        )
    } else {
        String::new()
    };
    let verdict_hidden = if verdict != "all" && !verdict.is_empty() {
        format!(
            r#"<input type="hidden" name="verdict" value="{}" />"#,
            esc(verdict)
        )
    } else {
        String::new()
    };
    let clear_q_link = if !q.is_empty() {
        let cleared_href = build_query_url(
            "/tools/medicine-checker",
            &[("category", cat), ("verdict", verdict)],
        );
        let clear_rel = rel_nofollow_if_query(&cleared_href);
        format!(
            r#"<a class="filter-reset-link" href="{cleared_href}"{clear_rel}>{}</a>"#,
            esc(ui.reset_btn),
        )
    } else {
        String::new()
    };

    let selected_html = payload
        .get("selected_entry")
        .filter(|v| !v.is_null())
        .or_else(|| {
            if !q.is_empty() {
                payload
                    .get("entries")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
            } else {
                None
            }
        })
        .map_or_else(String::new, render_medicine_detail);

    let err_html = render_error_banner(error);
    let cards_html = render_medicine_cards(payload, q, cat, verdict);
    let (page_title, _) = i18n::localized_tool_title_summary("medicine-checker", lang)
        .unwrap_or(("Japan medicine & prescription import checker", ""));
    let lead_text = match lang {
        ReaderLang::ZhHans => format!(
            "对照日本厚生劳动省麻药取缔部（NCD）与医药品入境确认书（輸入確認書）规定，核查 {total_cat} 种常见海外处方药、ADHD 药物、安眠药、感冒药与医疗器械。当前显示 {total} / {total_cat} 条。"
        ),
        ReaderLang::Ja => format!(
            "厚生労働省・麻薬取締部（NCD）の向精神薬上限や輸入確認書ルールに基づき、海外処方薬・ADHD治療薬・睡眠薬・市販薬・医療機器 {total_cat} 品目の持ち込み可否を確認できます（{total} / {total_cat} 件表示中）。"
        ),
        ReaderLang::En => format!(
            "Check {total_cat} commonly asked overseas prescriptions, ADHD medications, sleep aids, cold remedies, and medical devices against Japan\u{2019}s MHLW Narcotics Control Department and Yunyu Kakunin-sho rules. Showing {total} of {total_cat} entries."
        ),
    };
    let (pack_lbl, med_ph, portals_h2) = match lang {
        ReaderLang::Ja => (
            "荷造り前の注意：",
            "商品名・成分名・日本語名で検索（例：Adderall、Vyvanse、コンサータ、Xanax、Sudafed）",
            "厚生労働省・麻薬取締部（NCD）公式ポータル",
        ),
        ReaderLang::ZhHans => (
            "装箱前必读：",
            "搜索商品名、通用名或日语名（如 Adderall、Vyvanse、コンサータ、Sudafed）",
            "厚生劳动省与 NCD 官方入口",
        ),
        ReaderLang::En => (
            "Before you pack:",
            "Search brand, generic, or Japanese name (e.g. Adderall, Vyvanse, Concerta, Xanax, Sudafed, コンサータ)",
            "Official MHLW &amp; NCD portals",
        ),
    };

    let mut med_datalist = String::from(r#"<datalist id="med-suggest">"#);
    for m in crate::services::medicine_checker::all_medicines() {
        med_datalist.push_str(&format!(
            r#"<option value="{}"></option>"#,
            esc(&m.generic_name)
        ));
        if !m.japanese_name.is_empty() {
            med_datalist.push_str(&format!(
                r#"<option value="{}"></option>"#,
                esc(&m.japanese_name)
            ));
        }
        for b in m.brand_names.iter().take(2) {
            med_datalist.push_str(&format!(r#"<option value="{}"></option>"#, esc(b)));
        }
    }
    med_datalist.push_str("</datalist>");

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{lead_text}</p>
      </div>

      <div class="notice notice-amber"><div><strong>{pack_lbl}</strong> {disclaimer}</div></div>
      {err_html}

      <form method="GET" action="/tools/medicine-checker" class="search-input-wrap search-touch-only">
        {cat_hidden}
        {verdict_hidden}
        <input name="q" class="search-input" type="search" value="{q_val}" placeholder="{med_ph}" autocomplete="off" aria-label="{aria_med_search}" />
        <button type="submit" class="btn btn-primary">{check_btn}</button>
        {clear_q_link}
      </form>
      <form method="GET" action="/tools/medicine-checker" class="search-input-wrap search-desktop-only">
        {cat_hidden}
        {verdict_hidden}
        <input name="q" class="search-input" type="search" list="med-suggest" value="{q_val}" placeholder="{med_ph}" autocomplete="off" aria-label="{aria_med_search}" />
        <button type="submit" class="btn btn-primary">{check_btn}</button>
        {clear_q_link}
      </form>
      {med_datalist}
      {quick_chips}
      <nav class="filter-bar" aria-label="{aria_med_verdict}">{verdict_chips}</nav>
      <nav class="filter-bar" aria-label="{aria_med_cat}">{cat_chips}</nav>
      {selected_html}
      {cards_html}

      <div class="panel stack">
        <h2>{portals_h2}</h2>
        <div class="cluster">
          <a class="btn btn-secondary btn-sm" href="{ncd_url}" target="_blank" rel="noopener">{ncd_label} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="{yunyu_url}" target="_blank" rel="noopener">{yunyu_label} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="{guide_url}" target="_blank" rel="noopener">{guide_label} &rarr;</a>
        </div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        lead_text = esc(&lead_text),
        aria_med_search = esc(ui.aria_med_search),
        aria_med_verdict = esc(ui.aria_med_filter_verdict),
        aria_med_cat = esc(ui.aria_med_filter_cat),
        check_btn = esc(ui.extras_check_btn),
        disclaimer = esc(disclaimer),
        med_ph = esc(med_ph),
        q_val = esc(q),
        ncd_url = esc(str_at(portals, "ncd_url")),
        ncd_label = esc(str_at(portals, "ncd_label")),
        yunyu_url = esc(str_at(portals, "yunyu_url")),
        yunyu_label = esc(str_at(portals, "yunyu_label")),
        guide_url = esc(str_at(portals, "mhlw_guide_url")),
        guide_label = esc(str_at(portals, "mhlw_guide_label")),
    );

    let (seo_title, meta_desc) = match lang {
        ReaderLang::ZhHans => (
            "日本入境携带药品查询：处方药、ADHD 药物与进口确认书",
            format!(
                "对照日本厚生劳动省麻药取缔部（NCD）精神药物克数上限、违禁成分清单与进口确认书规则，查询 {total_cat} 种海外处方药、ADHD 药物、安眠药与常备药入境规定。"
            ),
        ),
        ReaderLang::Ja => (
            "海外処方薬・市販薬の日本持ち込みチェッカー（ADHD薬・輸入確認書）",
            format!(
                "厚生労働省・麻薬取締部（NCD）の向精神薬上限・禁止成分・輸入確認書ルールに基づき、海外処方薬・ADHD治療薬・睡眠薬・市販薬{total_cat}品目の持ち込み可否を確認できます。"
            ),
        ),
        ReaderLang::En => (
            "Japan Medicine Import Checker: Prescriptions, ADHD Meds & Rules",
            format!(
                "Check {total_cat} prescriptions, ADHD meds (Adderall, Vyvanse, Concerta), sleep aids, and OTC drugs against Japan\u{2019}s MHLW & NCD import and Yunyu Kakunin-sho rules."
            ),
        ),
    };

    Ok(layout_with_desc(
        seo_title,
        "tools",
        "",
        "",
        viewer,
        Some(&meta_desc),
        &body,
    ))
}

// 9. Wareki Era Converter & Japanese Paper-Form Helper (/tools/form-helper)

fn render_wareki_conversion(conv: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let dir = str_at(conv, "direction");
    let has_month = conv.get("month").and_then(Value::as_u64).is_some();
    let wy_num = conv.get("western_year").and_then(Value::as_i64);
    let main_text = if dir == "wareki_to_western" {
        format!(
            "{} = {}",
            str_at(conv, "wareki_ja"),
            str_at(conv, "western_display")
        )
    } else if !has_month {
        match wy_num {
            Some(2019) => "2019 = 平成31年 / 令和元年".to_string(),
            Some(1989) => "1989 = 昭和64年 / 平成元年".to_string(),
            Some(1926) => "1926 = 大正15年 / 昭和元年".to_string(),
            Some(1912) => "1912 = 明治45年 / 大正元年".to_string(),
            _ => format!(
                "{} = {}",
                str_at(conv, "western_display"),
                str_at(conv, "wareki_full_ja")
            ),
        }
    } else {
        format!(
            "{} = {}",
            str_at(conv, "western_display"),
            str_at(conv, "wareki_full_ja")
        )
    };
    let boundary_lbl = match lang {
        ReaderLang::Ja => "改元年：",
        ReaderLang::ZhHans => "改元年：",
        ReaderLang::En => "Transition year:",
    };
    let note_html = conv
        .get("transition_note")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map_or_else(String::new, |note| {
            format!(
                r#"<p class="wareki-note"><strong>{boundary_lbl}</strong> {}</p>"#,
                esc(note)
            )
        });

    let romaji_html = if lang == ReaderLang::En && !str_at(conv, "era_romaji").trim().is_empty() {
        format!(" ({})", esc(str_at(conv, "era_romaji")))
    } else {
        String::new()
    };

    format!(
        r#"<div class="wareki-result">
        <div class="wareki-result-row">
          <p class="wareki-display" lang="ja">{main_text}</p>
          <div class="wareki-meta">
            <span>{en}</span>
            <span aria-hidden="true">&middot;</span>
            <span><span lang="ja">{read}</span>{romaji_html}</span>
            <span aria-hidden="true">&middot;</span>
            <strong>{abbr}</strong>
          </div>
        </div>
        {note_html}
      </div>"#,
        main_text = esc(&main_text),
        en = esc(str_at(conv, "wareki_en")),
        read = esc(str_at(conv, "era_reading")),
        abbr = esc(str_at(conv, "wareki_abbr")),
    )
}

fn render_paper_form_sheet(form: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ds = i18n::localized_form_helper_dataset(lang);
    let id = str_at(form, "id");
    let tr = ds.and_then(|d| d.forms.get(id));
    let ex_prefix = match lang {
        ReaderLang::Ja => "記入例：",
        ReaderLang::ZhHans => "填写示例：",
        ReaderLang::En => "Example: ",
    };

    let mut fields_html = String::new();
    if let Some(fields) = form.get("fields").and_then(Value::as_array) {
        for (idx, f) in fields.iter().enumerate() {
            let f_tr = tr.and_then(|t| t.fields.get(idx));
            let meaning = pick_str(f_tr.map(|x| x.meaning.as_str()), str_at(f, "english"));
            let example = pick_str(f_tr.map(|x| x.example.as_str()), str_at(f, "example"));
            let tip = pick_str(f_tr.map(|x| x.tip.as_str()), str_at(f, "tip"));
            let meta_read = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
                format!(r#"<span class="meta">({})</span>"#, esc(str_at(f, "reading")))
            } else {
                format!(
                    r#"<span class="meta">({} &middot; {})</span>"#,
                    esc(str_at(f, "reading")),
                    esc(str_at(f, "romaji"))
                )
            };
            fields_html.push_str(&format!(
                r#"<div class="paper-field">
                  <div class="paper-field-jp" lang="ja">{jp} {meta_read}</div>
                  <strong>{meaning}</strong>
                  <div class="form-field-example" lang="ja">{ex_prefix}{ex}</div>
                  <p class="form-field-tip">{tip}</p>
                </div>"#,
                jp = esc(str_at(f, "japanese")),
                meaning = esc(meaning),
                ex = esc(example),
                tip = esc(tip),
            ));
        }
    }

    let (src_lbl, where_lbl, field_unit, pkt_btn, guide_btn) = match lang {
        ReaderLang::Ja => (
            "この申請書の公式情報源",
            "提出先：",
            "項目",
            "印刷用・窓口手続きシートを開く",
            "詳しいガイドを読む",
        ),
        ReaderLang::ZhHans => (
            "该表格的官方来源",
            "提交窗口：",
            "项字段",
            "打开可打印役所办事清单",
            "阅读完整指南",
        ),
        ReaderLang::En => (
            "Official sources for this form",
            "Where to file:",
            "fields",
            "Open printable City Hall packet",
            "Read full guide",
        ),
    };
    let sources = render_sources_disclosure_with_titles(
        src_lbl,
        form.get("citations").and_then(Value::as_array),
        tr.map(|t| t.citation_titles.as_slice()),
    );
    let title = pick_str(tr.map(|t| t.title.as_str()), str_at(form, "title"));
    let where_used = pick_str(tr.map(|t| t.where_used.as_str()), str_at(form, "where_used"));

    format!(
        r#"<article class="panel stack" id="form-{id}">
        <div class="panel-head">
          <div>
            <h2>{title}</h2>
            {form_jp_html}
          </div>
          <span class="pill pill-indigo">{count} {field_unit}</span>
        </div>
        <div class="notice"><div><strong>{where_lbl}</strong> {where_used}</div></div>
        <div class="paper-anatomy">{fields_html}</div>
        <div class="cluster no-print">
          <a class="btn btn-secondary btn-sm" href="/packets/{pkt}">{pkt_btn} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="/guides/{guide}">{guide_btn} &rarr;</a>
        </div>
        {sources}
      </article>"#,
        id = esc(id),
        title = esc(title),
        form_jp_html = {
            let jp = str_at(form, "japanese_title");
            if jp.trim().is_empty() || jp.trim() == title.trim() {
                String::new()
            } else {
                format!(r#"<div class="meta" lang="ja">{}</div>"#, esc(jp))
            }
        },
        count = form
            .get("fields")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        where_used = esc(where_used),
        pkt = url_enc(str_at(form, "related_packet_slug")),
        guide = url_enc(str_at(form, "related_guide_slug")),
    )
}

pub fn render_form_helper_page(
    prefill: Option<&Value>,
    payload: &Value,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let ds = i18n::localized_form_helper_dataset(lang);
    let disclaimer = pick_str(ds.map(|d| d.disclaimer.as_str()), str_at(payload, "disclaimer"));
    let sel_form = str_at(payload, "selected_form_id");

    let raw_mode = form_val(prefill, "mode", "");
    let raw_wy = form_val(prefill, "western_year", "");
    let raw_era = form_val(prefill, "era", "");
    let raw_ey = form_val(prefill, "era_year", "");
    let conv_val = payload.get("conversion").filter(|v| !v.is_null());

    // Keep both sides of the converter synced to the active conversion result
    let wy_val = if !raw_wy.is_empty() {
        raw_wy.clone()
    } else if let Some(wy) = conv_val.and_then(|c| c.get("western_year")).and_then(Value::as_i64) {
        wy.to_string()
    } else {
        "2026".to_string()
    };
    let mo_val = form_val(prefill, "month", "");
    let dy_val = form_val(prefill, "day", "");
    let era_val = if !raw_era.is_empty() {
        raw_era.to_ascii_lowercase()
    } else if let Some(era) = conv_val.and_then(|c| c.get("era")).and_then(Value::as_str) {
        era.to_ascii_lowercase()
    } else {
        "reiwa".to_string()
    };
    let ey_val = if !raw_ey.is_empty() {
        raw_ey.clone()
    } else if let Some(ey) = conv_val.and_then(|c| c.get("era_year")).and_then(Value::as_u64) {
        ey.to_string()
    } else {
        "8".to_string()
    };

    let form_hidden = if !sel_form.is_empty() && sel_form != "all" {
        format!(
            r#"<input type="hidden" name="form" value="{}" />"#,
            esc(sel_form)
        )
    } else {
        String::new()
    };

    let conv_html = conv_val.map_or_else(String::new, render_wareki_conversion);

    let quick_chips = render_chips(&[
        ("2026 → 令和8年", "/tools/form-helper?western_year=2026#conversion-result"),
        (
            "2019-04-30 (平成31年)",
            "/tools/form-helper?western_year=2019&month=4&day=30#conversion-result",
        ),
        (
            "2019-05-01 (令和元年)",
            "/tools/form-helper?western_year=2019&month=5&day=1#conversion-result",
        ),
        (
            match lang {
                ReaderLang::Ja => "1989年（改元年）",
                ReaderLang::ZhHans => "1989 年（改元年）",
                ReaderLang::En => "1989 transition year",
            },
            "/tools/form-helper?western_year=1989#conversion-result",
        ),
        (
            match lang {
                ReaderLang::Ja => "平成2年 → 1990年",
                ReaderLang::ZhHans => "平成 2 年 → 1990 年",
                ReaderLang::En => "Heisei 2 → 1990",
            },
            "/tools/form-helper?era=heisei&era_year=2#conversion-result",
        ),
        (
            match lang {
                ReaderLang::Ja => "昭和64年 → 1989年",
                ReaderLang::ZhHans => "昭和 64 年 → 1989 年",
                ReaderLang::En => "Showa 64 → 1989",
            },
            "/tools/form-helper?era=showa&era_year=64#conversion-result",
        ),
    ]);

    let tab_href = |form_id: &str| {
        build_query_url(
            "/tools/form-helper",
            &[
                ("form", form_id),
                ("mode", &raw_mode),
                ("western_year", &raw_wy),
                ("month", &mo_val),
                ("day", &dy_val),
                ("era", &raw_era),
                ("era_year", &raw_ey),
            ],
        )
    };

    let all_forms_href = tab_href("all");
    let mut form_tabs_html = format!(
        r#"<a class="filter-chip{}" href="{all_forms_href}">{}</a>"#,
        if sel_form == "all" || sel_form.is_empty() {
            r#" active" aria-current="page"#
        } else {
            ""
        },
        match lang {
            ReaderLang::ZhHans => "全部 5 种表格",
            ReaderLang::Ja => "全 5 種類の書類",
            ReaderLang::En => "All 5 forms",
        },
    );
    if let Some(tabs) = payload.get("form_tabs").and_then(Value::as_array) {
        for t in tabs {
            let tid = str_at(t, "id");
            let active = if sel_form == tid {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            let href = tab_href(tid);
            let tab_title = ds
                .and_then(|d| d.forms.get(tid))
                .map(|x| x.title.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| str_at(t, "title"));
            form_tabs_html.push_str(&format!(
                r#"<a class="filter-chip{active}" href="{href}">{}</a>"#,
                esc(tab_title),
            ));
        }
    }

    let mut forms_html = String::new();
    if let Some(forms) = payload.get("forms").and_then(Value::as_array) {
        for f in forms {
            forms_html.push_str(&render_paper_form_sheet(f));
        }
    }

    let mut ref_rows = String::new();
    if let Some(rows) = payload.get("quick_reference").and_then(Value::as_array) {
        for r in rows {
            ref_rows.push_str(&format!(
                r#"<div class="breakdown-row">
                  <div><strong>{}</strong> <span class="meta">({})</span><div class="meta">{}</div></div>
                  <span lang="ja"><strong>{}</strong></span>
                </div>"#,
                u64_at(r, "western_year"),
                esc(str_at(r, "abbr")),
                esc(str_at(r, "note")),
                esc(str_at(r, "wareki_ja")),
            ));
        }
    }

    let err_html = render_error_banner(error);
    let (page_title, page_lead) = i18n::localized_tool_title_summary("form-helper", lang).unwrap_or((
        "Wareki era converter & Japanese paper-form helper",
        "Convert exact Western dates and Japanese eras (Meiji through Reiwa, including transition dates and 元年) and read field-by-field guides for Japan\u{2019}s 5 most common government forms.",
    ));
    let (priv_lbl, h_w2j, l_wy, l_mo, l_dy, ph_mo, ph_dy, h_j2w, l_era, l_ey, cheat_lbl, forms_h2) =
        match lang {
            ReaderLang::Ja => (
                "プライバシー注意：",
                "西暦 &rarr; 和暦",
                "西暦年（1868〜2100）",
                "月（任意・1〜12）",
                "日（任意・1〜31）",
                "月",
                "日",
                "和暦 &rarr; 西暦",
                "元号",
                "和暦の年（元年は 1）",
                "西暦・和暦 早見表（1980年〜2026年）",
                "日本の主要公的申請書 5種類の記入項目ガイド",
            ),
            ReaderLang::ZhHans => (
                "隐私提示：",
                "西历 &rarr; 和历",
                "西历年份（1868–2100）",
                "月（选填，1–12）",
                "日（选填，1–31）",
                "月",
                "日",
                "和历 &rarr; 西历",
                "日本年号（元号）",
                "年号年份（元年填 1）",
                "和历速查对照表（1980–2026）",
                "日本 5 种常见行政申请表逐项填写指南",
            ),
            ReaderLang::En => (
                "Privacy note:",
                "Western &rarr; Wareki",
                "Western year (1868–2100)",
                "Month (optional, 1–12)",
                "Day (optional, 1–31)",
                "MM",
                "DD",
                "Wareki &rarr; Western",
                "Japanese era",
                "Era year (1 for 元年)",
                "Quick Wareki reference table (1980&ndash;2026)",
                "Annotated field-by-field guides for key Japanese government forms",
            ),
        };

    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>

      <div class="notice notice-amber"><div><strong>{priv_lbl}</strong> {disclaimer}</div></div>
      {err_html}

      <div class="panel wareki-card" id="conversion-result">
        {conv_html}
        <div class="wareki-forms">
          <form method="GET" action="/tools/form-helper#conversion-result" class="wareki-inline-form" autocomplete="off" data-form-type="other">
            <input type="hidden" name="mode" value="western_to_wareki" />
            {form_hidden}
            <span class="wareki-form-lbl">{h_w2j}</span>
            <div class="wareki-inputs">
              <input id="fh-wy" name="western_year" type="number" min="1868" max="2100" step="1" value="{wy_val}" required aria-label="{l_wy}" class="wareki-in-yr" autocomplete="off" data-form-type="other" />
              <input id="fh-mo" name="month" type="number" min="1" max="12" step="1" value="{mo_val}" placeholder="{ph_mo}" aria-label="{l_mo}" class="wareki-in-sm" autocomplete="off" data-form-type="other" />
              <input id="fh-dy" name="day" type="number" min="1" max="31" step="1" value="{dy_val}" placeholder="{ph_dy}" aria-label="{l_dy}" class="wareki-in-sm" autocomplete="off" data-form-type="other" />
              <button type="submit" class="btn btn-primary btn-sm">{btn_wareki}</button>
            </div>
          </form>

          <form method="GET" action="/tools/form-helper#conversion-result" class="wareki-inline-form" autocomplete="off" data-form-type="other">
            <input type="hidden" name="mode" value="wareki_to_western" />
            {form_hidden}
            <span class="wareki-form-lbl">{h_j2w}</span>
            <div class="wareki-inputs">
              <select id="fh-era" name="era" aria-label="{l_era}" class="wareki-in-era" autocomplete="off" data-form-type="other">
                <option value="reiwa"{e_r}>令和 Reiwa (2019&ndash;)</option>
                <option value="heisei"{e_h}>平成 Heisei (1989&ndash;2019)</option>
                <option value="showa"{e_s}>昭和 Showa (1926&ndash;1989)</option>
                <option value="taisho"{e_t}>大正 Taisho (1912&ndash;1926)</option>
                <option value="meiji"{e_m}>明治 Meiji (1868&ndash;1912)</option>
              </select>
              <input id="fh-ey" name="era_year" type="number" min="1" max="82" step="1" value="{ey_val}" required aria-label="{l_ey}" class="wareki-in-sm" autocomplete="off" data-form-type="other" />
              <button type="submit" class="btn btn-primary btn-sm">{btn_western}</button>
            </div>
          </form>
        </div>
        {quick_chips}
      </div>

      <details class="disclosure">
        <summary>{cheat_lbl}</summary>
        <div class="breakdown-list">{ref_rows}</div>
      </details>

      <section class="stack">
        <h2>{forms_h2}</h2>
        <nav class="filter-bar" aria-label="{aria_form_select}">{form_tabs_html}</nav>
        {forms_html}
      </section>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        aria_form_select = esc(ui.aria_form_select),
        btn_wareki = esc(ui.extras_form_helper_btn_to_wareki),
        btn_western = esc(ui.extras_form_helper_btn_to_western),
        disclaimer = esc(disclaimer),
        wy_val = esc(&wy_val),
        mo_val = esc(&mo_val),
        dy_val = esc(&dy_val),
        ey_val = esc(&ey_val),
        e_r = selected_attr(era_val == "reiwa"),
        e_h = selected_attr(era_val == "heisei"),
        e_s = selected_attr(era_val == "showa"),
        e_t = selected_attr(era_val == "taisho"),
        e_m = selected_attr(era_val == "meiji"),
    );

    Ok(layout_with_desc(
        page_title,
        "tools",
        "",
        "",
        viewer,
        Some(page_lead),
        &body,
    ))
}
