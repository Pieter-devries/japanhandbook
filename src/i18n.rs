//! Reader-language (`ReaderLang`) internationalization layer for JapanHandbook.
//!
//! JapanHandbook distinguishes two languages cleanly:
//! - **Country / Counter language (`ja`)**: Japanese official terms, counter phrases,
//!   ward names, and municipal search queries remain Japanese (`lang="ja"`).
//! - **Reader language (`ReaderLang`)**: The language the resident reads in — currently
//!   English (`en`) and Simplified Chinese (`zh-Hans`), structured so adding Traditional
//!   Chinese (`zh-Hant`), Korean (`ko`), Vietnamese (`vi`), etc. requires only:
//!   1. Adding a variant to [`ReaderLang`] and a corresponding [`UiStrings`] table.
//!   2. Adding localized values keyed by BCP-47 code (`"zh-Hans"`, `"ko"`, ...) in
//!      `data_sources/local_query_glosses.json` and runtime `translations/<code>/overlay.json`.

use serde::Deserialize;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReaderLang {
    #[default]
    En,
    Ja,
    ZhHans,
}

impl ReaderLang {
    /// BCP-47 code used in `<html lang="...">`, `Content-Language`, `?lang=`,
    /// `jp_lang` cookies, and localized JSON maps.
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ja => "ja",
            Self::ZhHans => "zh-Hans",
        }
    }

    /// Human-readable native language label for UI switchers and footers.
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ja => "日本語",
            Self::ZhHans => "简体中文",
        }
    }

    /// All currently enabled reader languages. Because multiple languages are enabled,
    /// the footer renders a zero-JS `/set-lang` language switcher automatically.
    pub const fn supported() -> &'static [Self] {
        &[Self::En, Self::Ja, Self::ZhHans]
    }

    /// Parses a BCP-47 tag or language prefix (e.g. `"en"`, `"ja"`, `"ja-JP"`, `"zh-CN"`, `"zh-Hans"`).
    pub fn from_code(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
        if norm == "en" || norm.starts_with("en-") {
            return Some(Self::En);
        }
        if norm == "ja" || norm.starts_with("ja-") {
            return Some(Self::Ja);
        }
        if matches!(
            norm.as_str(),
            "zh" | "zh-cn" | "zh-sg" | "zh-hans" | "zh-hans-cn" | "zh-hans-sg"
        ) {
            return Some(Self::ZhHans);
        }
        None
    }

    /// Resolves the active reader language in deterministic priority order:
    /// 1. Explicit query parameter (`?lang=`)
    /// 2. Persisted `jp_lang` cookie
    /// 3. `Accept-Language` HTTP header (respecting q-order / left-to-right preference)
    /// 4. Default (`ReaderLang::En`)
    pub fn resolve(
        query_lang: Option<&str>,
        cookie_lang: Option<&str>,
        accept_lang: Option<&str>,
    ) -> Self {
        if let Some(lang) = query_lang.and_then(Self::from_code) {
            return lang;
        }
        if let Some(lang) = cookie_lang.and_then(Self::from_code) {
            return lang;
        }
        if let Some(header) = accept_lang {
            let mut candidates: Vec<(f32, usize, Self)> = Vec::new();
            for (idx, part) in header.split(',').enumerate() {
                let mut segs = part.trim().split(';');
                let Some(tag) = segs.next() else { continue };
                let Some(lang) = Self::from_code(tag) else {
                    continue;
                };
                let mut q = 1.0f32;
                for param in segs {
                    if let Some(val) = param.trim().strip_prefix("q=") {
                        if let Ok(parsed) = val.trim().parse::<f32>() {
                            q = parsed.clamp(0.0, 1.0);
                        }
                    }
                }
                if q > 0.0 {
                    candidates.push((q, idx, lang));
                }
            }
            candidates.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(&b.1))
            });
            if let Some((_, _, best)) = candidates.first() {
                return *best;
            }
        }
        Self::default()
    }
}

thread_local! {
    static ACTIVE_READER_LANG: Cell<ReaderLang> = const { Cell::new(ReaderLang::En) };
}

struct LangResetGuard(ReaderLang);

impl Drop for LangResetGuard {
    fn drop(&mut self) {
        ACTIVE_READER_LANG.with(|cell| cell.set(self.0));
    }
}

/// Runs `f` with the thread-local active [`ReaderLang`] set for the duration of an HTTP request.
pub fn with_reader_lang<R>(lang: ReaderLang, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_READER_LANG.with(|cell| {
        let old = cell.get();
        cell.set(lang);
        old
    });
    let _guard = LangResetGuard(prev);
    f()
}

/// Returns the active [`ReaderLang`] for the current synchronous request (defaults to English).
pub fn current_reader_lang() -> ReaderLang {
    ACTIVE_READER_LANG.with(Cell::get)
}

/// Resolves a localized string map (`"en"`, `"zh-Hans"`, ...) with automatic fallback to English
/// and finally `fallback`.
pub fn resolve_localized<'a>(
    map: &'a BTreeMap<String, String>,
    lang: ReaderLang,
    fallback: &'a str,
) -> &'a str {
    if let Some(val) = map.get(lang.code()).map(String::as_str) {
        if !val.trim().is_empty() {
            return val;
        }
    }
    if let Some(en) = map.get("en").map(String::as_str) {
        if !en.trim().is_empty() {
            return en;
        }
    }
    fallback
}

/// Typed UI catalog for shared navigation, guide sections, city context, and search helpers.
pub struct UiStrings {
    pub brand_sub: &'static str,
    pub nav_guides: &'static str,
    pub nav_areas: &'static str,
    pub nav_tools: &'static str,
    pub nav_scam_check: &'static str,
    pub nav_scam_short: &'static str,
    pub nav_ask_us: &'static str,
    pub nav_ask_short: &'static str,
    pub nav_sign_in: &'static str,
    pub nav_account: &'static str,
    pub header_search_placeholder: &'static str,
    pub header_search_aria: &'static str,
    pub footer_tagline: &'static str,
    pub footer_license: &'static str,
    pub footer_reader_lang_label: &'static str,
    pub theme_label: &'static str,
    pub theme_auto: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub footer_city_label: &'static str,
    pub footer_city_not_set: &'static str,
    pub footer_city_choose: &'static str,
    pub footer_city_change: &'static str,
    pub footer_city_clear: &'static str,
    pub footer_link_checklist: &'static str,
    pub footer_link_calendar: &'static str,
    pub footer_link_phrases: &'static str,
    pub footer_link_packets: &'static str,
    pub footer_link_compare: &'static str,
    pub footer_link_vault: &'static str,
    pub footer_link_about: &'static str,
    pub footer_link_contribute: &'static str,
    pub footer_link_review: &'static str,
    pub footer_emerg_police: &'static str,
    pub footer_emerg_fire: &'static str,
    pub footer_emerg_consumer: &'static str,
    pub footer_dev_prefix: &'static str,
    pub footer_dev_developers: &'static str,
    pub footer_dev_full_text: &'static str,
    pub footer_dev_api: &'static str,
    pub city_desk_saved_label: &'static str,
    pub city_desk_area_hub: &'static str,
    pub city_desk_change: &'static str,
    pub city_desk_english_desk: &'static str,
    pub city_prompt_set: &'static str,
    pub home_page_title: &'static str,
    pub home_hero_title: &'static str,
    pub home_hero_lead: &'static str,
    pub home_search_placeholder: &'static str,
    pub home_search_btn: &'static str,
    pub home_start_situation: &'static str,
    pub home_journeys_meta: &'static str,
    pub home_browse_by_topic: &'static str,
    pub home_scam_title: &'static str,
    pub home_scam_body: &'static str,
    pub home_util_checklist_title: &'static str,
    pub home_util_checklist_desc: &'static str,
    pub home_util_checklist_link: &'static str,
    pub home_util_tools_title: &'static str,
    pub home_util_tools_desc: &'static str,
    pub home_util_tools_link1: &'static str,
    pub home_util_tools_link2: &'static str,
    pub home_util_packets_title: &'static str,
    pub home_util_packets_desc: &'static str,
    pub home_util_packets_link: &'static str,
    pub home_util_areas_title: &'static str,
    pub home_util_areas_desc: &'static str,
    pub home_util_areas_link1: &'static str,
    pub home_util_areas_link2: &'static str,
    pub journey_back_home: &'static str,
    pub journey_eyebrow: &'static str,
    pub journey_build_checklist_btn: &'static str,
    pub journey_deadlines_btn: &'static str,
    pub guides_all_title: &'static str,
    pub guides_view_topic: &'static str,
    pub guides_other_topics: &'static str,
    pub guides_search_placeholder: &'static str,
    pub guides_view_compact: &'static str,
    pub guides_view_cards: &'static str,
    pub guides_view_density_aria: &'static str,
    pub guides_most_used: &'static str,
    pub guides_jump_topics: &'static str,
    pub guides_back_top: &'static str,
    pub guides_filter_clear: &'static str,
    pub guides_search_site_link: &'static str,
    pub tools_page_title: &'static str,
    pub tools_page_lead: &'static str,
    pub tools_sec_money_title: &'static str,
    pub tools_sec_health_title: &'static str,
    pub tools_sec_plan_title: &'static str,
    pub packets_page_title: &'static str,
    pub guide_bilingual_notice: &'static str,
    pub guide_how_it_works: &'static str,
    pub guide_check_local_rules: &'static str,
    pub guide_real_examples: &'static str,
    pub guide_watch_out: &'static str,
    pub guide_words_to_know: &'static str,
    pub guide_step_by_step: &'static str,
    pub guide_read_next: &'static str,
    pub guide_on_this_page: &'static str,
    pub guide_official_sources: &'static str,
    pub guide_at_a_glance: &'static str,
    pub guide_show_at_counter: &'static str,
    pub guide_official_portals_label: &'static str,
    pub guide_search_city_terms_label: &'static str,
    pub guide_search_city_terms_hint: &'static str,
    pub checklist_search_hint_aria: &'static str,
    pub skip_to_content: &'static str,
    pub back_all_tools: &'static str,
    pub back_all_guides: &'static str,
    pub back_to_guide: &'static str,
    pub back_to_phrasebook: &'static str,
    pub filter_all: &'static str,
    pub filter_reset: &'static str,
    pub reset_btn: &'static str,
    pub search_btn: &'static str,
    pub checked_prefix: &'static str,
    pub search_showing_for: &'static str,
    pub search_instead_for: &'static str,
    pub search_related: &'static str,
    pub search_in_section: &'static str,
    pub search_empty_prefix: &'static str,
    pub search_empty_suffix: &'static str,
    pub search_ask_us_btn: &'static str,
    pub guide_sources_unit: &'static str,
    pub guide_phrases_unit: &'static str,
    pub guide_glance_say: &'static str,
    pub guide_glance_traps_prefix: &'static str,
    pub guide_glance_traps_suffix: &'static str,
    pub guide_glance_checklist: &'static str,
    pub guide_glance_jump_steps: &'static str,
    pub guide_examples_unit: &'static str,
    pub guide_search_all_phrases: &'static str,
    pub guide_rail_city_hall_title: &'static str,
    pub guide_rail_city_hall_btn: &'static str,
    pub guide_rail_scam_title: &'static str,
    pub guide_rail_scam_body: &'static str,
    pub guide_rail_scam_btn: &'static str,
    pub tools_sec_money_sub: &'static str,
    pub tools_sec_health_sub: &'static str,
    pub tools_sec_plan_sub: &'static str,
    pub badge_new: &'static str,
    pub badge_nothing_saved: &'static str,
    pub badge_shareable_url: &'static str,
    pub badge_printable: &'static str,
    pub areas_page_title: &'static str,
    pub areas_page_lead: &'static str,
    pub areas_compare_btn: &'static str,
    pub areas_set_city: &'static str,
    pub areas_saved_city: &'static str,
    pub areas_view_hub: &'static str,
    pub areas_city_hall: &'static str,
    pub areas_english_support: &'static str,
    pub areas_local_services: &'static str,
    pub packets_lead_suffix: &'static str,
    pub packet_where_to_go: &'static str,
    pub packet_deadline: &'static str,
    pub packet_fee: &'static str,
    pub packet_est_time: &'static str,
    pub packet_what_to_bring: &'static str,
    pub packet_phrases_title: &'static str,
    pub packet_read_full_guide: &'static str,
    pub scam_page_title: &'static str,
    pub scam_step1_heading: &'static str,
    pub scam_step1_lead: &'static str,
    pub scam_free_label: &'static str,
    pub scam_check_btn: &'static str,
    pub scam_start_new: &'static str,
    pub scam_change_answers: &'static str,
    pub counter_header_hint: &'static str,
    pub counter_prev: &'static str,
    pub counter_next: &'static str,
    pub requests_page_title: &'static str,
    pub requests_page_lead: &'static str,
    pub requests_suggest_title: &'static str,
    pub requests_list_title: &'static str,
    pub requests_sort_votes: &'static str,
    pub requests_sort_recent: &'static str,
    pub requests_send_btn: &'static str,
    pub requests_sign_in_upvote: &'static str,
    pub auth_sign_in_title: &'static str,
    pub auth_sign_in_lead: &'static str,
    pub auth_register_title: &'static str,
    pub auth_register_lead: &'static str,
    pub auth_email_label: &'static str,
    pub auth_password_label: &'static str,
    pub auth_display_name_label: &'static str,
    pub auth_sign_in_btn: &'static str,
    pub auth_create_btn: &'static str,
    pub error_back_home: &'static str,
    pub error_browse_guides: &'static str,
    pub error_open_tools: &'static str,
    pub error_heading_404: &'static str,
    pub error_heading_422: &'static str,
    pub error_heading_generic: &'static str,
    pub extras_furusato_btn: &'static str,
    pub extras_take_home_btn: &'static str,
    pub extras_movein_btn: &'static str,
    pub extras_decode_btn: &'static str,
    pub extras_check_btn: &'static str,
    pub extras_phrases_title: &'static str,
    pub extras_phrases_eyebrow: &'static str,
    pub extras_calendar_title: &'static str,
    pub extras_calendar_eyebrow: &'static str,
    pub extras_calendar_dl_annual: &'static str,
    pub extras_calendar_dl_annual_note: &'static str,
    pub extras_calendar_all: &'static str,
    pub extras_calendar_annual: &'static str,
    pub extras_calendar_life_events: &'static str,
    pub extras_calendar_apply_btn: &'static str,
    pub extras_checklist_title: &'static str,
    pub extras_checklist_eyebrow: &'static str,
    pub extras_checklist_edit_profile: &'static str,
    pub extras_checklist_start_over: &'static str,
    pub extras_compare_title: &'static str,
    pub extras_compare_eyebrow: &'static str,
    pub extras_compare_back: &'static str,
    pub extras_form_helper_btn_to_wareki: &'static str,
    pub extras_form_helper_btn_to_western: &'static str,
    pub aria_primary_nav: &'static str,
    pub aria_mobile_nav: &'static str,
    pub aria_breadcrumb: &'static str,
    pub aria_filter_topic: &'static str,
    pub aria_guides_in_topic: &'static str,
    pub aria_on_this_page_sources: &'static str,
    pub aria_filter_prefecture: &'static str,
    pub aria_sort_requests: &'static str,
    pub aria_jp_msg_send: &'static str,
    pub aria_formal_jp_notice: &'static str,
    pub aria_jp_notice_tpl: &'static str,
    pub aria_new_api_key: &'static str,
    pub aria_calc_mode: &'static str,
    pub aria_jp_negotiation_msg: &'static str,
    pub aria_mail_search: &'static str,
    pub aria_mail_filter_cat: &'static str,
    pub aria_phrase_filter: &'static str,
    pub aria_phrase_search: &'static str,
    pub aria_deadline_type: &'static str,
    pub aria_cal_filter_cat: &'static str,
    pub aria_mark_complete_prefix: &'static str,
    pub aria_med_search: &'static str,
    pub aria_med_filter_verdict: &'static str,
    pub aria_med_filter_cat: &'static str,
    pub aria_form_select: &'static str,
}

