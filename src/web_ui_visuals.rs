use crate::web_ui::esc;

// ---------------------------------------------------------------------------
// 15 Bespoke 3A Tool Sumi-Ink Micro-Illustrations (52x26) + Mincho Hanko
// ---------------------------------------------------------------------------

const INK_FURUSATO: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <path class="ink-s" d="M2 5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v20l-3-2-3 2-3-2-3 2-3-2-3 2V5z" stroke-width="1.2"/>
  <path class="ink-s" d="M7.5 8.5l3.5 4.2 3.5-4.2M11 12.7v5.3M8 13.5h6M8 16h6" stroke-width="1.1"/>
  <rect class="ink-l" x="27" y="12" width="27" height="5" rx="2.5" stroke-width="1.1"/>
  <rect class="ink-i-fill" x="27.5" y="12.5" width="16" height="4" rx="2"/>
  <line class="ink-s ink-dashed" x1="47" y1="8" x2="47" y2="21" stroke-width="1"/>
</svg>"#;

const INK_TAKE_HOME: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="2" y="3" width="50" height="22" rx="2.5" stroke-width="1.2"/>
  <line class="ink-i-stroke" x1="8" y1="9.5" x2="36" y2="9.5" stroke-width="2.6"/>
  <line class="ink-m" x1="8" y1="15" x2="22" y2="15" stroke-width="2.2"/>
  <line class="ink-l" x1="8" y1="20" x2="17" y2="20" stroke-width="2.2"/>
  <circle class="ink-l" cx="44" cy="14" r="2.2" stroke-width="1"/>
</svg>"#;

const INK_MOVEIN_COST: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <path class="ink-s" d="M4 14L15 5l11 9v10H4V14z" stroke-width="1.2"/>
  <rect class="ink-s" x="12.5" y="17" width="5" height="7" rx="0.8" stroke-width="1.1"/>
  <circle class="ink-i-stroke" cx="40" cy="12" r="4.5" stroke-width="1.3"/>
  <path class="ink-i-stroke" d="M43.2 15.2L50 22M47 19l-2 2" stroke-width="1.3"/>
</svg>"#;

const INK_LOAN_FINDER: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <line class="ink-i-stroke" x1="4" y1="8" x2="28" y2="8" stroke-width="2.8"/>
  <line class="ink-m" x1="4" y1="14.5" x2="39" y2="14.5" stroke-width="2.8"/>
  <line class="ink-l" x1="4" y1="21" x2="49" y2="21" stroke-width="2.8"/>
  <circle class="ink-s" cx="31" cy="8" r="1.5" stroke-width="1"/>
</svg>"#;

const INK_MOVEOUT_COST: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <line class="ink-l" x1="6" y1="23" x2="50" y2="23" stroke-width="1.1"/>
  <line class="ink-l" x1="6" y1="5" x2="6" y2="23" stroke-width="1.1"/>
  <line class="ink-i-stroke" x1="6" y1="6" x2="44" y2="23" stroke-width="1.6"/>
  <circle class="ink-i-fill" cx="25" cy="14.5" r="2.6"/>
  <line class="ink-m ink-dashed" x1="25" y1="17" x2="25" y2="23" stroke-width="1"/>
</svg>"#;

const INK_TAX_RESIDENCY: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <line class="ink-l" x1="33" y1="15" x2="52" y2="15" stroke-width="1.2"/>
  <line class="ink-i-stroke" x1="4" y1="15" x2="27" y2="15" stroke-width="1.8"/>
  <circle class="ink-i-fill" cx="10" cy="15" r="2.2"/>
  <circle class="ink-i-fill" cx="20" cy="15" r="2.2"/>
  <circle class="ink-paper-fill" cx="30" cy="15" r="3"/>
  <circle class="ink-s" cx="30" cy="15" r="3" stroke-width="1.3"/>
  <circle class="ink-v-fill" cx="46" cy="15" r="2.4"/>
</svg>"#;