const STRINGS_EN: UiStrings = UiStrings {
    brand_sub: "日本生活ハンドブック · Kanto & Kansai",
    nav_guides: "Guides",
    nav_areas: "Areas",
    nav_tools: "Tools",
    nav_scam_check: "Scam check",
    nav_scam_short: "Scam check",
    nav_ask_us: "Ask us",
    nav_ask_short: "Ask",
    nav_sign_in: "Sign in",
    nav_account: "Account",
    header_search_placeholder: "Search, e.g. daycare, 確定申告",
    header_search_aria: "Search JapanHandbook",
    footer_tagline: "JapanHandbook · General info, not legal or tax advice.",
    footer_license: "Apache-2.0 / CC BY-SA 4.0",
    footer_reader_lang_label: "Reader language",
    theme_label: "Appearance",
    theme_auto: "Auto",
    theme_light: "Light",
    theme_dark: "Dark",
    footer_city_label: "My city",
    footer_city_not_set: "Not set",
    footer_city_choose: "Choose city",
    footer_city_change: "Change",
    footer_city_clear: "Clear",
    footer_link_checklist: "My checklist",
    footer_link_calendar: "Resident calendar",
    footer_link_phrases: "Phrasebook",
    footer_link_packets: "Counter packets",
    footer_link_compare: "Compare wards",
    footer_link_vault: "Private vault",
    footer_link_about: "About & policy",
    footer_link_contribute: "Suggest an edit",
    footer_link_review: "Review queue",
    footer_emerg_police: "police",
    footer_emerg_fire: "fire & ambulance",
    footer_emerg_consumer: "consumer hotline",
    footer_dev_prefix: "Developers:",
    footer_dev_developers: "Docs",
    footer_dev_full_text: "Full",
    footer_dev_api: "OpenAPI",
    city_desk_saved_label: "Your saved city",
    city_desk_area_hub: "Area hub",
    city_desk_change: "Change",
    city_desk_english_desk: "English desk",
    city_prompt_set: "Set your city to fill in local search terms automatically",
    home_page_title: "Guides for living in Japan",
    home_hero_title: "Life in Japan, explained clearly.",
    home_hero_lead: "Practical guides for foreign residents in Japan, checked against official government sources.",
    home_search_placeholder: "Search, e.g. daycare, 確定申告, deposit…",
    home_search_btn: "Search",
    home_start_situation: "Start with your situation",
    home_journeys_meta: "Step-by-step guide lists for major life events",
    home_browse_by_topic: "Browse by topic",
    home_scam_title: "Check a quote, lease, mover, job offer, or message",
    home_scam_body: "Verify claims against Japanese consumer law and generate a Japanese reply template.",
    home_util_checklist_title: "Build my checklist",
    home_util_checklist_desc: "Guides, City Hall packets, and deadlines matched to your household.",
    home_util_checklist_link: "Just moved starter",
    home_util_tools_title: "Checkers & calculators",
    home_util_tools_desc: "Take-home pay, move-in cash, Japanese mail decoder, PR points, tax residency & loans.",
    home_util_tools_link1: "Take-home pay",
    home_util_tools_link2: "Mail decoder",
    home_util_packets_title: "City Hall & phrases",
    home_util_packets_desc: "16 printable counter sheets and 463 Japanese terms with full-screen counter cards.",
    home_util_packets_link: "Phrasebook (463)",
    home_util_areas_title: "Ward hubs & calendar",
    home_util_areas_desc: "13 Kanto & Kansai city offices, side-by-side comparison, and .ics civic deadlines.",
    home_util_areas_link1: "Compare wards",
    home_util_areas_link2: "Calendar (.ics)",
    journey_back_home: "Back to home",
    journey_eyebrow: "Step-by-step guide",
    journey_build_checklist_btn: "Build my checklist",
    journey_deadlines_btn: "Deadlines & .ics",
    guides_all_title: "All guides",
    guides_view_topic: "View topic",
    guides_other_topics: "Other topics",
    guides_search_placeholder: "Filter guides (e.g. daycare, deposit, 確定申告)...",
    guides_view_compact: "Compact",
    guides_view_cards: "Summaries",
    guides_view_density_aria: "View density",
    guides_most_used: "Most used",
    guides_jump_topics: "Topics",
    guides_back_top: "Back to top",
    guides_filter_clear: "Clear",
    guides_search_site_link: "Search tools & areas",
    tools_page_title: "Checkers & calculators",
    tools_page_lead: "Calculators, letter and medicine checkers, and printable City Hall sheets.",
    tools_sec_money_title: "Money, tax & housing",
    tools_sec_health_title: "Health, visas, forms & protection",
    tools_sec_plan_title: "Personal plan, calendar & City Hall",
    packets_page_title: "Take this to City Hall",
    guide_bilingual_notice: "",
    guide_how_it_works: "How it works in Japan",
    guide_check_local_rules: "Check the rules in your city",
    guide_real_examples: "Real examples from Kanto",
    guide_watch_out: "Watch out for",
    guide_words_to_know: "Words to know",
    guide_step_by_step: "Step by step",
    guide_read_next: "What to read next",
    guide_on_this_page: "On this page",
    guide_official_sources: "Official sources",
    guide_at_a_glance: "At a glance",
    guide_show_at_counter: "Show at counter",
    guide_official_portals_label: "Official online lookup",
    guide_search_city_terms_label: "Search official Japanese pages",
    guide_search_city_terms_hint: "Tap a term to search Google in Japanese (add your city or ward name to narrow results).",
    checklist_search_hint_aria: "Search in Japanese on Google",
    skip_to_content: "Skip to main content",
    back_all_tools: "All tools",
    back_all_guides: "All guides",
    back_to_guide: "Back to guide",
    back_to_phrasebook: "Back to phrasebook",
    filter_all: "All",
    filter_reset: "Reset filters",
    reset_btn: "Reset",
    search_btn: "Search",
    checked_prefix: "Checked",
    search_showing_for: "Showing results for",
    search_instead_for: "Search instead for",
    search_related: "Related",
    search_in_section: "In",
    search_empty_prefix: "We don\u{2019}t have a guide on",
    search_empty_suffix: "yet.",
    search_ask_us_btn: "Ask us to write one",
    guide_sources_unit: "official sources",
    guide_phrases_unit: "counter phrases",
    guide_glance_say: "Say at the counter",
    guide_glance_traps_prefix: "See all",
    guide_glance_traps_suffix: "traps",
    guide_glance_checklist: "Action checklist",
    guide_glance_jump_steps: "Jump to step-by-step",
    guide_examples_unit: "Kanto examples",
    guide_search_all_phrases: "Search all terms in Phrasebook",
    guide_rail_city_hall_title: "Going to City Hall?",
    guide_rail_city_hall_btn: "Open counter packet",
    guide_rail_scam_title: "Got a quote for this?",
    guide_rail_scam_body: "Check a contract, quote or message against Japanese consumer law.",
    guide_rail_scam_btn: "Check it",
    tools_sec_money_sub: "Take-home pay, upfront apartment cash, loan comparisons, move-out bills, and 5-year tax status.",
    tools_sec_health_sub: "Check overseas medicines before flying, decode Japanese letters and paper forms, score PR points, and audit quotes.",
    tools_sec_plan_sub: "Tailored checklists, exportable statutory deadlines, bilingual phrase cards, and printable visit sheets.",
    badge_new: "New",
    badge_nothing_saved: "Nothing saved",
    badge_shareable_url: "Shareable URL",
    badge_printable: "Printable",
    areas_page_title: "Ward & city hubs",
    areas_page_lead: "City hall addresses, English consultation desks, and local rules.",
    areas_compare_btn: "Compare wards side-by-side",
    areas_set_city: "Set as my city",
    areas_saved_city: "Your saved city",
    areas_view_hub: "View hub",
    areas_city_hall: "City hall",
    areas_english_support: "English & multilingual support",
    areas_local_services: "Local services & rules",
    packets_lead_suffix: "printable visit sheets with what to bring, deadlines, and Japanese phrases to show at the counter.",
    packet_where_to_go: "Where to go",
    packet_deadline: "Deadline",
    packet_fee: "Typical fee",
    packet_est_time: "Estimated time",
    packet_what_to_bring: "What to bring",
    packet_phrases_title: "Phrases to show at the counter",
    packet_read_full_guide: "Read the full guide",
    scam_page_title: "Am I being scammed?",
    scam_step1_heading: "What\u{2019}s happening?",
    scam_step1_lead: "Select the situation closest to yours to check applicable Japanese consumer law.",
    scam_free_label: "Other situation — describe what happened",
    scam_check_btn: "Check it",
    scam_start_new: "Start a new check",
    scam_change_answers: "Change my answers",
    counter_header_hint: "Show at counter",
    counter_prev: "Previous",
    counter_next: "Next phrase",
    requests_page_title: "Ask us to cover a topic",
    requests_page_lead: "Missing a topic? Submit a request to have it researched from official sources and added to the handbook.",
    requests_suggest_title: "Suggest a topic",
    requests_list_title: "Questions from residents",
    requests_sort_votes: "Most wanted",
    requests_sort_recent: "Newest",
    requests_send_btn: "Send question",
    requests_sign_in_upvote: "Sign in to upvote",
    auth_sign_in_title: "Sign in",
    auth_sign_in_lead: "Sign in to upvote topics, suggest cited guide updates, or manage personal API keys.",
    auth_register_title: "Create an account",
    auth_register_lead: "Vote on topics, propose official-source guide edits, and generate keys for the desktop vault tool.",
    auth_email_label: "Email address",
    auth_password_label: "Password",
    auth_display_name_label: "Display name (optional)",
    auth_sign_in_btn: "Sign in",
    auth_create_btn: "Create account",
    error_back_home: "Back to home",
    error_browse_guides: "Browse all guides",
    error_open_tools: "Open tools",
    error_heading_404: "Page not found",
    error_heading_422: "Personal ID numbers are not accepted",
    error_heading_generic: "Something went wrong",
    extras_furusato_btn: "Calculate safe limit",
    extras_take_home_btn: "Calculate take-home pay",
    extras_movein_btn: "Estimate move-in cash",
    extras_decode_btn: "Decode",
    extras_check_btn: "Check",
    extras_phrases_title: "Japanese phrasebook & counter glossary",
    extras_phrases_eyebrow: "Bilingual Glossary",
    extras_calendar_title: "Japan resident calendar & statutory deadlines",
    extras_calendar_eyebrow: "Civic Deadlines & .ics",
    extras_calendar_dl_annual: "Download annual calendar (.ics)",
    extras_calendar_dl_annual_note: "Download annual dates (.ics) — enter a trigger date below for life-event .ics",
    extras_calendar_all: "All",
    extras_calendar_annual: "Annual",
    extras_calendar_life_events: "Life events",
    extras_calendar_apply_btn: "Apply filters & date",
    extras_checklist_title: "My Japan checklist",
    extras_checklist_eyebrow: "Personal Action Pack",
    extras_checklist_edit_profile: "Edit household profile",
    extras_checklist_start_over: "Start over",
    extras_compare_title: "Compare wards & cities",
    extras_compare_eyebrow: "Side-by-Side Comparison",
    extras_compare_back: "All Kanto areas",
    extras_form_helper_btn_to_wareki: "Convert to Wareki",
    extras_form_helper_btn_to_western: "Convert to Western",
    aria_primary_nav: "Primary",
    aria_mobile_nav: "Mobile",
    aria_breadcrumb: "Breadcrumb",
    aria_filter_topic: "Filter by topic",
    aria_guides_in_topic: "Guides in this topic",
    aria_on_this_page_sources: "On this page and official sources",
    aria_filter_prefecture: "Filter by prefecture",
    aria_sort_requests: "Sort requests",
    aria_jp_msg_send: "Japanese message to send",
    aria_formal_jp_notice: "Formal Japanese notice template",
    aria_jp_notice_tpl: "Japanese notice template",
    aria_new_api_key: "New personal API key",
    aria_calc_mode: "Calculation mode",
    aria_jp_negotiation_msg: "Japanese negotiation message",
    aria_mail_search: "Search Japanese mail notices",
    aria_mail_filter_cat: "Filter mail by category",
    aria_phrase_filter: "Filter phrases by situation or topic",
    aria_phrase_search: "Search Japanese phrasebook",
    aria_deadline_type: "Deadline type",
    aria_cal_filter_cat: "Filter calendar by category",
    aria_mark_complete_prefix: "Mark complete",
    aria_med_search: "Search medications",
    aria_med_filter_verdict: "Filter medications by rule verdict",
    aria_med_filter_cat: "Filter medications by category",
    aria_form_select: "Select a Japanese government form",
};

const STRINGS_ZH_HANS: UiStrings = UiStrings {
    brand_sub: "日本生活手册 · 关东・关西",
    nav_guides: "指南",
    nav_areas: "区域",
    nav_tools: "工具",
    nav_scam_check: "防骗自查",
    nav_scam_short: "防骗自查",
    nav_ask_us: "提问",
    nav_ask_short: "提问",
    nav_sign_in: "登录",
    nav_account: "账户",
    header_search_placeholder: "搜索，例如 保育園、確定申告",
    header_search_aria: "搜索 JapanHandbook",
    footer_tagline: "JapanHandbook · 仅供一般参考，不构成法律或税务建议",
    footer_license: "Apache-2.0 / CC BY-SA 4.0",
    footer_reader_lang_label: "阅读语言",
    theme_label: "外观",
    theme_auto: "自动",
    theme_light: "浅色",
    theme_dark: "深色",
    footer_city_label: "我的城市",
    footer_city_not_set: "未设置",
    footer_city_choose: "选择城市",
    footer_city_change: "更改",
    footer_city_clear: "清除",
    footer_link_checklist: "我的清单",
    footer_link_calendar: "居民法定日历",
    footer_link_phrases: "实用日语词典",
    footer_link_packets: "役所办事包",
    footer_link_compare: "对比各市区",
    footer_link_vault: "私人加密保险库",
    footer_link_about: "关于与编辑规范",
    footer_link_contribute: "提交修改建议",
    footer_link_review: "审核队列",
    footer_emerg_police: "报警",
    footer_emerg_fire: "火警与急救",
    footer_emerg_consumer: "消费者热线",
    footer_dev_prefix: "开发者:",
    footer_dev_developers: "文档",
    footer_dev_full_text: "全文",
    footer_dev_api: "OpenAPI",
    city_desk_saved_label: "已保存的城市",
    city_desk_area_hub: "区域主页",
    city_desk_change: "更改",
    city_desk_english_desk: "外语咨询窗口",
    city_prompt_set: "设置您所在的城市，自动填充本地搜索词",
    home_page_title: "日本生活实用指南",
    home_hero_title: "日本生活指南，清晰明了。",
    home_hero_lead: "面向关东与关西地区外籍居民的实用生活指南，每篇均对照日本政府官方来源核实。",
    home_search_placeholder: "搜索，例如 保育園、確定申告、押金…",
    home_search_btn: "搜索",
    home_start_situation: "按生活场景开始",
    home_journeys_meta: "针对人生重要节点的分步指南清单",
    home_browse_by_topic: "按主题浏览",
    home_scam_title: "担心报价单、租房合同、搬家公司、录用通知或可疑短信有陷阱？",
    home_scam_body: "回答几个简短问题，核对日本消费者保护法规并获取可直接发送的日语维权模板。",
    home_util_checklist_title: "生成我的清单",
    home_util_checklist_desc: "按家庭情况筛选指南、紧急窗口与截止日期。",
    home_util_checklist_link: "刚搬来起步清单",
    home_util_tools_title: "计算器与查询工具",
    home_util_tools_desc: "税后薪资、搬家初期费用、日语信件解码、永住积分、税务居民身份与房贷。",
    home_util_tools_link1: "税后薪资",
    home_util_tools_link2: "信件解码",
    home_util_packets_title: "役所办事包与常用语",
    home_util_packets_desc: "16 份可打印窗口清单与 463 条带全屏展示卡的日语词汇。",
    home_util_packets_link: "实用日语词典 (463)",
    home_util_areas_title: "区域主页与市政日历",
    home_util_areas_desc: "13 个关东・关西市区役所指南、横向对比与可导入的 .ics 截止日期日历。",
    home_util_areas_link1: "对比各区",
    home_util_areas_link2: "日历 (.ics)",
    journey_back_home: "返回首页",
    journey_eyebrow: "分步指南",
    journey_build_checklist_btn: "生成我的清单",
    journey_deadlines_btn: "截止日期与日历 (.ics)",
    guides_all_title: "全部指南",
    guides_view_topic: "查看主题",
    guides_other_topics: "其他主题",
    guides_search_placeholder: "筛选指南（例如：保育园、报税、押金）...",
    guides_view_compact: "紧凑列表",
    guides_view_cards: "摘要视图",
    guides_view_density_aria: "视图密度",
    guides_most_used: "常用指南",
    guides_jump_topics: "主题索引",
    guides_back_top: "返回顶部",
    guides_filter_clear: "清除",
    guides_search_site_link: "在全站搜索工具与地区",
    tools_page_title: "实用计算器与查询工具",
    tools_page_lead: "薪资税费计算、日语信件解码、药品入境查询与市政日历。",
    tools_sec_money_title: "薪资、税务与租房购房",
    tools_sec_health_title: "医疗、签证、表格与防骗",
    tools_sec_plan_title: "个人清单、市政日历与役所窗口",
    packets_page_title: "役所窗口办事清单",
    guide_bilingual_notice: "简体中文模式已开启：导航、章节标题、核心主题与本地日语搜索提示已切换为简体中文；详细法规条款与案例正文暂保持英文原文与官方日语，以确保准确无误。",
    guide_how_it_works: "日本全国规则说明",
    guide_check_local_rules: "查询所在市区规则",
    guide_real_examples: "关东地区实务案例",
    guide_watch_out: "注意事项与常见坑",
    guide_words_to_know: "实用日语词汇",
    guide_step_by_step: "分步办理流程",
    guide_read_next: "延伸阅读",
    guide_on_this_page: "本页目录",
    guide_official_sources: "官方来源",
    guide_at_a_glance: "重点速览",
    guide_show_at_counter: "窗口出示",
    guide_official_portals_label: "官方在线查询",
    guide_search_city_terms_label: "搜索日本官方页面",
    guide_search_city_terms_hint: "点击词条用日语在 Google 搜索（加上您所在的市区名可缩小范围）。",
    checklist_search_hint_aria: "在 Google 上用日语搜索",
    skip_to_content: "跳至主要内容",
    back_all_tools: "全部工具",
    back_all_guides: "全部指南",
    back_to_guide: "返回指南",
    back_to_phrasebook: "返回词典",
    filter_all: "全部",
    filter_reset: "重置筛选",
    reset_btn: "重置",
    search_btn: "搜索",
    checked_prefix: "核验日期",
    search_showing_for: "当前显示以下关键词结果：",
    search_instead_for: "改为精确搜索",
    search_related: "相关",
    search_in_section: "匹配章节",
    search_empty_prefix: "暂未收录关于",
    search_empty_suffix: "的指南。",
    search_ask_us_btn: "提交主题需求",
    guide_sources_unit: "个官方来源",
    guide_phrases_unit: "条窗口短语",
    guide_glance_say: "窗口常用日语",
    guide_glance_traps_prefix: "查看全部",
    guide_glance_traps_suffix: "条避坑提示",
    guide_glance_checklist: "行动速览",
    guide_glance_jump_steps: "跳至分步流程",
    guide_examples_unit: "个关东案例",
    guide_search_all_phrases: "在词典中搜索全部词条",
    guide_rail_city_hall_title: "要去市区役所办事？",
    guide_rail_city_hall_btn: "打开办事清单",
    guide_rail_scam_title: "拿不准合同或报价？",
    guide_rail_scam_body: "对照日本消费者保护法规检查合同、报价单或可疑信息。",
    guide_rail_scam_btn: "立即自查",
    tools_sec_money_sub: "税后薪资、租房初期费用、房贷利率对比、退租账单核查与 5 年税务居民身份。",
    tools_sec_health_sub: "赴日前核查海外处方药入境规则、解码日语信件与表格、计算永住积分、排查报价陷阱。",
    tools_sec_plan_sub: "定制家庭行动清单、导出法定日历 (.ics)、双语窗口词典与可打印役所办事包。",
    badge_new: "上新",
    badge_nothing_saved: "不保存数据",
    badge_shareable_url: "可分享链接",
    badge_printable: "可打印",
    areas_page_title: "市区役所指南",
    areas_page_lead: "役所地址、外语咨询窗口与本地办事规则。",
    areas_compare_btn: "横向对比各区",
    areas_set_city: "设为我的城市",
    areas_saved_city: "已保存的城市",
    areas_view_hub: "查看主页",
    areas_city_hall: "市区役所",
    areas_english_support: "外语与多语种咨询",
    areas_local_services: "本地服务与规则",
    packets_lead_suffix: "份可打印窗口办事清单，涵盖所需材料、法定时限与窗口出示日语。",
    packet_where_to_go: "办理窗口",
    packet_deadline: "法定时限",
    packet_fee: "参考费用",
    packet_est_time: "预计耗时",
    packet_what_to_bring: "所需材料",
    packet_phrases_title: "窗口出示日语",
    packet_read_full_guide: "阅读完整指南",
    scam_page_title: "防骗与合同自查",
    scam_step1_heading: "您遇到了什么情况？",
    scam_step1_lead: "选择最接近的场景，核查适用的日本消费者法律规则。",
    scam_free_label: "不确定分类？直接描述经过",
    scam_check_btn: "开始检查",
    scam_start_new: "开始新的检查",
    scam_change_answers: "修改我的回答",
    counter_header_hint: "窗口出示卡",
    counter_prev: "上一条",
    counter_next: "下一条",
    requests_page_title: "提交想了解的主题",
    requests_page_lead: "没找到需要的内容？告诉我们，我们将核查日本官方资料并补充进指南。",
    requests_suggest_title: "提交新主题",
    requests_list_title: "居民提问列表",
    requests_sort_votes: "最多人想看",
    requests_sort_recent: "最新提交",
    requests_send_btn: "提交问题",
    requests_sign_in_upvote: "登录并点赞",
    auth_sign_in_title: "登录",
    auth_sign_in_lead: "登录后可为问题投票、提交附官方来源的指南修改建议或管理个人 API 密钥。",
    auth_register_title: "注册账户",
    auth_register_lead: "注册后可投票、提交带官方来源的指南更新，并生成本地加密保险库 API 密钥。",
    auth_email_label: "电子邮箱",
    auth_password_label: "密码",
    auth_display_name_label: "显示名称（选填）",
    auth_sign_in_btn: "登录",
    auth_create_btn: "创建账户",
    error_back_home: "返回首页",
    error_browse_guides: "浏览全部指南",
    error_open_tools: "打开实用工具",
    error_heading_404: "未找到该页面",
    error_heading_422: "请勿提交个人编号（My Number）",
    error_heading_generic: "请求无法完成",
    extras_furusato_btn: "计算安全额度",
    extras_take_home_btn: "计算税后收入",
    extras_movein_btn: "估算搬家初期费用",
    extras_decode_btn: "解码信件",
    extras_check_btn: "查询药品",
    extras_phrases_title: "实用日语词典与窗口词汇",
    extras_phrases_eyebrow: "双语词典",
    extras_calendar_title: "日本居民法定日历与截止日期",
    extras_calendar_eyebrow: "法定日历与 .ics",
    extras_calendar_dl_annual: "下载年度日历 (.ics)",
    extras_calendar_dl_annual_note: "下载年度日历 (.ics) — 人生事件请在下方输入触发日期导出单条 .ics",
    extras_calendar_all: "全部",
    extras_calendar_annual: "年度固定",
    extras_calendar_life_events: "人生事件",
    extras_calendar_apply_btn: "应用筛选与日期",
    extras_checklist_title: "我的日本生活清单",
    extras_checklist_eyebrow: "个人行动包",
    extras_checklist_edit_profile: "修改家庭条件",
    extras_checklist_start_over: "重新开始",
    extras_compare_title: "各市区横向对比",
    extras_compare_eyebrow: "市区对比",
    extras_compare_back: "返回全部区域",
    extras_form_helper_btn_to_wareki: "转换为和历",
    extras_form_helper_btn_to_western: "转换为西历",
    aria_primary_nav: "主菜单",
    aria_mobile_nav: "移动菜单",
    aria_breadcrumb: "面包屑",
    aria_filter_topic: "按主题筛选",
    aria_guides_in_topic: "同主题指南",
    aria_on_this_page_sources: "本页目录与官方来源",
    aria_filter_prefecture: "按都道府县筛选",
    aria_sort_requests: "排序请求",
    aria_jp_msg_send: "发送用日语消息",
    aria_formal_jp_notice: "正式日语通知模板",
    aria_jp_notice_tpl: "日语通知模板",
    aria_new_api_key: "新个人 API 密钥",
    aria_calc_mode: "计算模式",
    aria_jp_negotiation_msg: "协商日语消息",
    aria_mail_search: "搜索日语信件与通知",
    aria_mail_filter_cat: "按类别筛选信件",
    aria_phrase_filter: "按场景或主题筛选短语",
    aria_phrase_search: "搜索实用日语词典",
    aria_deadline_type: "截止日期类型",
    aria_cal_filter_cat: "按类别筛选日历",
    aria_mark_complete_prefix: "标记为完成",
    aria_med_search: "搜索药品",
    aria_med_filter_verdict: "按管制结论筛选药品",
    aria_med_filter_cat: "按类别筛选药品",
    aria_form_select: "选择日本政府表格",
};