const INK_MEDICINE: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <g transform="rotate(-14 14 14)">
    <rect class="ink-s" x="3" y="8" width="22" height="11" rx="5.5" stroke-width="1.2"/>
    <line class="ink-s" x1="14" y1="8" x2="14" y2="19" stroke-width="1.2"/>
  </g>
  <circle class="ink-g-fill" cx="33" cy="14" r="2.4"/>
  <circle class="ink-l" cx="41.5" cy="14" r="2.4" stroke-width="1.2"/>
  <circle class="ink-v-fill" cx="50" cy="14" r="2.4"/>
</svg>"#;

const INK_FORM_HELPER: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="4" y="3" width="32" height="22" rx="2" stroke-width="1.2"/>
  <line class="ink-m" x1="9" y1="9" x2="26" y2="9" stroke-width="1.3"/>
  <line class="ink-l" x1="9" y1="14.5" x2="30" y2="14.5" stroke-width="1.3"/>
  <line class="ink-l" x1="9" y1="20" x2="22" y2="20" stroke-width="1.3"/>
  <circle class="ink-i-stroke" cx="45" cy="14" r="5" stroke-width="1.2"/>
  <path class="ink-i-stroke" d="M42.8 14l1.6 1.6 3.2-3.4" stroke-width="1.2"/>
</svg>"#;

const INK_MAIL_DECODER: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="2" y="4" width="36" height="20" rx="2" stroke-width="1.2"/>
  <path class="ink-s" d="M2 6l18 10L38 6" stroke-width="1.1"/>
  <line class="ink-l" x1="46" y1="7" x2="46" y2="21" stroke-width="1.1"/>
  <line class="ink-l" x1="51" y1="7" x2="51" y2="17" stroke-width="1.1"/>
  <circle class="ink-paper-fill" cx="37" cy="22" r="4"/>
  <circle class="ink-v-stroke" cx="37" cy="22" r="4" stroke-width="1.1"/>
  <circle class="ink-v-fill" cx="37" cy="22" r="1.4"/>
</svg>"#;

const INK_PR_POINTS: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <path class="ink-l" d="M35.5 12.6A16 16 0 0 1 38 22" stroke-width="2.6"/>
  <path class="ink-i-stroke" d="M6 22A16 16 0 0 1 33 10.6" stroke-width="2.6"/>
  <circle class="ink-i-fill" cx="34" cy="11" r="2.2"/>
  <line class="ink-m" x1="44" y1="12" x2="52" y2="12" stroke-width="1.2"/>
  <line class="ink-l" x1="44" y1="18" x2="50" y2="18" stroke-width="1.2"/>
</svg>"#;

const INK_SCAM_CHECK: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <path class="ink-s" d="M16 3l11 4v8c0 5.5-4.5 9-11 11C9.5 24 5 20.5 5 15V7l11-4z" stroke-width="1.2"/>
  <line class="ink-v-stroke" x1="16" y1="9.5" x2="16" y2="15.5" stroke-width="1.6"/>
  <circle class="ink-v-fill" cx="16" cy="19" r="1.1"/>
  <line class="ink-m" x1="34" y1="10" x2="52" y2="10" stroke-width="1.2"/>
  <line class="ink-l" x1="34" y1="15.5" x2="46" y2="15.5" stroke-width="1.2"/>
  <line class="ink-l" x1="34" y1="21" x2="42" y2="21" stroke-width="1.2"/>
</svg>"#;

const INK_CHECKLIST: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-i-stroke" x="4" y="4" width="6" height="6" rx="1.2" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M5.5 7l1.2 1.2 2.2-2.4" stroke-width="1.1"/>
  <line class="ink-m" x1="14" y1="7" x2="48" y2="7" stroke-width="1.3"/>
  <rect class="ink-i-stroke" x="4" y="12.5" width="6" height="6" rx="1.2" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M5.5 15.5l1.2 1.2 2.2-2.4" stroke-width="1.1"/>
  <line class="ink-l" x1="14" y1="15.5" x2="40" y2="15.5" stroke-width="1.3"/>
  <rect class="ink-l" x="4" y="21" width="6" height="6" rx="1.2" stroke-width="1.1"/>
  <line class="ink-l" x1="14" y1="24" x2="34" y2="24" stroke-width="1.3"/>
</svg>"#;