const STRINGS_JA: UiStrings = UiStrings {
    brand_sub: "日本生活ハンドブック · 関東・関西",
    nav_guides: "ガイド",
    nav_areas: "エリア",
    nav_tools: "ツール",
    nav_scam_check: "契約・詐欺チェック",
    nav_scam_short: "詐欺診断",
    nav_ask_us: "質問する",
    nav_ask_short: "質問",
    nav_sign_in: "ログイン",
    nav_account: "アカウント",
    header_search_placeholder: "検索（例：保育園、確定申告）",
    header_search_aria: "JapanHandbook を検索",
    footer_tagline: "JapanHandbook · 一般情報（法的・税務助言ではありません）",
    footer_license: "Apache-2.0 / CC BY-SA 4.0",
    footer_reader_lang_label: "表示言語",
    theme_label: "外観",
    theme_auto: "自動",
    theme_light: "ライト",
    theme_dark: "ダーク",
    footer_city_label: "マイ市区町村",
    footer_city_not_set: "未設定",
    footer_city_choose: "市区町村を選ぶ",
    footer_city_change: "変更",
    footer_city_clear: "解除",
    footer_link_checklist: "マイチェックリスト",
    footer_link_calendar: "手続きカレンダー",
    footer_link_phrases: "窓口フレーズ集",
    footer_link_packets: "役所手続きシート",
    footer_link_compare: "市区町村を比較",
    footer_link_vault: "暗号化ボルト",
    footer_link_about: "このサイトについて",
    footer_link_contribute: "修正を提案する",
    footer_link_review: "レビュー待ち一覧",
    footer_emerg_police: "警察",
    footer_emerg_fire: "消防・救急",
    footer_emerg_consumer: "消費者ホットライン",
    footer_dev_prefix: "開発者:",
    footer_dev_developers: "API文書",
    footer_dev_full_text: "全文",
    footer_dev_api: "OpenAPI",
    city_desk_saved_label: "設定中の市区町村",
    city_desk_area_hub: "エリアページ",
    city_desk_change: "変更",
    city_desk_english_desk: "外国人相談窓口",
    city_prompt_set: "お住まいの市区町村を設定すると、自治体検索キーワードが自動で反映されます",
    home_page_title: "日本の暮らしガイド",
    home_hero_title: "日本の暮らし手続きを、わかりやすく。",
    home_hero_lead: "関東に住む外国籍住民向けの実用ガイド。すべて日本政府・自治体の公式情報源に基づき確認済みです。",
    home_search_placeholder: "検索（例：保育園、確定申告、敷金…）",
    home_search_btn: "検索",
    home_start_situation: "ライフイベントから探す",
    home_journeys_meta: "人生の節目ごとのステップ別ガイド一覧",
    home_browse_by_topic: "テーマ別に探す",
    home_scam_title: "見積もり・賃貸・引越し・求人・不審メッセージに不安がありますか？",
    home_scam_body: "いくつかの質問に答えるだけで日本の消費者法ルールを確認でき、そのまま送れる日本語通知文も作成できます。",
    home_util_checklist_title: "マイチェックリスト作成",
    home_util_checklist_desc: "家族構成に合うガイド・優先窓口・法定締切を抽出します。",
    home_util_checklist_link: "引越し直後スターター",
    home_util_tools_title: "シミュレーター＆チェッカー",
    home_util_tools_desc: "手取り給与、賃貸初期費用、郵便物デコーダー、永住ポイント、5年税務区分、ローン比較。",
    home_util_tools_link1: "手取り給与",
    home_util_tools_link2: "郵便物デコーダー",
    home_util_packets_title: "役所シート＆フレーズ集",
    home_util_packets_desc: "印刷できる16種類の窓口シートと、全画面表示できる463語の日本語フレーズ集。",
    home_util_packets_link: "フレーズ集 (463)",
    home_util_areas_title: "市区町村ガイド＆カレンダー",
    home_util_areas_desc: "関東・関西13自治体の役所情報、横並び比較、.ics出力対応の法定手続きカレンダー。",
    home_util_areas_link1: "市区町村を比較",
    home_util_areas_link2: "カレンダー (.ics)",
    journey_back_home: "ホームへ戻る",
    journey_eyebrow: "ステップ別ガイド",
    journey_build_checklist_btn: "マイチェックリストを作成",
    journey_deadlines_btn: "締切・カレンダー (.ics)",
    guides_all_title: "すべてのガイド",
    guides_view_topic: "テーマを見る",
    guides_other_topics: "その他のテーマ",
    guides_search_placeholder: "ガイドを絞り込む（例：保育園、確定申告、敷金）…",
    guides_view_compact: "コンパクト",
    guides_view_cards: "要約付き",
    guides_view_density_aria: "表示密度の切り替え",
    guides_most_used: "よく読まれているガイド",
    guides_jump_topics: "テーマ別インデックス",
    guides_back_top: "先頭へ戻る",
    guides_filter_clear: "クリア",
    guides_search_site_link: "ツール・エリアも含めて検索",
    tools_page_title: "シミュレーター＆確認ツール",
    tools_page_lead: "手取り試算、郵便物解読、持ち込み薬チェック、法定カレンダー。",
    tools_sec_money_title: "お金・税金・住まい",
    tools_sec_health_title: "医療・ビザ・書類・消費者保護",
    tools_sec_plan_title: "チェックリスト・カレンダー・役所窓口",
    packets_page_title: "役所窓口へ持参するシート",
    guide_bilingual_notice: "日本語UIモード：ナビゲーション、見出し、ガイド概要、自治体検索キーワードを日本語で表示しています。各ガイドの本文詳細・英語解説は正確性を保つため原文と公式日本語を併記しています。",
    guide_how_it_works: "日本の全国ルール",
    guide_check_local_rules: "お住まいの市区町村ルールを調べる",
    guide_real_examples: "関東エリアの実務事例",
    guide_watch_out: "注意点・よくある落とし穴",
    guide_words_to_know: "知っておきたい日本語用語",
    guide_step_by_step: "手続きのステップ",
    guide_read_next: "次におすすめのガイド",
    guide_on_this_page: "このページの目次",
    guide_official_sources: "公式情報源",
    guide_at_a_glance: "要点まとめ",
    guide_show_at_counter: "窓口で見せる",
    guide_official_portals_label: "公式オンライン照会",
    guide_search_city_terms_label: "自治体の公式ページを検索",
    guide_search_city_terms_hint: "キーワードをタップするとGoogleで日本語検索できます（市区町村名を入れると絞り込めます）。",
    checklist_search_hint_aria: "Googleで日本語検索する",
    skip_to_content: "本文へスキップ",
    back_all_tools: "すべてのツール",
    back_all_guides: "すべてのガイド",
    back_to_guide: "ガイドへ戻る",
    back_to_phrasebook: "フレーズ集へ戻る",
    filter_all: "すべて",
    filter_reset: "絞り込みを解除",
    reset_btn: "リセット",
    search_btn: "検索",
    checked_prefix: "確認日",
    search_showing_for: "検索結果：",
    search_instead_for: "元のキーワードで検索：",
    search_related: "関連",
    search_in_section: "該当セクション",
    search_empty_prefix: "「",
    search_empty_suffix: "」のガイドはまだ掲載されていません。",
    search_ask_us_btn: "テーマをリクエストする",
    guide_sources_unit: "件の公式出典",
    guide_phrases_unit: "語の窓口フレーズ",
    guide_glance_say: "窓口で伝える日本語",
    guide_glance_traps_prefix: "全",
    guide_glance_traps_suffix: "件の注意点を見る",
    guide_glance_checklist: "手続きのポイント",
    guide_glance_jump_steps: "ステップ別手順へ",
    guide_examples_unit: "件の関東事例",
    guide_search_all_phrases: "フレーズ集ですべての用語を検索",
    guide_rail_city_hall_title: "市区町村役所へ行く前に",
    guide_rail_city_hall_btn: "窓口シートを開く",
    guide_rail_scam_title: "契約書や見積もりが心配ですか？",
    guide_rail_scam_body: "見積もり・契約書・不審メッセージを日本の消費者法に照らしてチェックします。",
    guide_rail_scam_btn: "チェックする",
    tools_sec_money_sub: "手取り給与、賃貸初期費用、ローン金利比較、退去費用精算、5年税務居住者ルール。",
    tools_sec_health_sub: "海外処方薬の持ち込み確認、日本の郵便物・書類ガイド、永住ポイント、契約・詐欺チェック。",
    tools_sec_plan_sub: "世帯別チェックリスト、法定手続きカレンダー（.ics）、窓口フレーズ集、印刷用シート。",
    badge_new: "新機能",
    badge_nothing_saved: "データ非保存",
    badge_shareable_url: "URL共有可",
    badge_printable: "印刷対応",
    areas_page_title: "市区町村ガイド",
    areas_page_lead: "役所所在地、外国人相談窓口、地域の生活ルールをまとめています。",
    areas_compare_btn: "市区町村を横並び比較",
    areas_set_city: "マイ市区町村に設定",
    areas_saved_city: "設定中の市区町村",
    areas_view_hub: "エリア詳細を見る",
    areas_city_hall: "市区町村役所",
    areas_english_support: "多言語・外国人相談窓口",
    areas_local_services: "地域の行政サービス・ルール",
    packets_lead_suffix: "種類の印刷用窓口シート。持ち物・法定締切・窓口で見せる日本語フレーズをまとめています。",
    packet_where_to_go: "手続き窓口",
    packet_deadline: "法定締切",
    packet_fee: "目安手数料",
    packet_est_time: "所要時間目安",
    packet_what_to_bring: "持ち物",
    packet_phrases_title: "窓口で見せる日本語フレーズ",
    packet_read_full_guide: "詳しいガイドを読む",
    scam_page_title: "契約・詐欺チェック",
    scam_step1_heading: "どのような状況ですか？",
    scam_step1_lead: "最も近い状況を選んで、該当する日本の消費者法ルールを確認します。",
    scam_free_label: "当てはまる項目がわからない場合は状況を記入してください",
    scam_check_btn: "診断する",
    scam_start_new: "最初からやり直す",
    scam_change_answers: "回答を修正する",
    counter_header_hint: "窓口提示カード",
    counter_prev: "前へ",
    counter_next: "次のフレーズ",
    requests_page_title: "取り上げてほしいテーマをリクエスト",
    requests_page_lead: "探している情報が見つかりませんか？リクエストをいただければ公式資料を調査してガイドに追加します。",
    requests_suggest_title: "新しいテーマを提案",
    requests_list_title: "住民からの質問・リクエスト",
    requests_sort_votes: "人気順",
    requests_sort_recent: "新着順",
    requests_send_btn: "質問を送信",
    requests_sign_in_upvote: "ログインして投票",
    auth_sign_in_title: "ログイン",
    auth_sign_in_lead: "ログインすると、テーマへの投票、公式出典付きガイド修正提案、個人APIキー管理が利用できます。",
    auth_register_title: "アカウント作成",
    auth_register_lead: "登録するとテーマ投票、公式出典付きの修正提案、ローカル暗号化ボルト用APIキー発行が行えます。",
    auth_email_label: "メールアドレス",
    auth_password_label: "パスワード",
    auth_display_name_label: "表示名（任意）",
    auth_sign_in_btn: "ログイン",
    auth_create_btn: "アカウントを作成",
    error_back_home: "ホームへ戻る",
    error_browse_guides: "すべてのガイドを見る",
    error_open_tools: "ツール一覧を開く",
    error_heading_404: "ページが見つかりません",
    error_heading_422: "マイナンバー（個人番号）は入力できません",
    error_heading_generic: "エラーが発生しました",
    extras_furusato_btn: "上限額・残り枠を試算",
    extras_take_home_btn: "手取り給与を計算",
    extras_movein_btn: "初期費用を試算",
    extras_decode_btn: "郵便物を調べる",
    extras_check_btn: "薬を確認する",
    extras_phrases_title: "役所・暮らしの日本語フレーズ集",
    extras_phrases_eyebrow: "窓口用語集",
    extras_calendar_title: "日本の法定手続きカレンダー・締切一覧",
    extras_calendar_eyebrow: "法定締切＆.ics出力",
    extras_calendar_dl_annual: "年間カレンダー (.ics) をダウンロード",
    extras_calendar_dl_annual_note: "年間カレンダー (.ics) をダウンロード — ライフイベント用は下で基準日を入力してください",
    extras_calendar_all: "すべて",
    extras_calendar_annual: "毎年固定",
    extras_calendar_life_events: "ライフイベント",
    extras_calendar_apply_btn: "絞り込み・基準日を適用",
    extras_checklist_title: "マイ日本生活チェックリスト",
    extras_checklist_eyebrow: "世帯別アクション一覧",
    extras_checklist_edit_profile: "世帯条件を編集",
    extras_checklist_start_over: "最初からやり直す",
    extras_compare_title: "市区町村を比較",
    extras_compare_eyebrow: "自治体横並び比較",
    extras_compare_back: "関東エリア一覧へ戻る",
    extras_form_helper_btn_to_wareki: "和暦に変換",
    extras_form_helper_btn_to_western: "西暦に変換",
    aria_primary_nav: "メイン",
    aria_mobile_nav: "モバイル",
    aria_breadcrumb: "パンくず",
    aria_filter_topic: "トピックで絞り込み",
    aria_guides_in_topic: "同じトピックのガイド",
    aria_on_this_page_sources: "目次と公式出典",
    aria_filter_prefecture: "都道府県で絞り込み",
    aria_sort_requests: "質問の並び替え",
    aria_jp_msg_send: "送信用の日本語メッセージ",
    aria_formal_jp_notice: "正式な日本語通知テンプレート",
    aria_jp_notice_tpl: "日本語通知テンプレート",
    aria_new_api_key: "新しい個人APIキー",
    aria_calc_mode: "計算モード",
    aria_jp_negotiation_msg: "交渉用日本語メッセージ",
    aria_mail_search: "届いた郵便物・通知を検索",
    aria_mail_filter_cat: "カテゴリで郵便物を絞り込み",
    aria_phrase_filter: "場面・トピックでフレーズを絞り込み",
    aria_phrase_search: "窓口フレーズを検索",
    aria_deadline_type: "締切の種類",
    aria_cal_filter_cat: "カテゴリで手続きを絞り込み",
    aria_mark_complete_prefix: "完了としてマーク",
    aria_med_search: "医薬品を検索",
    aria_med_filter_verdict: "規制区分で医薬品を絞り込み",
    aria_med_filter_cat: "カテゴリで医薬品を絞り込み",
    aria_form_select: "日本の公的書類を選択",
};