const INK_CALENDAR: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="4" y="5" width="44" height="20" rx="2.5" stroke-width="1.2"/>
  <line class="ink-s" x1="4" y1="11" x2="48" y2="11" stroke-width="1.1"/>
  <line class="ink-s" x1="15" y1="2.5" x2="15" y2="5" stroke-width="1.2"/>
  <line class="ink-s" x1="37" y1="2.5" x2="37" y2="5" stroke-width="1.2"/>
  <circle class="ink-l" cx="14" cy="17.5" r="2" stroke-width="1"/>
  <circle class="ink-v-fill" cx="26" cy="17.5" r="2.3"/>
  <circle class="ink-l" cx="38" cy="17.5" r="2" stroke-width="1"/>
</svg>"#;

const INK_PHRASES: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-l" x="3" y="7" width="26" height="17" rx="2.5" stroke-width="1.1"/>
  <rect class="ink-paper-fill" x="19" y="3" width="32" height="19" rx="2.5"/>
  <rect class="ink-s" x="19" y="3" width="32" height="19" rx="2.5" stroke-width="1.2"/>
  <line class="ink-i-stroke" x1="25" y1="10" x2="42" y2="10" stroke-width="1.6"/>
  <line class="ink-l" x1="25" y1="15" x2="37" y2="15" stroke-width="1.3"/>
</svg>"#;

const INK_PACKETS: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="8" y="3" width="32" height="22" rx="2" stroke-width="1.2"/>
  <line class="ink-m" x1="13" y1="8.5" x2="29" y2="8.5" stroke-width="1.2"/>
  <line class="ink-l ink-dashed" x1="13" y1="13" x2="35" y2="13" stroke-width="1"/>
  <line class="ink-l" x1="13" y1="18" x2="26" y2="18" stroke-width="1.1"/>
  <circle class="ink-v-stroke" cx="32" cy="19" r="3" stroke-width="1"/>
</svg>"#;

pub fn tool_visual(slug: &str) -> (&'static str, &'static str) {
    match slug {
        "furusato" => (INK_FURUSATO, "税"),
        "take-home" => (INK_TAKE_HOME, "給"),
        "movein-cost" => (INK_MOVEIN_COST, "住"),
        "loan-finder" => (INK_LOAN_FINDER, "融"),
        "moveout-cost" => (INK_MOVEOUT_COST, "退"),
        "tax-residency" => (INK_TAX_RESIDENCY, "暦"),
        "medicine-checker" => (INK_MEDICINE, "薬"),
        "form-helper" => (INK_FORM_HELPER, "書"),
        "mail-decoder" => (INK_MAIL_DECODER, "郵"),
        "pr-points" => (INK_PR_POINTS, "永"),
        "scam-check" => (INK_SCAM_CHECK, "守"),
        "checklist" => (INK_CHECKLIST, "整"),
        "calendar" => (INK_CALENDAR, "日"),
        "phrases" => (INK_PHRASES, "言"),
        "packets" => (INK_PACKETS, "窓"),
        _ => (INK_PACKETS, "具"),
    }
}

/// Shared 3A seamless stationery tool card used on `/tools` and `/checklist`.
pub fn render_tool_card(href: &str, slug: &str, title: &str, desc: &str) -> String {
    let (svg, hanko) = tool_visual(slug);
    format!(
        r#"<a class="tool-card" href="{href}">
          <div class="stationery-head">
            {svg}
            <span class="stationery-hanko" lang="ja" aria-hidden="true">{hanko}</span>
          </div>
          <div class="stationery-body">
            <span class="tool-title">{title}</span>
            <span class="tool-desc">{desc}</span>
          </div>
        </a>"#,
        href = esc(href),
        svg = svg,
        hanko = esc(hanko),
        title = esc(title),
        desc = esc(desc),
    )
}

// ---------------------------------------------------------------------------
// 5 Bespoke 3A Home Journey Micro-Illustrations (52x26) + Mincho Hanko
// ---------------------------------------------------------------------------

const INK_JOURNEY_MOVED: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="3" y="7" width="18" height="14" rx="2" stroke-width="1.2"/>
  <line class="ink-m" x1="7" y1="12" x2="17" y2="12" stroke-width="1.1"/>
  <line class="ink-l" x1="7" y1="16.5" x2="14" y2="16.5" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M25 14h8m-3-3 3 3-3 3" stroke-width="1.2"/>
  <path class="ink-s" d="M37 14l7.5-6.5L52 14v8H37v-8z" stroke-width="1.2"/>
  <rect class="ink-l" x="42.5" y="17" width="4" height="5" stroke-width="1"/>