pub const fn ui(lang: ReaderLang) -> &'static UiStrings {
    match lang {
        ReaderLang::En => &STRINGS_EN,
        ReaderLang::Ja => &STRINGS_JA,
        ReaderLang::ZhHans => &STRINGS_ZH_HANS,
    }
}

#[derive(Debug, Default, Deserialize)]
struct LocalizedTitleSummary {
    #[serde(default)]
    title: String,
    #[serde(default)]
    summary: String,
}

#[derive(Debug, Default, Deserialize)]
struct TranslationOverlay {
    #[serde(default)]
    domains: HashMap<String, String>,
    #[serde(default)]
    tools: HashMap<String, LocalizedTitleSummary>,
    #[serde(default)]
    packets: HashMap<String, String>,
    #[serde(default)]
    guides: HashMap<String, LocalizedTitleSummary>,
}

static OVERLAY_JA: OnceLock<TranslationOverlay> = OnceLock::new();
static OVERLAY_ZH_HANS: OnceLock<TranslationOverlay> = OnceLock::new();

fn overlay_for(lang: ReaderLang) -> Option<&'static TranslationOverlay> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => Some(OVERLAY_JA.get_or_init(|| {
            match crate::content::read_content_file("translations/ja/overlay.json") {
                Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                Err(_) => TranslationOverlay::default(),
            }
        })),
        ReaderLang::ZhHans => Some(OVERLAY_ZH_HANS.get_or_init(|| {
            match crate::content::read_content_file("translations/zh-Hans/overlay.json") {
                Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                Err(_) => TranslationOverlay::default(),
            }
        })),
    }
}

/// Returns the localized domain label for `category`, falling back to `fallback` when English
/// or when no overlay entry exists.
pub fn localized_domain_label<'a>(category: &str, lang: ReaderLang, fallback: &'a str) -> &'a str {
    if let Some(overlay) = overlay_for(lang) {
        if let Some(label) = overlay.domains.get(category) {
            if !label.trim().is_empty() {
                return label.as_str();
            }
        }
    }
    fallback
}

/// Returns the localized `(title, summary)` pair for a tool slug if present in the active
/// reader language's runtime overlay.
pub fn localized_tool_title_summary(
    slug: &str,
    lang: ReaderLang,
) -> Option<(&'static str, &'static str)> {
    let entry = overlay_for(lang)?.tools.get(slug)?;
    if entry.title.trim().is_empty() {
        return None;
    }
    Some((entry.title.as_str(), entry.summary.as_str()))
}

/// Returns the localized `(title, summary)` pair for a guide slug if present in the active
/// reader language's runtime overlay.
pub fn localized_guide_title_summary(
    slug: &str,
    lang: ReaderLang,
) -> Option<(&'static str, &'static str)> {
    let entry = overlay_for(lang)?.guides.get(slug)?;
    if entry.title.trim().is_empty() {
        return None;
    }
    Some((entry.title.as_str(), entry.summary.as_str()))
}

/// Returns the localized title for a City Hall counter packet slug if present in the active
/// reader language's runtime overlay.
pub fn localized_packet_title(slug: &str, lang: ReaderLang) -> Option<&'static str> {
    let title = overlay_for(lang)?.packets.get(slug)?;
    if title.trim().is_empty() {
        return None;
    }
    Some(title.as_str())
}

/// Splits a trap/warning string on the first ASCII `": "` or fullwidth Japanese `"："` separator.
pub fn split_colon_title(s: &str) -> Option<(&str, &str)> {
    let ascii = s.find(": ");
    let fullwidth = s.find('：');
    match (ascii, fullwidth) {
        (Some(a), Some(f)) if f < a => Some((s[..f].trim(), s[f + '：'.len_utf8()..].trim())),
        (Some(a), _) => Some((s[..a].trim(), s[a + 2..].trim())),
        (None, Some(f)) => Some((s[..f].trim(), s[f + '：'.len_utf8()..].trim())),
        (None, None) => None,
    }
}

/// Full localized guide content loaded lazily from `translations/<lang>/guides/<slug>.json`.
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedWorkedExample {
    #[serde(default)]
    pub municipality: String,
    #[serde(default)]
    pub details: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct GuideContentTranslation {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub national_framework: String,
    #[serde(default)]
    pub local_lookup_playbook: String,
    #[serde(default)]
    pub worked_examples: Vec<LocalizedWorkedExample>,
    #[serde(default)]
    pub common_traps: Vec<String>,
    #[serde(default)]
    pub body_markdown: String,
    #[serde(default)]
    pub term_meanings: Vec<String>,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

/// Full localized area hub content loaded lazily from `translations/<lang>/areas/<slug>.json`.
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedAreaHighlight {
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct AreaContentTranslation {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub prefecture: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub city_hall_name: String,
    #[serde(default)]
    pub city_hall_address: String,
    #[serde(default)]
    pub city_hall_hours: String,
    #[serde(default)]
    pub english_support_name: String,
    #[serde(default)]
    pub english_support_details: String,
    #[serde(default)]
    pub compare_facts: crate::areas::AreaCompareFacts,
    #[serde(default)]
    pub highlights: Vec<LocalizedAreaHighlight>,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

/// Full localized City Hall packet content loaded lazily from `translations/<lang>/packets/<slug>.json`.
#[derive(Debug, Default, Deserialize)]
pub struct PacketContentTranslation {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub where_to_go: String,
    #[serde(default)]
    pub deadline: String,
    #[serde(default)]
    pub typical_fee: String,
    #[serde(default)]
    pub estimated_time: String,
    #[serde(default)]
    pub what_to_bring: Vec<String>,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub phrase_situations: Vec<String>,
    #[serde(default)]
    pub watch_out: Vec<String>,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

/// Localized dataset category label & description.
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedCategoryLabel {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// Full localized civic deadlines dataset (`translations/<lang>/datasets/civic_deadlines.json`).
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedDeadlineItem {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub date_label: String,
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub watch_out: String,
    #[serde(default)]
    pub action_steps: Vec<String>,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DeadlinesDatasetTranslation {
    #[serde(default)]
    pub categories: HashMap<String, LocalizedCategoryLabel>,
    #[serde(default)]
    pub deadlines: HashMap<String, LocalizedDeadlineItem>,
}

/// Full localized mail decoder dataset (`translations/<lang>/datasets/mail_decoder.json`).
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedPaperAnatomy {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub meaning: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct LocalizedMailItem {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub sender: String,
    #[serde(default)]
    pub envelope_clues: Vec<String>,
    #[serde(default)]
    pub urgency_label: String,
    #[serde(default)]
    pub typical_deadline: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub verification_rule: String,
    #[serde(default)]
    pub paper_anatomy: Vec<LocalizedPaperAnatomy>,
    #[serde(default)]
    pub action_steps: Vec<String>,
    #[serde(default)]
    pub watch_out: String,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MailDatasetTranslation {
    #[serde(default)]
    pub safety_notice: String,
    #[serde(default)]
    pub categories: HashMap<String, LocalizedCategoryLabel>,
    #[serde(default)]
    pub items: HashMap<String, LocalizedMailItem>,
}

/// Full localized medicine import rules dataset (`translations/<lang>/datasets/medicine_import_rules.json`).
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedVerdictLabel {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct LocalizedMedicineEntry {
    #[serde(default)]
    pub limit_summary: String,
    #[serde(default)]
    pub action_required: String,
    #[serde(default)]
    pub watch_out: String,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MedicineDatasetTranslation {
    #[serde(default)]
    pub disclaimer: String,
    #[serde(default)]
    pub categories: HashMap<String, LocalizedCategoryLabel>,
    #[serde(default)]
    pub verdicts: HashMap<String, LocalizedVerdictLabel>,
    #[serde(default)]
    pub entries: HashMap<String, LocalizedMedicineEntry>,
}

/// Full localized form helper dataset (`translations/<lang>/datasets/form_helper.json`).
#[derive(Debug, Default, Deserialize)]
pub struct LocalizedFormField {
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub example: String,
    #[serde(default)]
    pub tip: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct LocalizedFormGuide {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub where_used: String,
    #[serde(default)]
    pub fields: Vec<LocalizedFormField>,
    #[serde(default)]
    pub citation_titles: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FormHelperDatasetTranslation {
    #[serde(default)]
    pub disclaimer: String,
    #[serde(default)]
    pub forms: HashMap<String, LocalizedFormGuide>,
}

fn load_translation_dir<T: for<'de> Deserialize<'de>>(rel_dir: &str) -> HashMap<String, T> {
    let mut map = HashMap::new();
    let Ok(entries) = crate::content::read_content_dir_json(rel_dir) else {
        return map;
    };
    for (rel_path, raw) in entries {
        let Some(stem) = std::path::Path::new(&rel_path)
            .file_stem()
            .and_then(|s| s.to_str())
        else {
            continue;
        };
        if let Ok(parsed) = serde_json::from_str::<T>(&raw) {
            map.insert(stem.to_string(), parsed);
        }
    }
    map
}

fn load_translation_file<T: for<'de> Deserialize<'de>>(rel_path: &str) -> Option<T> {
    let raw = crate::content::read_content_file(rel_path).ok()?;
    serde_json::from_str::<T>(&raw).ok()
}

static GUIDES_JA: OnceLock<HashMap<String, GuideContentTranslation>> = OnceLock::new();
static GUIDES_ZH_HANS: OnceLock<HashMap<String, GuideContentTranslation>> = OnceLock::new();
static AREAS_JA: OnceLock<HashMap<String, AreaContentTranslation>> = OnceLock::new();
static AREAS_ZH_HANS: OnceLock<HashMap<String, AreaContentTranslation>> = OnceLock::new();
static PACKETS_JA: OnceLock<HashMap<String, PacketContentTranslation>> = OnceLock::new();
static PACKETS_ZH_HANS: OnceLock<HashMap<String, PacketContentTranslation>> = OnceLock::new();

static DEADLINES_JA: OnceLock<Option<DeadlinesDatasetTranslation>> = OnceLock::new();
static DEADLINES_ZH_HANS: OnceLock<Option<DeadlinesDatasetTranslation>> = OnceLock::new();
static MAIL_JA: OnceLock<Option<MailDatasetTranslation>> = OnceLock::new();
static MAIL_ZH_HANS: OnceLock<Option<MailDatasetTranslation>> = OnceLock::new();
static MEDICINE_JA: OnceLock<Option<MedicineDatasetTranslation>> = OnceLock::new();
static MEDICINE_ZH_HANS: OnceLock<Option<MedicineDatasetTranslation>> = OnceLock::new();
static FORM_HELPER_JA: OnceLock<Option<FormHelperDatasetTranslation>> = OnceLock::new();
static FORM_HELPER_ZH_HANS: OnceLock<Option<FormHelperDatasetTranslation>> = OnceLock::new();

pub fn localized_guide_content(
    slug: &str,
    lang: ReaderLang,
) -> Option<&'static GuideContentTranslation> {
    let map = match lang {
        ReaderLang::En => return None,
        ReaderLang::Ja => {
            GUIDES_JA.get_or_init(|| load_translation_dir("translations/ja/guides"))
        }
        ReaderLang::ZhHans => {
            GUIDES_ZH_HANS.get_or_init(|| load_translation_dir("translations/zh-Hans/guides"))
        }
    };
    map.get(slug)
}

pub fn localized_area_content(
    slug: &str,
    lang: ReaderLang,
) -> Option<&'static AreaContentTranslation> {
    let map = match lang {
        ReaderLang::En => return None,
        ReaderLang::Ja => AREAS_JA.get_or_init(|| load_translation_dir("translations/ja/areas")),
        ReaderLang::ZhHans => {
            AREAS_ZH_HANS.get_or_init(|| load_translation_dir("translations/zh-Hans/areas"))
        }
    };
    map.get(slug)
}

pub fn localized_packet_content(
    slug: &str,
    lang: ReaderLang,
) -> Option<&'static PacketContentTranslation> {
    let map = match lang {
        ReaderLang::En => return None,
        ReaderLang::Ja => {
            PACKETS_JA.get_or_init(|| load_translation_dir("translations/ja/packets"))
        }
        ReaderLang::ZhHans => {
            PACKETS_ZH_HANS.get_or_init(|| load_translation_dir("translations/zh-Hans/packets"))
        }
    };
    map.get(slug)
}

pub fn localized_deadlines_dataset(lang: ReaderLang) -> Option<&'static DeadlinesDatasetTranslation> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => DEADLINES_JA
            .get_or_init(|| load_translation_file("translations/ja/datasets/civic_deadlines.json"))
            .as_ref(),
        ReaderLang::ZhHans => DEADLINES_ZH_HANS
            .get_or_init(|| {
                load_translation_file("translations/zh-Hans/datasets/civic_deadlines.json")
            })
            .as_ref(),
    }
}

pub fn localized_mail_dataset(lang: ReaderLang) -> Option<&'static MailDatasetTranslation> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => MAIL_JA
            .get_or_init(|| load_translation_file("translations/ja/datasets/mail_decoder.json"))
            .as_ref(),
        ReaderLang::ZhHans => MAIL_ZH_HANS
            .get_or_init(|| {
                load_translation_file("translations/zh-Hans/datasets/mail_decoder.json")
            })
            .as_ref(),
    }
}

pub fn localized_medicine_dataset(lang: ReaderLang) -> Option<&'static MedicineDatasetTranslation> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => MEDICINE_JA
            .get_or_init(|| {
                load_translation_file("translations/ja/datasets/medicine_import_rules.json")
            })
            .as_ref(),
        ReaderLang::ZhHans => MEDICINE_ZH_HANS
            .get_or_init(|| {
                load_translation_file("translations/zh-Hans/datasets/medicine_import_rules.json")
            })
            .as_ref(),
    }
}

pub fn localized_form_helper_dataset(
    lang: ReaderLang,
) -> Option<&'static FormHelperDatasetTranslation> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => FORM_HELPER_JA
            .get_or_init(|| load_translation_file("translations/ja/datasets/form_helper.json"))
            .as_ref(),
        ReaderLang::ZhHans => FORM_HELPER_ZH_HANS
            .get_or_init(|| {
                load_translation_file("translations/zh-Hans/datasets/form_helper.json")
            })
            .as_ref(),
    }
}

#[derive(Debug, Deserialize)]
struct QueryGlossFile {
    entries: Vec<QueryGlossEntry>,
}

#[derive(Debug, Deserialize)]
struct QueryGlossEntry {
    query: String,
    gloss: BTreeMap<String, String>,
}

type QueryGlossMap = HashMap<String, BTreeMap<String, String>>;
static LOCAL_QUERY_GLOSSES: OnceLock<Result<QueryGlossMap, String>> = OnceLock::new();

fn gloss_registry() -> Option<&'static HashMap<String, BTreeMap<String, String>>> {
    LOCAL_QUERY_GLOSSES
        .get_or_init(|| {
            let raw = crate::content::read_content_file("data_sources/local_query_glosses.json")
                .map_err(|e| format!("Failed to load data_sources/local_query_glosses.json: {e}"))?;
            let parsed: QueryGlossFile = serde_json::from_str(&raw)
                .map_err(|e| format!("Invalid data_sources/local_query_glosses.json: {e}"))?;
            Ok(parsed
                .entries
                .into_iter()
                .map(|e| (e.query, e.gloss))
                .collect())
        })
        .as_ref()
        .ok()
}

/// Returns the reader-language subtitle for a Japanese municipal search query, if known.
pub fn local_query_gloss(query: &str, lang: ReaderLang) -> Option<&'static str> {
    let trimmed = query.trim();
    let map = gloss_registry()?.get(trimmed)?;
    let resolved = resolve_localized(map, lang, "");
    (!resolved.is_empty()).then_some(resolved)
}