</svg>"#;

const INK_JOURNEY_BABY: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="4" y="4" width="22" height="20" rx="2.5" stroke-width="1.2"/>
  <circle class="ink-v-stroke" cx="15" cy="12" r="4" stroke-width="1.1"/>
  <line class="ink-l" x1="9" y1="19.5" x2="21" y2="19.5" stroke-width="1.2"/>
  <line class="ink-m" x1="33" y1="10" x2="50" y2="10" stroke-width="1.3"/>
  <circle class="ink-v-fill" cx="35" cy="17.5" r="2"/>
  <line class="ink-l" x1="41" y1="17.5" x2="50" y2="17.5" stroke-width="1.3"/>
</svg>"#;

const INK_JOURNEY_HOME: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <path class="ink-s" d="M4 14L17 4l13 10v10H4V14z" stroke-width="1.2"/>
  <rect class="ink-s" x="14" y="17" width="6" height="7" rx="0.8" stroke-width="1.1"/>
  <rect class="ink-i-stroke" x="10" y="9" width="7" height="3.5" rx="0.8" stroke-width="1"/>
  <line class="ink-m" x1="37" y1="11" x2="52" y2="11" stroke-width="1.3"/>
  <line class="ink-l" x1="37" y1="16.5" x2="49" y2="16.5" stroke-width="1.3"/>
  <line class="ink-l" x1="37" y1="22" x2="45" y2="22" stroke-width="1.3"/>
</svg>"#;

const INK_JOURNEY_TAX: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-l" x="5" y="16" width="5" height="7" rx="1" stroke-width="1"/>
  <rect class="ink-m" x="14" y="12" width="5" height="11" rx="1" stroke-width="1"/>
  <rect class="ink-i-fill" x="23" y="7" width="5" height="16" rx="1"/>
  <circle class="ink-s" cx="42" cy="14" r="8" stroke-width="1.2"/>
  <path class="ink-i-stroke" d="M39 10.5l3 3.8 3-3.8M42 14.3v4.2M39.5 15h5" stroke-width="1.1"/>
</svg>"#;

const INK_JOURNEY_LEAVING: &str = r#"<svg class="ink-glyph" width="52" height="26" viewBox="0 0 56 28" aria-hidden="true">
  <rect class="ink-s" x="4" y="6" width="18" height="16" rx="2" stroke-width="1.2"/>
  <line class="ink-m" x1="8" y1="11.5" x2="18" y2="11.5" stroke-width="1.2"/>
  <line class="ink-l" x1="8" y1="16.5" x2="14" y2="16.5" stroke-width="1.2"/>
  <path class="ink-l ink-dashed" d="M26 17c5-4 10-7 16-9" stroke-width="1.2"/>
  <path class="ink-v-stroke" d="M36 10l12-4-4 12-3-5-5-3z" stroke-width="1.2"/>
</svg>"#;

pub fn journey_visual(slug: &str) -> (&'static str, &'static str) {
    match slug {
        "just-moved" => (INK_JOURNEY_MOVED, "転"),
        "having-a-baby" => (INK_JOURNEY_BABY, "育"),
        "buying-or-building" => (INK_JOURNEY_HOME, "家"),
        "tax-and-money" => (INK_JOURNEY_TAX, "税"),
        "changing-jobs-or-leaving" => (INK_JOURNEY_LEAVING, "発"),
        _ => (INK_JOURNEY_MOVED, "旅"),
    }
}

// ---------------------------------------------------------------------------
// 4 Home Utility Strip Open Sumi-Ink Icons (18x18, drawn straight on paper)
// ---------------------------------------------------------------------------

pub fn utility_icon_svg(key: &str) -> &'static str {
    match key {
        "checklist" => r#"<svg class="ink-glyph" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><rect class="ink-s" x="4" y="4" width="16" height="16" rx="2.5" stroke-width="1.5"/><path class="ink-i-stroke" d="m8.5 12 2.4 2.4L15.5 9.5" stroke-width="1.6"/></svg>"#,
        "tools" => r#"<svg class="ink-glyph" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><rect class="ink-s" x="4" y="2.5" width="16" height="19" rx="2" stroke-width="1.5"/><path class="ink-s" d="M8 6.5h8M8 11.5h2M14 11.5h2M8 15.5h2M14 15.5h2" stroke-width="1.5"/></svg>"#,
        "packets" => r#"<svg class="ink-glyph" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M14 2.5H6a2 2 0 0 0-2 2v15a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8.5z" stroke-width="1.5"/><path class="ink-s" d="M14 2.5v6h6M9 13h6M9 17h4" stroke-width="1.4"/></svg>"#,
        "areas" => r#"<svg class="ink-glyph" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M20 10c0 6.5-8 12-8 12s-8-5.5-8-12a8 8 0 0 1 16 0z" stroke-width="1.5"/><circle class="ink-i-stroke" cx="12" cy="10" r="2.6" stroke-width="1.5"/></svg>"#,
        _ => r#"<svg class="ink-glyph" width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><circle class="ink-s" cx="12" cy="12" r="8" stroke-width="1.5"/></svg>"#,
    }
}

// ---------------------------------------------------------------------------
// 8 Domain Category Open Sumi-Ink Icons (18x18) + Mincho Hanko
// ---------------------------------------------------------------------------

pub fn domain_icon_and_hanko(cat: &str) -> (&'static str, &'static str) {
    match cat {
        "housing" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z" stroke-width="1.45"/></svg>"#,
            "住",
        ),
        "legal-exit" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M12 21.5s7.5-3.8 7.5-9.5V5L12 2.2 4.5 5v7c0 5.7 7.5 9.5 7.5 9.5z" stroke-width="1.45"/><path class="ink-v-stroke" d="M12 8.5v4.5M12 16h.01" stroke-width="1.6"/></svg>"#,
            "法",
        ),
        "finance" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><circle class="ink-s" cx="12" cy="12" r="8.5" stroke-width="1.45"/><path class="ink-i-stroke" d="M9 8l3 4 3-4M12 12v5M9.2 12.5h5.6M9.2 15h5.6" stroke-width="1.4"/></svg>"#,
            "財",
        ),
        "family" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><circle class="ink-s" cx="9" cy="8" r="2.8" stroke-width="1.45"/><circle class="ink-s" cx="16.5" cy="9.5" r="2" stroke-width="1.4"/><path class="ink-s" d="M3.5 19a5.5 5.5 0 0 1 11 0M14.5 19a3.8 3.8 0 0 1 6-2.8" stroke-width="1.45"/></svg>"#,
            "家",
        ),
        "immigration" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><rect class="ink-s" x="3" y="4.5" width="18" height="15" rx="2" stroke-width="1.45"/><circle class="ink-s" cx="9" cy="11" r="2" stroke-width="1.35"/><path class="ink-s" d="M14 10h4M14 14h4M6.5 16.5a3 3 0 0 1 5 0" stroke-width="1.35"/></svg>"#,
            "在",
        ),
        "healthcare" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M9 3.5h6v5.5h5.5v6H15v5.5H9V15H3.5V9H9z" stroke-width="1.45"/></svg>"#,
            "医",
        ),
        "work" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><rect class="ink-s" x="3" y="7" width="18" height="13" rx="2" stroke-width="1.45"/><path class="ink-s" d="M8.5 7V5.2A1.8 1.8 0 0 1 10.3 3.4h3.4a1.8 1.8 0 0 1 1.8 1.8V7M3 13h18" stroke-width="1.4"/></svg>"#,
            "働",
        ),
        "mobility" => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><circle class="ink-s" cx="6.5" cy="17.5" r="2.8" stroke-width="1.45"/><circle class="ink-s" cx="17.5" cy="17.5" r="2.8" stroke-width="1.45"/><path class="ink-s" d="M6.5 17.5L10 9h5l2.5 8.5M9 9h4M12 17.5l3-8.5" stroke-width="1.4"/></svg>"#,
            "車",
        ),
        _ => (
            r#"<svg class="ink-glyph" width="17" height="17" viewBox="0 0 24 24" aria-hidden="true"><path class="ink-s" d="M2.5 5.5A2.5 2.5 0 0 1 5 3h7v17.5H5A2.5 2.5 0 0 1 2.5 18zM21.5 5.5A2.5 2.5 0 0 0 19 3h-7v17.5h7a2.5 2.5 0 0 0 2.5-2.5z" stroke-width="1.45"/></svg>"#,
            "案",
        ),
    }
}