static TOOL_UI_JA: OnceLock<HashMap<String, String>> = OnceLock::new();
static TOOL_UI_ZH_HANS: OnceLock<HashMap<String, String>> = OnceLock::new();

fn tool_ui_for(lang: ReaderLang) -> Option<&'static HashMap<String, String>> {
    match lang {
        ReaderLang::En => None,
        ReaderLang::Ja => Some(TOOL_UI_JA.get_or_init(|| {
            match crate::content::read_content_file("translations/ja/tool_ui.json") {
                Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                Err(_) => HashMap::new(),
            }
        })),
        ReaderLang::ZhHans => Some(TOOL_UI_ZH_HANS.get_or_init(|| {
            match crate::content::read_content_file("translations/zh-Hans/tool_ui.json") {
                Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                Err(_) => HashMap::new(),
            }
        })),
    }
}

/// Returns localized tool UI copy from external `$CONTENT_DIR/translations/<lang>/tool_ui.json`,
/// falling back cleanly to `en_fallback` when in English or if a key is absent.
pub fn tool_text<'a>(lang: ReaderLang, key: &str, en_fallback: &'a str) -> &'a str {
    if let Some(map) = tool_ui_for(lang) {
        if let Some(val) = map.get(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    en_fallback
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeds::all_kanto_guides;
    use regex::Regex;

    fn has_cjk_han(s: &str) -> bool {
        s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
    }

    fn has_ja_script(s: &str) -> bool {
        s.chars().any(|c| {
            ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{4E00}'..='\u{9FFF}').contains(&c)
        })
    }

    #[test]
    fn reader_lang_resolves_priority_and_restores_scope() {
        assert_eq!(ReaderLang::resolve(Some("en-US"), None, None), ReaderLang::En);
        assert_eq!(
            ReaderLang::resolve(Some("zh-Hans"), Some("en"), Some("ja,en;q=0.8")),
            ReaderLang::ZhHans
        );
        for code in ["ja", "ja-JP", "ja_jp"] {
            assert_eq!(
                ReaderLang::from_code(code),
                Some(ReaderLang::Ja),
                "Expected {code} to map to ReaderLang::Ja"
            );
        }
        for code in ["zh", "zh-CN", "zh_sg", "zh-hans", "zh-Hans-CN", "zh-Hans-SG"] {
            assert_eq!(
                ReaderLang::from_code(code),
                Some(ReaderLang::ZhHans),
                "Expected {code} to map to ReaderLang::ZhHans"
            );
        }
        assert_eq!(
            ReaderLang::resolve(None, None, Some("zh-CN,zh;q=0.9,en;q=0.8")),
            ReaderLang::ZhHans
        );
        assert_eq!(
            ReaderLang::resolve(None, None, Some("ja-JP,ja;q=0.9,en;q=0.8")),
            ReaderLang::Ja
        );
        assert_eq!(
            ReaderLang::resolve(None, Some("en"), Some("zh-CN,zh;q=0.9")),
            ReaderLang::En
        );
        assert_eq!(
            ReaderLang::resolve(None, None, Some("ko-KR,ja;q=0.8")),
            ReaderLang::Ja
        );
        assert_eq!(
            ReaderLang::resolve(None, None, Some("ko-KR,fr;q=0.8")),
            ReaderLang::En
        );
        assert_eq!(
            ReaderLang::supported(),
            &[ReaderLang::En, ReaderLang::Ja, ReaderLang::ZhHans]
        );

        assert_eq!(current_reader_lang(), ReaderLang::En);
        let inside_zh = with_reader_lang(ReaderLang::ZhHans, || {
            (
                current_reader_lang().code(),
                current_reader_lang().native_name(),
                ui(current_reader_lang()).nav_guides,
            )
        });
        assert_eq!(inside_zh, ("zh-Hans", "简体中文", "指南"));
        let inside_ja = with_reader_lang(ReaderLang::Ja, || {
            (
                current_reader_lang().code(),
                current_reader_lang().native_name(),
                ui(current_reader_lang()).nav_guides,
            )
        });
        assert_eq!(inside_ja, ("ja", "日本語", "ガイド"));
        assert_eq!(current_reader_lang(), ReaderLang::En);
    }

    #[test]
    fn resolve_localized_falls_back_gracefully_to_english_and_fallback() {
        let mut map = BTreeMap::new();
        map.insert("en".to_string(), "Building confirmation".to_string());
        map.insert("zh-Hans".to_string(), "建筑确认申请".to_string());
        assert_eq!(
            resolve_localized(&map, ReaderLang::En, "fallback"),
            "Building confirmation"
        );
        assert_eq!(
            resolve_localized(&map, ReaderLang::ZhHans, "fallback"),
            "建筑确认申请"
        );
        let en_only: BTreeMap<String, String> =
            [("en".to_string(), "English only".to_string())].into_iter().collect();
        assert_eq!(
            resolve_localized(&en_only, ReaderLang::ZhHans, "fallback"),
            "English only"
        );
        let empty = BTreeMap::new();
        assert_eq!(
            resolve_localized(&empty, ReaderLang::En, "fallback"),
            "fallback"
        );
    }

    #[test]
    fn zh_hans_overlay_covers_domains_tools_packets_and_flagship_guides() {
        for lang in [ReaderLang::Ja, ReaderLang::ZhHans] {
            let code = lang.code();
            for domain in [
                "housing",
                "legal-exit",
                "finance",
                "family",
                "immigration",
                "healthcare",
                "work",
                "mobility",
            ] {
                let lbl = localized_domain_label(domain, lang, "FALLBACK");
                assert_ne!(lbl, "FALLBACK", "Missing {code} domain label for {domain}");
                assert!(has_ja_script(lbl), "Expected localized label for {code}/{domain}: {lbl}");
                assert_eq!(localized_domain_label(domain, ReaderLang::En, "FALLBACK"), "FALLBACK");
            }

            for tool in [
                "furusato",
                "take-home",
                "movein-cost",
                "mail-decoder",
                "medicine-checker",
                "form-helper",
                "pr-points",
                "tax-residency",
                "moveout-cost",
                "loan-finder",
                "scam-check",
                "checklist",
                "calendar",
                "phrases",
                "packets",
            ] {
                let (title, summary) = localized_tool_title_summary(tool, lang)
                    .unwrap_or_else(|| panic!("Missing {code} overlay for tool {tool}"));
                assert!(has_ja_script(title), "Expected {code} title for tool {tool}: {title}");
                assert!(has_ja_script(summary), "Expected {code} summary for tool {tool}: {summary}");
                assert!(localized_tool_title_summary(tool, ReaderLang::En).is_none());
            }

            for pkt in crate::packets::all_packets() {
                let title = localized_packet_title(&pkt.slug, lang)
                    .unwrap_or_else(|| panic!("Missing {code} overlay for packet {}", pkt.slug));
                assert!(
                    has_ja_script(title),
                    "Expected {code} title for packet {}: {title}",
                    pkt.slug
                );
            }

            let overlay = overlay_for(lang).unwrap_or_else(|| panic!("{code} overlay loaded"));
            let all_guides = all_kanto_guides();
            assert!(
                overlay.guides.len() >= all_guides.len(),
                "Expected {code} overlay to cover all {} guides, got {}",
                all_guides.len(),
                overlay.guides.len()
            );
            for g in &all_guides {
                let (title, summary) = localized_guide_title_summary(&g.slug, lang)
                    .unwrap_or_else(|| panic!("Missing {code} overlay for guide {}", g.slug));
                assert!(
                    has_ja_script(title) && has_ja_script(summary),
                    "Expected {code} title & summary for guide {}: {title} / {summary}",
                    g.slug
                );
            }
        }
    }

    #[test]
    fn every_local_playbook_japanese_query_has_reader_language_subtitle() {
        let quote_re = Regex::new(r#""([^"]+)""#).unwrap();
        let mut missing_en = Vec::new();
        let mut missing_ja = Vec::new();
        let mut missing_zh = Vec::new();
        for g in all_kanto_guides() {
            for cap in quote_re.captures_iter(&g.sections.local_lookup_playbook) {
                let q = cap[1].trim();
                let has_ja = has_ja_script(q);
                if !has_ja {
                    continue;
                }
                let en = local_query_gloss(q, ReaderLang::En);
                if en.is_none() {
                    missing_en.push(format!("{}: {q}", g.slug));
                }
                let ja = local_query_gloss(q, ReaderLang::Ja);
                if ja.is_none() || !ja.is_some_and(has_ja_script) || ja == en {
                    missing_ja.push(format!("{}: {q} -> {:?}", g.slug, ja));
                }
                let zh = local_query_gloss(q, ReaderLang::ZhHans);
                if zh.is_none() || !zh.is_some_and(has_cjk_han) || zh == en {
                    missing_zh.push(format!("{}: {q} -> {:?}", g.slug, zh));
                }
            }
        }
        assert!(
            missing_en.is_empty(),
            "Local Japanese search queries missing English subtitles in data_sources/local_query_glosses.json: {missing_en:?}"
        );
        assert!(
            missing_ja.is_empty(),
            "Local Japanese search queries missing Japanese subtitles in data_sources/local_query_glosses.json: {missing_ja:?}"
        );
        assert!(
            missing_zh.is_empty(),
            "Local Japanese search queries missing Simplified Chinese subtitles in data_sources/local_query_glosses.json: {missing_zh:?}"
        );

        // Also verify all entries in local_query_glosses.json have valid ja and zh-Hans translations
        for (q, map) in gloss_registry().expect("local_query_glosses.json should load") {
            let ja = map.get("ja").map(String::as_str).unwrap_or("");
            assert!(
                !ja.trim().is_empty() && has_ja_script(ja),
                "Gloss entry '{q}' is missing a valid ja translation"
            );
            let zh = map.get("zh-Hans").map(String::as_str).unwrap_or("");
            assert!(
                !zh.trim().is_empty() && has_cjk_han(zh),
                "Gloss entry '{q}' is missing a valid zh-Hans translation"
            );
        }
    }

    #[test]
    fn japanese_full_content_translations_cover_all_guides_areas_packets_and_datasets() {
        assert_eq!(
            split_colon_title("見出し：本文の説明"),
            Some(("見出し", "本文の説明"))
        );
        assert_eq!(
            split_colon_title("Heading: body text"),
            Some(("Heading", "body text"))
        );
        assert_eq!(split_colon_title("No separator here"), None);

        let quote_re = Regex::new(r#""([^"]+)""#).unwrap();

        // 1. All seeded guides (>=94)
        let all_guides = all_kanto_guides();
        assert!(all_guides.len() >= 94);
        for g in &all_guides {
            let tr = localized_guide_content(&g.slug, ReaderLang::Ja)
                .unwrap_or_else(|| panic!("Missing full ja guide translation for {}", g.slug));
            assert!(has_ja_script(&tr.title), "Missing ja title in {}", g.slug);
            assert!(has_ja_script(&tr.summary), "Missing ja summary in {}", g.slug);
            assert!(
                has_ja_script(&tr.national_framework),
                "Missing ja national_framework in {}",
                g.slug
            );
            assert!(
                has_ja_script(&tr.local_lookup_playbook),
                "Missing ja local_lookup_playbook in {}",
                g.slug
            );
            assert!(
                has_ja_script(&tr.body_markdown),
                "Missing ja body_markdown in {}",
                g.slug
            );
            assert_eq!(
                tr.worked_examples.len(),
                g.sections.worked_examples.len(),
                "worked_examples length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.common_traps.len(),
                g.sections.common_traps.len(),
                "common_traps length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.term_meanings.len(),
                g.japanese_terms.len(),
                "term_meanings length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.citation_titles.len(),
                g.citations.len(),
                "citation_titles length mismatch in {}",
                g.slug
            );
            // Every quoted Japanese search query in English local_lookup_playbook must appear verbatim in ja
            for cap in quote_re.captures_iter(&g.sections.local_lookup_playbook) {
                let q = cap[1].trim();
                if has_ja_script(q) {
                    assert!(
                        tr.local_lookup_playbook.contains(&format!("\"{q}\"")),
                        "ja local_lookup_playbook for {} dropped quoted query \"{q}\"",
                        g.slug
                    );
                }
            }
        }

        // 2. All 10 areas
        let all_areas = crate::areas::all_areas();
        assert_eq!(all_areas.len(), 13);
        for a in all_areas {
            let tr = localized_area_content(&a.slug, ReaderLang::Ja)
                .unwrap_or_else(|| panic!("Missing full ja area translation for {}", a.slug));
            assert!(has_ja_script(&tr.name), "Missing ja name in {}", a.slug);
            assert!(has_ja_script(&tr.summary), "Missing ja summary in {}", a.slug);
            assert!(
                has_ja_script(&tr.compare_facts.structure),
                "Missing ja compare_facts.structure in {}",
                a.slug
            );
            assert_eq!(
                tr.highlights.len(),
                a.highlights.len(),
                "highlights length mismatch in {}",
                a.slug
            );
            assert_eq!(
                tr.citation_titles.len(),
                a.citations.len(),
                "citation_titles length mismatch in {}",
                a.slug
            );
        }

        // 3. All 16 packets
        let all_pkts = crate::packets::all_packets();
        assert_eq!(all_pkts.len(), 16);
        for p in all_pkts {
            let tr = localized_packet_content(&p.slug, ReaderLang::Ja)
                .unwrap_or_else(|| panic!("Missing full ja packet translation for {}", p.slug));
            assert!(has_ja_script(&tr.title), "Missing ja title in {}", p.slug);
            assert_eq!(
                tr.what_to_bring.len(),
                p.what_to_bring.len(),
                "what_to_bring length mismatch in {}",
                p.slug
            );
            assert_eq!(
                tr.steps.len(),
                p.steps.len(),
                "steps length mismatch in {}",
                p.slug
            );
            assert_eq!(
                tr.phrase_situations.len(),
                p.counter_phrases.len(),
                "phrase_situations length mismatch in {}",
                p.slug
            );
            assert_eq!(
                tr.watch_out.len(),
                p.watch_out.len(),
                "watch_out length mismatch in {}",
                p.slug
            );
            assert_eq!(
                tr.citation_titles.len(),
                p.citations.len(),
                "citation_titles length mismatch in {}",
                p.slug
            );
        }

        // 4. All 4 datasets
        let deadlines_ds = localized_deadlines_dataset(ReaderLang::Ja)
            .expect("ja civic_deadlines dataset loaded");
        assert!(
            deadlines_ds.deadlines.len() >= crate::services::calendar::all_deadlines().len(),
            "ja deadlines count mismatch"
        );
        for d in crate::services::calendar::all_deadlines() {
            let item = deadlines_ds
                .deadlines
                .get(&d.id)
                .unwrap_or_else(|| panic!("Missing ja deadline {}", d.id));
            assert!(has_ja_script(&item.title) && has_ja_script(&item.summary));
        }

        let mail_ds =
            localized_mail_dataset(ReaderLang::Ja).expect("ja mail_decoder dataset loaded");
        assert!(has_ja_script(&mail_ds.safety_notice));
        assert!(mail_ds.items.len() >= 35, "Expected >=35 ja mail items");

        let med_ds = localized_medicine_dataset(ReaderLang::Ja)
            .expect("ja medicine_import_rules dataset loaded");
        assert!(has_ja_script(&med_ds.disclaimer));
        assert!(med_ds.entries.len() >= 47, "Expected >=47 ja medicine entries");

        let form_ds = localized_form_helper_dataset(ReaderLang::Ja)
            .expect("ja form_helper dataset loaded");
        assert!(has_ja_script(&form_ds.disclaimer));
        assert_eq!(form_ds.forms.len(), 5, "Expected 5 ja paper forms");
    }

    #[test]
    fn zh_hans_full_content_translations_cover_all_guides_areas_packets_and_datasets() {
        let quote_re = Regex::new(r#""([^"]+)""#).unwrap();

        // 1. All seeded guides (>=94)
        let all_guides = all_kanto_guides();
        assert!(all_guides.len() >= 94);
        for g in &all_guides {
            let tr = localized_guide_content(&g.slug, ReaderLang::ZhHans)
                .unwrap_or_else(|| panic!("Missing full zh-Hans guide translation for {}", g.slug));
            assert!(has_cjk_han(&tr.title), "Missing zh-Hans title in {}", g.slug);
            assert!(has_cjk_han(&tr.summary), "Missing zh-Hans summary in {}", g.slug);
            assert!(
                has_cjk_han(&tr.national_framework),
                "Missing zh-Hans national_framework in {}",
                g.slug
            );
            assert!(
                has_cjk_han(&tr.local_lookup_playbook),
                "Missing zh-Hans local_lookup_playbook in {}",
                g.slug
            );
            assert!(
                has_cjk_han(&tr.body_markdown),
                "Missing zh-Hans body_markdown in {}",
                g.slug
            );
            assert_eq!(
                tr.worked_examples.len(),
                g.sections.worked_examples.len(),
                "zh-Hans worked_examples length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.common_traps.len(),
                g.sections.common_traps.len(),
                "zh-Hans common_traps length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.term_meanings.len(),
                g.japanese_terms.len(),
                "zh-Hans term_meanings length mismatch in {}",
                g.slug
            );
            assert_eq!(
                tr.citation_titles.len(),
                g.citations.len(),
                "zh-Hans citation_titles length mismatch in {}",
                g.slug
            );
            for cap in quote_re.captures_iter(&g.sections.local_lookup_playbook) {
                let q = cap[1].trim();
                if has_ja_script(q) {
                    assert!(
                        tr.local_lookup_playbook.contains(&format!("\"{q}\"")),
                        "zh-Hans local_lookup_playbook for {} dropped quoted query \"{q}\"",
                        g.slug
                    );
                }
            }
        }

        // 2. All 13 Kanto & Kansai areas
        let all_areas = crate::areas::all_areas();
        assert_eq!(all_areas.len(), 13);
        for a in all_areas {
            let tr = localized_area_content(&a.slug, ReaderLang::ZhHans)
                .unwrap_or_else(|| panic!("Missing full zh-Hans area translation for {}", a.slug));
            assert!(has_cjk_han(&tr.name), "Missing zh-Hans name in {}", a.slug);
            assert!(has_cjk_han(&tr.summary), "Missing zh-Hans summary in {}", a.slug);
            assert!(
                has_cjk_han(&tr.compare_facts.structure),
                "Missing zh-Hans compare_facts.structure in {}",
                a.slug
            );
            assert_eq!(tr.highlights.len(), a.highlights.len());
            assert_eq!(tr.citation_titles.len(), a.citations.len());
        }

        // 3. All 16 packets
        let all_pkts = crate::packets::all_packets();
        assert_eq!(all_pkts.len(), 16);
        for p in all_pkts {
            let tr = localized_packet_content(&p.slug, ReaderLang::ZhHans)
                .unwrap_or_else(|| panic!("Missing full zh-Hans packet translation for {}", p.slug));
            assert!(has_cjk_han(&tr.title), "Missing zh-Hans title in {}", p.slug);
            assert_eq!(tr.what_to_bring.len(), p.what_to_bring.len());
            assert_eq!(tr.steps.len(), p.steps.len());
            assert_eq!(tr.phrase_situations.len(), p.counter_phrases.len());
            assert_eq!(tr.watch_out.len(), p.watch_out.len());
            assert_eq!(tr.citation_titles.len(), p.citations.len());
        }

        // 4. All 4 datasets
        let deadlines_ds = localized_deadlines_dataset(ReaderLang::ZhHans)
            .expect("zh-Hans civic_deadlines dataset loaded");
        assert!(deadlines_ds.deadlines.len() >= crate::services::calendar::all_deadlines().len());
        for d in crate::services::calendar::all_deadlines() {
            let item = deadlines_ds
                .deadlines
                .get(&d.id)
                .unwrap_or_else(|| panic!("Missing zh-Hans deadline {}", d.id));
            assert!(has_cjk_han(&item.title) && has_cjk_han(&item.summary));
        }

        let mail_ds =
            localized_mail_dataset(ReaderLang::ZhHans).expect("zh-Hans mail_decoder dataset loaded");
        assert!(has_cjk_han(&mail_ds.safety_notice));
        assert!(mail_ds.items.len() >= 35);

        let med_ds = localized_medicine_dataset(ReaderLang::ZhHans)
            .expect("zh-Hans medicine_import_rules dataset loaded");
        assert!(has_cjk_han(&med_ds.disclaimer));
        assert!(med_ds.entries.len() >= 47);

        let form_ds = localized_form_helper_dataset(ReaderLang::ZhHans)
            .expect("zh-Hans form_helper dataset loaded");
        assert!(has_cjk_han(&form_ds.disclaimer));
        assert_eq!(form_ds.forms.len(), 5);
    }

    #[test]
    fn tool_ui_translations_have_parity_placeholders_and_complete_rust_coverage() {
        let ja = tool_ui_for(ReaderLang::Ja).expect("translations/ja/tool_ui.json must load");
        let zh =
            tool_ui_for(ReaderLang::ZhHans).expect("translations/zh-Hans/tool_ui.json must load");

        assert!(ja.len() >= 417, "Expected >= 417 ja keys, got {}", ja.len());
        assert_eq!(ja.len(), zh.len(), "tool_ui.json key count mismatch");

        let placeholder_re = Regex::new(r"\{[a-z_]+\}").unwrap();
        for (key, ja_val) in ja {
            assert!(
                !ja_val.trim().is_empty(),
                "Empty ja tool_ui value for {key}"
            );
            assert!(
                has_ja_script(ja_val)
                    || (key == "scam.help.police_title_tpl" && ja_val == "{term}"),
                "Expected Japanese script in ja tool_ui key {key}: {ja_val}"
            );
            let zh_val = zh
                .get(key)
                .unwrap_or_else(|| panic!("Missing zh-Hans tool_ui key: {key}"));
            assert!(
                !zh_val.trim().is_empty(),
                "Empty zh-Hans tool_ui value for {key}"
            );
            assert!(
                has_cjk_han(zh_val) || (key == "scam.result.routed_mid" && zh_val == "”。"),
                "Expected Simplified Chinese characters in zh-Hans tool_ui key {key}: {zh_val}"
            );
            assert!(
                !zh_val.contains(" vs "),
                "Unlocalized ' vs ' in zh-Hans tool_ui key {key}: {zh_val}"
            );
            let mut ja_phs: Vec<&str> = placeholder_re.find_iter(ja_val).map(|m| m.as_str()).collect();
            let mut zh_phs: Vec<&str> = placeholder_re.find_iter(zh_val).map(|m| m.as_str()).collect();
            ja_phs.sort_unstable();
            zh_phs.sort_unstable();
            assert_eq!(
                ja_phs, zh_phs,
                "Template placeholder mismatch for {key}: ja={ja_phs:?} vs zh={zh_phs:?}"
            );
        }

        let key_re =
            Regex::new(r#"\b(?:tool_text|t|t_ui|t_term|t_ui_term)\(\s*[^,]+,\s*"([^"]+)""#)
                .unwrap();
        let web_ui_src = include_str!("web_ui.rs");
        let web_ui_extras_src = include_str!("web_ui_extras.rs");
        for src in [web_ui_src, web_ui_extras_src] {
            for cap in key_re.captures_iter(src) {
                let k = &cap[1];
                assert!(ja.contains_key(k), "Rust UI key {k} missing from ja/tool_ui.json");
                assert!(
                    zh.contains_key(k),
                    "Rust UI key {k} missing from zh-Hans/tool_ui.json"
                );
            }
        }
        assert_eq!(
            tool_text(ReaderLang::En, "common.edit_inputs", "Edit inputs"),
            "Edit inputs"
        );
        assert_ne!(
            tool_text(ReaderLang::Ja, "common.edit_inputs", "Edit inputs"),
            "Edit inputs"
        );
        assert_ne!(
            tool_text(ReaderLang::ZhHans, "common.edit_inputs", "Edit inputs"),
            "Edit inputs"
        );
    }
}