// ---------------------------------------------------------------------------
// 13 Minimalist Sumi-Ink City / Ward Micro-Skylines (56x24, drawn on paper)
// ---------------------------------------------------------------------------

const SKY_SHIBUYA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="22" x2="58" y2="22" stroke-width="1.1"/>
  <path class="ink-l ink-dashed" d="M10 25h40" stroke-width="1"/>
  <rect class="ink-s" x="8" y="10" width="9" height="12" stroke-width="1.15"/>
  <rect class="ink-i-stroke" x="20" y="4" width="11" height="18" stroke-width="1.25"/>
  <rect class="ink-s" x="34" y="8" width="11" height="14" stroke-width="1.15"/>
  <rect class="ink-m" x="48" y="13" width="6" height="9" stroke-width="1.1"/>
</svg>"#;

const SKY_MINATO: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <rect class="ink-m" x="8" y="12" width="10" height="11" stroke-width="1.1"/>
  <path class="ink-v-stroke" d="M30 3l3 11 4 9h-3l-4-6-4 6h-3l4-9zM28.2 13h3.6" stroke-width="1.25"/>
  <rect class="ink-m" x="43" y="10" width="9" height="13" stroke-width="1.1"/>
</svg>"#;

const SKY_SHINJUKU: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <rect class="ink-m" x="7" y="13" width="9" height="10" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M21 23V4h5v6h8V4h5v19" stroke-width="1.25"/>
  <rect class="ink-s" x="43" y="9" width="9" height="14" stroke-width="1.15"/>
</svg>"#;

const SKY_MEGURO: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <path class="ink-i-stroke" d="M4 22q14-3 26 0t26 0" stroke-width="1.2"/>
  <circle class="ink-v-stroke" cx="15" cy="12" r="5" stroke-width="1.1"/>
  <line class="ink-s" x1="15" y1="17" x2="15" y2="21" stroke-width="1.1"/>
  <rect class="ink-s" x="26" y="12" width="11" height="9" stroke-width="1.1"/>
  <circle class="ink-v-stroke" cx="46" cy="13" r="4.5" stroke-width="1.1"/>
  <line class="ink-s" x1="46" y1="17.5" x2="46" y2="21" stroke-width="1.1"/>
</svg>"#;

const SKY_SETAGAYA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <circle class="ink-s" cx="12" cy="14" r="4.5" stroke-width="1.1"/>
  <line class="ink-s" x1="12" y1="18.5" x2="12" y2="23" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M21 15l8-6 8 6v8H21v-8z" stroke-width="1.2"/>
  <path class="ink-m" d="M41 16l6-5 6 5v7H41v-7z" stroke-width="1.1"/>
</svg>"#;

const SKY_YOKOHAMA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <path class="ink-i-stroke" d="M4 22q12-2.5 26 0t26 0" stroke-width="1.15"/>
  <path class="ink-s" d="M10 21l2.5-16h5L20 21" stroke-width="1.2"/>
  <circle class="ink-i-stroke" cx="32" cy="13.5" r="6" stroke-width="1.25"/>
  <circle class="ink-s" cx="32" cy="13.5" r="1.4" stroke-width="1"/>
  <path class="ink-m" d="M43 21v-7l5.5-3.5L54 14v7" stroke-width="1.1"/>
</svg>"#;

const SKY_KAWASAKI: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <path class="ink-s" d="M7 23V12l12-3v14" stroke-width="1.15"/>
  <rect class="ink-i-stroke" x="24" y="7" width="11" height="16" stroke-width="1.2"/>
  <line class="ink-m" x1="42" y1="5" x2="42" y2="23" stroke-width="2"/>
  <line class="ink-m" x1="49" y1="9" x2="49" y2="23" stroke-width="2"/>
</svg>"#;

const SKY_KAMAKURA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <path class="ink-l" d="M2 22q14-14 28-4 14-10 28 4" stroke-width="1.15"/>
  <line class="ink-v-stroke" x1="20" y1="8.5" x2="40" y2="8.5" stroke-width="1.8"/>
  <line class="ink-v-stroke" x1="26" y1="12.5" x2="34" y2="12.5" stroke-width="1.3"/>
  <line class="ink-v-stroke" x1="25" y1="9.6" x2="25" y2="22" stroke-width="1.5"/>
  <line class="ink-v-stroke" x1="35" y1="9.6" x2="35" y2="22" stroke-width="1.5"/>
  <path class="ink-i-stroke" d="M8 23q10-2 22 0t22 0" stroke-width="1"/>
</svg>"#;

const SKY_SAITAMA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <rect class="ink-m" x="8" y="13" width="8" height="10" stroke-width="1.1"/>
  <path class="ink-s" d="M20 23q10-14 20 0" stroke-width="1.25"/>
  <path class="ink-i-stroke" d="M24 23q6-8 12 0" stroke-width="1.1"/>
  <rect class="ink-m" x="44" y="8" width="9" height="15" stroke-width="1.15"/>
</svg>"#;

const SKY_CHIBA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <path class="ink-i-stroke" d="M4 22q14-2 26 0t26 0" stroke-width="1.1"/>
  <line class="ink-s" x1="6" y1="13" x2="54" y2="13" stroke-width="1.4"/>
  <rect class="ink-i-stroke" x="22" y="7" width="16" height="5" rx="2.5" stroke-width="1.15"/>
  <line class="ink-m" x1="16" y1="13" x2="16" y2="21.5" stroke-width="1.2"/>
  <line class="ink-m" x1="30" y1="13" x2="30" y2="21.5" stroke-width="1.2"/>
  <line class="ink-m" x1="44" y1="13" x2="44" y2="21.5" stroke-width="1.2"/>
</svg>"#;

const SKY_OSAKA: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <path class="ink-s" d="M18 23l3-7h18l3 7" stroke-width="1.2"/>
  <path class="ink-i-stroke" d="M21 16l3-3h12l3 3" stroke-width="1.2"/>
  <path class="ink-s" d="M24 13v-4h12v4" stroke-width="1.15"/>
  <path class="ink-i-stroke" d="M23 9l7-5 7 5" stroke-width="1.25"/>
</svg>"#;

const SKY_KYOTO: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <line class="ink-l" x1="2" y1="23" x2="58" y2="23" stroke-width="1.1"/>
  <line class="ink-v-stroke" x1="30" y1="2" x2="30" y2="6" stroke-width="1.2"/>
  <path class="ink-v-stroke" d="M23 9l7-3 7 3" stroke-width="1.2"/>
  <path class="ink-s" d="M24 9h12v3.5H24z" stroke-width="1.05"/>
  <path class="ink-v-stroke" d="M20.5 15.5l9.5-3 9.5 3" stroke-width="1.2"/>
  <path class="ink-s" d="M22.5 15.5h15V23h-15z" stroke-width="1.1"/>
</svg>"#;

const SKY_KOBE: &str = r#"<svg class="ink-glyph" width="56" height="24" viewBox="0 0 60 26" aria-hidden="true">
  <path class="ink-l" d="M2 22q16-16 34-4 12-7 22 4" stroke-width="1.15"/>
  <path class="ink-v-stroke" d="M28 5h4l-1.5 9 2 8h-5l2-8z" stroke-width="1.2"/>
  <path class="ink-s" d="M40 22q6-7 12 0" stroke-width="1.1"/>
  <path class="ink-i-stroke" d="M6 23q14-2 26 0t22 0" stroke-width="1"/>
</svg>"#;

pub fn area_skyline_svg(slug: &str, prefecture: &str) -> &'static str {
    match slug {
        "shibuya-ku" => SKY_SHIBUYA,
        "minato-ku" => SKY_MINATO,
        "shinjuku-ku" => SKY_SHINJUKU,
        "meguro-ku" => SKY_MEGURO,
        "setagaya-ku" => SKY_SETAGAYA,
        "yokohama-shi" => SKY_YOKOHAMA,
        "kawasaki-shi" => SKY_KAWASAKI,
        "kamakura-shi" => SKY_KAMAKURA,
        "saitama-shi" => SKY_SAITAMA,
        "chiba-shi" => SKY_CHIBA,
        "osaka-shi" => SKY_OSAKA,
        "kyoto-shi" => SKY_KYOTO,
        "kobe-shi" => SKY_KOBE,
        _ => match prefecture {
            "Kanagawa" => SKY_KAMAKURA,
            "Saitama" | "Chiba" => SKY_SAITAMA,
            "Osaka" | "Kyoto" => SKY_KYOTO,
            _ => SKY_SHINJUKU,
        },
    }
}

// ---------------------------------------------------------------------------
// 16 Counter Packet Icons + 2-Char Mincho Hanko (shared /packets & /checklist)
// ---------------------------------------------------------------------------

pub fn packet_icon_and_hanko(slug: &str) -> (&'static str, &'static str) {
    match slug {
        "moving-in-ward-office" => (domain_icon_and_hanko("housing").0, "転入"),
        "moving-out-leaving-japan" => (domain_icon_and_hanko("legal-exit").0, "転出"),
        "filing-kakutei-shinkoku" => (domain_icon_and_hanko("finance").0, "確定"),
        "getting-tax-certificates" => (domain_icon_and_hanko("finance").0, "証明"),
        "visa-renewal-job-change" => (domain_icon_and_hanko("immigration").0, "在留"),
        "permanent-residency-application" => (domain_icon_and_hanko("immigration").0, "永住"),
        "registering-newborn-baby" => (domain_icon_and_hanko("family").0, "出生"),
        "registering-marriage" => (domain_icon_and_hanko("family").0, "婚姻"),
        "registering-personal-seal-inkan" => (domain_icon_and_hanko("immigration").0, "印鑑"),
        "applying-for-daycare-hoikuen" => (domain_icon_and_hanko("family").0, "保育"),
        "converting-drivers-license" => (domain_icon_and_hanko("mobility").0, "免許"),
        "opening-japanese-bank-account" => (domain_icon_and_hanko("finance").0, "口座"),
        "maina-card-renewal" => (domain_icon_and_hanko("immigration").0, "更新"),
        "hello-work-unemployment" => (domain_icon_and_hanko("work").0, "雇用"),
        "calling-consumer-hotline-188" => (domain_icon_and_hanko("legal-exit").0, "相談"),
        "applying-mental-health-support-disability-certificate" => {
            (domain_icon_and_hanko("healthcare").0, "医療")
        }
        _ => (domain_icon_and_hanko("immigration").0, "窓口"),
    }
}

/// Shared 3A seamless stationery counter-sheet card used on `/packets` and `/checklist`.
pub fn render_packet_card(
    href: &str,
    slug: &str,
    title: &str,
    jp_title: &str,
    fact1: &str,
    fact2: &str,
) -> String {
    let (icon_svg, hanko) = packet_icon_and_hanko(slug);
    let jp_html = if jp_title.trim().is_empty() || jp_title.trim() == title.trim() {
        String::new()
    } else {
        format!(r#"<span class="packet-jp" lang="ja">{}</span>"#, esc(jp_title))
    };
    let facts = match (fact1.trim(), fact2.trim()) {
        ("", "") => String::new(),
        (a, "") => esc(a),
        ("", b) => esc(b),
        (a, b) => format!("{} &middot; {}", esc(a), esc(b)),
    };
    format!(
        r#"<a class="packet-card" href="{href}">
          <div class="stationery-head">
            <span class="stationery-icon" aria-hidden="true">{icon_svg}</span>
            <span class="stationery-hanko stationery-hanko-wide" lang="ja" aria-hidden="true">{hanko}</span>
          </div>
          <div class="stationery-body">
            <span class="packet-title">{title}</span>
            {jp_html}
          </div>
          <span class="packet-facts">{facts}</span>
        </a>"#,
        href = esc(href),
        icon_svg = icon_svg,
        hanko = esc(hanko),
        title = esc(title),
        jp_html = jp_html,
        facts = facts,
    )
}
