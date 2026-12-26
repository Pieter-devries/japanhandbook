use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::areas;
use crate::crypto::{now_iso8601, today_ymd, uuid_v4};
use crate::db::Db;
use crate::error::{ApiError, ApiResult};
use crate::i18n::{self, ReaderLang};
use crate::models::{AuthContext, Citation, Guide, JapaneseTerm};
use crate::packets;
use crate::services::{
    auth, form_helper, guides, mail_decoder, medicine_checker, phrases, proposals, requests,
    salary_tax, scam_check, search,
};

#[derive(Debug, Clone)]
pub struct ViewerSession {
    pub auth: AuthContext,
    pub csrf_token: String,
}

pub const STRICT_ZERO_JS_CSP: &str = "default-src 'self'; script-src 'none'; style-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
pub const CANONICAL_ORIGIN: &str = "https://japanhandbook.jp";

pub const THEME_COLOR_LIGHT: &str = "#f7f4ed";
pub const THEME_COLOR_DARK: &str = "#131417";

pub(crate) const GUIDE_BOOK_ICON_SM: &str = r#"<svg class="related-card-icon" viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 5.5A2.5 2.5 0 0 1 4.5 3H12v18H4.5A2.5 2.5 0 0 1 2 18.5z"/><path d="M22 5.5A2.5 2.5 0 0 0 19.5 3H12v18h7.5a2.5 2.5 0 0 0 2.5-2.5z"/></svg>"#;
pub(crate) const CTA_ICON_BOOK: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 5.5A2.5 2.5 0 0 1 4.5 3H12v18H4.5A2.5 2.5 0 0 1 2 18.5z"/><path d="M22 5.5A2.5 2.5 0 0 0 19.5 3H12v18h7.5a2.5 2.5 0 0 0 2.5-2.5z"/></svg>"#;
pub(crate) const CTA_ICON_SHIELD: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"/></svg>"#;
pub(crate) const CTA_ICON_PACKETS: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M9 9h6M9 13h6M9 17h4"/></svg>"#;
pub(crate) const CTA_ICON_FORM: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="3" width="16" height="18" rx="2"/><path d="M8 8h8M8 12h8M8 16h5"/></svg>"#;
pub(crate) const CTA_ICON_CALC: &str = r#"<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="2" width="16" height="20" rx="2"/><path d="M8 6h8M8 11h2M14 11h2M8 15h2M14 15h2M8 19h8"/></svg>"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReaderTheme {
    #[default]
    Auto,
    Light,
    Dark,
}

impl ReaderTheme {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn supported() -> &'static [Self] {
        &[Self::Auto, Self::Light, Self::Dark]
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" | "system" | "default" => Some(Self::Auto),
            "light" | "day" => Some(Self::Light),
            "dark" | "night" => Some(Self::Dark),
            _ => None,
        }
    }

    /// Resolves the active reader theme in deterministic priority order:
    /// 1. Explicit query parameter (`?theme=`)
    /// 2. Persisted `jp_theme` cookie
    /// 3. Default (`ReaderTheme::Auto`, following OS `prefers-color-scheme`)
    pub fn resolve(query_theme: Option<&str>, cookie_theme: Option<&str>) -> Self {
        if let Some(raw) = query_theme {
            let trimmed = raw.trim();
            if trimmed.eq_ignore_ascii_case("clear") {
                return Self::Auto;
            }
            if let Some(theme) = Self::from_code(trimmed) {
                return theme;
            }
        }
        if let Some(theme) = cookie_theme.and_then(Self::from_code) {
            return theme;
        }
        Self::default()
    }

    /// Attribute appended to `<html>` (`""` for `Auto` so default SSR markup stays minimal).
    pub const fn html_attr(self) -> &'static str {
        match self {
            Self::Auto => "",
            Self::Light => r#" data-theme="light""#,
            Self::Dark => r#" data-theme="dark""#,
        }
    }

    /// `<meta name="color-scheme">` and `<meta name="theme-color">` tags for `<head>`.
    pub const fn head_color_meta_html(self) -> &'static str {
        match self {
            Self::Auto => {
                "  <meta name=\"color-scheme\" content=\"light dark\" />\n  <meta name=\"theme-color\" content=\"#f7f4ed\" media=\"(prefers-color-scheme: light)\" />\n  <meta name=\"theme-color\" content=\"#131417\" media=\"(prefers-color-scheme: dark)\" />"
            }
            Self::Light => {
                "  <meta name=\"color-scheme\" content=\"light\" />\n  <meta name=\"theme-color\" content=\"#f7f4ed\" />"
            }
            Self::Dark => {
                "  <meta name=\"color-scheme\" content=\"dark\" />\n  <meta name=\"theme-color\" content=\"#131417\" />"
            }
        }
    }
}

thread_local! {
    static ACTIVE_REQUEST_PATH: RefCell<String> = const { RefCell::new(String::new()) };
    static ACTIVE_READER_THEME: Cell<ReaderTheme> = const { Cell::new(ReaderTheme::Auto) };
}

struct ReaderThemeGuard(ReaderTheme);

impl Drop for ReaderThemeGuard {
    fn drop(&mut self) {
        ACTIVE_READER_THEME.with(|cell| cell.set(self.0));
    }
}

/// Runs `f` with the thread-local active [`ReaderTheme`] set for SSR pages, error pages,
/// counter modal cards, and ops views.
pub(crate) fn with_reader_theme<R>(theme: ReaderTheme, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_READER_THEME.with(|cell| cell.replace(theme));
    let _guard = ReaderThemeGuard(prev);
    f()
}

pub(crate) fn current_reader_theme() -> ReaderTheme {
    ACTIVE_READER_THEME.with(Cell::get)
}

struct RequestPathGuard(String);

impl Drop for RequestPathGuard {
    fn drop(&mut self) {
        let prev = std::mem::take(&mut self.0);
        ACTIVE_REQUEST_PATH.with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

/// Runs `f` with the thread-local safe relative request path set so footer language
/// switchers (`/set-lang?lang=...&next=...`) return readers to the exact page they are viewing.
pub(crate) fn with_request_path<R>(path: &str, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_REQUEST_PATH.with(|cell| {
        let mut slot = cell.borrow_mut();
        std::mem::replace(&mut *slot, path.to_string())
    });
    let _guard = RequestPathGuard(prev);
    f()
}

fn current_request_path() -> String {
    ACTIVE_REQUEST_PATH.with(|cell| {
        let slot = cell.borrow();
        if slot.is_empty() {
            "/".to_string()
        } else {
            slot.clone()
        }
    })
}

const DOMAIN_ORDER: &[&str] = &[
    "housing",
    "legal-exit",
    "finance",
    "family",
    "immigration",
    "healthcare",
    "work",
    "mobility",
];

const GUEST_USER_EMAIL: &str = "community-guest@japanhandbook.local";

pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn url_enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else if *b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub(crate) fn domain_meta(cat: &str) -> (&'static str, &'static str) {
    match cat {
        "housing" => ("Home, renting & building", "住宅・賃貸・外構"),
        "legal-exit" => ("Contracts, rights & leaving Japan", "契約・消費者・出国"),
        "finance" => ("Taxes, banking & transfers", "税金・銀行・送金"),
        "family" => ("Family & childcare", "子育て・保育園"),
        "immigration" => ("Visas & city hall", "在留資格・役所"),
        "healthcare" => ("Healthcare & emergencies", "医療・救急"),
        "work" => ("Work & business", "労働法・起業"),
        "mobility" => ("Driving & cars", "運転免許・車"),
        _ => ("General", "一般"),
    }
}

fn localized_domain_meta(cat: &str, lang: ReaderLang) -> (&'static str, &'static str) {
    let (en_label, jp) = domain_meta(cat);
    (i18n::localized_domain_label(cat, lang, en_label), jp)
}

fn localized_guide_copy(g: &Guide, lang: ReaderLang) -> (&str, &str) {
    if lang != ReaderLang::En {
        if let Some((title, summary)) = i18n::localized_guide_title_summary(&g.slug, lang) {
            let resolved_summary = if summary.trim().is_empty() {
                g.summary.as_str()
            } else {
                summary
            };
            return (title, resolved_summary);
        }
    }
    (g.title.as_str(), g.summary.as_str())
}

fn domain_description(cat: &str, lang: ReaderLang) -> &'static str {
    match (cat, lang) {
        ("housing", ReaderLang::Ja) => "日本での賃貸、マイホーム購入、注文住宅、リフォーム、ライフライン、ペット手続き。",
        ("legal-exit", ReaderLang::Ja) => "消費者保護、契約トラブル診断、警察・防犯、遺言、本帰国手続き。",
        ("finance", ReaderLang::Ja) => "確定申告、銀行口座、海外送金、新NISA・iDeCo、保険控除、税関ルール。",
        ("family", ReaderLang::Ja) => "妊娠・出産、新生児ビザ、保育園、ベビーシッター、学校、小児医療。",
        ("immigration", ReaderLang::Ja) => "在留資格、更新・転職届出、永住権、帰化、市区町村役所、マイナンバーカード。",
        ("healthcare", ReaderLang::Ja) => "健康保険、病院検索、処方薬、メンタルヘルス支援、介護保険、救急相談。",
        ("work", ReaderLang::Ja) => "労働法、失業保険、ハラスメント相談、育休・介護休業、開業・フリーランス。",
        ("mobility", ReaderLang::Ja) => "外免切替、運転免許更新、マイカー・車検、自転車の青切符と賠償保険。",
        (_, ReaderLang::Ja) => "日本政府・自治体の公式情報源に基づき確認した生活ガイド。",
        ("housing", ReaderLang::ZhHans) => "日本租房、购房、自建住宅、翻新补贴、水电宽带与养宠指南。",
        ("legal-exit", ReaderLang::ZhHans) => "消费者维权、合同防骗核查、报警安全、遗嘱与离日回国全流程。",
        ("finance", ReaderLang::ZhHans) => "报税、银行开户、跨境汇款、NISA 与养老金、保险抵税与海关规则。",
        ("family", ReaderLang::ZhHans) => "怀孕生育、新生儿 30 天签证、保育园、保姆补贴、公立/国际学校与儿科。",
        ("immigration", ReaderLang::ZhHans) => "工作签证、续签跳槽报备、永住许可、归化入籍、市区役所与个人番号卡。",
        ("healthcare", ReaderLang::ZhHans) => "健康保险、外语就医、处方药携药入境、心理健康补助、介护保险与急救。",
        ("work", ReaderLang::ZhHans) => "日本劳动法、离职失业保险、职场骚扰维权、产育假、自由职业与创业。",
        ("mobility", ReaderLang::ZhHans) => "外国驾照换证、买车车检、交通 IC 卡，以及自行车防盗登录与罚款新规。",
        (_, ReaderLang::ZhHans) => "面向在日外籍居民的实用生活指南，均对照日本政府官方来源核实。",
        ("housing", ReaderLang::En) => "Renting, buying, building, renovations, utilities, internet and pets in Japan.",
        ("legal-exit", ReaderLang::En) => "Consumer protection, contract checks, police safety, wills and leaving Japan.",
        ("finance", ReaderLang::En) => "Tax filing, banking, cross-border transfers, investments, insurance and customs.",
        ("family", ReaderLang::En) => "Pregnancy, registering a newborn, daycare, babysitters, schools and pediatrics.",
        ("immigration", ReaderLang::En) => "Visas, renewals, permanent residency, naturalization, city hall and ID cards.",
        ("healthcare", ReaderLang::En) => "Health insurance, clinics, prescriptions, mental health, nursing care and emergencies.",
        ("work", ReaderLang::En) => "Employment rights, job loss, unemployment benefits, harassment, leave and freelancing.",
        ("mobility", ReaderLang::En) => "Driver's licenses, owning a car, and bicycle registration, insurance and traffic rules.",
        (_, ReaderLang::En) => "Plain-English guides checked against official government sources.",
    }
}

struct JourneyStep {
    slug: &'static str,
    why: &'static str,
    why_ja: &'static str,
    why_zh: &'static str,
}

impl JourneyStep {
    const fn why_for(&self, lang: ReaderLang) -> &'static str {
        match lang {
            ReaderLang::En => self.why,
            ReaderLang::Ja => self.why_ja,
            ReaderLang::ZhHans => self.why_zh,
        }
    }
}

struct JourneyMeta {
    slug: &'static str,
    title: &'static str,
    title_ja: &'static str,
    title_zh: &'static str,
    desc: &'static str,
    desc_ja: &'static str,
    desc_zh: &'static str,
    steps: &'static [JourneyStep],
}

impl JourneyMeta {
    const fn title_for(&self, lang: ReaderLang) -> &'static str {
        match lang {
            ReaderLang::En => self.title,
            ReaderLang::Ja => self.title_ja,
            ReaderLang::ZhHans => self.title_zh,
        }
    }

    const fn desc_for(&self, lang: ReaderLang) -> &'static str {
        match lang {
            ReaderLang::En => self.desc,
            ReaderLang::Ja => self.desc_ja,
            ReaderLang::ZhHans => self.desc_zh,
        }
    }
}

fn format_guide_count(count: usize, lang: ReaderLang) -> String {
    match lang {
        ReaderLang::En => {
            if count == 1 {
                "1 guide".to_string()
            } else {
                format!("{count} guides")
            }
        }
        ReaderLang::Ja => format!("{count} 件のガイド"),
        ReaderLang::ZhHans => format!("{count} 篇指南"),
    }
}

const JOURNEYS: &[JourneyMeta] = &[
    JourneyMeta {
        slug: "just-moved",
        title: "Just moved to Japan",
        title_ja: "日本へ引っ越したばかり",
        title_zh: "刚搬到日本",
        desc: "Ward office, bank account, SIM, utilities, and your first 14 days.",
        desc_ja: "役所での転入届、銀行口座、携帯SIM、ライフラインなど最初の14日間。",
        desc_zh: "市区役所登记、银行开户、手机卡、水电煤气与头 14 天必办事项。",
        steps: &[
            JourneyStep {
                slug: "ward-office-juminhyo-inkan-moving-kanto",
                why: "Register your address within 14 days and get your residence certificate.",
                why_ja: "引越し後14日以内に役所で転入届を出し、住民票を取得します。",
                why_zh: "搬入后 14 天内到役所登记住址，并开具住民票。",
            },
            JourneyStep {
                slug: "maina-card-mynaportal-health-insurance-kanto",
                why: "Understand your My Number Card, health insurance linking, and visa-expiry renewal rules.",
                why_ja: "マイナンバーカード、マイナ保険証の紐づけ、ビザ更新後の有効期限延長を確認します。",
                why_zh: "了解个人番号卡、绑定医保卡以及签证更新后的电子证书延期规则。",
            },
            JourneyStep {
                slug: "opening-bank-account-credit-cards-cashless-kanto",
                why: "Avoid the 6-month bank restriction and middle-name katakana traps.",
                why_ja: "来日6ヶ月制限やミドルネームのカタカナ表記トラブルを避けて口座開設します。",
                why_zh: "避开抵日 6 个月银行开户限制及片假名拼写不一致的常见坑。",
            },
            JourneyStep {
                slug: "mobile-sim-home-internet-nhk-kanto",
                why: "Set up a phone plan, home fiber internet, and handle NHK visits calmly.",
                why_ja: "携帯SIM・光回線の契約手順と、NHK訪問時の落ち着いた対応を確認します。",
                why_zh: "办理日本手机号与家庭光纤宽带，并冷静应对 NHK 上门拜访。",
            },
            JourneyStep {
                slug: "utilities-garbage-sodai-gomi-disaster-prep-kanto",
                why: "Start electricity, gas, and water, and learn local trash sorting and oversized-waste rules.",
                why_ja: "電気・ガス・水道の開通と、地域のごみ分別・粗大ごみ予約ルールを押さえます。",
                why_zh: "开通水电煤气，掌握当地垃圾分类与大型垃圾预约规则。",
            },
            JourneyStep {
                slug: "bicycles-registration-insurance-traffic-fines-kanto",
                why: "Register your bicycle, check local liability insurance rules, and avoid new traffic fines.",
                why_ja: "自転車の防犯登録、賠償責任保険、2026年の青切符ルールを確認します。",
                why_zh: "完成自行车防盗登录、投保赔偿责任险并了解交通违章蓝单新规。",
            },
        ],
    },
    JourneyMeta {
        slug: "having-a-baby",
        title: "Having a baby",
        title_ja: "妊娠・出産・子育て",
        title_zh: "迎接新生儿",
        desc: "Birth registration, the 30-day visa rule, grants, and daycare.",
        desc_ja: "出生届、30日以内の新生児ビザ申請、各種給付金、保育園の申し込み。",
        desc_zh: "出生登记、30 天签证规定、育儿津贴与保育园申请。",
        steps: &[
            JourneyStep {
                slug: "pregnancy-childbirth-allowances-kanto",
                why: "Get your Mother and Child Handbook, prenatal vouchers, and the ¥500,000 childbirth grant.",
                why_ja: "母子健康手帳、妊婦健診受診票、50万円の出産育児一時金の受け取り方を確認します。",
                why_zh: "领取母子健康手册、产检补助券与 50 万日元分娩补助。",
            },
            JourneyStep {
                slug: "registering-newborn-baby-30-day-visa-kanto",
                why: "Register the birth within 14 days and apply for your baby's visa within 30 days.",
                why_ja: "出生後14日以内に役所で出生届を出し、30日以内に入管で在留資格を取得します。",
                why_zh: "出生后 14 天内向役所提交出生届，并在 30 天内向入管局申请在留资格。",
            },
            JourneyStep {
                slug: "daycare-hoikuen-kanto",
                why: "Learn how municipal daycare points work and when to apply.",
                why_ja: "市区町村ごとの保育園指数（ポイント）と4月入園の応募スケジュールを確認します。",
                why_zh: "了解各市区保育园积分规则及集中入园申请时间线。",
            },
            JourneyStep {
                slug: "babysitters-childcare-support-kanto",
                why: "Find vetted babysitters and municipal hourly childcare subsidies.",
                why_ja: "届出済みベビーシッターの確認方法と東京都・自治体の時間単位補助を調べます。",
                why_zh: "核验正规保姆资质并申领东京都及市区每小时育儿补贴。",
            },
            JourneyStep {
                slug: "international-schools-tuition-subsidies-pediatrics-kanto",
                why: "Claim free child medical cards, routine vaccines, and school tuition subsidies.",
                why_ja: "子ども医療費助成証、定期予防接種、学校の授業料支援対象条件を確認します。",
                why_zh: "申领儿童免费医疗证、按时接种常规疫苗并核查学校学费补贴资格。",
            },
        ],
    },
    JourneyMeta {
        slug: "buying-or-building",
        title: "Buying or building a home",
        title_ja: "マイホーム購入・注文住宅",
        title_zh: "买房或自建住宅",
        desc: "Hazard maps, mortgages, exterior contracts, taxes, and solar.",
        desc_ja: "ハザードマップ、住宅ローン、外構契約、不動産の税金、太陽光補助金。",
        desc_zh: "灾害风险地图、房贷、外构合同、不动产税与太阳能补助。",
        steps: &[
            JourneyStep {
                slug: "buying-land-hazard-maps-ground-surveys-kanto",
                why: "Check flood and landslide hazard maps, ground surveys, and setback rules before making an offer.",
                why_ja: "買付前に洪水・土砂災害マップ、地盤調査、道路セットバック規定を確認します。",
                why_zh: "出价前先核查洪水滑坡灾害图、地基勘测与道路退线规则。",
            },
            JourneyStep {
                slug: "mortgages-home-loans-buying-property-kanto",
                why: "Compare home loans, Flat 35, and split-disbursement financing for foreign buyers.",
                why_ja: "外国籍向けの銀行住宅ローン、フラット35、つなぎ融資・分割実行を比較します。",
                why_zh: "对比外籍购房者的银行房贷、Flat 35 与建房分期放款方案。",
            },
            JourneyStep {
                slug: "building-a-house-exterior-gaiko-kanto",
                why: "Check the ¥5 million contractor license rule, avoid lump-sum quotes, and protect your warranty.",
                why_ja: "500万円の建設業許可ルール、一式見積もりの注意点、瑕疵保証の境界を確認します。",
                why_zh: "核查 500 万日元建设业许可门槛、避开打包模糊报价并守住保修权益。",
            },
            JourneyStep {
                slug: "property-taxes-registration-earthquake-insurance-kanto",
                why: "File for real estate acquisition tax reductions and set up fire and earthquake insurance.",
                why_ja: "不動産取得税の軽減申告を行い、火災保険・地震保険を適切に手配します。",
                why_zh: "申报不动产取得税减免并合理配置火灾与地震保险。",
            },
            JourneyStep {
                slug: "solar-panels-subsidies-kanto",
                why: "Stack solar and battery subsidies and check payback and moving clawback rules.",
                why_ja: "太陽光・蓄電池補助金を併用し、交付決定前着工NGや返還要件を確認します。",
                why_zh: "叠加光伏与蓄电池补贴，核对审批顺序与搬迁补贴追回红线。",
            },
            JourneyStep {
                slug: "home-renovations-eco-subsidies-kanto",
                why: "Combine national window insulation, water heater, and seismic upgrade grants.",
                why_ja: "国の内窓断熱・省エネ給湯器・耐震改修補助金と自治体助成を組み合わせます。",
                why_zh: "组合申请国家内窗隔热、高效热水器与抗震加固补贴。",
            },
        ],
    },
    JourneyMeta {
        slug: "tax-and-money",
        title: "Tax season & money",
        title_ja: "確定申告・税金とお金",
        title_zh: "报税季与个人财务",
        desc: "Filing taxes, foreign income, transfers, NISA, and deductions.",
        desc_ja: "確定申告、国外所得、海外送金、新NISA、各種所得控除まとめ。",
        desc_zh: "确定申告、海外收入、跨境汇款、NISA 与各项税务扣除。",
        steps: &[
            JourneyStep {
                slug: "taxes-kakutei-shinkoku-banking-kanto",
                why: "Check whether you need to file a tax return, how resident tax works, and overseas asset reporting.",
                why_ja: "確定申告の要否、翌年6月からの住民税の仕組み、国外財産調書を確認します。",
                why_zh: "确认是否需要自行确定申告、理解住民税滞后机制与海外资产申报。",
            },
            JourneyStep {
                slug: "cross-border-taxes-rsus-foreign-tax-credits-kanto",
                why: "Report RSUs, foreign income, and foreign tax credits.",
                why_ja: "海外RSU（株式報酬）、国外源泉所得、外国税額控除を正しく申告します。",
                why_zh: "合规申报海外股权激励（RSU）、境外所得与外国税额控除。",
            },
            JourneyStep {
                slug: "furusato-nozei-medical-deductions-gift-tax-kanto",
                why: "Lower your taxes with hometown donations and medical expense deductions.",
                why_ja: "ふるさと納税と医療費控除を活用して所得税・住民税を適正に軽減します。",
                why_zh: "善用故乡纳税与医疗费控除合法降低所得税与住民税。",
            },
            JourneyStep {
                slug: "life-earthquake-insurance-tax-deductions-kanto",
                why: "Claim life and earthquake insurance deductions on your year-end adjustment or return.",
                why_ja: "年末調整や確定申告で生命保険料控除・地震保険料控除を忘れずに申告します。",
                why_zh: "在年末调整或确定申告中申报生命保险与地震保险扣除。",
            },
            JourneyStep {
                slug: "currency-exchange-overseas-remittances-kanto",
                why: "Send money abroad without hidden exchange markups and prepare bank source-of-funds checks.",
                why_ja: "為替手数料を抑えて海外送金し、銀行の原資確認・AML照会書類を準備します。",
                why_zh: "降低跨境汇款隐性汇差成本，并提前备齐银行资金来源核查材料。",
            },
        ],
    },
    JourneyMeta {
        slug: "changing-jobs-or-leaving",
        title: "Changing jobs or leaving Japan",
        title_ja: "転職・退職・日本出国",
        title_zh: "换工作或离开日本",
        desc: "Visa notifications, unemployment, deposits, and exit steps.",
        desc_ja: "入管への14日以内届出、失業保険、敷金精算、本帰国前の全手続き。",
        desc_zh: "入管局申报、失业保险、退房押金与离境前手续。",
        steps: &[
            JourneyStep {
                slug: "visa-renewal-change-status-switching-jobs-kanto",
                why: "Notify Immigration within 14 days of leaving or joining a company and check work eligibility.",
                why_ja: "退職・入社から14日以内に入管へ届け出て、新しい職種が在留資格に合うか確認します。",
                why_zh: "离职或入职后 14 天内向入管局报备，并核实新岗位是否符合现有签证。",
            },
            JourneyStep {
                slug: "labor-law-employment-contracts-disputes-kanto",
                why: "Know your rights on paid leave, notice periods, dismissal, and pressured resignations.",
                why_ja: "有給休暇消化、退職予告期間、解雇規制、退職勧奨への法的権利を確認します。",
                why_zh: "掌握带薪年假、辞职通知期、解雇保护及应对劝退（退職勧奨）的法定权利。",
            },
            JourneyStep {
                slug: "unemployment-insurance-job-loss-reskilling-kanto",
                why: "Apply at Hello Work, compare post-job health insurance options, and check reskilling grants.",
                why_ja: "ハローワークの失業給付、退職後の健康保険切替、教育訓練給付金を確認します。",
                why_zh: "前往 Hello Work 申领失业金、对比离职后医保方案并查询技能再培训补贴。",
            },
            JourneyStep {
                slug: "rental-contracts-tenant-rights-disputes-kanto",
                why: "Give proper move-out notice and avoid unfair wallpaper and cleaning deductions.",
                why_ja: "期限内に退去予告を行い、国交省ガイドラインに基づき不当な敷金請求を防ぎます。",
                why_zh: "按期发出解约通知，并依据国土交通省指引拒绝不合理的壁纸与清洁扣款。",
            },
            JourneyStep {
                slug: "consumer-rights-cooling-off-leaving-japan-kanto",
                why: "Appoint a tax representative, close utilities and pensions, and wrap up before flying out.",
                why_ja: "出国前に納税管理人の選任、海外転出届、ライフライン解約、年金手続きを完了します。",
                why_zh: "离境前指定纳税管理人、结清水电账户、办理海外转出届并规划年金脱退一时金。",
            },
        ],
    },
];

fn find_journey(slug: &str) -> Option<&'static JourneyMeta> {
    JOURNEYS.iter().find(|j| j.slug == slug)
}

fn journey_neighbors_for(slug: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    for j in JOURNEYS {
        for (i, step) in j.steps.iter().enumerate() {
            if step.slug == slug {
                if i > 0 {
                    out.push(j.steps[i - 1].slug);
                }
                if i + 1 < j.steps.len() {
                    out.push(j.steps[i + 1].slug);
                }
            }
        }
    }
    out
}

fn truncate_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Trims any trailing unclosed opening bracket/quote (`(`, `（`, `「`, `《`) left after truncation.
fn strip_unclosed_openers(s: &mut String, min_chars: usize) {
    for (open, close) in [('(', ')'), ('（', '）'), ('「', '」'), ('《', '》')] {
        while s.matches(open).count() > s.matches(close).count() {
            if let Some(idx) = s.rfind(open) {
                if s[..idx].chars().count() >= min_chars {
                    s.truncate(idx);
                    continue;
                }
            }
            break;
        }
    }
}

/// Truncates a `<meta name="description">` cleanly at word or CJK punctuation boundaries
/// without splitting numeric thousands separators (e.g. `10,000`) or leaving unclosed brackets.
fn truncate_meta_desc(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let budget = max_chars.saturating_sub(1);
    let prefix: String = trimmed.chars().take(budget).collect();
    let min_chars = budget / 2;

    let mut cut_str = if let Some(cut) = prefix
        .char_indices()
        .rev()
        .find(|&(idx, ch)| {
            let next_char = trimmed[idx + ch.len_utf8()..].chars().next();
            let is_numeric_comma = ch == ',' && next_char.is_some_and(|n| n.is_ascii_digit());
            let is_break = !is_numeric_comma
                && (ch.is_whitespace() || matches!(ch, '。' | '、' | '，' | '；' | ',' | ';'));
            is_break && prefix[..idx].chars().count() >= min_chars
        })
        .map(|(idx, _)| idx)
    {
        prefix[..cut].to_string()
    } else {
        prefix.clone()
    };

    strip_unclosed_openers(&mut cut_str, min_chars / 2);
    let clean = cut_str
        .trim_end_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | ';' | ':' | '、' | '，' | '；' | '(' | '（' | '「' | '《' | '-'
                )
        })
        .trim();
    if !clean.is_empty() {
        format!("{clean}…")
    } else {
        format!("{}…", prefix.trim_end())
    }
}

/// Trims overly long guide titles cleanly at clause boundaries for `<title>` / `og:title`
/// while preserving full `<h1>` headings on the page.
fn compact_seo_title(title: &str, lang: ReaderLang) -> String {
    let trimmed = title.trim();
    let max_chars = match lang {
        ReaderLang::En => 72,
        ReaderLang::Ja | ReaderLang::ZhHans => 44,
    };
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    let scan_window: String = trimmed.chars().take(max_chars + 3).collect();
    let prefix: String = trimmed.chars().take(max_chars).collect();
    let min_chars = max_chars / 2;
    let separators = match lang {
        ReaderLang::En => &[": ", ", ", " & ", " / ", " - "][..],
        ReaderLang::Ja | ReaderLang::ZhHans => &["：", "、", "・", "／", "（", ": ", ", "][..],
    };

    let mut best_end: Option<usize> = None;
    for sep in separators {
        for (idx, _) in scan_window.match_indices(sep) {
            let head = &scan_window[..idx];
            let char_len = head.chars().count();
            let balanced_parens = head.matches('(').count() == head.matches(')').count()
                && head.matches('（').count() == head.matches('）').count()
                && head.matches('「').count() == head.matches('」').count()
                && head.matches('《').count() == head.matches('》').count();
            if char_len >= min_chars
                && char_len <= max_chars
                && balanced_parens
                && best_end.is_none_or(|cur| idx > cur)
            {
                best_end = Some(idx);
            }
        }
    }

    let mut candidate = String::new();
    if let Some(idx) = best_end {
        candidate.push_str(&scan_window[..idx]);
    } else if lang == ReaderLang::En {
        if let Some(idx) = prefix.rfind(|c: char| c.is_whitespace()) {
            if prefix[..idx].chars().count() >= min_chars {
                candidate.push_str(&prefix[..idx]);
            } else {
                candidate.push_str(&prefix);
            }
        } else {
            candidate.push_str(&prefix);
        }
    } else {
        candidate.push_str(&prefix);
    }

    strip_unclosed_openers(&mut candidate, min_chars / 2);

    let cleaned = candidate
        .trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ':' | ',' | '&' | '/' | '-' | '：' | '、' | '・')
        })
        .trim();
    if cleaned.is_empty() {
        truncate_meta_desc(trimmed, max_chars)
    } else {
        cleaned.to_string()
    }
}

/// Escapes `text` and highlights case-insensitive token occurrences (len >= 2)
/// with `<mark class="search-hit">...</mark>`, safely across UTF-8 boundaries.
fn highlight_snippet_html(text: &str, query: &str) -> String {
    let mut tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .map(|t| t.trim_matches(['-', '_']).to_lowercase())
        .filter(|t| t.chars().count() >= 2)
        .collect();
    if !query.is_ascii() {
        for bi in search::extract_cjk_bigrams(&tokens) {
            if !tokens.contains(&bi) {
                tokens.push(bi);
            }
        }
    }
    if tokens.is_empty() {
        return esc(text);
    }

    let chars: Vec<char> = text.chars().collect();
    let lower_chars: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut mark = vec![false; chars.len()];

    for tok in &tokens {
        let tok_chars: Vec<char> = tok.chars().collect();
        let tlen = tok_chars.len();
        if tlen == 0 || tlen > lower_chars.len() {
            continue;
        }
        for i in 0..=(lower_chars.len() - tlen) {
            if lower_chars[i..i + tlen] == tok_chars[..] {
                for m in &mut mark[i..i + tlen] {
                    *m = true;
                }
            }
        }
    }

    let mut out = String::with_capacity(text.len() + 32);
    let mut in_mark = false;
    for (idx, &ch) in chars.iter().enumerate() {
        if mark[idx] && !in_mark {
            out.push_str(r#"<mark class="search-hit">"#);
            in_mark = true;
        } else if !mark[idx] && in_mark {
            out.push_str("</mark>");
            in_mark = false;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    if in_mark {
        out.push_str("</mark>");
    }
    out
}

pub(crate) fn localized_human_date(iso: &str, lang: ReaderLang) -> String {
    let parts: Vec<&str> = iso.split('-').collect();
    if parts.len() == 3 {
        let month_num = parts[1].trim_start_matches('0');
        let day_num = parts[2].trim_start_matches('0');
        let day_str = if day_num.is_empty() { parts[2] } else { day_num };
        if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
            if parts[1].len() == 2 && parts[1].chars().all(|c| c.is_ascii_digit()) {
                let m_str = if month_num.is_empty() { parts[1] } else { month_num };
                return format!("{}年{}月{}日", parts[0], m_str, day_str);
            }
            return iso.to_string();
        }
        let month = match parts[1] {
            "01" => "Jan",
            "02" => "Feb",
            "03" => "Mar",
            "04" => "Apr",
            "05" => "May",
            "06" => "Jun",
            "07" => "Jul",
            "08" => "Aug",
            "09" => "Sep",
            "10" => "Oct",
            "11" => "Nov",
            "12" => "Dec",
            _ => return iso.to_string(),
        };
        return format!("{day_str} {month} {}", parts[0]);
    }
    iso.to_string()
}

pub(crate) fn human_date(iso: &str) -> String {
    localized_human_date(iso, i18n::current_reader_lang())
}

fn human_authority(raw: &str) -> &'static str {
    match (raw, i18n::current_reader_lang()) {
        ("national_gov", ReaderLang::Ja) => "国の機関",
        ("prefectural_gov", ReaderLang::Ja) => "都道府県",
        ("municipal_gov", ReaderLang::Ja) => "市区町村役所",
        ("quasi_gov_primary", ReaderLang::Ja) => "公的機関",
        ("foreign_gov", ReaderLang::Ja) => "外国政府機関",
        (_, ReaderLang::Ja) => "公式出典",
        ("national_gov", ReaderLang::ZhHans) => "日本中央政府",
        ("prefectural_gov", ReaderLang::ZhHans) => "都道府县政府",
        ("municipal_gov", ReaderLang::ZhHans) => "市区役所",
        ("quasi_gov_primary", ReaderLang::ZhHans) => "官方公共机构",
        ("foreign_gov", ReaderLang::ZhHans) => "外国政府机构",
        (_, ReaderLang::ZhHans) => "官方来源",
        ("national_gov", ReaderLang::En) => "Government of Japan",
        ("prefectural_gov", ReaderLang::En) => "Prefectural government",
        ("municipal_gov", ReaderLang::En) => "City or ward office",
        ("quasi_gov_primary", ReaderLang::En) => "Official public agency",
        ("foreign_gov", ReaderLang::En) => "Foreign government",
        (_, ReaderLang::En) => "Official source",
    }
}

fn human_language(raw: &str) -> &str {
    match (raw, i18n::current_reader_lang()) {
        ("ja", ReaderLang::Ja) => "日本語",
        ("en", ReaderLang::Ja) => "英語",
        ("ja/en" | "en/ja" | "bilingual", ReaderLang::Ja) => "日本語・英語",
        ("ja", ReaderLang::ZhHans) => "日语",
        ("en", ReaderLang::ZhHans) => "英语",
        ("ja/en" | "en/ja" | "bilingual", ReaderLang::ZhHans) => "日语・英语",
        ("ja", ReaderLang::En) => "Japanese",
        ("en", ReaderLang::En) => "English",
        ("ja/en" | "en/ja" | "bilingual", ReaderLang::En) => "Japanese & English",
        (other, _) => other,
    }
}

pub(crate) fn localized_prefecture_label(pref: &str, lang: ReaderLang) -> &str {
    match (pref, lang) {
        ("Tokyo", ReaderLang::Ja) => "東京都",
        ("Kanagawa", ReaderLang::Ja) => "神奈川県",
        ("Saitama", ReaderLang::Ja) => "埼玉県",
        ("Chiba", ReaderLang::Ja) => "千葉県",
        ("Osaka", ReaderLang::Ja) => "大阪府",
        ("Kyoto", ReaderLang::Ja) => "京都府",
        ("Hyogo", ReaderLang::Ja) => "兵庫県",
        ("Tokyo", ReaderLang::ZhHans) => "东京都",
        ("Kanagawa", ReaderLang::ZhHans) => "神奈川县",
        ("Saitama", ReaderLang::ZhHans) => "埼玉县",
        ("Chiba", ReaderLang::ZhHans) => "千叶县",
        ("Osaka", ReaderLang::ZhHans) => "大阪府",
        ("Kyoto", ReaderLang::ZhHans) => "京都府",
        ("Hyogo", ReaderLang::ZhHans) => "兵库县",
        _ => pref,
    }
}

fn human_request_status(raw: &str) -> &'static str {
    match raw {
        "open" => "Open",
        "researching" => "Researching",
        "proposal_linked" => "Draft in review",
        "fulfilled" => "Published",
        "declined" => "Closed",
        _ => "Open",
    }
}

fn human_proposal_status(raw: &str) -> &'static str {
    match raw {
        "pending_review" => "In review",
        "changes_requested" => "Needs edits",
        "merged" => "Published",
        "rejected" => "Closed",
        _ => "In review",
    }
}

fn title_case_slug(s: &str) -> String {
    s.split('-')
        .filter(|p| !p.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn is_disallowed_url_left_boundary(b: u8) -> bool {
    matches!(
        b,
        b'@' | b'.' | b'-' | b'/' | b'=' | b'?' | b':' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z'
    )
}

fn validate_authoritative_inline_url(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("://") && !lower.starts_with("https://") {
        return None;
    }
    let candidate = if lower.starts_with("https://") {
        format!("https://{}", &raw[8..])
    } else {
        format!("https://{raw}")
    };
    let (_, host) = crate::citations::parse_strict_https_url(&candidate).ok()?;
    crate::citations::infer_authority_type(&host)?;
    Some(candidate)
}

fn official_jp_url_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\A(?:https://)?[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*\.jp(?:/[a-zA-Z0-9._~:/?#\[\]@!$&'*+,;=%-]*)?",
        )
        .expect("valid anchored official jp url regex")
    })
}

fn http_url_token_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"\A(?i:https?://)[^\s<>"'()\]】）」]+"#)
            .expect("valid anchored http url token regex")
    })
}

fn is_exact_official_jp_url(raw: &str) -> bool {
    !raw.is_empty()
        && official_jp_url_prefix_re()
            .find(raw)
            .is_some_and(|m| m.start() == 0 && m.end() == raw.len())
        && validate_authoritative_inline_url(raw).is_some()
}

fn match_official_jp_url_at(raw: &str, idx: usize) -> Option<(&str, String)> {
    let bytes = raw.as_bytes();
    if idx >= bytes.len() || !bytes[idx].is_ascii_alphanumeric() {
        return None;
    }
    if idx > 0 && is_disallowed_url_left_boundary(bytes[idx - 1]) {
        return None;
    }
    let m = official_jp_url_prefix_re().find(&raw[idx..])?;
    let clean = m
        .as_str()
        .trim_end_matches(['.', ',', ';', ':', ')', ']', '"', '\'', '!', '?']);
    if clean.is_empty() {
        return None;
    }
    let href = validate_authoritative_inline_url(clean)?;
    Some((clean, href))
}

fn render_inline_portal_link(raw_url: &str, href: &str) -> String {
    format!(
        r#"<a class="inline-portal-link" href="{}" target="_blank" rel="noopener">{} &nearr;</a>"#,
        esc(href),
        esc(raw_url),
    )
}

/// Converts inline markdown (`**bold**`, `` `code` ``, `[text](https://...)`) to safe HTML,
/// auto-linking bare or backticked authoritative official portals from `citations.rs`.
/// Input must be plain text (not pre-escaped); this function escapes all literal text.
fn render_inline_md(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Bold: **...**
        if bytes[i..].starts_with(b"**") {
            if let Some(rel_end) = raw[i + 2..].find("**") {
                let inner = &raw[i + 2..i + 2 + rel_end];
                if !inner.is_empty() {
                    out.push_str("<strong>");
                    out.push_str(&render_inline_md(inner));
                    out.push_str("</strong>");
                    i += 2 + rel_end + 2;
                    continue;
                }
            }
        }
        // Italic: *...*
        if bytes[i] == b'*' && !bytes[i..].starts_with(b"**") {
            if let Some(rel_end) = raw[i + 1..].find('*') {
                let inner = &raw[i + 1..i + 1 + rel_end];
                if !inner.is_empty() && !inner.starts_with(' ') && !inner.ends_with(' ') {
                    out.push_str("<em>");
                    out.push_str(&render_inline_md(inner));
                    out.push_str("</em>");
                    i += 1 + rel_end + 1;
                    continue;
                }
            }
        }
        // Inline code: `...` (auto-link standalone authoritative official URLs)
        if bytes[i] == b'`' {
            if let Some(rel_end) = raw[i + 1..].find('`') {
                let inner = &raw[i + 1..i + 1 + rel_end];
                let trimmed = inner.trim();
                if is_exact_official_jp_url(trimmed) {
                    if let Some(href) = validate_authoritative_inline_url(trimmed) {
                        out.push_str(&render_inline_portal_link(trimmed, &href));
                    } else {
                        out.push_str("<code>");
                        out.push_str(&esc(inner));
                        out.push_str("</code>");
                    }
                } else {
                    out.push_str("<code>");
                    out.push_str(&esc(inner));
                    out.push_str("</code>");
                }
                i += 1 + rel_end + 1;
                continue;
            }
        }
        // Link: [label](url). Allow only safe relative paths or external HTTPS URLs on official domains.
        if bytes[i] == b'[' {
            if let Some(close_bracket) = raw[i + 1..].find("](") {
                let label = &raw[i + 1..i + 1 + close_bracket];
                let after = i + 1 + close_bracket + 2;
                if let Some(close_paren) = raw[after..].find(')') {
                    let href = raw[after..after + close_paren].trim();
                    let safe_relative = href.starts_with('/')
                        && !href.starts_with("//")
                        && !href.contains('\\')
                        && href.chars().all(|c| !c.is_control());
                    let safe_external =
                        href.starts_with("https://") && crate::citations::is_authoritative_url(href);
                    if safe_relative || safe_external {
                        let target = if safe_external {
                            r#" target="_blank" rel="noopener""#
                        } else {
                            ""
                        };
                        out.push_str(&format!(
                            r#"<a href="{}"{}>{}</a>"#,
                            esc(href),
                            target,
                            esc(label)
                        ));
                        i = after + close_paren + 1;
                        continue;
                    }
                }
            }
        }
        // Consume explicit http(s):// tokens wholesale so embedded hosts in non-authoritative or http:// URLs cannot re-match
        if let Some(m) = http_url_token_prefix_re().find(&raw[i..]) {
            let clean = m
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', ')', ']', '"', '\'', '!', '?']);
            let boundary_ok = i == 0 || !is_disallowed_url_left_boundary(bytes[i - 1]);
            if !clean.is_empty() {
                if boundary_ok {
                    if let Some(href) = validate_authoritative_inline_url(clean) {
                        out.push_str(&render_inline_portal_link(clean, &href));
                        i += clean.len();
                        continue;
                    }
                }
                out.push_str(&esc(clean));
                i += clean.len();
                continue;
            }
        }
        // Bare authoritative official .jp portal URL
        if let Some((clean_url, href)) = match_official_jp_url_at(raw, i) {
            out.push_str(&render_inline_portal_link(clean_url, &href));
            i += clean_url.len();
            continue;
        }

        // Advance one UTF-8 character safely
        let ch = raw[i..].chars().next().unwrap();
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
        i += ch.len_utf8();
    }

    out
}

fn strip_ordered_prefix(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut digits = 0;
    while digits < bytes.len() && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if digits > 0 && digits + 1 < bytes.len() && bytes[digits] == b'.' && bytes[digits + 1] == b' ' {
        Some(line[digits + 2..].trim())
    } else {
        None
    }
}

/// Renders guide `body_markdown` into clean semantic HTML (`h3`, `ul`, `ol`, `p`).
fn render_simple_markdown(md: &str) -> String {
    let mut out = String::new();
    let mut list_mode: Option<&str> = None; // Some("ul") or Some("ol")

    let close_list = |out: &mut String, mode: &mut Option<&str>| {
        if let Some(tag) = mode.take() {
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    };

    for raw_line in md.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            close_list(&mut out, &mut list_mode);
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("### ")
            .or_else(|| line.strip_prefix("## "))
            .or_else(|| line.strip_prefix("# "))
        {
            close_list(&mut out, &mut list_mode);
            out.push_str("<h3>");
            out.push_str(&render_inline_md(rest.trim()));
            out.push_str("</h3>");
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            if list_mode != Some("ul") {
                close_list(&mut out, &mut list_mode);
                out.push_str("<ul>");
                list_mode = Some("ul");
            }
            out.push_str("<li>");
            out.push_str(&render_inline_md(rest.trim()));
            out.push_str("</li>");
        } else if let Some(rest) = strip_ordered_prefix(line) {
            if list_mode != Some("ol") {
                close_list(&mut out, &mut list_mode);
                out.push_str("<ol>");
                list_mode = Some("ol");
            }
            out.push_str("<li>");
            out.push_str(&render_inline_md(rest));
            out.push_str("</li>");
        } else {
            close_list(&mut out, &mut list_mode);
            out.push_str("<p>");
            out.push_str(&render_inline_md(line));
            out.push_str("</p>");
        }
    }

    close_list(&mut out, &mut list_mode);
    out
}

fn is_sentence_abbrev(token: &str) -> bool {
    const ABBREVS: &[&str] = &[
        "no.", "art.", "vs.", "e.g.", "i.e.", "u.s.", "dr.", "mr.", "mrs.", "ms.", "st.", "jr.",
        "sr.", "inc.", "co.", "ltd.", "jan.", "feb.", "mar.", "apr.", "jun.", "jul.", "aug.",
        "sep.", "sept.", "oct.", "nov.", "dec.", "approx.", "est.", "min.", "max.", "fig.", "sec.",
        "ch.",
    ];
    let low = token
        .trim_start_matches(['(', '"', '\'', '“', '「'])
        .to_ascii_lowercase();
    if ABBREVS.contains(&low.as_str()) {
        return true;
    }
    let bytes = low.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b'.'
}

/// Splits dense prose into natural sentences without breaking inside parentheses,
/// decimals, URLs, or common legal/date abbreviations (`Art. 46`, `No. 3`, `vs.`).
fn split_sentences(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut paren_depth = 0usize;

    for (idx, ch) in trimmed.char_indices() {
        if idx < start {
            continue;
        }
        match ch {
            '(' | '（' => paren_depth += 1,
            ')' | '）' => paren_depth = paren_depth.saturating_sub(1),
            '。' | '！' | '？' if paren_depth == 0 => {
                let after_punct = idx + ch.len_utf8();
                let rest = &trimmed[after_punct..];
                if rest.starts_with(['」', '』', '）', ')', '"']) {
                    continue;
                }
                let seg = trimmed[start..after_punct].trim();
                if !seg.is_empty() {
                    out.push(seg.to_string());
                }
                let ws_len = rest
                    .char_indices()
                    .find(|(_, c)| !c.is_whitespace())
                    .map(|(i, _)| i)
                    .unwrap_or(rest.len());
                start = after_punct + ws_len;
            }
            '.' | '!' | '?' if paren_depth == 0 => {
                let after_punct = idx + ch.len_utf8();
                let rest = &trimmed[after_punct..];
                let Some(first_after) = rest.chars().next() else {
                    continue;
                };
                if !first_after.is_whitespace() {
                    continue;
                }
                let ws_len = rest
                    .char_indices()
                    .find(|(_, c)| !c.is_whitespace())
                    .map(|(i, _)| i);
                let Some(ws_offset) = ws_len else {
                    continue;
                };
                let next_start = after_punct + ws_offset;
                let Some(next_ch) = trimmed[next_start..].chars().next() else {
                    continue;
                };
                let starts_sentence = next_ch.is_uppercase()
                    || next_ch.is_ascii_digit()
                    || matches!(next_ch, '"' | '\'' | '(' | '“' | '「' | '¥');
                if !starts_sentence {
                    continue;
                }
                let seg = trimmed[start..after_punct].trim();
                let last_tok = seg.split_whitespace().next_back().unwrap_or("");
                if is_sentence_abbrev(last_tok) {
                    continue;
                }
                out.push(seg.to_string());
                start = next_start;
            }
            _ => {}
        }
    }

    let tail = trimmed[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn group_sentences(sentences: &[String], max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;

    for s in sentences {
        let s_len = s.chars().count();
        if !cur.is_empty() && cur_len + 1 + s_len > max_chars {
            out.push(std::mem::take(&mut cur));
            cur_len = 0;
        }
        if !cur.is_empty() && !cur.ends_with(['。', '！', '？']) {
            cur.push(' ');
            cur_len += 1;
        }
        cur.push_str(s);
        cur_len += s_len;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn find_marker(text: &str, from: usize, marker: &str) -> Option<usize> {
    let mut search_from = from;
    while let Some(rel) = text[search_from..].find(marker) {
        let abs = search_from + rel;
        let boundary_ok = abs == 0
            || text[..abs]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, ':' | ';' | '.' | ',' | '—'));
        if boundary_ok {
            return Some(abs);
        }
        search_from = abs + marker.len();
    }
    None
}

fn clean_numbered_item_body(raw: &str) -> String {
    let mut body = raw.trim().to_string();
    let mut stripped_sep = false;
    for suffix in ["; and", ", and", ";"] {
        if let Some(trimmed) = body.strip_suffix(suffix) {
            body = trimmed.trim_end().to_string();
            stripped_sep = true;
            break;
        }
    }
    if stripped_sep
        && !body.ends_with('.')
        && !body.ends_with('!')
        && !body.ends_with('?')
    {
        body.push('.');
    }
    if let Some(first) = body.chars().next() {
        if first.is_ascii_lowercase() {
            let mut cap = String::with_capacity(body.len());
            cap.push(first.to_ascii_uppercase());
            cap.push_str(&body[first.len_utf8()..]);
            body = cap;
        }
    }
    body
}

/// Detects sequential inline `(1) ... (2) ...` frameworks inside a single guide prose block.
fn parse_numbered_framework(text: &str) -> Option<(String, Vec<(u32, String)>)> {
    let pos1 = find_marker(text, 0, "(1) ")?;
    let _pos2 = find_marker(text, pos1 + 4, "(2) ")?;

    let lead = text[..pos1].trim().to_string();
    let mut items = Vec::new();
    let mut num = 1u32;
    let mut cur_pos = pos1;

    loop {
        let cur_marker = format!("({num}) ");
        let body_start = cur_pos + cur_marker.len();
        let next_marker = format!("({}) ", num + 1);
        if let Some(next_pos) = find_marker(text, body_start, &next_marker) {
            let body = clean_numbered_item_body(&text[body_start..next_pos]);
            if !body.is_empty() {
                items.push((num, body));
            }
            cur_pos = next_pos;
            num += 1;
        } else {
            let body = clean_numbered_item_body(&text[body_start..]);
            if !body.is_empty() {
                items.push((num, body));
            }
            break;
        }
    }

    (items.len() >= 2).then_some((lead, items))
}

fn split_item_title(body: &str) -> (Option<String>, String) {
    if let Some((head_t, rest_t)) = i18n::split_colon_title(body) {
        if !head_t.is_empty()
            && !rest_t.is_empty()
            && head_t.chars().count() <= 95
            && split_sentences(head_t).len() == 1
        {
            return (Some(head_t.to_string()), rest_t.to_string());
        }
    }
    (None, body.trim().to_string())
}

/// Substitutes Japanese municipal, prefectural, and police placeholders with the
/// reader's saved Kanto city when available.
pub(crate) fn localize_query_for_city(raw_query: &str, city: Option<&areas::AreaHub>) -> String {
    let Some(area) = city else {
        return raw_query.trim().to_string();
    };
    let mut out = raw_query.trim().to_string();
    for tok in ["[市区町村名]", "[区市町村名]", "[新市区町村名]"] {
        if out.contains(tok) {
            out = out.replace(tok, &area.japanese_name);
        }
    }
    for tok in ["[都道府県警察]", "[県名]警察"] {
        if out.contains(tok) {
            out = out.replace(tok, area.police_ja());
        }
    }
    let pref_ja = area.prefecture_ja();
    for tok in ["[都道府県名]", "[都道府県]"] {
        if out.contains(tok) {
            out = out.replace(tok, pref_ja);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Builds a clean Google Search URL for a Japanese civic search phrase, substituting
/// the reader's saved city (or stripping placeholders when unset) and adding `site:lg.jp`
/// or `site:jp` when a municipal/prefectural/police placeholder was present.
pub(crate) fn google_search_url_for_city_query(
    raw_query: &str,
    city: Option<&areas::AreaHub>,
) -> String {
    let scope_lg_jp = [
        "[市区町村名]",
        "[区市町村名]",
        "[新市区町村名]",
        "[都道府県名]",
        "[都道府県]",
    ]
    .iter()
    .any(|tok| raw_query.contains(tok));
    let scope_jp = ["[都道府県警察]", "[県名]警察"]
        .iter()
        .any(|tok| raw_query.contains(tok));

    let mut cleaned = if city.is_some() {
        localize_query_for_city(raw_query, city)
    } else {
        let mut s = raw_query.trim().to_string();
        for tok in [
            "[市区町村名]",
            "[区市町村名]",
            "[新市区町村名]",
            "[都道府県名]",
            "[都道府県]",
        ] {
            if s.contains(tok) {
                s = s.replace(tok, " ");
            }
        }
        for tok in ["[都道府県警察]", "[県名]警察"] {
            if s.contains(tok) {
                s = s.replace(tok, " 警察 ");
            }
        }
        s
    };
    if cleaned.contains("[駅名]") {
        cleaned = cleaned.replace("[駅名]", " ");
    }

    let mut normalized = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if scope_lg_jp {
        normalized.push_str(" site:lg.jp");
    } else if scope_jp {
        normalized.push_str(" site:jp");
    }
    format!("https://www.google.com/search?q={}", url_enc(&normalized))
}

/// Builds a clean Google Search URL for a Japanese civic search phrase, stripping
/// bracket placeholders (`[市区町村名]`, `[都道府県名]`, etc.) and adding `site:lg.jp`
/// when a municipal/prefectural placeholder was present.
pub(crate) fn google_search_url_for_query(raw_query: &str) -> String {
    google_search_url_for_city_query(raw_query, None)
}

/// Renders a clickable Japanese search term chip with an optional reader-language subtitle.
pub(crate) fn render_clickable_search_chip(
    display_query: &str,
    search_url: &str,
    subtitle: Option<&str>,
) -> String {
    let sub_html = subtitle
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(String::new, |sub| {
            format!(r#"<span class="search-chip-sub">{}</span>"#, esc(sub))
        });
    format!(
        r#"<a class="search-chip" href="{url}" target="_blank" rel="noopener"><span class="search-chip-top"><span class="search-chip-ja" lang="ja">{q}</span><span class="search-chip-arrow" aria-hidden="true">&nearr;</span></span>{sub_html}</a>"#,
        url = esc(search_url),
        q = esc(display_query),
    )
}

fn official_jp_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i:https?://)[^\s<>"'()\]】）」]+|[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*\.jp(?:/[a-zA-Z0-9._~:/?#\[\]@!$&'*+,;=%-]*)?"#,
        )
        .expect("valid official jp url regex")
    })
}

fn resolve_official_portal(
    raw: &str,
    validated_href: &str,
    citations: &[Citation],
) -> (String, String) {
    let lower = raw.to_ascii_lowercase();
    let stripped = if lower.starts_with("https://") {
        &raw[8..]
    } else if lower.starts_with("http://") {
        &raw[7..]
    } else {
        raw
    };
    let needle = stripped.trim_end_matches('/').to_ascii_lowercase();
    let host = needle.split('/').next().unwrap_or(&needle);

    if let Some(c) = citations
        .iter()
        .find(|c| {
            crate::citations::is_authoritative_url(&c.url)
                && c.url.to_ascii_lowercase().contains(&needle)
        })
        .or_else(|| {
            citations.iter().find(|c| {
                crate::citations::is_authoritative_url(&c.url)
                    && c.url.to_ascii_lowercase().contains(host)
            })
        })
    {
        return (c.url.clone(), truncate_text(&c.title, 56));
    }

    (validated_href.to_string(), stripped.to_string())
}

/// Escapes plain text while auto-linking strictly allowlisted HTTPS portals from `citations.rs`.
fn linkify_official_jp_urls(
    text: &str,
    citations: &[Citation],
    portals: &mut Vec<(String, String)>,
) -> String {
    let re = official_jp_url_re();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;

    for m in re.find_iter(text) {
        let start = m.start();
        let raw_match = m.as_str();
        let clean = raw_match.trim_end_matches(['.', ',', ';', ':', ')', ']', '"', '\'', '!', '?']);
        if clean.is_empty() {
            continue;
        }
        let end = start + clean.len();
        if start > 0 && is_disallowed_url_left_boundary(bytes[start - 1]) {
            out.push_str(&esc(&text[last..end]));
            last = end;
            continue;
        }
        let Some(validated_href) = validate_authoritative_inline_url(clean) else {
            out.push_str(&esc(&text[last..end]));
            last = end;
            continue;
        };
        out.push_str(&esc(&text[last..start]));

        let (href, label) = resolve_official_portal(clean, &validated_href, citations);
        if !portals.iter().any(|(_, existing)| existing == &href) {
            portals.push((label, href.clone()));
        }
        out.push_str(&format!(
            r#"<a class="inline-portal-link" href="{}" target="_blank" rel="noopener">{} &nearr;</a>"#,
            esc(&href),
            esc(clean),
        ));
        last = end;
    }

    out.push_str(&esc(&text[last..]));
    out
}

fn render_paragraphs_html(
    text: &str,
    max_chars: usize,
    lead_first: bool,
    class_opt: Option<&str>,
    citations: &[Citation],
) -> String {
    let mut out = String::new();
    let mut is_first = true;
    let mut portals = Vec::new();
    for raw_block in text.split("\n\n") {
        let block = raw_block.trim();
        if block.is_empty() {
            continue;
        }
        let sents = split_sentences(block);
        let paras = group_sentences(&sents, max_chars);
        for p in paras {
            let formatted = if citations.is_empty() && !p.contains(".jp") {
                esc(&p)
            } else {
                linkify_official_jp_urls(&p, citations, &mut portals)
            };
            if is_first && lead_first {
                out.push_str(&format!(r#"<p class="prose-lead">{formatted}</p>"#));
            } else if let Some(cls) = class_opt {
                out.push_str(&format!(r#"<p class="{cls}">{formatted}</p>"#));
            } else {
                out.push_str(&format!("<p>{formatted}</p>"));
            }
            is_first = false;
        }
    }
    out
}

/// Formats `national_framework` into a calm lead and structured rule cards (never a 25-line mobile wall of text).
fn render_national_framework(text: &str, citations: &[Citation]) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some((lead, items)) = parse_numbered_framework(trimmed) {
        let mut out = render_paragraphs_html(&lead, 280, true, None, citations);
        out.push_str(r#"<ol class="rule-list rule-list-numbered">"#);
        for (num, body) in items {
            let (title_opt, rest) = split_item_title(&body);
            let title_html = title_opt.map_or_else(String::new, |t| {
                format!(r#"<strong class="rule-title">{}</strong>"#, esc(&t))
            });
            let body_html = render_paragraphs_html(&rest, 300, false, None, citations);
            out.push_str(&format!(
                r#"<li class="rule-item"><span class="rule-num" aria-hidden="true">{num}</span><div class="rule-body">{title_html}{body_html}</div></li>"#
            ));
        }
        out.push_str("</ol>");
        return out;
    }

    if trimmed.contains("\n\n") {
        return render_paragraphs_html(trimmed, 300, true, None, citations);
    }

    let sents = split_sentences(trimmed);
    let mut portals = Vec::new();
    if sents.len() <= 1 {
        return format!(
            r#"<p class="prose-lead">{}</p>"#,
            linkify_official_jp_urls(trimmed, citations, &mut portals)
        );
    }

    let mut out = format!(
        r#"<p class="prose-lead">{}</p>"#,
        linkify_official_jp_urls(&sents[0], citations, &mut portals)
    );
    let chunks = group_sentences(&sents[1..], 230);
    out.push_str(r#"<ul class="rule-list">"#);
    for chunk in chunks {
        let (title_opt, rest) = split_item_title(&chunk);
        let title_html = title_opt.map_or_else(String::new, |t| {
            format!(r#"<strong class="rule-title">{}</strong>"#, esc(&t))
        });
        out.push_str(&format!(
            r#"<li class="rule-item"><div class="rule-body">{title_html}<p>{}</p></div></li>"#,
            linkify_official_jp_urls(&rest, citations, &mut portals)
        ));
    }
    out.push_str("</ul>");
    out
}

fn contains_japanese(s: &str) -> bool {
    s.chars()
        .any(|c| ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{4E00}'..='\u{9FFF}').contains(&c))
}

fn format_local_inline(
    text: &str,
    citations: &[Citation],
    portals: &mut Vec<(String, String)>,
    queries: &mut Vec<String>,
    city: Option<&areas::AreaHub>,
) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('"') {
        out.push_str(&linkify_official_jp_urls(&rest[..open], citations, portals));
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('"') else {
            out.push_str(&linkify_official_jp_urls(&rest[open..], citations, portals));
            return out;
        };
        let inner = after_open[..close].trim();
        if !inner.is_empty() && inner.chars().count() <= 90 && contains_japanese(inner) {
            let display_q = localize_query_for_city(inner, city);
            let search_url = google_search_url_for_city_query(inner, city);
            out.push_str(&format!(
                r#"<a class="query-inline" href="{}" target="_blank" rel="noopener" lang="ja">{}</a>"#,
                esc(&search_url),
                esc(&display_q)
            ));
            if !queries.iter().any(|q| q == inner) {
                queries.push(inner.to_string());
            }
        } else {
            out.push_str(&linkify_official_jp_urls(
                &rest[open..open + 1 + close + 1],
                citations,
                portals,
            ));
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(&linkify_official_jp_urls(rest, citations, portals));
    out
}

fn personalize_subtitle_for_city(gloss: &str, city: Option<&areas::AreaHub>) -> String {
    let Some(area) = city else {
        return gloss.to_string();
    };
    gloss
        .replace("Your ward/city", &area.name)
        .replace("Your new city", &area.name)
        .replace("Your city", &area.name)
        .replace("your city", &area.name)
        .replace("Your prefecture", &area.prefecture)
        .replace("您所在都道府县警察", area.police_ja())
        .replace("您所在县警察", area.police_ja())
        .replace("您所在都道府县", area.prefecture_ja())
        .replace("您新迁入的市区", &area.japanese_name)
        .replace("您所在区市町村", &area.japanese_name)
        .replace("您所在市区", &area.japanese_name)
        .replace("所在市区", &area.japanese_name)
        .replace("お住まいの都道府県警察", area.police_ja())
        .replace("お住まいの県警察", area.police_ja())
        .replace("お住まいの都道府県", area.prefecture_ja())
        .replace("転入先の市区町村", &area.japanese_name)
        .replace("お住まいの市区町村", &area.japanese_name)
}

fn lookup_query_subtitle(
    query: &str,
    terms: &[JapaneseTerm],
    lang: ReaderLang,
    city: Option<&areas::AreaHub>,
) -> Option<String> {
    if let Some(gloss) = i18n::local_query_gloss(query, lang) {
        return Some(personalize_subtitle_for_city(gloss, city));
    }
    let matched: Vec<&str> = terms
        .iter()
        .filter(|t| !t.kanji.is_empty() && query.contains(&t.kanji))
        .map(|t| t.meaning(lang))
        .filter(|m| !m.trim().is_empty())
        .take(2)
        .collect();
    if matched.is_empty() {
        None
    } else {
        Some(matched.join(" · "))
    }
}

/// Formats `local_lookup_playbook` into a structured card with an optional saved City Hall desk,
/// clickable official portal buttons, and clickable Japanese search chips with reader-language subtitles.
fn render_local_playbook(
    text: &str,
    citations: &[Citation],
    terms: &[JapaneseTerm],
    lang: ReaderLang,
    city: Option<&areas::AreaHub>,
) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let ui = i18n::ui(lang);
    let mut queries = Vec::new();
    let mut portals = Vec::new();
    let mut body = String::new();
    for raw_block in trimmed.split("\n\n") {
        let block = raw_block.trim();
        if block.is_empty() {
            continue;
        }
        let sents = split_sentences(block);
        for para in group_sentences(&sents, 260) {
            body.push_str("<p>");
            body.push_str(&format_local_inline(
                &para,
                citations,
                &mut portals,
                &mut queries,
                city,
            ));
            body.push_str("</p>");
        }
    }

    let city_desk_html = match city {
        Some(area) => {
            let area_tr = i18n::localized_area_content(&area.slug, lang);
            let pref_lbl = area_tr
                .map(|t| t.prefecture.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| localized_prefecture_label(&area.prefecture, lang));
            let ch_name_str = area_tr
                .map(|t| t.city_hall_name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&area.city_hall.name);
            let hours_str = area_tr
                .map(|t| t.city_hall_hours.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&area.city_hall.hours);
            let en_name_str = area_tr
                .map(|t| t.english_support_name.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&area.english_support.name);
            let phone_html = render_phone_link(&area.city_hall.phone);
            let desk_jp_html = if lang == ReaderLang::En {
                format!(
                    r#" <span class="local-city-desk-jp" lang="ja">{}</span>"#,
                    esc(&area.japanese_name)
                )
            } else {
                String::new()
            };
            format!(
                r#"<div class="local-city-desk">
                  <div class="local-city-desk-head">
                    <span class="local-city-desk-label">{saved_lbl} &middot; {pref}</span>
                    <div class="local-city-desk-actions">
                      <a href="/areas/{slug}">{hub_lbl} &rarr;</a>
                      <a href="/areas">{chg_lbl}</a>
                    </div>
                  </div>
                  <div class="local-city-desk-title"><strong>{ch_name}</strong>{desk_jp_html}</div>
                  <div class="local-city-desk-meta">{hours}</div>
                  <div class="local-city-desk-meta">{en_desk_lbl}: {en_name}</div>
                  <div class="local-city-desk-meta">{phone_html}</div>
                </div>"#,
                saved_lbl = esc(ui.city_desk_saved_label),
                pref = esc(pref_lbl),
                slug = url_enc(&area.slug),
                hub_lbl = esc(ui.city_desk_area_hub),
                chg_lbl = esc(ui.city_desk_change),
                ch_name = esc(ch_name_str),
                desk_jp_html = desk_jp_html,
                hours = esc(hours_str),
                en_desk_lbl = esc(ui.city_desk_english_desk),
                en_name = esc(en_name_str),
                phone_html = phone_html,
            )
        }
        None => String::new(),
    };

    let portals_html = if portals.is_empty() {
        String::new()
    } else {
        let mut btns = String::new();
        for (label, href) in &portals {
            btns.push_str(&format!(
                r#"<a class="btn btn-secondary btn-sm" href="{}" target="_blank" rel="noopener">{} &nearr;</a>"#,
                esc(href),
                esc(label),
            ));
        }
        format!(
            r#"<div class="local-portals"><span class="local-portals-label">{}</span><div class="cluster">{btns}</div></div>"#,
            esc(ui.guide_official_portals_label),
        )
    };

    let city_prompt_html = if city.is_none() {
        format!(
            r#"<p class="local-city-prompt"><a href="/areas">{} &rarr;</a></p>"#,
            esc(ui.city_prompt_set)
        )
    } else {
        String::new()
    };

    let queries_html = if queries.is_empty() {
        city_prompt_html.to_string()
    } else {
        let mut chips = String::new();
        for q in &queries {
            let display_q = localize_query_for_city(q, city);
            let search_url = google_search_url_for_city_query(q, city);
            let subtitle = lookup_query_subtitle(q, terms, lang, city);
            chips.push_str(&render_clickable_search_chip(
                &display_q,
                &search_url,
                subtitle.as_deref(),
            ));
        }
        format!(
            r#"<div class="local-queries"><span class="local-queries-label">{}</span><p class="local-queries-hint">{}</p><div class="search-chip-list">{chips}</div>{city_prompt_html}</div>"#,
            esc(ui.guide_search_city_terms_label),
            esc(ui.guide_search_city_terms_hint),
        )
    };

    format!(
        r#"<div class="local-playbook-card">{city_desk_html}{body}{portals_html}{queries_html}</div>"#
    )
}

fn render_example_body(details: &str) -> String {
    render_paragraphs_html(details, 260, false, Some("example-body"), &[])
}

fn render_quick_suggest_datalist(lang: ReaderLang) -> &'static str {
    match lang {
        ReaderLang::Ja => r#"<datalist id="jp-quick-suggest"><option value="確定申告"></option><option value="保育園"></option><option value="500万円 手取り"></option><option value="800万円 手取り"></option><option value="令和8年"></option><option value="平成2年"></option><option value="不在票"></option><option value="督促状"></option><option value="ねんきん定期便"></option><option value="コンサータ"></option><option value="ビバンセ"></option><option value="アデロール"></option><option value="鎌倉市"></option><option value="世田谷区"></option><option value="港区"></option><option value="横浜市"></option><option value="敷金 退去費用"></option><option value="太陽光 補助金"></option><option value="永住権 ポイント"></option><option value="188"></option></datalist>"#,
        ReaderLang::ZhHans => r#"<datalist id="jp-quick-suggest"><option value="确定申告"></option><option value="保育园"></option><option value="父母探亲"></option><option value="500万日元"></option><option value="令和8年"></option><option value="不在票"></option><option value="督促状"></option><option value="Concerta"></option><option value="Adderall"></option><option value="镰仓市"></option><option value="世田谷区"></option><option value="港区"></option><option value="横滨市"></option><option value="押金 退租"></option><option value="光伏 补贴"></option><option value="永住积分"></option><option value="188"></option></datalist>"#,
        ReaderLang::En => r#"<datalist id="jp-quick-suggest"><option value="daycare"></option><option value="5m salary"></option><option value="8m salary"></option><option value="2026"></option><option value="Heisei 2"></option><option value="Concerta"></option><option value="Adderall"></option><option value="Vyvanse"></option><option value="Ambien"></option><option value="fuzaihyo"></option><option value="red envelope"></option><option value="NHK"></option><option value="Kamakura"></option><option value="Setagaya"></option><option value="Minato"></option><option value="Yokohama"></option><option value="deposit"></option><option value="PR points"></option><option value="solar subsidies"></option><option value="確定申告"></option></datalist>"#,
    }
}

fn localized_area_pill_name(area: &areas::AreaHub, lang: ReaderLang, short: bool) -> &str {
    match lang {
        ReaderLang::Ja => area.japanese_name.as_str(),
        ReaderLang::ZhHans => i18n::localized_area_content(&area.slug, lang)
            .map(|t| t.name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&area.japanese_name),
        ReaderLang::En => {
            if short {
                area.name
                    .strip_suffix(" Ward")
                    .or_else(|| area.name.strip_suffix(" City"))
                    .unwrap_or(&area.name)
            } else {
                area.name.as_str()
            }
        }
    }
}

fn prefecture_display_order(pref: &str) -> (u8, &str) {
    let rank = match pref {
        "Tokyo" => 0,
        "Kanagawa" => 1,
        "Saitama" => 2,
        "Chiba" => 3,
        "Osaka" => 4,
        "Kyoto" => 5,
        "Hyogo" => 6,
        _ => 10,
    };
    (rank, pref)
}

fn theme_display_label(theme: ReaderTheme, ui: &i18n::UiStrings) -> &'static str {
    match theme {
        ReaderTheme::Auto => ui.theme_auto,
        ReaderTheme::Light => ui.theme_light,
        ReaderTheme::Dark => ui.theme_dark,
    }
}

fn render_quick_prefs_menu(
    lang: ReaderLang,
    active_city: Option<&areas::AreaHub>,
    theme: ReaderTheme,
    raw_next: &str,
    next_param: &str,
) -> String {
    let ui = i18n::ui(lang);
    let lang_short = match lang {
        ReaderLang::En => "EN",
        ReaderLang::Ja => "日本語",
        ReaderLang::ZhHans => "中文",
    };

    let mut lang_pills = String::new();
    for opt in ReaderLang::supported() {
        let active_cls = if *opt == lang { " active" } else { "" };
        let cur_attr = if *opt == lang {
            r#" aria-current="true""#
        } else {
            ""
        };
        lang_pills.push_str(&format!(
            r#"<a class="quick-prefs-pill{active_cls}" href="/set-lang?lang={code}&amp;next={next_param}" rel="nofollow"{cur_attr}>{name}</a>"#,
            code = esc(opt.code()),
            name = esc(opt.native_name()),
        ));
    }

    // Keep the city picker compact and viewport-bounded whether JapanHandbook has 13 or 100+ cities.
    let all_areas = areas::all_areas();
    let mut by_pref: BTreeMap<(u8, &str), Vec<&areas::AreaHub>> = BTreeMap::new();
    for area in all_areas {
        by_pref
            .entry(prefecture_display_order(&area.prefecture))
            .or_default()
            .push(area);
    }

    let mut city_select_groups = String::new();
    if active_city.is_none() {
        let placeholder = match lang {
            ReaderLang::Ja => "市区町村を選択…",
            ReaderLang::ZhHans => "选择所在城市…",
            ReaderLang::En => "Jump to a city…",
        };
        city_select_groups.push_str(&format!(
            r#"<option value="" selected>{}</option>"#,
            esc(placeholder),
        ));
    }
    let mut city_groups_html = String::new();
    for ((_, pref_en), list) in &by_pref {
        let pref_lbl = localized_prefecture_label(pref_en, lang);
        let mut opt_html = String::new();
        let mut pills_html = String::new();
        for area in list {
            let is_active = active_city.is_some_and(|c| c.slug == area.slug);
            let active_cls = if is_active { " active" } else { "" };
            let cur_attr = if is_active {
                r#" aria-current="true""#
            } else {
                ""
            };
            let sel_attr = if is_active { " selected" } else { "" };
            let label = localized_area_pill_name(area, lang, true);
            opt_html.push_str(&format!(
                r#"<option value="{slug}"{sel_attr}>{label}</option>"#,
                slug = esc(&area.slug),
                label = esc(label),
            ));
            pills_html.push_str(&format!(
                r#"<a class="quick-prefs-pill{active_cls}" href="/set-city?city={slug}&amp;next={next_param}" rel="nofollow"{cur_attr}>{label}</a>"#,
                slug = url_enc(&area.slug),
                label = esc(label),
            ));
        }
        city_select_groups.push_str(&format!(
            r#"<optgroup label="{pref_lbl}">{opt_html}</optgroup>"#,
            pref_lbl = esc(pref_lbl),
        ));
        city_groups_html.push_str(&format!(
            r#"<div class="quick-prefs-pref-group">
              <span class="quick-prefs-pref-title">{pref_lbl}</span>
              <div class="quick-prefs-pills">{pills_html}</div>
            </div>"#,
            pref_lbl = esc(pref_lbl),
        ));
    }

    let city_clear_html = if active_city.is_some() {
        format!(
            r#"<a class="quick-prefs-clear" href="/set-city?city=clear&amp;next={next_param}" rel="nofollow">{}</a>"#,
            esc(ui.footer_city_clear),
        )
    } else {
        String::new()
    };

    let search_lbl = match lang {
        ReaderLang::Ja => "検索",
        ReaderLang::ZhHans => "搜索",
        ReaderLang::En => "Search",
    };
    let city_default_lbl = match lang {
        ReaderLang::Ja => "地域",
        ReaderLang::ZhHans => "城市",
        ReaderLang::En => "City",
    };
    let set_city_btn = match lang {
        ReaderLang::Ja => "設定",
        ReaderLang::ZhHans => "确定",
        ReaderLang::En => "Set",
    };
    let all_areas_lbl = match lang {
        ReaderLang::Ja => format!("すべての地域 ({})", all_areas.len()),
        ReaderLang::ZhHans => format!("全部城市 ({})", all_areas.len()),
        ReaderLang::En => format!("All areas ({})", all_areas.len()),
    };
    let (city_trigger_text, city_active_cls, city_aria) = match active_city {
        Some(area) => {
            let short = localized_area_pill_name(area, lang, true);
            (
                short.to_string(),
                " quick-prefs-btn-active",
                format!("{}: {short}", ui.footer_city_label),
            )
        }
        None => (
            city_default_lbl.to_string(),
            "",
            ui.footer_city_label.to_string(),
        ),
    };
    let compare_lbl = esc(ui.areas_compare_btn);
    let theme_active_cls = if theme == ReaderTheme::Auto {
        ""
    } else {
        " quick-prefs-btn-active"
    };
    let theme_aria = format!("{}: {}", ui.theme_label, theme_display_label(theme, ui));
    let theme_trigger_icons = match theme {
        ReaderTheme::Light => {
            r#"<svg class="quick-prefs-icon" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" /></svg>"#
        }
        ReaderTheme::Dark => {
            r#"<svg class="quick-prefs-icon" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" /></svg>"#
        }
        ReaderTheme::Auto => {
            r#"<svg class="quick-prefs-icon theme-icon-light" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" /></svg><svg class="quick-prefs-icon theme-icon-dark" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" /></svg>"#
        }
    };
    let mut theme_pills = String::new();
    for opt in ReaderTheme::supported() {
        let active_cls = if *opt == theme { " active" } else { "" };
        let cur_attr = if *opt == theme {
            r#" aria-current="true""#
        } else {
            ""
        };
        let pill_icon = match opt {
            ReaderTheme::Auto => {
                r#"<svg class="theme-pill-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9" /><path d="M12 3a9 9 0 0 1 0 18z" fill="currentColor" /></svg>"#
            }
            ReaderTheme::Light => {
                r#"<svg class="theme-pill-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4" /><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41" /></svg>"#
            }
            ReaderTheme::Dark => {
                r#"<svg class="theme-pill-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z" /></svg>"#
            }
        };
        theme_pills.push_str(&format!(
            r#"<a class="quick-prefs-pill{active_cls}" href="/set-theme?theme={code}&amp;next={next_param}" rel="nofollow"{cur_attr}>{pill_icon}<span>{name}</span></a>"#,
            code = esc(opt.code()),
            name = esc(theme_display_label(*opt, ui)),
        ));
    }

    format!(
        r#"<details class="quick-prefs" name="topbar-menu" data-menu="search">
        <summary class="quick-prefs-btn quick-prefs-icon-btn" aria-label="{search_aria}" title="{search_lbl}">
          <svg class="quick-prefs-icon" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
        </summary>
        <div class="quick-prefs-panel">
          <div class="quick-prefs-group">
            <span class="quick-prefs-label">{search_lbl}</span>
            <form class="quick-prefs-search" method="GET" action="/">
              <input name="q" type="search" placeholder="{ph}" autocomplete="off" aria-label="{search_aria}" />
              <button type="submit" class="btn btn-primary btn-sm">{go_btn}</button>
            </form>
          </div>
        </div>
      </details>
      <details class="quick-prefs" name="topbar-menu" data-menu="city">
        <summary class="quick-prefs-btn{city_active_cls}" aria-label="{city_aria}" title="{city_aria}">
          <svg class="quick-prefs-icon" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z" /><circle cx="12" cy="10" r="3" /></svg>
          <span class="quick-prefs-city-label">{city_trigger_text}</span>
        </summary>
        <div class="quick-prefs-panel">
          <div class="quick-prefs-group">
            <div class="quick-prefs-head">
              <span class="quick-prefs-label">{city_lbl}</span>
              {city_clear_html}
            </div>
            <form class="quick-prefs-city-form" method="GET" action="/set-city">
              <input type="hidden" name="next" value="{raw_next_esc}" />
              <select name="city" aria-label="{city_lbl}">{city_select_groups}</select>
              <button type="submit" class="btn btn-primary btn-sm">{set_city_btn}</button>
            </form>
            <div class="quick-prefs-city-scroll">{city_groups_html}</div>
            <div class="quick-prefs-footer">
              <a class="quick-prefs-footer-link" href="/areas">{all_areas_lbl}</a>
              <a class="quick-prefs-footer-link" href="/areas/compare">{compare_lbl} &rarr;</a>
            </div>
          </div>
        </div>
      </details>
      <details class="quick-prefs" name="topbar-menu" data-menu="theme">
        <summary class="quick-prefs-btn quick-prefs-icon-btn{theme_active_cls}" aria-label="{theme_aria}" title="{theme_aria}">
          {theme_trigger_icons}
        </summary>
        <div class="quick-prefs-panel">
          <div class="quick-prefs-group">
            <span class="quick-prefs-label">{theme_lbl}</span>
            <div class="quick-prefs-pills">{theme_pills}</div>
          </div>
        </div>
      </details>
      <details class="quick-prefs" name="topbar-menu" data-menu="lang">
        <summary class="quick-prefs-btn" aria-label="{lang_lbl}" title="{lang_lbl}">
          <svg class="quick-prefs-icon quick-prefs-globe" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10" /><path d="M2 12h20" /><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" /></svg>
          <span>{lang_short}</span>
        </summary>
        <div class="quick-prefs-panel">
          <div class="quick-prefs-group">
            <span class="quick-prefs-label">{lang_lbl}</span>
            <div class="quick-prefs-pills">{lang_pills}</div>
          </div>
        </div>
      </details>"#,
        search_lbl = esc(search_lbl),
        ph = esc(ui.header_search_placeholder),
        search_aria = esc(ui.header_search_aria),
        go_btn = esc(ui.search_btn),
        city_active_cls = city_active_cls,
        city_aria = esc(&city_aria),
        city_trigger_text = esc(&city_trigger_text),
        city_lbl = esc(ui.footer_city_label),
        city_clear_html = city_clear_html,
        raw_next_esc = esc(raw_next),
        city_select_groups = city_select_groups,
        set_city_btn = esc(set_city_btn),
        city_groups_html = city_groups_html,
        all_areas_lbl = esc(&all_areas_lbl),
        compare_lbl = compare_lbl,
        theme_active_cls = theme_active_cls,
        theme_aria = esc(&theme_aria),
        theme_trigger_icons = theme_trigger_icons,
        theme_lbl = esc(ui.theme_label),
        theme_pills = theme_pills,
        lang_lbl = esc(ui.footer_reader_lang_label),
        lang_short = esc(lang_short),
        lang_pills = lang_pills,
    )
}

pub(crate) fn parse_instant_salary_yen_pub(q: &str) -> Option<u64> {
    parse_instant_salary_yen(q)
}

pub(crate) fn parse_instant_wareki_pub(q: &str) -> Option<(i32, String, String, u32)> {
    let conv = try_instant_wareki(q)?;
    let western_year = conv.get("western_year").and_then(Value::as_i64)? as i32;
    let era_name = conv
        .get("era_name")
        .or_else(|| conv.get("era"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let era_ja = conv
        .get("wareki_ja")
        .or_else(|| conv.get("japanese"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let era_year = conv
        .get("era_year")
        .and_then(Value::as_u64)
        .unwrap_or(1) as u32;
    Some((western_year, era_name, era_ja, era_year))
}

fn parse_instant_salary_yen(q: &str) -> Option<u64> {
    let trimmed = q.trim();
    let low = trimmed.to_ascii_lowercase();
    // Match "500万円", "800万", "1000万 手取り"
    if let Some(pos) = trimmed.find('万') {
        let prefix: String = trimmed[..pos]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let cleaned = prefix.replace(',', "");
        if let Ok(val) = cleaned.parse::<f64>() {
            let yen = (val * 10_000.0).round() as u64;
            if (1_000_000..=100_000_000).contains(&yen) {
                return Some(yen);
            }
        }
    }
    // Match "5m", "8.5m salary", "6 million", "5000000 yen"
    let salary_re = Regex::new(r"(?i)\b(\d+(?:\.\d+)?)\s*(m|million)\b").ok()?;
    if let Some(cap) = salary_re.captures(&low) {
        let has_context = low.contains("sal")
            || low.contains("pay")
            || low.contains("take")
            || low.contains("net")
            || low.contains("tax")
            || low.contains("yen")
            || low.contains("income")
            || low.contains("jpy")
            || trimmed.split_whitespace().count() <= 2;
        if has_context {
            if let Ok(val) = cap[1].parse::<f64>() {
                let yen = (val * 1_000_000.0).round() as u64;
                if (1_000_000..=100_000_000).contains(&yen) {
                    return Some(yen);
                }
            }
        }
    }
    None
}

fn try_instant_wareki(q: &str) -> Option<Value> {
    let trimmed = q.trim();
    // 1. YYYY-MM-DD
    let ymd_re = Regex::new(r"^(\d{4})[-/](\d{1,2})[-/](\d{1,2})$").ok()?;
    if let Some(cap) = ymd_re.captures(trimmed) {
        let y: i32 = cap[1].parse().ok()?;
        let m: u32 = cap[2].parse().ok()?;
        let d: u32 = cap[3].parse().ok()?;
        if (1868..=2100).contains(&y) {
            return form_helper::query_form_helper(&json!({
                "western_year": y, "month": m, "day": d
            }))
            .ok()
            .and_then(|v| v.get("conversion").cloned())
            .filter(|v| !v.is_null());
        }
    }
    // 2. Exact 4-digit Western year (e.g. "1990", "2026")
    if trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(y) = trimmed.parse::<i32>() {
            if (1868..=2100).contains(&y) {
                return form_helper::query_form_helper(&json!({ "western_year": y }))
                    .ok()
                    .and_then(|v| v.get("conversion").cloned())
                    .filter(|v| !v.is_null());
            }
        }
    }
    // 3. Japanese era: 令和8年 / 令和元年 / 平成2年 / 昭和64年 / 大正5年 / 明治45年
    for (prefix, era_id) in [
        ("令和", "reiwa"),
        ("平成", "heisei"),
        ("昭和", "showa"),
        ("大正", "taisho"),
        ("明治", "meiji"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let clean = rest.trim().trim_end_matches('年').trim();
            let ey: Option<u32> = if clean == "元" {
                Some(1)
            } else {
                clean.parse().ok()
            };
            if let Some(year_num) = ey {
                return form_helper::query_form_helper(&json!({
                    "era": era_id, "era_year": year_num
                }))
                .ok()
                .and_then(|v| v.get("conversion").cloned())
                .filter(|v| !v.is_null());
            }
        }
    }
    // 4. Romaji era: "reiwa 8", "heisei 2", "showa 64"
    let romaji_re = Regex::new(r"(?i)^(reiwa|heisei|showa|taisho|meiji)\s+(\d{1,2})$").ok()?;
    if let Some(cap) = romaji_re.captures(trimmed) {
        let era = cap[1].to_ascii_lowercase();
        let ey: u32 = cap[2].parse().ok()?;
        return form_helper::query_form_helper(&json!({ "era": era, "era_year": ey }))
            .ok()
            .and_then(|v| v.get("conversion").cloned())
            .filter(|v| !v.is_null());
    }
    None
}

fn render_instant_answer_card(
    query: &str,
    lang: ReaderLang,
    active_city: Option<&areas::AreaHub>,
) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let low = trimmed.to_ascii_lowercase();
    let ui = i18n::ui(lang);
    let badge_lbl = match lang {
        ReaderLang::Ja => "クイック回答",
        ReaderLang::ZhHans => "即时答案",
        ReaderLang::En => "Instant answer",
    };

    // 1. Emergency numbers (110 / 119 / 188)
    if matches!(
        low.as_str(),
        "110" | "119" | "188" | "police" | "ambulance" | "fire" | "emergency" | "consumer hotline"
    ) || matches!(
        trimmed,
        "警察"
            | "救急"
            | "救急車"
            | "消防"
            | "消費者ホットライン"
            | "緊急"
            | "报警"
            | "急救"
            | "救护车"
            | "火警"
            | "消费者热线"
            | "紧急"
    ) {
        let (title, body) = match lang {
            ReaderLang::Ja => (
                "日本の緊急連絡先（タップで発信）",
                "事件・事故は110番、急病・火災は119番、悪質商法や契約トラブル相談は局番なしの188番（消費者ホットライン）へ。",
            ),
            ReaderLang::ZhHans => (
                "日本紧急联系电话（点击直拨）",
                "报警请拨 110，火警与急救请拨 119，消费维权与合同纠纷请直拨 188 消费者热线。",
            ),
            ReaderLang::En => (
                "Japan emergency numbers (tap to dial)",
                "Dial 110 for police, 119 for fire or ambulance, and 188 for the National Consumer Hotline (English/multilingual support available).",
            ),
        };
        return format!(
            r#"<div class="instant-answer instant-answer-critical">
              <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill urgency-pill-critical">24/7</span></div>
              <p class="instant-answer-title">{title}</p>
              <p class="instant-answer-body">{body}</p>
              <div class="instant-answer-actions">
                <a class="btn btn-primary btn-sm" href="tel:110">110 &middot; {p}</a>
                <a class="btn btn-primary btn-sm" href="tel:119">119 &middot; {f}</a>
                <a class="btn btn-secondary btn-sm" href="tel:188">188 &middot; {c}</a>
              </div>
            </div>"#,
            p = esc(ui.footer_emerg_police),
            f = esc(ui.footer_emerg_fire),
            c = esc(ui.footer_emerg_consumer),
        );
    }

    // 2. Wareki <-> Western instant conversion
    if let Some(conv) = try_instant_wareki(trimmed) {
        let western = conv.get("western_display").and_then(Value::as_str).unwrap_or("");
        let wareki_full = conv.get("wareki_full_ja").and_then(Value::as_str).unwrap_or("");
        let abbr = conv.get("wareki_abbr").and_then(Value::as_str).unwrap_or("");
        let wareki_en = conv.get("wareki_en").and_then(Value::as_str).unwrap_or("");
        let note = conv.get("transition_note").and_then(Value::as_str).unwrap_or("");
        let cta = match lang {
            ReaderLang::Ja => "西暦・和暦変換＆書類ガイドを開く",
            ReaderLang::ZhHans => "打开和历换算与表格助手",
            ReaderLang::En => "Open full Wareki & form helper",
        };
        let note_html = if note.is_empty() {
            String::new()
        } else {
            format!(r#"<p class="instant-answer-body">{}</p>"#, esc(note))
        };
        return format!(
            r#"<div class="instant-answer instant-answer-sage">
              <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill pill-indigo">{abbr}</span></div>
              <p class="instant-answer-title" lang="ja">{western} = {wareki_full}</p>
              <p class="instant-answer-body">{wareki_en}</p>
              {note_html}
              <div class="instant-answer-actions">
                <a class="btn btn-secondary btn-sm" href="/tools/form-helper">{cta} &rarr;</a>
              </div>
            </div>"#,
            western = esc(western),
            wareki_full = esc(wareki_full),
            abbr = esc(abbr),
            wareki_en = esc(wareki_en),
        );
    }

    // 3. Take-home salary instant calculation
    if let Some(gross_yen) = parse_instant_salary_yen(trimmed) {
        let pref = active_city
            .map(|a| a.prefecture.to_ascii_lowercase())
            .unwrap_or_else(|| "tokyo".to_string());
        if let Ok(res) = salary_tax::calculate_take_home(&json!({
            "annual_gross_yen": gross_yen,
            "prefecture": pref,
            "employment_mode": "employee",
            "tax_year": 2026
        })) {
            let s = &res["summary"];
            let mo_net = s.get("monthly_net_yen").and_then(Value::as_i64).unwrap_or(0);
            let ann_net = s.get("annual_net_yen").and_then(Value::as_i64).unwrap_or(0);
            let furu = s.get("furusato_safe_cap_yen").and_then(Value::as_i64).unwrap_or(0);
            let gross_fmt = format_yen_ui(gross_yen as i64);
            let pref_lbl = localized_prefecture_label(
                match pref.as_str() {
                    "kanagawa" => "Kanagawa",
                    "saitama" => "Saitama",
                    "chiba" => "Chiba",
                    "osaka" => "Osaka",
                    "kyoto" => "Kyoto",
                    "hyogo" => "Hyogo",
                    _ => "Tokyo",
                },
                lang,
            );
            let (title, l_mo, l_ann, l_furu, cta) = match lang {
                ReaderLang::Ja => (
                    format!("額面年収 {gross_fmt} の手取り目安（{pref_lbl}・会社員・2026年）"),
                    "月間手取り目安",
                    "年間手取り目安",
                    "ふるさと納税 安全上限",
                    "扶養・iDeCo・1年目条件で詳細計算",
                ),
                ReaderLang::ZhHans => (
                    format!("年薪 {gross_fmt} 税后估算（{pref_lbl} · 公司职员 · 2026）"),
                    "月均税后",
                    "全年税后",
                    "故乡纳税安全上限",
                    "自定义扣除与详细测算",
                ),
                ReaderLang::En => (
                    format!("Estimated take-home on {gross_fmt}/yr ({pref_lbl} employee, FY2026)"),
                    "Monthly net (est.)",
                    "Annual take-home",
                    "Safe Furusato cap",
                    "Customize deductions & Year-1",
                ),
            };
            return format!(
                r#"<div class="instant-answer instant-answer-sage">
                  <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill">{pref_lbl}</span></div>
                  <p class="instant-answer-title">{title}</p>
                  <div class="instant-answer-grid">
                    <div class="instant-answer-metric"><strong>{mo}</strong><span>{l_mo}</span></div>
                    <div class="instant-answer-metric"><strong>{ann}</strong><span>{l_ann}</span></div>
                    <div class="instant-answer-metric"><strong>{furu_s}</strong><span>{l_furu}</span></div>
                  </div>
                  <div class="instant-answer-actions">
                    <a class="btn btn-primary btn-sm" href="/tools/take-home?annual_gross_yen={gross_yen}&amp;prefecture={pref_enc}">{cta} &rarr;</a>
                  </div>
                </div>"#,
                title = esc(&title),
                pref_lbl = esc(pref_lbl),
                mo = esc(&format_yen_ui(mo_net)),
                ann = esc(&format_yen_ui(ann_net)),
                furu_s = esc(&format_yen_ui(furu)),
                pref_enc = url_enc(&pref),
            );
        }
    }

    // 4. Medicine import exact instant verdict
    let med_hit = medicine_checker::all_medicines().iter().find(|m| {
        m.generic_name.eq_ignore_ascii_case(trimmed)
            || m.japanese_name == trimmed
            || m.brand_names
                .iter()
                .any(|b| b.eq_ignore_ascii_case(trimmed))
            || (trimmed.chars().count() >= 4
                && (m.japanese_name.contains(trimmed)
                    || m.brand_names
                        .iter()
                        .any(|b| b.to_ascii_lowercase() == low)))
    });
    if let Some(med) = med_hit {
        let ds = i18n::localized_medicine_dataset(lang);
        let tr = ds.and_then(|d| d.entries.get(&med.id));
        let v_lbl = ds
            .and_then(|d| d.verdicts.get(&med.verdict))
            .map(|v| v.label.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(match med.verdict.as_str() {
                "prohibited" => "Strictly prohibited",
                "advance_permit_required" => "Advance NCD permit required",
                "psychotropic_limit" => "Psychotropic total cap",
                "general_rx_one_month" => "General Rx (<=1 month)",
                _ => "General OTC (<=2 months)",
            });
        let limit = tr
            .map(|t| t.limit_summary.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&med.limit_summary);
        let (card_cls, pill_cls) = match med.verdict.as_str() {
            "prohibited" => ("instant-answer-critical", "urgency-pill-critical"),
            "advance_permit_required" => ("instant-answer-amber", "urgency-pill-high"),
            "psychotropic_limit" => ("instant-answer-amber", "urgency-pill-elevated"),
            _ => ("instant-answer-sage", "urgency-pill-low"),
        };
        let title = if lang == ReaderLang::Ja {
            format!("{}（{}）", med.japanese_name, med.generic_name)
        } else {
            format!("{} ({})", med.generic_name, med.japanese_name)
        };
        let cta = match lang {
            ReaderLang::Ja => "持ち込み手続き・必要書類の詳細を見る",
            ReaderLang::ZhHans => "查看携药入境手续与官方要求",
            ReaderLang::En => "See full MHLW permit & packing rules",
        };
        return format!(
            r#"<div class="instant-answer {card_cls}">
              <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill {pill_cls}">{v_lbl}</span></div>
              <p class="instant-answer-title">{title}</p>
              <p class="instant-answer-body">{limit}</p>
              <div class="instant-answer-actions">
                <a class="btn btn-primary btn-sm" href="/tools/medicine-checker?med={id}#med-detail" rel="nofollow">{cta} &rarr;</a>
              </div>
            </div>"#,
            v_lbl = esc(v_lbl),
            title = esc(&title),
            limit = esc(limit),
            id = url_enc(&med.id),
        );
    }

    // 5. Japanese mail / notice instant triage
    let mail_hit = mail_decoder::all_mail_items().iter().find(|m| {
        trimmed.chars().count() >= 2
            && (m.japanese_title.contains(trimmed)
                || m.romaji.eq_ignore_ascii_case(trimmed)
                || m.keywords.iter().any(|k| k.eq_ignore_ascii_case(trimmed)))
    });
    if let Some(mail) = mail_hit {
        let ds = i18n::localized_mail_dataset(lang);
        let tr = ds.and_then(|d| d.items.get(&mail.id));
        let title = tr
            .map(|t| t.title.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&mail.title);
        let urg_lbl = tr
            .map(|t| t.urgency_label.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&mail.urgency_label);
        let summary = tr
            .map(|t| t.summary.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&mail.summary);
        let deadline = tr
            .map(|t| t.typical_deadline.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&mail.typical_deadline);
        let (card_cls, pill_cls) = match mail.urgency.as_str() {
            "critical" => ("instant-answer-critical", "urgency-pill-critical"),
            "high" => ("instant-answer-amber", "urgency-pill-high"),
            "elevated" => ("instant-answer-amber", "urgency-pill-elevated"),
            _ => ("instant-answer-sage", "urgency-pill-low"),
        };
        let cta = match lang {
            ReaderLang::Ja => "書類の見方・対応手順を開く",
            ReaderLang::ZhHans => "查看单据字段解析与处理步骤",
            ReaderLang::En => "Open full mail anatomy & steps",
        };
        let jp_suffix = if mail.japanese_title.trim().is_empty()
            || mail.japanese_title.trim() == title.trim()
            || (lang == ReaderLang::Ja && title.contains(mail.japanese_title.trim()))
        {
            String::new()
        } else {
            format!(r#" <span class="meta" lang="ja">{}</span>"#, esc(&mail.japanese_title))
        };
        return format!(
            r#"<div class="instant-answer {card_cls}">
              <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill {pill_cls}">{urg_lbl}</span></div>
              <p class="instant-answer-title">{title}{jp_suffix}</p>
              <p class="instant-answer-body">{summary}</p>
              <p class="meta">{deadline}</p>
              <div class="instant-answer-actions">
                <a class="btn btn-primary btn-sm" href="/tools/mail-decoder?doc={id}#decoded" rel="nofollow">{cta} &rarr;</a>
              </div>
            </div>"#,
            urg_lbl = esc(urg_lbl),
            title = esc(title),
            summary = esc(summary),
            deadline = esc(deadline),
            id = url_enc(&mail.id),
        );
    }

    // 6. Kanto Ward / City instant desk
    let area_hit = areas::all_areas().iter().find(|a| {
        let base_en = a
            .name
            .strip_suffix(" Ward")
            .or_else(|| a.name.strip_suffix(" City"))
            .unwrap_or(&a.name);
        let base_ja = a
            .japanese_name
            .strip_suffix('区')
            .or_else(|| a.japanese_name.strip_suffix('市'))
            .unwrap_or(&a.japanese_name);
        let matches_zh = !trimmed.is_ascii()
            && i18n::localized_area_content(&a.slug, ReaderLang::ZhHans).is_some_and(|tr| {
                let base_zh = tr
                    .name
                    .strip_suffix('区')
                    .or_else(|| tr.name.strip_suffix('市'))
                    .unwrap_or(&tr.name);
                tr.name == trimmed || base_zh == trimmed
            });
        a.slug.eq_ignore_ascii_case(trimmed)
            || a.name.eq_ignore_ascii_case(trimmed)
            || base_en.eq_ignore_ascii_case(trimmed)
            || a.japanese_name == trimmed
            || base_ja == trimmed
            || matches_zh
    });
    if let Some(area) = area_hit {
        let tr = i18n::localized_area_content(&area.slug, lang);
        let name = tr
            .map(|t| t.name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&area.name);
        let pref = tr
            .map(|t| t.prefecture.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| localized_prefecture_label(&area.prefecture, lang));
        let ch_name = tr
            .map(|t| t.city_hall_name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&area.city_hall.name);
        let ch_hours = tr
            .map(|t| t.city_hall_hours.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&area.city_hall.hours);
        let phone_html = render_phone_link(&area.city_hall.phone);
        let slug_enc = url_enc(&area.slug);
        return format!(
            r#"<div class="instant-answer instant-answer-sage">
              <div class="instant-answer-head"><span class="instant-answer-badge">{badge_lbl}</span><span class="pill">{pref}</span></div>
              <p class="instant-answer-title">{name}: {ch_name}</p>
              <p class="instant-answer-body">{ch_hours}</p>
              <div class="instant-answer-actions">
                {phone_html}
                <a class="btn btn-primary btn-sm" href="/set-city?city={slug_enc}&amp;next=%2Fareas%2F{slug_enc}" rel="nofollow">{set_lbl}</a>
                <a class="btn btn-secondary btn-sm" href="/areas/{slug_enc}">{hub_lbl} &rarr;</a>
                <a class="btn btn-ghost btn-sm" href="/areas/compare?a={slug_enc}">{cmp_lbl} &rarr;</a>
              </div>
            </div>"#,
            pref = esc(pref),
            name = esc(name),
            ch_name = esc(ch_name),
            ch_hours = esc(ch_hours),
            set_lbl = esc(ui.areas_set_city),
            hub_lbl = esc(ui.areas_view_hub),
            cmp_lbl = esc(ui.footer_link_compare),
        );
    }

    String::new()
}
pub(crate) fn css_version_hashes() -> &'static (String, String) {
    static HASHES: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    HASHES.get_or_init(|| {
        let t_min = crate::wire_opt::minify_css(include_str!("../web/tokens.css"));
        let h_min = crate::wire_opt::minify_css(include_str!("../web/handbook.css"));
        let t_v = crate::crypto::sha256_hex(&t_min)[..10].to_string();
        let h_v = crate::crypto::sha256_hex(&h_min)[..10].to_string();
        (t_v, h_v)
    })
}

fn css_links_html() -> String {
    let (tv, hv) = css_version_hashes();
    format!(
        r#"  <link rel="stylesheet" href="/tokens.css?v={tv}" />
  <link rel="stylesheet" href="/handbook.css?v={hv}" />"#
    )
}

pub(crate) fn layout(
    title: &str,
    active_nav: &str,
    header_q: &str,
    extra_dev_links: &str,
    viewer: Option<&ViewerSession>,
    body: &str,
) -> String {
    layout_with_desc(
        title,
        active_nav,
        header_q,
        extra_dev_links,
        viewer,
        None,
        body,
    )
}

pub(crate) fn layout_with_desc(
    title: &str,
    active_nav: &str,
    header_q: &str,
    extra_dev_links: &str,
    viewer: Option<&ViewerSession>,
    meta_desc_override: Option<&str>,
    body: &str,
) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);

    let nav_cls = |key: &str| {
        if active_nav == key {
            "nav-link active"
        } else {
            "nav-link"
        }
    };
    let tab_cls = |key: &str| {
        if active_nav == key {
            "mobile-tab active"
        } else {
            "mobile-tab"
        }
    };
    let aria_cur = |key: &str| {
        if active_nav == key {
            r#" aria-current="page""#
        } else {
            ""
        }
    };

    let header_search_html = if active_nav == "home" {
        String::new()
    } else {
        format!(
            r#"<form class="header-search search-touch-only" method="GET" action="/">
        <svg class="search-icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
        <input name="q" type="search" value="{header_q}" placeholder="{ph}" autocomplete="off" aria-label="{aria}" />
      </form>
      <form class="header-search search-desktop-only" method="GET" action="/">
        <svg class="search-icon" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
        <input name="q" type="search" list="jp-quick-suggest" value="{header_q}" placeholder="{ph}" autocomplete="off" aria-label="{aria}" />
      </form>"#,
            header_q = esc(header_q),
            ph = esc(ui.header_search_placeholder),
            aria = esc(ui.header_search_aria),
        )
    };

    let account_cls = if active_nav == "account" {
        "nav-account active"
    } else {
        "nav-account"
    };
    let account_cur = aria_cur("account");
    let account_link_html = match viewer {
        Some(_) => format!(
            r#"<a class="{account_cls}"{account_cur} href="/account">{}</a>"#,
            esc(ui.nav_account)
        ),
        None => format!(
            r#"<a class="{account_cls}"{account_cur} href="/login">{}</a>"#,
            esc(ui.nav_sign_in)
        ),
    };

    let maintainer_footer_link = match viewer {
        Some(v) if v.auth.user.role == "maintainer" => {
            format!(r#"<li><a href="/review">{}</a></li>"#, esc(ui.footer_link_review))
        }
        _ => String::new(),
    };

    let cur_path = current_request_path();
    let next_param = if cur_path == "/" || cur_path == "/_error" {
        "/".to_string()
    } else {
        url_enc(&cur_path)
    };

    let footer_lang_html = if ReaderLang::supported().len() > 1 {
        let mut links = String::new();
        for opt in ReaderLang::supported() {
            let active = if *opt == lang { r#" aria-current="true""# } else { "" };
            links.push_str(&format!(
                r#"<a href="/set-lang?lang={code}&amp;next={next_param}" rel="nofollow"{active}>{name}</a>"#,
                code = esc(opt.code()),
                next_param = next_param,
                name = esc(opt.native_name()),
            ));
        }
        format!(
            r#"<div class="footer-lang">{links}</div>"#,
        )
    } else {
        format!(
            r#"<div class="footer-lang"><strong>{}</strong></div>"#,
            esc(lang.native_name()),
        )
    };

    let active_city = areas::current_reader_city();
    let active_theme = current_reader_theme();
    let quick_prefs_html =
        render_quick_prefs_menu(lang, active_city, active_theme, &cur_path, &next_param);
    let quick_suggest_html = render_quick_suggest_datalist(lang);

    let footer_theme_html = {
        let mut links = String::new();
        for opt in ReaderTheme::supported() {
            let active = if *opt == active_theme {
                r#" aria-current="true""#
            } else {
                ""
            };
            links.push_str(&format!(
                r#"<a href="/set-theme?theme={code}&amp;next={next_param}" rel="nofollow"{active}>{name}</a>"#,
                code = esc(opt.code()),
                next_param = next_param,
                name = esc(theme_display_label(*opt, ui)),
            ));
        }
        format!(
            r#"<div class="footer-theme" role="group" aria-label="{lbl}">{links}</div>"#,
            lbl = esc(ui.theme_label),
        )
    };

    let footer_city_html = match active_city {
        Some(area) => {
            let city_display = localized_area_pill_name(area, lang, false);
            format!(
                r#"<div class="footer-city"><strong>{city_name}</strong> &middot; <a href="/areas">{chg_lbl}</a> &middot; <a href="/set-city?city=clear&amp;next={next_param}" rel="nofollow">{clr_lbl}</a></div>"#,
                city_name = esc(city_display),
                chg_lbl = esc(ui.footer_city_change),
                clr_lbl = esc(ui.footer_city_clear),
                next_param = next_param,
            )
        }
        None => format!(
            r#"<div class="footer-city"><a href="/areas">{choose_lbl}</a></div>"#,
            choose_lbl = esc(ui.footer_city_choose),
        ),
    };

    let clean_path = cur_path.split('?').next().unwrap_or(&cur_path);
    let is_private_page = matches!(
        clean_path,
        "/vault"
            | "/login"
            | "/register"
            | "/forgot-password"
            | "/reset-password"
            | "/account"
            | "/contribute"
            | "/review"
            | "/_error"
    );
    let robots_meta = if is_private_page {
        "noindex, nofollow"
    } else {
        "index, follow, max-snippet:-1"
    };
    let meta_desc = match meta_desc_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(d) => truncate_meta_desc(d, 160),
        None => match lang {
            ReaderLang::Ja => truncate_meta_desc(
                &format!(
                    "{}｜日本在住の外国人向け公式出典つき生活ガイド・手取り計算・役所手続き・防犯診断。",
                    title
                ),
                160,
            ),
            ReaderLang::ZhHans => truncate_meta_desc(
                &format!(
                    "{}｜面向在日长期外籍居民的官方来源生活指南、税后薪资计算、役所手续与防骗核查。",
                    title
                ),
                160,
            ),
            ReaderLang::En => truncate_meta_desc(
                &format!(
                    "{}: Primary-source-backed living guide, calculators, and city-hall handbook for foreign residents in Japan.",
                    title
                ),
                160,
            ),
        },
    };
    let og_locale = match lang {
        ReaderLang::Ja => "ja_JP",
        ReaderLang::ZhHans => "zh_CN",
        ReaderLang::En => "en_US",
    };
    let og_image_alt = match lang {
        ReaderLang::Ja => "JapanHandbook｜在日外国人向け公式出典つき暮らしのハンドブック",
        ReaderLang::ZhHans => "JapanHandbook｜面向在日外籍居民的官方来源生活指南",
        ReaderLang::En => "JapanHandbook: Official-Source Civic Handbook for Foreign Residents in Japan",
    };
    let og_type = if clean_path.starts_with("/guides/") {
        "article"
    } else {
        "website"
    };
    let alt_md_link = if let Some(slug) = clean_path.strip_prefix("/guides/") {
        if !slug.is_empty() && !slug.contains('/') {
            format!(
                r#"  <link rel="alternate" type="text/markdown" href="/api/v1/guides/{}.md" title="Markdown version for AI agents" />"#,
                esc(slug)
            )
        } else {
            String::new()
        }
    } else if let Some(slug) = clean_path.strip_prefix("/areas/") {
        if !slug.is_empty() && slug != "compare" && !slug.contains('/') {
            format!(
                r#"  <link rel="alternate" type="text/markdown" href="/api/v1/areas/{}.md" title="Markdown version for AI agents" />"#,
                esc(slug)
            )
        } else {
            String::new()
        }
    } else if let Some(slug) = clean_path.strip_prefix("/packets/") {
        if !slug.is_empty() && !slug.contains('/') {
            format!(
                r#"  <link rel="alternate" type="text/markdown" href="/api/v1/packets/{}.md" title="Markdown version for AI agents" />"#,
                esc(slug)
            )
        } else {
            String::new()
        }
    } else if clean_path == "/" || clean_path == "/guides" {
        r#"  <link rel="alternate" type="text/markdown" href="/llms.txt" title="Compact AI agent index" />"#.to_string()
    } else {
        String::new()
    };
    let (canonical_and_og_url, hreflang_links) = if is_private_page {
        (String::new(), String::new())
    } else {
        let p_esc = esc(clean_path);
        let base_abs = format!("{CANONICAL_ORIGIN}{p_esc}");
        let canonical_url = match lang {
            ReaderLang::En => base_abs.clone(),
            ReaderLang::Ja => format!("{base_abs}?lang=ja"),
            ReaderLang::ZhHans => format!("{base_abs}?lang=zh-Hans"),
        };
        let canonical_block = format!(
            "  <link rel=\"canonical\" href=\"{canonical_url}\" />\n\
             \x20 <meta property=\"og:url\" content=\"{canonical_url}\" />"
        );
        let hreflang_block = format!(
            "  <link rel=\"alternate\" hreflang=\"x-default\" href=\"{base_abs}\" />\n\
             \x20 <link rel=\"alternate\" hreflang=\"en\" href=\"{base_abs}\" />\n\
             \x20 <link rel=\"alternate\" hreflang=\"ja\" href=\"{base_abs}?lang=ja\" />\n\
             \x20 <link rel=\"alternate\" hreflang=\"zh-Hans\" href=\"{base_abs}?lang=zh-Hans\" />"
        );
        (canonical_block, hreflang_block)
    };
    let og_image_url = format!("{CANONICAL_ORIGIN}/og-card.png");
    let brand_sub_html = match lang {
        ReaderLang::En => r#"<span lang="ja">日本生活ハンドブック</span>"#.to_string(),
        _ => esc(ui.brand_sub),
    };

    format!(
        r##"<!DOCTYPE html>
<html lang="{lang_code}" data-reader-lang="{lang_code}"{theme_attr}>
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
{theme_meta}
  <title>{title} | JapanHandbook</title>
  <meta name="description" content="{meta_desc}" />
  <meta name="robots" content="{robots_meta}" />
  <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
  <link rel="icon" href="/favicon.ico" sizes="any" />
  <meta property="og:site_name" content="JapanHandbook" />
  <meta property="og:type" content="{og_type}" />
  <meta property="og:title" content="{title} | JapanHandbook" />
  <meta property="og:description" content="{meta_desc}" />
  <meta property="og:locale" content="{og_locale}" />
  <meta property="og:image" content="{og_image_url}" />
  <meta property="og:image:width" content="1200" />
  <meta property="og:image:height" content="630" />
  <meta property="og:image:alt" content="{og_image_alt}" />
  <meta name="twitter:card" content="summary_large_image" />
  <meta name="twitter:image" content="{og_image_url}" />
{canonical_and_og_url}
{hreflang_links}
{alt_md_link}
{css_links}
  <link rel="expect" href="#main-content" blocking="render" />
</head>
<body>
  <a class="skip-link" href="#main-content">{skip_to_content}</a>
  <header class="topbar">
    <div class="topbar-inner">
      <a class="brand" href="/">
        <span class="brand-seal" aria-hidden="true">JH</span>
        <span class="brand-text">
          <span class="brand-title">JapanHandbook</span>
          <span class="brand-sub">{brand_sub_html}</span>
        </span>
      </a>

      <nav class="desktop-nav" aria-label="{aria_primary_nav}">
        <a class="{nav_handbook}"{cur_handbook} href="/guides">{nav_guides}</a>
        <a class="{nav_areas}"{cur_areas} href="/areas">{nav_areas_lbl}</a>
        <a class="{nav_tools}"{cur_tools} href="/tools">{nav_tools_lbl}</a>
        <a class="{nav_scam}"{cur_scam} href="/scam-check">{nav_scam_lbl}</a>
        <a class="{nav_requests}"{cur_requests} href="/requests">{nav_ask_us}</a>
      </nav>

      {header_search_html}
      <div class="topbar-actions">
        {quick_prefs_html}
        {account_link_html}
      </div>
    </div>
  </header>

  <main class="container" id="main-content" tabindex="-1">
    {body}
  </main>
  {quick_suggest_html}

  <footer class="site-footer">
    {footer_motif}
    <div class="site-footer-inner">
      <div class="footer-main">
        <ul class="footer-links">
          <li><a href="/checklist">{fl_checklist}</a></li>
          <li><a href="/calendar">{fl_calendar}</a></li>
          <li><a href="/phrases">{fl_phrases}</a></li>
          <li><a href="/packets">{fl_packets}</a></li>
          <li><a href="/areas/compare">{fl_compare}</a></li>
          <li><a href="/vault">{fl_vault}</a></li>
          <li><a href="/about">{fl_about}</a></li>
          <li><a href="/contribute">{fl_contribute}</a></li>
          {maintainer_footer_link}
        </ul>
        <ul class="footer-emergency">
          <li><strong>110</strong> {fe_police}</li>
          <li><strong>119</strong> {fe_fire}</li>
          <li><strong>188</strong> {fe_consumer}</li>
        </ul>
      </div>
      <div class="footer-meta">
        <div class="footer-prefs">
          {footer_lang_html}
          {footer_theme_html}
          {footer_city_html}
        </div>
        <p class="footer-about">{footer_tagline} &middot; {footer_license}</p>
      </div>
      <ul class="footer-dev">
        <li>{fd_prefix}</li>
        <li><a href="/developers">{fd_developers}</a></li>
        <li><a href="/llms.txt">llms.txt</a></li>
        <li><a href="/llms-full.txt">{fd_full_text}</a></li>
        <li><a href="/openapi.json">{fd_api}</a></li>
        {extra_dev_links}
      </ul>
    </div>
  </footer>

  <nav class="mobile-nav" aria-label="{aria_mobile_nav}">
    <a class="{tab_handbook}"{cur_handbook} href="/guides"><svg class="mobile-tab-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20" /><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z" /></svg><span class="mobile-tab-label">{nav_guides}</span></a>
    <a class="{tab_areas}"{cur_areas} href="/areas"><svg class="mobile-tab-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M21 10c0 7-9 13-9 13s-9-6-9-13a9 9 0 0 1 18 0z" /><circle cx="12" cy="10" r="3" /></svg><span class="mobile-tab-label">{nav_areas_lbl}</span></a>
    <a class="{tab_tools}"{cur_tools} href="/tools"><svg class="mobile-tab-icon" viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="2" width="16" height="20" rx="2" /><line x1="8" y1="6" x2="16" y2="6" /><line x1="8" y1="11" x2="10" y2="11" /><line x1="14" y1="11" x2="16" y2="11" /><line x1="8" y1="15" x2="10" y2="15" /><line x1="14" y1="15" x2="16" y2="15" /></svg><span class="mobile-tab-label">{nav_tools_lbl}</span></a>
    <a class="{tab_scam}"{cur_scam} href="/scam-check"><svg class="mobile-tab-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" /><path d="m9 12 2 2 4-4" /></svg><span class="mobile-tab-label">{nav_scam_short}</span></a>
    <a class="{tab_requests}"{cur_requests} href="/requests"><svg class="mobile-tab-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" /></svg><span class="mobile-tab-label">{nav_ask_short}</span></a>
  </nav>
</body>
</html>"##,
        lang_code = esc(lang.code()),
        title = esc(title),
        meta_desc = esc(&meta_desc),
        robots_meta = robots_meta,
        og_type = og_type,
        og_locale = og_locale,
        hreflang_links = hreflang_links,
        alt_md_link = alt_md_link,
        css_links = css_links_html(),
        nav_handbook = nav_cls("handbook"),
        nav_areas = nav_cls("areas"),
        nav_tools = nav_cls("tools"),
        nav_scam = nav_cls("scam"),
        nav_requests = nav_cls("requests"),
        cur_handbook = aria_cur("handbook"),
        cur_areas = aria_cur("areas"),
        cur_tools = aria_cur("tools"),
        cur_scam = aria_cur("scam"),
        cur_requests = aria_cur("requests"),
        tab_handbook = tab_cls("handbook"),
        tab_areas = tab_cls("areas"),
        tab_tools = tab_cls("tools"),
        tab_scam = tab_cls("scam"),
        tab_requests = tab_cls("requests"),
        nav_guides = esc(ui.nav_guides),
        nav_areas_lbl = esc(ui.nav_areas),
        nav_tools_lbl = esc(ui.nav_tools),
        nav_scam_lbl = esc(ui.nav_scam_check),
        nav_scam_short = esc(ui.nav_scam_short),
        nav_ask_us = esc(ui.nav_ask_us),
        nav_ask_short = esc(ui.nav_ask_short),
        skip_to_content = esc(ui.skip_to_content),
        aria_primary_nav = esc(ui.aria_primary_nav),
        aria_mobile_nav = esc(ui.aria_mobile_nav),
        footer_tagline = esc(ui.footer_tagline),
        footer_license = esc(ui.footer_license),
        fl_checklist = esc(ui.footer_link_checklist),
        fl_calendar = esc(ui.footer_link_calendar),
        fl_phrases = esc(ui.footer_link_phrases),
        fl_packets = esc(ui.footer_link_packets),
        fl_compare = esc(ui.footer_link_compare),
        fl_vault = esc(ui.footer_link_vault),
        fl_about = esc(ui.footer_link_about),
        fl_contribute = esc(ui.footer_link_contribute),
        fe_police = esc(ui.footer_emerg_police),
        fe_fire = esc(ui.footer_emerg_fire),
        fe_consumer = esc(ui.footer_emerg_consumer),
        fd_prefix = esc(ui.footer_dev_prefix),
        fd_developers = esc(ui.footer_dev_developers),
        fd_full_text = esc(ui.footer_dev_full_text),
        fd_api = esc(ui.footer_dev_api),
        footer_lang_html = footer_lang_html,
        footer_theme_html = footer_theme_html,
        footer_city_html = footer_city_html,
        theme_attr = active_theme.html_attr(),
        theme_meta = active_theme.head_color_meta_html(),
        header_search_html = header_search_html,
        quick_prefs_html = quick_prefs_html,
        quick_suggest_html = quick_suggest_html,
        account_link_html = account_link_html,
        maintainer_footer_link = maintainer_footer_link,
        extra_dev_links = extra_dev_links,
        footer_motif = render_seigaiha_motif("footer"),
        body = body,
    )
}

/// Subtle inline SVG *seigaiha* (concentric ocean wave) motif controlled
/// purely by CSS color, opacity, and masking (CSP `default-src 'self'` compliant).
fn render_seigaiha_motif(variant: &str) -> String {
    format!(
        r##"<svg class="motif-seigaiha motif-seigaiha-{v} no-print" aria-hidden="true" viewBox="0 0 480 44" preserveAspectRatio="xMidYMax slice"><defs><pattern id="jp-seigaiha-{v}" width="48" height="24" patternUnits="userSpaceOnUse"><path d="M0 24a24 24 0 0 1 48 0M7 24a17 17 0 0 1 34 0M14 24a10 10 0 0 1 20 0M-24 12a24 24 0 0 1 48 0M-17 12a17 17 0 0 1 34 0M-10 12a10 10 0 0 1 20 0M24 12a24 24 0 0 1 48 0M31 12a17 17 0 0 1 34 0M38 12a10 10 0 0 1 20 0" fill="none" stroke="currentColor" stroke-width="1"/></pattern></defs><rect width="480" height="44" fill="url(#jp-seigaiha-{v})"/></svg>"##,
        v = variant
    )
}

fn localize_search_entity_card(ent: &Value, lang: ReaderLang) -> (String, String, String, String) {
    let kind = ent.get("kind").and_then(Value::as_str).unwrap_or("");
    let slug = ent.get("slug").and_then(Value::as_str).unwrap_or("");
    let raw_title = ent.get("title").and_then(Value::as_str).unwrap_or("");
    let raw_kind_label = ent
        .get("kind_label")
        .and_then(Value::as_str)
        .unwrap_or("Resource");
    let raw_summary = ent.get("summary").and_then(Value::as_str).unwrap_or("");
    let raw_jp = ent
        .get("japanese_title")
        .and_then(Value::as_str)
        .unwrap_or("");

    if lang == ReaderLang::En {
        return (
            raw_title.to_string(),
            raw_kind_label.to_string(),
            raw_summary.to_string(),
            raw_jp.to_string(),
        );
    }

    let kind_label = match (kind, slug, lang) {
        ("mail_item", _, ReaderLang::ZhHans) => "日语单据解读",
        ("mail_item", _, ReaderLang::Ja) => "郵便・通知解読",
        ("phrase", "phrasebook", ReaderLang::ZhHans) => "实用日语词典",
        ("phrase", "phrasebook", ReaderLang::Ja) => "フレーズ集",
        ("phrase", _, ReaderLang::ZhHans) => "常用日语",
        ("phrase", _, ReaderLang::Ja) => "フレーズ",
        ("medicine", _, ReaderLang::ZhHans) => "药品入境合规",
        ("medicine", _, ReaderLang::Ja) => "医薬品持込チェック",
        ("paper_form", _, ReaderLang::ZhHans) => "表格填写指南",
        ("paper_form", _, ReaderLang::Ja) => "書類記入ガイド",
        ("deadline", "resident-calendar", ReaderLang::ZhHans) => "居民法定日历",
        ("deadline", "resident-calendar", ReaderLang::Ja) => "暮らしのカレンダー",
        ("deadline", _, ReaderLang::ZhHans) => "法定截止日",
        ("deadline", _, ReaderLang::Ja) => "期限・締切",
        ("area", _, ReaderLang::ZhHans) => "地区指南",
        ("area", _, ReaderLang::Ja) => "地域ハブ",
        ("packet", _, ReaderLang::ZhHans) => "窗口清单",
        ("packet", _, ReaderLang::Ja) => "窓口パケット",
        ("tool", "scam-check", ReaderLang::ZhHans) => "防骗自查",
        ("tool", "scam-check", ReaderLang::Ja) => "詐欺診断",
        ("tool", "form-helper", ReaderLang::ZhHans) => "表格助手",
        ("tool", "form-helper", ReaderLang::Ja) => "書類記入サポート",
        ("tool", _, ReaderLang::ZhHans) => "实用工具",
        ("tool", _, ReaderLang::Ja) => "ツール",
        ("checklist", _, ReaderLang::ZhHans) => "个人清单",
        ("checklist", _, ReaderLang::Ja) => "チェックリスト",
        ("area_compare", _, ReaderLang::ZhHans) => "地区对比",
        ("area_compare", _, ReaderLang::Ja) => "自治体比較",
        (_, _, ReaderLang::ZhHans) => "相关资源",
        (_, _, ReaderLang::Ja) => "関連ページ",
        _ => raw_kind_label,
    }
    .to_string();

    match kind {
        "mail_item" => {
            let jp = mail_decoder::all_mail_items()
                .iter()
                .find(|m| m.id == slug)
                .map(|m| m.japanese_title.as_str())
                .unwrap_or(raw_jp);
            if let Some(tr) = i18n::localized_mail_dataset(lang).and_then(|d| d.items.get(slug)) {
                let title = if tr.title.trim().is_empty() {
                    raw_title.to_string()
                } else {
                    tr.title.clone()
                };
                let summary = if tr.summary.trim().is_empty() {
                    raw_summary.to_string()
                } else {
                    truncate_text(&tr.summary, 150)
                };
                return (title, kind_label, summary, jp.to_string());
            }
        }
        "phrase" => {
            if slug == "phrasebook" {
                let (title, summary) = i18n::localized_tool_title_summary("phrases", lang)
                    .map(|(t, s)| (t.to_string(), s.to_string()))
                    .unwrap_or_else(|| match lang {
                        ReaderLang::ZhHans => (
                            "日本政务实用日语词典".to_string(),
                            "检索役所、诊所、银行与租房常用日语词汇、读音及窗口展示卡。".to_string(),
                        ),
                        ReaderLang::Ja => (
                            "日本の手続き・暮らしフレーズ集".to_string(),
                            "役所・病院・銀行・賃貸で使える日本語フレーズと窓口カードを検索できます。".to_string(),
                        ),
                        ReaderLang::En => (raw_title.to_string(), raw_summary.to_string()),
                    });
                return (title, kind_label, summary, String::new());
            }
            if let Some(p) = phrases::all_phrases().iter().find(|p| p.id == slug) {
                let localized_guide = i18n::localized_guide_content(&p.guide_slug, lang);
                let meaning = localized_guide
                    .and_then(|gt| gt.term_meanings.get(p.term_index))
                    .map(String::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        p.translations
                            .get(lang.code())
                            .map(|t| t.meaning.as_str())
                            .filter(|s| !s.trim().is_empty())
                    })
                    .unwrap_or(&p.english);
                let title = format!("{} · {}", p.kanji, meaning);
                let summary = match lang {
                    ReaderLang::Ja => truncate_text(&p.counter_phrase, 150),
                    ReaderLang::ZhHans => {
                        let g_title = localized_guide
                            .map(|gt| gt.title.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| {
                                i18n::localized_guide_title_summary(&p.guide_slug, lang)
                                    .map(|(t, _)| t)
                            })
                            .unwrap_or("");
                        let composed = if g_title.is_empty() {
                            format!("窗口常用日语：「{}」", p.counter_phrase)
                        } else {
                            format!("{g_title} · 窗口常用日语：「{}」", p.counter_phrase)
                        };
                        truncate_text(&composed, 150)
                    }
                    ReaderLang::En => raw_summary.to_string(),
                };
                return (title, kind_label, summary, String::new());
            }
        }
        "medicine" => {
            let orig = medicine_checker::all_medicines()
                .iter()
                .find(|m| m.id == slug);
            if let Some(tr) =
                i18n::localized_medicine_dataset(lang).and_then(|d| d.entries.get(slug))
            {
                let title = match orig {
                    Some(m) if !m.japanese_name.trim().is_empty() => {
                        format!("{}（{}）", m.japanese_name, m.generic_name)
                    }
                    _ => raw_title.to_string(),
                };
                let summary = if tr.limit_summary.trim().is_empty() {
                    raw_summary.to_string()
                } else {
                    truncate_text(&tr.limit_summary, 150)
                };
                return (title, kind_label, summary, String::new());
            }
        }
        "paper_form" => {
            let jp = form_helper::all_paper_forms()
                .iter()
                .find(|f| f.id == slug)
                .map(|f| f.japanese_title.as_str())
                .unwrap_or(raw_jp);
            if let Some(tr) =
                i18n::localized_form_helper_dataset(lang).and_then(|d| d.forms.get(slug))
            {
                let title = if tr.title.trim().is_empty() {
                    raw_title.to_string()
                } else {
                    tr.title.clone()
                };
                let summary = if tr.where_used.trim().is_empty() {
                    raw_summary.to_string()
                } else {
                    truncate_text(&tr.where_used, 150)
                };
                return (title, kind_label, summary, jp.to_string());
            }
        }
        "deadline" => {
            if slug == "resident-calendar" {
                let (title, summary) = i18n::localized_tool_title_summary("calendar", lang)
                    .map(|(t, s)| (t.to_string(), s.to_string()))
                    .unwrap_or_else(|| match lang {
                        ReaderLang::ZhHans => (
                            "日本居民法定日历与 .ics 提醒".to_string(),
                            "查看税务、签证、入学等年度法定截止日与人生节点期限，并导出 .ics 日历。".to_string(),
                        ),
                        ReaderLang::Ja => (
                            "暮らしの期限カレンダー（.ics 対応）".to_string(),
                            "税金・在留資格・保育などの年間締切と手続き期限を確認し、.ics で登録できます。".to_string(),
                        ),
                        ReaderLang::En => (raw_title.to_string(), raw_summary.to_string()),
                    });
                return (title, kind_label, summary, String::new());
            }
            if let Some(tr) =
                i18n::localized_deadlines_dataset(lang).and_then(|d| d.deadlines.get(slug))
            {
                let title = if tr.title.trim().is_empty() {
                    raw_title.to_string()
                } else if tr.date_label.trim().is_empty() {
                    tr.title.clone()
                } else {
                    format!("{}（{}）", tr.title, tr.date_label)
                };
                let summary = if tr.summary.trim().is_empty() {
                    raw_summary.to_string()
                } else {
                    truncate_text(&tr.summary, 150)
                };
                return (title, kind_label, summary, String::new());
            }
        }
        "area" => {
            if let Some(tr) = i18n::localized_area_content(slug, lang) {
                let title = if tr.name.trim().is_empty() {
                    raw_title.to_string()
                } else {
                    tr.name.clone()
                };
                let summary = if tr.summary.trim().is_empty() {
                    raw_summary.to_string()
                } else {
                    truncate_text(&tr.summary, 150)
                };
                return (title, kind_label, summary, String::new());
            }
        }
        "packet" => {
            if let Some(tr) = i18n::localized_packet_content(slug, lang) {
                let title = if tr.title.trim().is_empty() {
                    raw_title.to_string()
                } else {
                    tr.title.clone()
                };
                let summary = if !tr.where_to_go.trim().is_empty() && !tr.deadline.trim().is_empty()
                {
                    truncate_text(&format!("{} · {}", tr.where_to_go, tr.deadline), 150)
                } else if !tr.where_to_go.trim().is_empty() {
                    truncate_text(&tr.where_to_go, 150)
                } else {
                    raw_summary.to_string()
                };
                return (title, kind_label, summary, String::new());
            }
        }
        "tool" => {
            if let Some((t, s)) = i18n::localized_tool_title_summary(slug, lang) {
                return (
                    t.to_string(),
                    kind_label,
                    truncate_text(s, 150),
                    String::new(),
                );
            }
            if slug == "scam-check" {
                let (t, s) = match lang {
                    ReaderLang::ZhHans => (
                        "防骗自查：报价单、租房与合同风险核查",
                        "核查装修报价、屋顶推销、退租押金、中介费、搬家报价、电信/NHK 与工作录用陷阱，并提供可直接发送的日语通知模板。",
                    ),
                    ReaderLang::Ja => (
                        "契約・見積もり詐欺診断＆通知テンプレート",
                        "リフォーム見積もり・敷金・仲介手数料・引越し・求人・NHK などのトラブルを診断し、送付用テンプレートを作成できます。",
                    ),
                    ReaderLang::En => (raw_title, raw_summary),
                };
                return (t.to_string(), kind_label, s.to_string(), String::new());
            }
        }
        "checklist" => {
            let (title, summary) = i18n::localized_tool_title_summary("checklist", lang)
                .map(|(t, s)| (t.to_string(), truncate_text(s, 150)))
                .unwrap_or_else(|| match lang {
                    ReaderLang::ZhHans => (
                        "我的日本生活待办清单".to_string(),
                        "按您的城市、签证类型与家庭情况生成专属指南、窗口清单与截止日提醒（零数据存储）。".to_string(),
                    ),
                    ReaderLang::Ja => (
                        "マイ生活チェックリスト".to_string(),
                        "お住まいの市区町村・在留資格・家族構成に合わせたガイドと手続き期限を一覧化します。".to_string(),
                    ),
                    ReaderLang::En => (raw_title.to_string(), raw_summary.to_string()),
                });
            return (title, kind_label, summary, String::new());
        }
        "area_compare" => {
            let (title, summary) = i18n::localized_tool_title_summary("areas-compare", lang)
                .map(|(t, s)| (t.to_string(), truncate_text(s, 150)))
                .unwrap_or_else(|| match lang {
                    ReaderLang::ZhHans => (
                        "各市区役所横向对比".to_string(),
                        "对比各市区役所的周末窗口、外语支持、医保费率、保育园、补贴与防灾信息。".to_string(),
                    ),
                    ReaderLang::Ja => (
                        "市区町村の横並び比較".to_string(),
                        "各自治体の休日開庁・多言語窓口・保険料率・保育・補助金・ハザード情報を並べて比較できます。".to_string(),
                    ),
                    ReaderLang::En => (raw_title.to_string(), raw_summary.to_string()),
                });
            return (title, kind_label, summary, String::new());
        }
        _ => {}
    }

    (
        raw_title.to_string(),
        kind_label,
        raw_summary.to_string(),
        raw_jp.to_string(),
    )
}

fn localize_search_section_label(
    raw_section: &str,
    anchor: Option<&str>,
    lang: ReaderLang,
) -> String {
    if lang == ReaderLang::En {
        return raw_section.to_string();
    }
    match (anchor, lang) {
        (Some("how-it-works"), ReaderLang::ZhHans) => "日本全国制度与规定".to_string(),
        (Some("how-it-works"), ReaderLang::Ja) => "日本の制度・ルール".to_string(),
        (Some("local-rules"), ReaderLang::ZhHans) => "如何查询您所在市区规定".to_string(),
        (Some("local-rules"), ReaderLang::Ja) => "お住まいの市区町村ルールの調べ方".to_string(),
        (Some("common-traps"), ReaderLang::ZhHans) => "常见陷阱与注意事项".to_string(),
        (Some("common-traps"), ReaderLang::Ja) => "注意点・よくある落とし穴".to_string(),
        (Some("real-examples"), ReaderLang::ZhHans) => "真实案例参考".to_string(),
        (Some("real-examples"), ReaderLang::Ja) => "具体的な事例".to_string(),
        (Some("steps"), ReaderLang::ZhHans) => "分步办理清单".to_string(),
        (Some("steps"), ReaderLang::Ja) => "手続きステップ".to_string(),
        _ => String::new(),
    }
}

fn extract_centered_snippet(text: &str, needle: &str, max_chars: usize) -> Option<String> {
    let cleaned_lines: String = text
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim_start_matches('-').trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = search::strip_md_emphasis(&cleaned_lines);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || needle.is_empty() {
        return None;
    }
    let text_chars: Vec<char> = trimmed.chars().collect();
    let lower_chars: Vec<char> = text_chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let needle_chars: Vec<char> = needle.to_lowercase().chars().collect();
    if needle_chars.is_empty() || needle_chars.len() > lower_chars.len() {
        return None;
    }
    let pos = lower_chars
        .windows(needle_chars.len())
        .position(|w| w == needle_chars.as_slice())?;
    if text_chars.len() <= max_chars {
        return Some(trimmed.to_string());
    }
    let half = max_chars / 2;
    let start = pos.saturating_sub(half);
    let end = (start + max_chars).min(text_chars.len());
    let start = end.saturating_sub(max_chars);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&text_chars[start..end]);
    if end < text_chars.len() {
        out.push('…');
    }
    Some(out)
}

fn localize_guide_search_snippet(
    slug: &str,
    anchor: Option<&str>,
    raw_snippet: &str,
    query: &str,
    lang: ReaderLang,
) -> String {
    if lang == ReaderLang::En {
        return raw_snippet.to_string();
    }
    if let Some(gt) = i18n::localized_guide_content(slug, lang) {
        let q_trimmed = query.trim();
        if !q_trimmed.is_empty() && !q_trimmed.is_ascii() {
            let mut needles: Vec<String> = vec![q_trimmed.to_string()];
            let toks: Vec<String> = q_trimmed
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| t.chars().count() >= 2)
                .map(str::to_lowercase)
                .collect();
            for t in &toks {
                if !needles.contains(t) {
                    needles.push(t.clone());
                }
            }
            for bi in search::extract_cjk_bigrams(&toks) {
                if !needles.contains(&bi) {
                    needles.push(bi);
                }
            }
            if needles
                .iter()
                .any(|n| gt.summary.to_lowercase().contains(n.as_str()))
            {
                return truncate_text(gt.summary.trim(), 165);
            }
            let mut passages: Vec<&str> = Vec::new();
            for trap in &gt.common_traps {
                passages.push(trap.as_str());
            }
            for ex in &gt.worked_examples {
                passages.push(ex.details.as_str());
            }
            passages.push(gt.national_framework.as_str());
            passages.push(gt.local_lookup_playbook.as_str());
            passages.push(gt.body_markdown.as_str());
            for needle in &needles {
                for passage in &passages {
                    if let Some(snip) = extract_centered_snippet(passage, needle, 165) {
                        return snip;
                    }
                }
            }
        }
        let candidate = match anchor {
            Some("common-traps") => gt
                .common_traps
                .first()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&gt.summary),
            Some("real-examples") => gt
                .worked_examples
                .first()
                .map(|ex| ex.details.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&gt.summary),
            Some("local-rules") => {
                if !gt.local_lookup_playbook.trim().is_empty() {
                    gt.local_lookup_playbook.as_str()
                } else {
                    gt.summary.as_str()
                }
            }
            Some("how-it-works") => {
                if !gt.national_framework.trim().is_empty() {
                    gt.national_framework.as_str()
                } else {
                    gt.summary.as_str()
                }
            }
            _ => gt.summary.as_str(),
        };
        if !candidate.trim().is_empty() {
            return truncate_text(candidate.trim(), 165);
        }
        if !gt.summary.trim().is_empty() {
            return truncate_text(gt.summary.trim(), 165);
        }
    }
    if let Some((_, sum)) = i18n::localized_guide_title_summary(slug, lang) {
        if !sum.trim().is_empty() {
            return truncate_text(sum.trim(), 165);
        }
    }
    raw_snippet.to_string()
}

pub fn render_home_page(
    db: &Db,
    query: &str,
    exact: bool,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all_guides = guides::cached_all_guides(db)?;
    let stats = guides::get_taxonomy_and_stats(db)?;
    let total_guides = stats.get("total_guides").and_then(Value::as_u64).unwrap_or(0);

    let trimmed = query.trim();
    let mut search_results_html = String::new();

    if !trimmed.is_empty() {
        search_results_html.push_str(r#"<div class="search-panel">"#);
        let instant_html = render_instant_answer_card(trimmed, lang, areas::current_reader_city());
        search_results_html.push_str(&instant_html);
        if exact {
            let filters = guides::GuideFilters {
                q: Some(trimmed.to_string()),
                limit: Some(10),
                ..Default::default()
            };
            let res = guides::list_guides(db, &filters)?;
            let results = res
                .get("guides")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if results.is_empty() {
                search_results_html.push_str(&format!(
                    r#"<div class="search-empty"><p>{pre} &ldquo;{q}&rdquo; {suf}</p><a class="btn btn-secondary btn-sm" href="/requests">{ask}</a></div>"#,
                    pre = esc(ui.search_empty_prefix),
                    q = esc(trimmed),
                    suf = esc(ui.search_empty_suffix),
                    ask = esc(ui.search_ask_us_btn),
                ));
            } else {
                for r in &results {
                    let slug = r.get("slug").and_then(Value::as_str).unwrap_or("");
                    let title_raw = r.get("title").and_then(Value::as_str).unwrap_or("");
                    let cat = r.get("category").and_then(Value::as_str).unwrap_or("");
                    let summary_raw = r.get("summary").and_then(Value::as_str).unwrap_or("");
                    let (title, summary) = i18n::localized_guide_title_summary(slug, lang)
                        .unwrap_or((title_raw, summary_raw));
                    let (domain_label, _) = localized_domain_meta(cat, lang);
                    search_results_html.push_str(&format!(
                        r#"<a class="search-result-row" href="/guides/{}">
                          <div class="search-result-head">
                            <span class="search-result-title">{}</span>
                            <span class="pill">{}</span>
                          </div>
                          <p class="search-result-snippet">{}</p>
                        </a>"#,
                        url_enc(slug),
                        esc(title),
                        esc(domain_label),
                        esc(summary),
                    ));
                }
            }
        } else {
            let res = search::search_guides(db, trimmed, 10)?;
            let typo_corrected = res
                .get("typo_corrected")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let corrected_q = res.get("corrected_query").and_then(Value::as_str);

            if typo_corrected {
                if let Some(cq) = corrected_q {
                    search_results_html.push_str(&format!(
                        r#"<div class="search-correction-bar">{showing} <strong>{cq}</strong>. <a href="/?q={q_enc}&amp;exact=1">{instead} &ldquo;{q}&rdquo;</a></div>"#,
                        showing = esc(ui.search_showing_for),
                        cq = esc(cq),
                        q_enc = url_enc(trimmed),
                        instead = esc(ui.search_instead_for),
                        q = esc(trimmed)
                    ));
                }
            }
            if !typo_corrected {
                if let Some(terms) = res.get("suggested_terms").and_then(Value::as_array) {
                    let has_jp_kana =
                        |s: &str| s.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
                    let mut short_chips: Vec<(String, String)> = Vec::new();
                    for t in terms {
                        let kind = t.get("kind").and_then(Value::as_str).unwrap_or("");
                        let raw_label = t.get("label").and_then(Value::as_str).unwrap_or("");
                        let short_label = raw_label
                            .split(" · ")
                            .next()
                            .unwrap_or(raw_label)
                            .split(['（', '('])
                            .next()
                            .unwrap_or("")
                            .trim();
                        if short_label.is_empty()
                            || short_label.chars().count() > 12
                            || short_label.eq_ignore_ascii_case(trimmed)
                        {
                            continue;
                        }
                        if lang == ReaderLang::ZhHans
                            && (has_jp_kana(short_label)
                                || (kind == "intent" && short_label.is_ascii()))
                        {
                            continue;
                        }
                        if lang == ReaderLang::Ja && kind == "intent" && short_label.is_ascii() {
                            continue;
                        }
                        let tq = t.get("query").and_then(Value::as_str).unwrap_or(short_label);
                        if !short_chips.iter().any(|(l, _)| l == short_label) {
                            short_chips.push((short_label.to_string(), tq.to_string()));
                            if short_chips.len() >= 3 {
                                break;
                            }
                        }
                    }
                    if !short_chips.is_empty() {
                        search_results_html.push_str(&format!(
                            r#"<div class="search-suggest-row"><span class="search-suggest-label">{}</span>"#,
                            esc(ui.search_related),
                        ));
                        for (label, tq) in short_chips {
                            search_results_html.push_str(&format!(
                                r#"<a class="chip" href="/?q={}">{}</a>"#,
                                url_enc(&tq),
                                esc(&label)
                            ));
                        }
                        search_results_html.push_str("</div>");
                    }
                }
            }
            let related_entities: Vec<&Value> = res
                .get("related_entities")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().take(3).collect())
                .unwrap_or_default();

            let empty_vec = Vec::new();
            let results = res
                .get("results")
                .and_then(Value::as_array)
                .unwrap_or(&empty_vec);
            let top_score = results
                .first()
                .and_then(|r| r.get("score"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let min_score = (top_score / 4).max(1);
            let filtered: Vec<&Value> = results
                .iter()
                .filter(|r| {
                    r.get("score")
                        .and_then(Value::as_u64)
                        .map(|s| s >= min_score)
                        .unwrap_or(true)
                })
                .take(6)
                .collect();

            let hl_query = corrected_q.unwrap_or(trimmed);

            if filtered.is_empty() && related_entities.is_empty() && instant_html.is_empty() {
                search_results_html.push_str(&format!(
                    r#"<div class="search-empty"><p>{pre} &ldquo;{q}&rdquo; {suf}</p><a class="btn btn-secondary btn-sm" href="/requests">{ask}</a></div>"#,
                    pre = esc(ui.search_empty_prefix),
                    q = esc(trimmed),
                    suf = esc(ui.search_empty_suffix),
                    ask = esc(ui.search_ask_us_btn),
                ));
            } else {
                for ent in &related_entities {
                    let url = ent.get("url").and_then(Value::as_str).unwrap_or("/");
                    let (title, kind_label, summary, jp_title) =
                        localize_search_entity_card(ent, lang);
                    let jp_trimmed = jp_title.trim();
                    let jp_html = if jp_trimmed.is_empty()
                        || jp_trimmed == title.trim()
                        || (lang == ReaderLang::Ja && title.contains(jp_trimmed))
                    {
                        String::new()
                    } else {
                        format!(
                            r#"<span class="search-result-term" lang="ja">{}</span>"#,
                            esc(jp_trimmed)
                        )
                    };
                    search_results_html.push_str(&format!(
                        r#"<a class="search-result-row" href="{url}">
                          <div class="search-result-head">
                            <span class="search-result-title">{title}</span>
                            <span class="pill">{kind_label}</span>
                          </div>
                          <p class="search-result-snippet">{summary_hl}</p>
                          {jp_html}
                        </a>"#,
                        url = esc(url),
                        title = esc(&title),
                        kind_label = esc(&kind_label),
                        summary_hl = highlight_snippet_html(&summary, hl_query),
                        jp_html = jp_html,
                    ));
                }

                for r in filtered {
                    let slug = r.get("slug").and_then(Value::as_str).unwrap_or("");
                    let title = r.get("title").and_then(Value::as_str).unwrap_or("");
                    let cat = r.get("category").and_then(Value::as_str).unwrap_or("");
                    let raw_snippet = r
                        .get("snippet")
                        .and_then(Value::as_str)
                        .or_else(|| r.get("summary").and_then(Value::as_str))
                        .unwrap_or("");
                    let snippet_section = r.get("snippet_section").and_then(Value::as_str);
                    let snippet_anchor = r.get("snippet_anchor").and_then(Value::as_str);
                    let matched_term = r.get("matched_jp_term").and_then(Value::as_object);

                    let href = match snippet_anchor {
                        Some(a) if !a.is_empty() => format!("/guides/{}#{}", url_enc(slug), esc(a)),
                        _ => format!("/guides/{}", url_enc(slug)),
                    };
                    let localized_sec = snippet_section
                        .filter(|s| !s.is_empty())
                        .map(|sec| localize_search_section_label(sec, snippet_anchor, lang));
                    let sec_html = match localized_sec {
                        Some(sec) if !sec.is_empty() => format!(
                            r#"<div class="search-result-section">{} &ldquo;{}&rdquo;</div>"#,
                            esc(ui.search_in_section),
                            esc(&sec)
                        ),
                        _ => String::new(),
                    };
                    let term_html = match matched_term {
                        Some(obj) => {
                            let k = obj.get("kanji").and_then(Value::as_str).unwrap_or("");
                            let rm = obj.get("romaji").and_then(Value::as_str).unwrap_or("");
                            if k.is_empty() {
                                String::new()
                            } else if rm.is_empty() || matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
                                format!(r#"<span class="search-result-term" lang="ja">{}</span>"#, esc(k))
                            } else {
                                format!(
                                    r#"<span class="search-result-term"><span lang="ja">{}</span> &middot; {}</span>"#,
                                    esc(k),
                                    esc(rm)
                                )
                            }
                        }
                        None => String::new(),
                    };

                    let (domain_label, _) = localized_domain_meta(cat, lang);
                    let display_title = i18n::localized_guide_title_summary(slug, lang)
                        .map(|(t, _)| t)
                        .unwrap_or(title);
                    let display_snippet = localize_guide_search_snippet(
                        slug,
                        snippet_anchor,
                        raw_snippet,
                        trimmed,
                        lang,
                    );
                    search_results_html.push_str(&format!(
                        r#"<a class="search-result-row" href="{href}">
                          <div class="search-result-head">
                            <span class="search-result-title">{title}</span>
                            <span class="pill">{domain_label}</span>
                          </div>
                          {sec_html}
                          <p class="search-result-snippet">{snippet_hl}</p>
                          {term_html}
                        </a>"#,
                        href = href,
                        title = esc(display_title),
                        domain_label = esc(domain_label),
                        sec_html = sec_html,
                        snippet_hl = highlight_snippet_html(&display_snippet, hl_query),
                        term_html = term_html,
                    ));
                }
            }
        }
        search_results_html.push_str("</div>");
    }

    let chips_section_html = if trimmed.is_empty() {
        let quick_chips: [(&str, &str); 8] = match lang {
            ReaderLang::En => [
                ("Newborn 30-day visa", "newborn 30 day visa"),
                ("Opening a bank account", "opening a bank account"),
                ("Take-home pay & Furusato", "take home pay furusato"),
                ("Decode Japanese mail", "decode japanese mail"),
                ("Bicycle fines & insurance", "bicycle fines insurance"),
                ("Getting my deposit back", "landlord keeping deposit"),
                ("Solar panel subsidies", "solar panel subsidies"),
                ("Filing taxes (確定申告)", "確定申告"),
            ],
            ReaderLang::Ja => [
                ("新生児の30日ビザ", "新生児 30日 ビザ"),
                ("銀行口座の開設", "銀行口座 開設"),
                ("手取り給与・ふるさと納税", "手取り ふるさと納税"),
                ("日本語の郵便物を解読", "郵便物 解読"),
                ("自転車の反則金・保険", "自転車 反則金 保険"),
                ("敷金返還トラブル", "敷金 退去費用"),
                ("太陽光パネル補助金", "太陽光パネル 補助金"),
                ("確定申告", "確定申告"),
            ],
            ReaderLang::ZhHans => [
                ("新生儿 30 天签证", "新生儿 30 天签证"),
                ("开设日本银行账户", "开设日本银行账户"),
                ("税后薪资与故乡纳税", "税后薪资 故乡纳税"),
                ("日语信件解码", "日语信件解码"),
                ("自行车罚款与保险", "自行车罚款 保险"),
                ("退房押金纠纷", "退房押金纠纷"),
                ("太阳能板补助", "太阳能板补助"),
                ("报税（确定申告）", "确定申告"),
            ],
        };
        let mut chips_html = String::new();
        for (label, q) in quick_chips {
            chips_html.push_str(&format!(
                r#"<a class="chip" href="/?q={}">{}</a>"#,
                url_enc(q),
                esc(label)
            ));
        }
        format!(r#"<div class="suggestion-chips">{chips_html}</div>"#)
    } else {
        String::new()
    };

    let journeys_section_html = if trimmed.is_empty() {
        let mut cards = String::new();
        for j in JOURNEYS {
            let count = j
                .steps
                .iter()
                .filter(|s| all_guides.iter().any(|g| g.slug == s.slug))
                .count();
            let count_str = format_guide_count(count, lang);
            let (j_svg, j_hanko) = crate::web_ui_visuals::journey_visual(j.slug);
            cards.push_str(&format!(
                r#"<a class="journey-card" href="/journeys/{}">
                  <div class="stationery-head">
                    {}
                    <span class="stationery-hanko" lang="ja" aria-hidden="true">{}</span>
                  </div>
                  <div class="stationery-body">
                    <span class="journey-title">{}</span>
                    <span class="journey-desc">{}</span>
                    <span class="journey-count">{}</span>
                  </div>
                </a>"#,
                url_enc(j.slug),
                j_svg,
                esc(j_hanko),
                esc(j.title_for(lang)),
                esc(j.desc_for(lang)),
                esc(&count_str),
            ));
        }
        format!(
            r#"<div>
        <div class="section-header">
          <h2>{}</h2>
          <span class="meta">{}</span>
        </div>
        <div class="journey-grid">{cards}</div>
      </div>"#,
            esc(ui.home_start_situation),
            esc(ui.home_journeys_meta),
        )
    } else {
        String::new()
    };

    let mut grouped: BTreeMap<&str, Vec<&Guide>> = BTreeMap::new();
    for g in all_guides.iter() {
        grouped.entry(g.category.as_str()).or_default().push(g);
    }
    let mut ordered_cats: Vec<&str> = DOMAIN_ORDER.to_vec();
    for cat in grouped.keys() {
        if !ordered_cats.contains(cat) {
            ordered_cats.push(cat);
        }
    }

    let mut domain_cards = String::new();
    for cat in ordered_cats {
        if let Some(items) = grouped.get(cat) {
            let (title, jp) = localized_domain_meta(cat, lang);
            let count_label = format_guide_count(items.len(), lang);
            let mut preview = String::new();
            for g in items.iter().take(3) {
                let (g_title, _) = localized_guide_copy(g, lang);
                preview.push_str(&format!(r#"<li>{}</li>"#, esc(g_title)));
            }
            let (d_icon, d_hanko) = crate::web_ui_visuals::domain_icon_and_hanko(cat);
            let domain_jp_html = if lang == ReaderLang::En {
                format!(r#"<div class="domain-jp" lang="ja">{}</div>"#, esc(jp))
            } else {
                String::new()
            };
            domain_cards.push_str(&format!(
                r#"<a class="domain-card" href="/topics/{}">
                  <div class="domain-card-top">
                    <div class="domain-head">
                      <span class="stationery-icon" aria-hidden="true">{}</span>
                      <span class="domain-title">{}</span>
                    </div>
                    <div class="domain-card-end">
                      <span class="domain-count">{}</span>
                      <span class="stationery-hanko" lang="ja" aria-hidden="true">{}</span>
                    </div>
                  </div>
                  {}
                  <ul class="domain-list">{}</ul>
                </a>"#,
                url_enc(cat),
                d_icon,
                esc(title),
                esc(&count_label),
                esc(d_hanko),
                domain_jp_html,
                preview
            ));
        }
    }

    let (browse_meta, view_all_guides_label) = match lang {
        ReaderLang::En => (
            format!("{total_guides} guides, each linked to official sources"),
            format!("View all {total_guides} guides"),
        ),
        ReaderLang::Ja => (
            format!("全 {total_guides} 件のガイド・すべて公式出典リンク付き"),
            format!("すべてのガイド {total_guides} 件を見る"),
        ),
        ReaderLang::ZhHans => (
            format!("共 {total_guides} 篇指南，均附日本官方来源链接"),
            format!("查看全部 {total_guides} 篇指南"),
        ),
    };

    let utility_strip_html = if trimmed.is_empty() {
        let uc_icon = crate::web_ui_visuals::utility_icon_svg("checklist");
        let ut_icon = crate::web_ui_visuals::utility_icon_svg("tools");
        let up_icon = crate::web_ui_visuals::utility_icon_svg("packets");
        let ua_icon = crate::web_ui_visuals::utility_icon_svg("areas");
        format!(
            r#"<div class="utility-strip">
        <div class="utility-card">
          <div class="utility-head">
            <span class="stationery-icon" aria-hidden="true">{uc_icon}</span>
            <a class="utility-title" href="/checklist">{uc_title}</a>
          </div>
          <span class="utility-desc">{uc_desc}</span>
          <div class="utility-sublinks">
            <a href="/checklist?interests=moving,banking">{uc_link} &rarr;</a>
          </div>
        </div>
        <div class="utility-card">
          <div class="utility-head">
            <span class="stationery-icon" aria-hidden="true">{ut_icon}</span>
            <a class="utility-title" href="/tools">{ut_title}</a>
          </div>
          <span class="utility-desc">{ut_desc}</span>
          <div class="utility-sublinks">
            <a href="/tools/take-home">{ut_link1}</a>
            <a href="/tools/mail-decoder">{ut_link2}</a>
          </div>
        </div>
        <div class="utility-card">
          <div class="utility-head">
            <span class="stationery-icon" aria-hidden="true">{up_icon}</span>
            <a class="utility-title" href="/packets">{up_title}</a>
          </div>
          <span class="utility-desc">{up_desc}</span>
          <div class="utility-sublinks">
            <a href="/phrases">{up_link} &rarr;</a>
          </div>
        </div>
        <div class="utility-card">
          <div class="utility-head">
            <span class="stationery-icon" aria-hidden="true">{ua_icon}</span>
            <a class="utility-title" href="/areas">{ua_title}</a>
          </div>
          <span class="utility-desc">{ua_desc}</span>
          <div class="utility-sublinks">
            <a href="/areas/compare">{ua_link1}</a>
            <a href="/calendar">{ua_link2}</a>
          </div>
        </div>
      </div>"#,
            uc_icon = uc_icon,
            ut_icon = ut_icon,
            up_icon = up_icon,
            ua_icon = ua_icon,
            uc_title = esc(ui.home_util_checklist_title),
            uc_desc = esc(ui.home_util_checklist_desc),
            uc_link = esc(ui.home_util_checklist_link),
            ut_title = esc(ui.home_util_tools_title),
            ut_desc = esc(ui.home_util_tools_desc),
            ut_link1 = esc(ui.home_util_tools_link1),
            ut_link2 = esc(ui.home_util_tools_link2),
            up_title = esc(ui.home_util_packets_title),
            up_desc = esc(ui.home_util_packets_desc),
            up_link = esc(ui.home_util_packets_link),
            ua_title = esc(ui.home_util_areas_title),
            ua_desc = esc(ui.home_util_areas_desc),
            ua_link1 = esc(ui.home_util_areas_link1),
            ua_link2 = esc(ui.home_util_areas_link2),
        )
    } else {
        String::new()
    };

    let hero_motif = render_seigaiha_motif("hero");
    let body = format!(
        r#"<section class="stack">
      <div class="hero">
        {hero_motif}
        <h1>{hero_title}</h1>
        <p class="hero-lead">{hero_lead}</p>

        <div class="search-shell">
          <form method="GET" action="/" class="search-input-wrap search-touch-only">
            <svg class="search-icon-lg" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
            <input name="q" class="search-input" type="search" value="{q_val}" placeholder="{search_ph}" autocomplete="off" aria-label="{search_aria}" />
            <button type="submit" class="btn btn-primary">{search_btn}</button>
          </form>
          <form method="GET" action="/" class="search-input-wrap search-desktop-only">
            <svg class="search-icon-lg" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
            <input name="q" class="search-input" type="search" list="jp-quick-suggest" value="{q_val}" placeholder="{search_ph}" autocomplete="off" aria-label="{search_aria}" />
            <button type="submit" class="btn btn-primary">{search_btn}</button>
          </form>
          {search_results_html}
        </div>

        {chips_section_html}
      </div>

      {journeys_section_html}
      {utility_strip_html}

      <a class="cta-card" href="/scam-check">
        <span class="cta-card-icon" aria-hidden="true">{CTA_ICON_SHIELD}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{scam_title}</span>
          <span class="cta-card-body">{scam_body}</span>
        </span>
      </a>

      <div>
        <div class="section-header">
          <h2>{browse_heading}</h2>
          <div class="cluster">
            <span class="meta">{browse_meta}</span>
            <a href="/guides">{view_all_guides_label} &rarr;</a>
          </div>
        </div>
        <div class="domain-grid">{domain_cards}</div>
      </div>
    </section>"#,
        hero_title = esc(ui.home_hero_title),
        hero_lead = esc(ui.home_hero_lead),
        q_val = esc(trimmed),
        search_ph = esc(ui.home_search_placeholder),
        search_aria = esc(ui.header_search_aria),
        search_btn = esc(ui.home_search_btn),
        browse_heading = esc(ui.home_browse_by_topic),
        scam_title = esc(ui.home_scam_title),
        scam_body = esc(ui.home_scam_body),
        browse_meta = esc(&browse_meta),
        view_all_guides_label = esc(&view_all_guides_label),
        search_results_html = search_results_html,
        chips_section_html = chips_section_html,
        journeys_section_html = journeys_section_html,
        utility_strip_html = utility_strip_html,
        domain_cards = domain_cards,
    );

    Ok(layout(
        ui.home_page_title,
        "home",
        trimmed,
        "",
        viewer,
        &body,
    ))
}

fn render_topic_filter_bar(all_guides: &[Guide], active_cat: Option<&str>) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for g in all_guides {
        *counts.entry(g.category.as_str()).or_insert(0) += 1;
    }

    let all_active = if active_cat.is_none() {
        r#" active" aria-current="page"#
    } else {
        ""
    };
    let mut chips = format!(
        r#"<a class="filter-chip{all_active}" href="/guides">{} ({})</a>"#,
        esc(ui.filter_all),
        all_guides.len()
    );

    let mut ordered_cats: Vec<&str> = DOMAIN_ORDER.to_vec();
    for cat in counts.keys() {
        if !ordered_cats.contains(cat) {
            ordered_cats.push(cat);
        }
    }

    for cat in ordered_cats {
        if let Some(&n) = counts.get(cat) {
            let (label, _) = localized_domain_meta(cat, lang);
            let cls = if active_cat == Some(cat) {
                r#" active" aria-current="page"#
            } else {
                ""
            };
            chips.push_str(&format!(
                r#"<a class="filter-chip{cls}" href="/topics/{}">{} ({n})</a>"#,
                url_enc(cat),
                esc(label)
            ));
        }
    }

    format!(
        r#"<nav class="filter-bar" aria-label="{}">{chips}</nav>"#,
        esc(ui.aria_filter_topic)
    )
}

fn render_guide_card(g: &Guide) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let (title, summary) = localized_guide_copy(g, lang);
    let src_label = if lang != ReaderLang::En {
        format!("{} {}", g.citations.len(), ui.guide_sources_unit)
    } else if g.citations.len() == 1 {
        "1 official source".to_string()
    } else {
        format!("{} official sources", g.citations.len())
    };
    let term_label = if lang != ReaderLang::En {
        format!("{} {}", g.japanese_terms.len(), ui.guide_phrases_unit)
    } else if g.japanese_terms.len() == 1 {
        "1 counter phrase".to_string()
    } else {
        format!("{} counter phrases", g.japanese_terms.len())
    };
    let (domain_label, _) = localized_domain_meta(&g.category, lang);
    let (d_icon, _) = crate::web_ui_visuals::domain_icon_and_hanko(&g.category);
    format!(
        r#"<a class="guide-card" href="/guides/{}">
          <div class="guide-card-head">
            <span class="stationery-icon" aria-hidden="true">{}</span>
            <span class="guide-card-topic">{}</span>
          </div>
          <span class="guide-card-title">{}</span>
          <p class="guide-card-summary">{}</p>
          <span class="guide-card-meta">{} &middot; {}</span>
        </a>"#,
        url_enc(&g.slug),
        d_icon,
        esc(domain_label),
        esc(title),
        esc(summary),
        esc(&src_label),
        esc(&term_label),
    )
}

const FEATURED_GUIDE_SLUGS: &[&str] = &[
    "ward-office-juminhyo-inkan-moving-kanto",
    "visa-renewal-change-status-switching-jobs-kanto",
    "taxes-kakutei-shinkoku-banking-kanto",
    "furusato-nozei-medical-deductions-gift-tax-kanto",
    "rental-contracts-tenant-rights-disputes-kanto",
    "maina-card-mynaportal-health-insurance-kanto",
];

fn render_guide_ledger_row(g: &Guide) -> String {
    let lang = i18n::current_reader_lang();
    let (title, _) = localized_guide_copy(g, lang);
    let src_badge = match lang {
        ReaderLang::En if g.citations.len() == 1 => "1 source".to_string(),
        ReaderLang::En => format!("{} sources", g.citations.len()),
        ReaderLang::Ja => format!("出典{}件", g.citations.len()),
        ReaderLang::ZhHans => format!("{} 个来源", g.citations.len()),
    };
    format!(
        r#"<a class="guide-ledger-row" href="/guides/{}">
          <span class="guide-ledger-title">{}</span>
          <span class="guide-ledger-meta">{} <span class="guide-ledger-arrow" aria-hidden="true">&rarr;</span></span>
        </a>"#,
        url_enc(&g.slug),
        esc(title),
        esc(&src_badge),
    )
}

fn guides_index_url(q: &str, cards_view: bool) -> String {
    let trimmed = q.trim();
    match (trimmed.is_empty(), cards_view) {
        (true, false) => "/guides".to_string(),
        (true, true) => "/guides?view=cards".to_string(),
        (false, false) => format!("/guides?q={}", url_enc(trimmed)),
        (false, true) => format!("/guides?q={}&amp;view=cards", url_enc(trimmed)),
    }
}

pub fn render_guides_index_page(
    db: &Db,
    q: &str,
    view: &str,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all_guides = guides::cached_all_guides(db)?;
    let trimmed_q = q.trim();
    let cards_view = view.eq_ignore_ascii_case("cards");
    let filter_bar = render_topic_filter_bar(&all_guides, None);

    let compact_href = format!("{}#guides-list", guides_index_url(trimmed_q, false));
    let cards_href = format!("{}#guides-list", guides_index_url(trimmed_q, true));
    let compact_cls = if !cards_view {
        r#" active" aria-current="page"#
    } else {
        ""
    };
    let cards_cls = if cards_view {
        r#" active" aria-current="page"#
    } else {
        ""
    };
    let hidden_view = if cards_view {
        r#"<input type="hidden" name="view" value="cards" />"#
    } else {
        ""
    };
    let clear_btn = if !trimmed_q.is_empty() {
        format!(
            r#"<a class="btn btn-secondary btn-sm" href="{}">{}</a>"#,
            guides_index_url("", cards_view),
            esc(ui.guides_filter_clear),
        )
    } else {
        String::new()
    };

    let view_toggle_html = format!(
        r#"<div class="guides-view-toggle" role="group" aria-label="{density_aria}">
          <a class="guides-view-option{compact_cls}" href="{compact_href}">{compact_lbl}</a>
          <a class="guides-view-option{cards_cls}" href="{cards_href}">{cards_lbl}</a>
        </div>"#,
        density_aria = esc(ui.guides_view_density_aria),
        compact_cls = compact_cls,
        compact_href = compact_href,
        compact_lbl = esc(ui.guides_view_compact),
        cards_cls = cards_cls,
        cards_href = cards_href,
        cards_lbl = esc(ui.guides_view_cards),
    );

    let toolbar = format!(
        r#"<div class="guides-toolbar">
        <form method="GET" action="/guides" class="guides-search-form search-touch-only" role="search">
          {hidden_view}
          <svg class="search-icon-lg" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
          <input name="q" class="guides-search-input" type="search" value="{q_val}" placeholder="{ph}" autocomplete="off" aria-label="{aria}" />
          <button type="submit" class="btn btn-primary btn-sm">{search_btn}</button>
          {clear_btn}
        </form>
        <form method="GET" action="/guides" class="guides-search-form search-desktop-only" role="search">
          {hidden_view}
          <svg class="search-icon-lg" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
          <input name="q" class="guides-search-input" type="search" list="jp-quick-suggest" value="{q_val}" placeholder="{ph}" autocomplete="off" aria-label="{aria}" />
          <button type="submit" class="btn btn-primary btn-sm">{search_btn}</button>
          {clear_btn}
        </form>
      </div>"#,
        hidden_view = hidden_view,
        q_val = esc(trimmed_q),
        ph = esc(ui.guides_search_placeholder),
        aria = esc(ui.guides_search_placeholder),
        search_btn = esc(ui.search_btn),
        clear_btn = clear_btn,
    );

    let main_content = if !trimmed_q.is_empty() {
        let matched = guides::search_guides_matched(db, trimmed_q)?;
        let display_q: String = trimmed_q.chars().take(120).collect();
        let status_text = match lang {
            ReaderLang::En => format!(
                "{} {} matching \u{201C}{}\u{201D}",
                matched.len(),
                if matched.len() == 1 { "guide" } else { "guides" },
                display_q
            ),
            ReaderLang::Ja => format!("「{}」に一致するガイド {} 件", display_q, matched.len()),
            ReaderLang::ZhHans => format!("共找到 {} 篇与“{}”相关的指南", matched.len(), display_q),
        };
        let status_bar = format!(
            r#"<div class="guides-filter-status" id="guides-list">
          <span>{}</span>
          <div class="guides-filter-actions">
            {view_toggle_html}
            <a href="/?q={}">{} &rarr;</a>
          </div>
        </div>"#,
            esc(&status_text),
            url_enc(trimmed_q),
            esc(ui.guides_search_site_link),
        );
        if matched.is_empty() {
            format!(
                r#"{status_bar}
        <div class="search-empty">
          <p>{pre} &ldquo;{q}&rdquo; {suf}</p>
          <a class="btn btn-secondary btn-sm" href="/requests">{ask}</a>
        </div>"#,
                status_bar = status_bar,
                pre = esc(ui.search_empty_prefix),
                q = esc(trimmed_q),
                suf = esc(ui.search_empty_suffix),
                ask = esc(ui.search_ask_us_btn),
            )
        } else if cards_view {
            let mut cards = String::new();
            for g in &matched {
                cards.push_str(&render_guide_card(g));
            }
            format!(r#"{status_bar}<div class="guide-list-grid">{cards}</div>"#)
        } else {
            let mut rows = String::new();
            for g in &matched {
                rows.push_str(&render_guide_ledger_row(g));
            }
            format!(r#"{status_bar}<div class="guide-ledger">{rows}</div>"#)
        }
    } else {
        let by_slug: BTreeMap<&str, &Guide> = all_guides
            .iter()
            .map(|g| (g.slug.as_str(), g))
            .collect();
        let mut featured_links = String::new();
        for slug in FEATURED_GUIDE_SLUGS {
            if let Some(&g) = by_slug.get(slug) {
                let (title, _) = localized_guide_copy(g, lang);
                featured_links.push_str(&format!(
                    r#"<a class="guides-featured-link" href="/guides/{}"><span>{}</span><span class="guide-ledger-arrow" aria-hidden="true">&rarr;</span></a>"#,
                    url_enc(&g.slug),
                    esc(title),
                ));
            }
        }
        let featured_strip = if featured_links.is_empty() {
            String::new()
        } else {
            format!(
                r#"<section class="guides-featured" aria-label="{lbl}">
            <div class="guides-featured-label">{lbl}</div>
            <div class="guides-featured-grid">{featured_links}</div>
          </section>"#,
                lbl = esc(ui.guides_most_used),
            )
        };

        let mut grouped: BTreeMap<&str, Vec<&Guide>> = BTreeMap::new();
        for g in all_guides.iter() {
            grouped.entry(g.category.as_str()).or_default().push(g);
        }
        let mut ordered_cats: Vec<&str> = DOMAIN_ORDER.to_vec();
        for cat in grouped.keys() {
            if !ordered_cats.contains(cat) {
                ordered_cats.push(cat);
            }
        }

        let mut toc_links = String::new();
        let mut jump_links = String::new();
        let mut bands = String::new();
        for cat in ordered_cats {
            if let Some(items) = grouped.get(cat) {
                let (title, jp) = localized_domain_meta(cat, lang);
                let anchor_id = format!("topic-{}", cat);
                toc_links.push_str(&format!(
                    r##"<li><a class="guides-toc-link" href="#{}"><span>{}</span><span class="guides-toc-count">{}</span></a></li>"##,
                    esc(&anchor_id),
                    esc(title),
                    items.len(),
                ));
                jump_links.push_str(&format!(
                    r##"<a class="guides-jump-link" href="#{}">{} <span class="guides-toc-count">{}</span></a>"##,
                    esc(&anchor_id),
                    esc(title),
                    items.len(),
                ));
                let items_html = if cards_view {
                    let mut cards = String::new();
                    for g in items {
                        cards.push_str(&render_guide_card(g));
                    }
                    format!(r#"<div class="guide-list-grid">{cards}</div>"#)
                } else {
                    let mut rows = String::new();
                    for g in items {
                        rows.push_str(&render_guide_ledger_row(g));
                    }
                    format!(r#"<div class="guide-ledger">{rows}</div>"#)
                };
                let (d_icon, _) = crate::web_ui_visuals::domain_icon_and_hanko(cat);
                let domain_jp_html = if lang == ReaderLang::En {
                    format!(r#"<div class="domain-jp" lang="ja">{}</div>"#, esc(jp))
                } else {
                    String::new()
                };
                bands.push_str(&format!(
                    r#"<section class="topic-band" id="{anchor_id}">
                      <div class="topic-band-header">
                        <div class="topic-band-heading">
                          <span class="stationery-icon" aria-hidden="true">{d_icon}</span>
                          <div>
                            <h2>{title} <span class="topic-band-count">{count}</span></h2>
                            {domain_jp_html}
                          </div>
                        </div>
                        <a href="/topics/{cat_enc}">{view_topic} &rarr;</a>
                      </div>
                      {items_html}
                    </section>"#,
                    d_icon = d_icon,
                    anchor_id = esc(&anchor_id),
                    title = esc(title),
                    count = items.len(),
                    domain_jp_html = domain_jp_html,
                    cat_enc = url_enc(cat),
                    view_topic = esc(ui.guides_view_topic),
                ));
            }
        }

        format!(
            r##"<nav class="guides-jump-strip" aria-label="{jump_lbl}">{jump_links}</nav>
      <div class="guides-directory-layout">
        <aside class="guides-toc-rail" aria-label="{jump_lbl}">
          <div class="guides-toc-heading"><span>{jump_lbl}</span><span class="guides-toc-count">{total_guides}</span></div>
          <ul class="guides-toc-list">{toc_links}</ul>
          <a class="guides-toc-top" href="#guides-top">&uarr; {back_top}</a>
        </aside>
        <div class="guides-directory-main">{featured_strip}<div class="guides-list-bar" id="guides-list"><span class="guides-list-heading">{browse_heading}</span>{view_toggle_html}</div>{bands}</div>
      </div>"##,
            featured_strip = featured_strip,
            browse_heading = esc(ui.home_browse_by_topic),
            view_toggle_html = view_toggle_html,
            jump_lbl = esc(ui.guides_jump_topics),
            total_guides = all_guides.len(),
            jump_links = jump_links,
            toc_links = toc_links,
            back_top = esc(ui.guides_back_top),
            bands = bands,
        )
    };

    let body = format!(
        r#"<section class="stack" id="guides-top">
      <div class="page-header">
        <h1>{}</h1>
      </div>
      {toolbar}
      {filter_bar}
      {main_content}
    </section>"#,
        esc(ui.guides_all_title),
    );

    let guides_desc = format!("{}: {}", ui.guides_all_title, ui.home_browse_by_topic);
    Ok(layout_with_desc(
        ui.guides_all_title,
        "handbook",
        "",
        "",
        viewer,
        Some(&guides_desc),
        &body,
    ))
}

pub fn render_topic_hub_page(
    db: &Db,
    category: &str,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all_guides = guides::cached_all_guides(db)?;
    let matching: Vec<&Guide> = all_guides
        .iter()
        .filter(|g| g.category == category)
        .collect();
    if matching.is_empty() && !DOMAIN_ORDER.contains(&category) {
        return Err(ApiError::not_found("Topic not found"));
    }

    let (title, jp) = localized_domain_meta(category, lang);
    let desc = domain_description(category, lang).trim_end_matches(['.', '。']);
    let count_str = format_guide_count(matching.len(), lang);
    let filter_bar = render_topic_filter_bar(&all_guides, Some(category));

    let mut cards = String::new();
    for g in &matching {
        cards.push_str(&render_guide_card(g));
    }

    let scam_cta = if matches!(category, "housing" | "legal-exit" | "finance" | "work") {
        format!(
            r#"<a class="cta-card" href="/scam-check">
        <span class="cta-card-icon" aria-hidden="true">{CTA_ICON_SHIELD}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{}</span>
          <span class="cta-card-body">{}</span>
        </span>
      </a>"#,
            esc(ui.home_scam_title),
            esc(ui.home_scam_body),
        )
    } else {
        String::new()
    };

    let (topic_icon, topic_hanko) = crate::web_ui_visuals::domain_icon_and_hanko(category);
    let topic_jp_html = if lang == ReaderLang::En {
        format!(r#"<div class="domain-jp" lang="ja">{}</div>"#, esc(jp))
    } else {
        String::new()
    };
    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/guides">&larr; {back_guides}</a>
      <div class="page-header">
        <div class="topic-header-mark">
          <span class="stationery-icon" aria-hidden="true">{topic_icon}</span>
          <span class="stationery-hanko" lang="ja" aria-hidden="true">{topic_hanko}</span>
        </div>
        <h1>{title}</h1>
        {topic_jp_html}
        <p class="lead">{desc} <span class="muted">&middot; {count_str}</span></p>
      </div>
      {filter_bar}
      <div class="guide-list-grid">{cards}</div>
      {scam_cta}
    </section>"#,
        back_guides = esc(ui.back_all_guides),
        topic_icon = topic_icon,
        topic_hanko = esc(topic_hanko),
        title = esc(title),
        topic_jp_html = topic_jp_html,
        desc = esc(desc),
        count_str = esc(&count_str),
        filter_bar = filter_bar,
        cards = cards,
        scam_cta = scam_cta,
    );

    Ok(layout_with_desc(
        title,
        "handbook",
        "",
        "",
        viewer,
        Some(desc),
        &body,
    ))
}

pub fn render_journey_page(
    db: &Db,
    slug: &str,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let journey = find_journey(slug).ok_or_else(|| ApiError::not_found("Journey not found"))?;
    let all_guides = guides::cached_all_guides(db)?;

    let mut steps_html = String::new();
    for step in journey.steps {
        if let Some(g) = all_guides.iter().find(|item| item.slug == step.slug) {
            let (g_title, _) = localized_guide_copy(g, lang);
            steps_html.push_str(&format!(
                r#"<li>
                  <a class="journey-step-card" href="/guides/{}">
                    <span class="journey-step-title">{}</span>
                    <span class="journey-step-why">{}</span>
                  </a>
                </li>"#,
                url_enc(&g.slug),
                esc(g_title),
                esc(step.why_for(lang)),
            ));
        }
    }

    let (checklist_qs, cal_filter, banner_title, banner_desc) = match (journey.slug, lang) {
        ("just-moved", ReaderLang::En) => (
            "interests=moving,banking,ward-office&yrs=0",
            "immigration",
            "Turn this move into a personal checklist",
            "Filter to your ward, track 14-day moving deadlines, and export civic reminders to your calendar.",
        ),
        ("just-moved", ReaderLang::Ja) => (
            "interests=moving,banking,ward-office&yrs=0",
            "immigration",
            "この引越しからマイチェックリストを作成",
            "お住まいの市区町村で絞り込み、14日以内の転入締切や手続きをカレンダーへ登録できます。",
        ),
        ("just-moved", ReaderLang::ZhHans) => (
            "interests=moving,banking,ward-office&yrs=0",
            "immigration",
            "把本次搬家生成专属待办清单",
            "按所在市区筛选步骤、追踪 14 天迁入截止期，并将法定提醒导出至日历。",
        ),
        ("having-a-baby", ReaderLang::En) => (
            "expecting_child=true&interests=childcare,daycare",
            "family",
            "Plan birth registration, 30-day visa & daycare windows",
            "Build a household checklist for newborn paperwork and export April Hoikuen & 30-day visa dates.",
        ),
        ("having-a-baby", ReaderLang::Ja) => (
            "expecting_child=true&interests=childcare,daycare",
            "family",
            "出生届・30日ビザ・保育園申込スケジュールを整理",
            "新生児手続きの世帯別リストを作成し、4月入園募集や30日ビザ締切をカレンダー出力できます。",
        ),
        ("having-a-baby", ReaderLang::ZhHans) => (
            "expecting_child=true&interests=childcare,daycare",
            "family",
            "规划出生登记、30 天签证与保育园申请窗口",
            "生成新生儿手续家庭清单，并导出 4 月入园申请与 30 天签证截止日期。",
        ),
        ("buying-or-building", ReaderLang::En) => (
            "homeowner=true&planning_solar_or_renovation=true&interests=solar,housing",
            "housing",
            "Check homeowner sequencing traps & eco deadlines",
            "Generate a homeowner checklist (with pre-contract subsidy warnings) and export key housing dates.",
        ),
        ("buying-or-building", ReaderLang::Ja) => (
            "homeowner=true&planning_solar_or_renovation=true&interests=solar,housing",
            "housing",
            "マイホーム手続きの順番と補助金締切を確認",
            "交付決定前着工NGの注意点を含む持ち家チェックリストと不動産税・補助金の締切を出力します。",
        ),
        ("buying-or-building", ReaderLang::ZhHans) => (
            "homeowner=true&planning_solar_or_renovation=true&interests=solar,housing",
            "housing",
            "核查购房建房先后顺序陷阱与补贴截止期",
            "生成屋主专属清单（含签约前补贴红线提醒）并导出关键房产税费日期。",
        ),
        ("tax-and-money", ReaderLang::En) => (
            "interests=taxes,furusato,nisa",
            "taxes",
            "Prepare for tax season, Furusato Nozei & the 5-year rule",
            "Build a tailored tax checklist and import Kakutei Shinkoku, Jan 10 One-Stop & Jun 30 dates.",
        ),
        ("tax-and-money", ReaderLang::Ja) => (
            "interests=taxes,furusato,nisa",
            "taxes",
            "確定申告・ふるさと納税・5年ルールに備える",
            "税務チェックリストを作成し、確定申告・1月10日ワンストップ特例・6月30日締切を登録できます。",
        ),
        ("tax-and-money", ReaderLang::ZhHans) => (
            "interests=taxes,furusato,nisa",
            "taxes",
            "备战报税季、故乡纳税与 5 年税务居民界线",
            "生成个人税务清单并一键导入确定申告、1 月 10 日一站式特例与 6 月 30 日关键节点。",
        ),
        (_, ReaderLang::En) => (
            "planning_to_leave_japan=true&interests=visa,leaving",
            "immigration",
            "Track job-change & move-out statutory deadlines",
            "Build a transition checklist for 14-day Immigration notices, deposit recovery & exit paperwork.",
        ),
        (_, ReaderLang::Ja) => (
            "planning_to_leave_japan=true&interests=visa,leaving",
            "immigration",
            "転職・退職・帰国の法定締切を管理",
            "14日以内の入管届出、敷金返還対策、本帰国手続きをまとめた移行チェックリストを作成します。",
        ),
        (_, ReaderLang::ZhHans) => (
            "planning_to_leave_japan=true&interests=visa,leaving",
            "immigration",
            "追踪换工作与离境回国法定截止日期",
            "生成过渡期清单，覆盖 14 天入管申报、退房押金维权与离境全套手续。",
        ),
    };

    let j_title = journey.title_for(lang);
    let body = format!(
        r#"<div class="flow">
      <a class="back-link" href="/">&larr; {back_home}</a>
      <div class="page-header">
        <p class="eyebrow">{eyebrow}</p>
        <h1>{title}</h1>
        <p class="lead">{desc}</p>
      </div>
      <div class="journey-banner">
        <div class="journey-banner-text">
          <strong>{banner_title}</strong>
          <p>{banner_desc}</p>
        </div>
        <div class="cluster">
          <a class="btn btn-primary btn-sm" href="/checklist?{checklist_qs}">{checklist_btn} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="/calendar?filter={cal_filter}">{deadlines_btn} &rarr;</a>
        </div>
      </div>
      <ol class="journey-steps">
        {steps_html}
      </ol>
    </div>"#,
        back_home = esc(ui.journey_back_home),
        eyebrow = esc(ui.journey_eyebrow),
        title = esc(j_title),
        desc = esc(journey.desc_for(lang)),
        banner_title = esc(banner_title),
        banner_desc = esc(banner_desc),
        checklist_qs = checklist_qs,
        cal_filter = cal_filter,
        checklist_btn = esc(ui.journey_build_checklist_btn),
        deadlines_btn = esc(ui.journey_deadlines_btn),
        steps_html = steps_html,
    );

    Ok(layout_with_desc(
        j_title,
        "handbook",
        "",
        "",
        viewer,
        Some(journey.desc_for(lang)),
        &body,
    ))
}

pub fn render_guide_page(
    db: &Db,
    slug: &str,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all_guides = guides::cached_all_guides(db)?;
    let g = guides::get_guide_by_slug(db, slug)?;

    let mut grouped: BTreeMap<&str, Vec<&Guide>> = BTreeMap::new();
    for item in all_guides.iter() {
        grouped.entry(item.category.as_str()).or_default().push(item);
    }
    let mut ordered_cats: Vec<&str> = DOMAIN_ORDER.to_vec();
    for cat in grouped.keys() {
        if !ordered_cats.contains(cat) {
            ordered_cats.push(cat);
        }
    }

    let (domain_label, _) = localized_domain_meta(&g.category, lang);
    let tr = i18n::localized_guide_content(&g.slug, lang);
    let (fallback_title, fallback_summary) = localized_guide_copy(&g, lang);
    let guide_title = tr
        .map(|t| t.title.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_title);
    let guide_summary = tr
        .map(|t| t.summary.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_summary);
    let cur_items = grouped.get(g.category.as_str()).cloned().unwrap_or_default();

    // Scalable sidebar: current topic expanded + other 7 topics as compact 1-line links
    let mut cur_links_html = String::new();
    for item in &cur_items {
        let is_cur = item.slug == g.slug;
        let active = if is_cur { " active" } else { "" };
        let cur_attr = if is_cur { r#" aria-current="page""# } else { "" };
        let (item_title, _) = localized_guide_copy(item, lang);
        cur_links_html.push_str(&format!(
            r#"<a class="sidebar-link{}"{} href="/guides/{}">{}</a>"#,
            active,
            cur_attr,
            url_enc(&item.slug),
            esc(item_title)
        ));
    }

    let mut other_topics_html = String::new();
    for cat in &ordered_cats {
        if *cat == g.category.as_str() {
            continue;
        }
        if let Some(items) = grouped.get(cat) {
            let (title, _) = localized_domain_meta(cat, lang);
            other_topics_html.push_str(&format!(
                r#"<a class="sidebar-topic-link" href="/topics/{}"><span>{}</span><span class="sidebar-topic-count">{}</span></a>"#,
                url_enc(cat),
                esc(title),
                items.len()
            ));
        }
    }

    let sidebar = format!(
        r#"<a class="back-link" href="/guides">&larr; {all_guides_lbl}</a>
        <div class="sidebar-group">
          <a class="sidebar-group-title" href="/topics/{cat_enc}">{domain_label}</a>
          {cur_links_html}
        </div>
        <div class="sidebar-topics">
          <p class="eyebrow">{other_topics_lbl}</p>
          {other_topics_html}
        </div>"#,
        all_guides_lbl = esc(ui.guides_all_title),
        cat_enc = url_enc(&g.category),
        domain_label = esc(domain_label),
        cur_links_html = cur_links_html,
        other_topics_lbl = esc(ui.guides_other_topics),
        other_topics_html = other_topics_html,
    );

    let mut examples = String::new();
    for (idx, ex) in g.sections.worked_examples.iter().enumerate() {
        let tr_ex = tr.and_then(|t| t.worked_examples.get(idx));
        let muni = tr_ex
            .map(|e| e.municipality.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&ex.municipality);
        let details = tr_ex
            .map(|e| e.details.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&ex.details);
        examples.push_str(&format!(
            r#"<div class="example-card"><div class="example-title">{}</div>{}</div>"#,
            esc(muni),
            render_example_body(details)
        ));
    }

    let active_traps: &[String] = tr
        .filter(|t| !t.common_traps.is_empty())
        .map(|t| t.common_traps.as_slice())
        .unwrap_or(g.sections.common_traps.as_slice());

    let mut traps = String::new();
    for t in active_traps {
        if let Some((head, rest)) = i18n::split_colon_title(t) {
            traps.push_str(&format!(
                r#"<div class="trap-card"><strong class="trap-title">{}</strong><span class="trap-body">{}</span></div>"#,
                esc(head),
                esc(rest)
            ));
        } else {
            traps.push_str(&format!(
                r#"<div class="trap-card"><span class="trap-body">{}</span></div>"#,
                esc(t)
            ));
        }
    }

    let mut terms = String::new();
    for (idx, term) in g.japanese_terms.iter().enumerate() {
        let meaning = tr
            .and_then(|t| t.term_meanings.get(idx))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| term.meaning(lang));
        let en_html = if meaning.trim().is_empty()
            || (lang == ReaderLang::Ja && meaning.trim() == term.kanji.trim())
        {
            String::new()
        } else {
            format!(r#"<div class="term-english">{}</div>"#, esc(meaning))
        };
        let phrase_meaning = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
            term.translations
                .get(lang.code())
                .map(|t| t.counter_phrase.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("")
        } else {
            term.counter_phrase_meaning(lang)
        };
        let phrase_en_html = if phrase_meaning.trim().is_empty() {
            String::new()
        } else {
            format!(
                r#"<p class="term-phrase-en">&ldquo;{}&rdquo;</p>"#,
                esc(phrase_meaning)
            )
        };
        let reading_meta = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
            format!(r#"<div class="term-reading"><span lang="ja">{}</span></div>"#, esc(&term.reading))
        } else {
            format!(
                r#"<div class="term-reading"><span lang="ja">{}</span> &middot; {}</div>"#,
                esc(&term.reading),
                esc(&term.romaji)
            )
        };
        terms.push_str(&format!(
            r#"<div class="term-card">
              <div class="term-head">
                <div>
                  <div class="term-kanji" lang="ja">{}</div>
                  {en_html}
                  {reading_meta}
                </div>
                <a class="btn btn-secondary btn-sm" href="/counter/{}/{}">{}</a>
              </div>
              <div class="term-phrase">
                <p class="term-phrase-jp" lang="ja">「{}」</p>
                {phrase_en_html}
              </div>
            </div>"#,
            esc(&term.kanji),
            url_enc(&g.slug),
            idx,
            esc(ui.guide_show_at_counter),
            esc(&term.counter_phrase)
        ));
    }

    let localized_citations: Vec<Citation> = g
        .citations
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let mut copy = c.clone();
            if let Some(title) = tr
                .and_then(|t| t.citation_titles.get(idx))
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                copy.title = title.to_string();
            }
            copy
        })
        .collect();

    let mut citations = String::new();
    for c in &localized_citations {
        citations.push_str(&format!(
            r#"<div class="source-item">
              <a class="source-link" href="{}" target="_blank" rel="noopener">{}</a>
              <div class="source-meta">{} &middot; {}</div>
            </div>"#,
            esc(&c.url),
            esc(&c.title),
            esc(human_authority(&c.authority_type)),
            esc(human_language(&c.language))
        ));
    }

    // At-a-Glance strip derived automatically from existing Guide fields
    let glance_trap = active_traps
        .first()
        .map(|t| {
            let head = i18n::split_colon_title(t)
                .map(|(h, _)| h)
                .unwrap_or(t.trim());
            truncate_text(head, 72)
        })
        .unwrap_or_else(|| match lang {
            ReaderLang::Ja => "契約・申請の前に主要ルールを確認してください。".to_string(),
            ReaderLang::ZhHans => "签约或申报前请核对关键规则。".to_string(),
            ReaderLang::En => "Review key rules before signing or filing.".to_string(),
        });
    let trap_count = active_traps.len();

    let slug_enc = url_enc(&g.slug);
    let glance_term_html = if let Some(first_term) = g.japanese_terms.first() {
        let meaning = tr
            .and_then(|t| t.term_meanings.first())
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| first_term.meaning(lang));
        let en_suffix = if meaning.trim().is_empty()
            || (lang == ReaderLang::Ja && meaning.trim() == first_term.kanji.trim())
        {
            String::new()
        } else if lang == ReaderLang::Ja {
            format!("（{}）", esc(truncate_text(meaning, 28).as_str()))
        } else {
            format!(" ({})", esc(meaning))
        };
        format!(
            r#"<div class="glance-item">
              <span class="glance-label">{say_lbl}</span>
              <span class="glance-value"><span lang="ja">{kanji}</span>{en_suffix}</span>
              <a class="glance-link" href="/counter/{slug_enc}/0">{show_lbl} &rarr;</a>
            </div>"#,
            say_lbl = esc(ui.guide_glance_say),
            kanji = esc(&first_term.kanji),
            show_lbl = esc(ui.guide_show_at_counter),
        )
    } else {
        String::new()
    };

    let at_a_glance_html = format!(
        r##"<div class="at-a-glance">
          <p class="glance-title">{glance_title}</p>
          <div class="glance-grid">
            <div class="glance-item">
              <span class="glance-label">{watch_out_lbl}</span>
              <span class="glance-value">{glance_trap}</span>
              <a class="glance-link" href="#watch-out-for">{traps_pre} {trap_count} {traps_suf} &rarr;</a>
            </div>
            {glance_term_html}
            <div class="glance-item">
              <span class="glance-label">{chk_lbl}</span>
              <span class="glance-value">{cit_n} {src_unit} &middot; {ex_n} {ex_unit}</span>
              <a class="glance-link" href="#step-by-step">{jump_steps} &rarr;</a>
            </div>
          </div>
        </div>"##,
        glance_title = esc(ui.guide_at_a_glance),
        watch_out_lbl = esc(ui.guide_watch_out),
        glance_trap = esc(&glance_trap),
        traps_pre = esc(ui.guide_glance_traps_prefix),
        trap_count = trap_count,
        traps_suf = esc(ui.guide_glance_traps_suffix),
        glance_term_html = glance_term_html,
        chk_lbl = esc(ui.guide_glance_checklist),
        cit_n = g.citations.len(),
        src_unit = esc(ui.guide_sources_unit),
        ex_n = g.sections.worked_examples.len(),
        ex_unit = esc(ui.guide_examples_unit),
        jump_steps = esc(ui.guide_glance_jump_steps),
    );

    let bilingual_notice_html =
        if lang != ReaderLang::En && tr.is_none() && !ui.guide_bilingual_notice.is_empty() {
            format!(
                r#"<div class="notice"><div>{}</div></div>"#,
                esc(ui.guide_bilingual_notice)
            )
        } else {
            String::new()
        };

    // Related guides ("What to read next")
    let neighbors = journey_neighbors_for(&g.slug);
    let related = search::find_related_guides(&all_guides, &g, &neighbors, 4);
    let mut related_cards = String::new();
    for rg in &related {
        let (r_domain, _) = localized_domain_meta(&rg.category, lang);
        let (r_title, r_summary) = localized_guide_copy(rg, lang);
        related_cards.push_str(&format!(
            r#"<a class="related-card" href="/guides/{}">
              <span class="related-card-topic">{GUIDE_BOOK_ICON_SM}{}</span>
              <strong class="related-card-title">{}</strong>
              <span class="related-card-summary">{}</span>
            </a>"#,
            url_enc(&rg.slug),
            esc(r_domain),
            esc(r_title),
            esc(r_summary),
        ));
    }

    let packet_rail_html = {
        let mut rail_cards = String::new();
        let matching_pkts = packets::find_packets_for_guide(&g.slug);
        if let Some(pkt) = matching_pkts.first() {
            let pkt_title = i18n::localized_packet_title(&pkt.slug, lang).unwrap_or(&pkt.title);
            rail_cards.push_str(&format!(
                r#"<div class="rail-card">
            <h3 class="rail-title">{ch_title}</h3>
            <p>{ch_body}</p>
            <a class="btn btn-primary btn-sm btn-block" href="/packets/{slug}">{ch_btn}</a>
          </div>"#,
                ch_title = esc(ui.guide_rail_city_hall_title),
                ch_body = match lang {
                    ReaderLang::ZhHans => {
                        format!("带上可打印的材料清单与窗口日语：{}。", esc(pkt_title))
                    }
                    ReaderLang::Ja => {
                        format!("持ち物チェックリストと窓口用日本語フレーズ：{}。", esc(pkt_title))
                    }
                    ReaderLang::En => {
                        format!(
                            "Bring our printable checklist &amp; Japanese phrases for {}.",
                            esc(pkt_title)
                        )
                    }
                },
                slug = url_enc(&pkt.slug),
                ch_btn = esc(ui.guide_rail_city_hall_btn),
            ));
        }
        let tool_link: Option<(&str, &str, &str, &str)> = match g.slug.as_str() {
            "loans-in-japan-house-car-solar-foreigners-kanto"
            | "mortgages-home-loans-buying-property-kanto"
            | "building-a-house-exterior-gaiko-kanto"
            | "co-buying-pair-loans-joint-ownership-kanto"
            | "solar-panels-subsidies-kanto"
            | "home-renovations-eco-subsidies-kanto"
            | "buying-used-car-shaken-taxes-parking-kanto"
            | "freelancing-sole-proprietor-kk-gk-kanto"
            | "business-manager-startup-visa-tokyo-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "ローン条件を比較しますか？",
                    "在留資格・日本語力に合う日本の金融機関と総返済額を比較できます。",
                    "/tools/loan-finder",
                    "ローン比較を開く",
                ),
                ReaderLang::ZhHans => (
                    "正在比较贷款方案？",
                    "查看匹配您签证与日语水平的日本银行，并测算总利息。",
                    "/tools/loan-finder",
                    "打开贷款对比",
                ),
                ReaderLang::En => (
                    "Comparing loan options?",
                    "Check which Japanese banks match your visa &amp; Japanese level, and compare total interest.",
                    "/tools/loan-finder",
                    "Open loan finder",
                ),
            }),
            "visas-permanent-residency-hsp-kanto"
            | "naturalization-kika-vs-permanent-residency-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "永住ポイントを計算する",
                    "高度専門職ポイント（70点・80点）と永住申請までの年数を試算します。",
                    "/tools/pr-points",
                    "計算ツールを開く",
                ),
                ReaderLang::ZhHans => (
                    "测算您的永住积分",
                    "计算高度人才（HSP）积分（70/80 分）与永住申请时间线。",
                    "/tools/pr-points",
                    "打开积分计算器",
                ),
                ReaderLang::En => (
                    "Check your PR score",
                    "Calculate your Highly Skilled Professional points (70 or 80 pts) and PR timeline.",
                    "/tools/pr-points",
                    "Open calculator",
                ),
            }),
            "taxes-kakutei-shinkoku-banking-kanto"
            | "furusato-nozei-medical-deductions-gift-tax-kanto"
            | "nisa-ideco-pensions-retirement-kanto"
            | "life-earthquake-insurance-tax-deductions-kanto"
            | "side-income-crypto-rental-income-taxes-kanto"
            | "remote-work-foreign-employer-eor-taxes-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "手取り給与＆ふるさと納税を試算",
                    "2026年の手取り額・2年目の住民税・ふるさと納税の安全上限額を計算します。",
                    "/tools/take-home",
                    "計算ツールを開く",
                ),
                ReaderLang::ZhHans => (
                    "估算税后薪资与故乡纳税",
                    "计算 2026 税后年薪、第二年住民税及故乡纳税安全上限。",
                    "/tools/take-home",
                    "打开计算器",
                ),
                ReaderLang::En => (
                    "Estimate take-home &amp; Furusato",
                    "Calculate 2026 net salary, Year-2 Resident Tax, and your safe Furusato Nozei limit.",
                    "/tools/take-home",
                    "Open calculator",
                ),
            }),
            "cross-border-taxes-rsus-foreign-tax-credits-kanto"
            | "inheritance-gift-tax-rules-foreign-residents-kanto"
            | "pension-lump-sum-withdrawal-vs-totalization-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "5年税務居住者区分を確認",
                    "国外所得課税、5,000万円超の国外財産調書、出国税の適用時期を確認します。",
                    "/tools/tax-residency",
                    "チェッカーを開く",
                ),
                ReaderLang::ZhHans => (
                    "核查 5 年税务居民身份",
                    "确认海外所得、5,000 万日元海外资产申报及离境税适用时间。",
                    "/tools/tax-residency",
                    "打开核查器",
                ),
                ReaderLang::En => (
                    "Check your 5-year tax status",
                    "See when overseas income, the ¥50M asset report, and Exit Tax apply to you.",
                    "/tools/tax-residency",
                    "Open checker",
                ),
            }),
            "real-estate-broker-fees-key-money-negotiation-kanto"
            | "short-term-furnished-housing-sharehouses-ur-kanto"
            | "moving-companies-estimates-change-of-address-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "賃貸初期費用＆仲介手数料を試算",
                    "礼金・宅建業法46条の仲介手数料0.5ヶ月原則・UR賃貸の節約額を確認します。",
                    "/tools/movein-cost",
                    "試算ツールを開く",
                ),
                ReaderLang::ZhHans => (
                    "估算租房初期费用与中介费",
                    "核对礼金、第 46 条 0.5 个月中介费上限、UR 省钱额与租金负担比。",
                    "/tools/movein-cost",
                    "打开估算器",
                ),
                ReaderLang::En => (
                    "Estimate move-in cash &amp; fees",
                    "Audit key money, Art. 46 0.5-month brokerage limits, UR savings, and rent affordability.",
                    "/tools/movein-cost",
                    "Open estimator",
                ),
            }),
            "rental-contracts-tenant-rights-disputes-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "退去費用・敷金精算を確認",
                    "国交省ガイドラインに基づくクロスの6年減価償却と日本語の請求文を作成します。",
                    "/tools/moveout-cost",
                    "計算ツールを開く",
                ),
                ReaderLang::ZhHans => (
                    "对退房账单有疑问？",
                    "按 6 年壁纸折旧测算合理分摊，并生成日语沟通模板。",
                    "/tools/moveout-cost",
                    "打开计算器",
                ),
                ReaderLang::En => (
                    "Disputing a move-out bill?",
                    "Estimate 6-year wallpaper depreciation and get a ready-to-send Japanese request.",
                    "/tools/moveout-cost",
                    "Open calculator",
                ),
            }),
            "medications-prescriptions-adhd-controlled-drugs-kanto"
            | "dentists-prescriptions-checkups-importing-medicine-kanto"
            | "chronic-illness-intractable-disease-subsidies-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "海外からの薬の持ち込みを確認",
                    "47品目の処方薬・市販薬について厚労省の携帯輸入規制・輸入確認証の要否を確認。",
                    "/tools/medicine-checker",
                    "持ち込み薬チェックを開く",
                ),
                ReaderLang::ZhHans => (
                    "携带海外药品入境日本？",
                    "对照厚生劳动省麻药取缔部与输入确认书规则查询 47 种常见药品。",
                    "/tools/medicine-checker",
                    "打开药品查询",
                ),
                ReaderLang::En => (
                    "Bringing medicine into Japan?",
                    "Check 47 overseas prescriptions & OTC meds against MHLW NCD caps, bans, and Yunyu Kakunin-sho rules.",
                    "/tools/medicine-checker",
                    "Open medicine checker",
                ),
            }),
            "disability-certificate-mental-health-benefits-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "役所の申請書を記入しますか？",
                    "西暦・和暦変換と、自立支援医療（1割負担）・障害者手帳申請書の記入ガイド。",
                    "/tools/form-helper?form=mental-health-support",
                    "書類ガイドを開く",
                ),
                ReaderLang::ZhHans => (
                    "需要填写日语申请表？",
                    "西历/和历转换与自立支援医疗及障碍者手账表格逐项填写说明。",
                    "/tools/form-helper?form=mental-health-support",
                    "打开表格助手",
                ),
                ReaderLang::En => (
                    "Filling out Japanese forms?",
                    "Convert Western/Wareki dates and see field-by-field kanji help for the 10% copay & disability form.",
                    "/tools/form-helper?form=mental-health-support",
                    "Open form helper",
                ),
            }),
            "mail-deliveries-customs-duties-importing-kanto"
            | "mobile-sim-home-internet-nhk-kanto"
            | "utilities-garbage-sodai-gomi-disaster-prep-kanto"
            | "health-insurance-high-cost-medical-kanto"
            | "nursing-care-insurance-age-40-disability-support-kanto"
            | "maina-card-mynaportal-health-insurance-kanto"
            | "ward-office-juminhyo-inkan-moving-kanto"
            | "visa-renewal-change-status-switching-jobs-kanto"
            | "japanese-license-renewal-gold-points-tickets-kanto" => Some(match lang {
                ReaderLang::Ja => (
                    "届いた郵便物・不在票を調べる",
                    "役所の納付書、督促状、不在連絡票、NHK通知などを個人情報入力なしで判別します。",
                    "/tools/mail-decoder",
                    "郵便物デコーダーを開く",
                ),
                ReaderLang::ZhHans => (
                    "收到看不懂的日语信件或通知？",
                    "无需输入个人信息，即可识别役所账单、催缴通知、快递单与 NHK 信件。",
                    "/tools/mail-decoder",
                    "打开信件解码",
                ),
                ReaderLang::En => (
                    "Got a Japanese letter or slip?",
                    "Decode ward bills, overdue notices, delivery slips, and NHK letters without sharing personal details.",
                    "/tools/mail-decoder",
                    "Open mail decoder",
                ),
            }),
            _ => None,
        };
        if let Some((t_head, t_desc, t_href, t_cta)) = tool_link {
            rail_cards.push_str(&format!(
                r#"<div class="rail-card">
            <h3 class="rail-title">{t_head}</h3>
            <p>{t_desc}</p>
            <a class="btn btn-secondary btn-sm btn-block" href="{t_href}">{t_cta}</a>
          </div>"#
            ));
        }
        rail_cards
    };

    let checked_date = human_date(&g.last_verified_at);
    let active_nat = tr
        .map(|t| t.national_framework.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&g.sections.national_framework);
    let active_local = tr
        .map(|t| t.local_lookup_playbook.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&g.sections.local_lookup_playbook);
    let active_body_md = tr
        .map(|t| t.body_markdown.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&g.sections.body_markdown);
    let playbook_html = render_simple_markdown(active_body_md);
    let cat_enc = url_enc(&g.category);

    let extra_dev_links = format!(
        r#"<li><a href="/api/v1/guides/{slug_enc}.md">This guide (.md)</a></li><li><a href="/api/v1/guides/{slug_enc}">This guide (JSON)</a></li>"#
    );

    let drawer_summary = match lang {
        ReaderLang::ZhHans => format!("{}（{} 篇指南）", esc(domain_label), cur_items.len()),
        ReaderLang::Ja => format!("{}（{} 件のガイド）", esc(domain_label), cur_items.len()),
        ReaderLang::En => format!("In {} ({} guides)", esc(domain_label), cur_items.len()),
    };
    let drawer_all_lbl = match lang {
        ReaderLang::ZhHans => format!("浏览全部 {} 篇指南", all_guides.len()),
        ReaderLang::Ja => format!("すべてのガイド {} 件を見る", all_guides.len()),
        ReaderLang::En => format!("Browse all {} guides", all_guides.len()),
    };
    let body = format!(
        r##"<section>
      <div class="reading-progress no-print" aria-hidden="true"></div>
      <details class="mobile-guide-menu">
        <summary>{drawer_summary}</summary>
        <div>
          {cur_links_html}
          <a class="back-link" href="/guides">{drawer_all_lbl} &rarr;</a>
        </div>
      </details>
      <div class="handbook-layout">
        <aside class="sidebar-nav" aria-label="{aria_guides}">{sidebar}</aside>
        <article class="guide-article" itemscope itemtype="https://schema.org/Article">
          <nav class="breadcrumb" aria-label="{aria_breadcrumb}">
            <a href="/guides">{nav_guides_lbl}</a>
            <span aria-hidden="true">/</span>
            <a href="/topics/{cat_enc}">{domain_label}</a>
            <span class="muted">&middot; <span class="hanko-seal" aria-hidden="true">済</span>{checked_lbl} <time itemprop="dateModified" datetime="{checked_iso}">{checked_date}</time></span>
          </nav>
          <h1 itemprop="headline">{title}</h1>
          <p class="guide-lead" itemprop="description">{summary}</p>
          {bilingual_notice_html}
          {at_a_glance_html}
          <nav class="guide-quick-jump no-print" aria-label="{h_toc}">
            <a href="#how-it-works">{h_how}</a>
            <a href="#local-rules">{h_local}</a>
            <a href="#watch-out-for">{h_traps}</a>
            <a href="#words">{h_words}</a>
            <a href="#step-by-step">{h_steps}</a>
          </nav>

          <section class="guide-section" id="how-it-works">
            <h2>{h_how}</h2>
            {nat}
          </section>

          <section class="guide-section" id="local-rules">
            <h2>{h_local}</h2>
            {local}
          </section>

          <section class="guide-section" id="real-examples">
            <h2>{h_examples}</h2>
            {examples}
          </section>

          <section class="guide-section" id="watch-out-for">
            <h2>{h_traps}</h2>
            {traps}
          </section>

          <section class="guide-section" id="words">
            <div class="section-header">
              <h2>{h_words}</h2>
              <a class="meta-link" href="/phrases?category={cat_enc}">{search_phrases_lbl} &rarr;</a>
            </div>
            {terms}
          </section>

          <section class="guide-section" id="step-by-step">
            <h2>{h_steps}</h2>
            {playbook_html}
          </section>

          <section class="related-section" id="related-guides">
            <h2>{h_next}</h2>
            <div class="related-grid">{related_cards}</div>
          </section>
        </article>
        <aside class="right-rail" aria-label="{aria_rail}">
          <div class="rail-card">
            <h3 class="rail-title">{h_toc}</h3>
            <ul class="toc-list">
              <li><a href="#how-it-works">{h_how}</a></li>
              <li><a href="#local-rules">{h_local}</a></li>
              <li><a href="#real-examples">{h_examples}</a></li>
              <li><a href="#watch-out-for">{h_traps}</a></li>
              <li><a href="#words">{h_words}</a></li>
              <li><a href="#step-by-step">{h_steps}</a></li>
              <li><a href="#related-guides">{h_next}</a></li>
            </ul>
          </div>
          <div class="rail-card">
            <h3 class="rail-title"><span class="hanko-seal hanko-seal-indigo" aria-hidden="true">公</span>{h_sources}</h3>
            {citations}
          </div>
          {packet_rail_html}
          <div class="rail-card">
            <h3 class="rail-title">{rail_scam_title}</h3>
            <p>{rail_scam_body}</p>
            <a class="btn btn-secondary btn-sm btn-block" href="/scam-check">{rail_scam_btn}</a>
          </div>
        </aside>
      </div>
    </section>"##,
        drawer_summary = drawer_summary,
        drawer_all_lbl = drawer_all_lbl,
        domain_label = esc(domain_label),
        cur_links_html = cur_links_html,
        sidebar = sidebar,
        cat_enc = cat_enc,
        nav_guides_lbl = esc(ui.nav_guides),
        checked_lbl = esc(ui.checked_prefix),
        checked_iso = esc(&g.last_verified_at),
        checked_date = esc(&checked_date),
        aria_guides = esc(ui.aria_guides_in_topic),
        aria_breadcrumb = esc(ui.aria_breadcrumb),
        aria_rail = esc(ui.aria_on_this_page_sources),
        title = esc(guide_title),
        summary = esc(guide_summary),
        bilingual_notice_html = bilingual_notice_html,
        at_a_glance_html = at_a_glance_html,
        h_how = esc(ui.guide_how_it_works),
        h_local = esc(ui.guide_check_local_rules),
        h_examples = esc(ui.guide_real_examples),
        h_traps = esc(ui.guide_watch_out),
        h_words = esc(ui.guide_words_to_know),
        search_phrases_lbl = esc(ui.guide_search_all_phrases),
        h_steps = esc(ui.guide_step_by_step),
        h_next = esc(ui.guide_read_next),
        h_toc = esc(ui.guide_on_this_page),
        h_sources = esc(ui.guide_official_sources),
        rail_scam_title = esc(ui.guide_rail_scam_title),
        rail_scam_body = esc(ui.guide_rail_scam_body),
        rail_scam_btn = esc(ui.guide_rail_scam_btn),
        nat = render_national_framework(active_nat, &localized_citations),
        local = render_local_playbook(
            active_local,
            &localized_citations,
            &g.japanese_terms,
            lang,
            areas::current_reader_city(),
        ),
        examples = examples,
        traps = traps,
        terms = terms,
        playbook_html = playbook_html,
        related_cards = related_cards,
        packet_rail_html = packet_rail_html,
        citations = citations,
    );

    let seo_title = compact_seo_title(guide_title, lang);
    Ok(layout_with_desc(
        &seo_title,
        "handbook",
        "",
        &extra_dev_links,
        viewer,
        Some(guide_summary),
        &body,
    ))
}

pub fn render_error_page(status: u16, code: &str, message: &str) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let heading = if code == "MY_NUMBER_PROHIBITED" {
        ui.error_heading_422
    } else if status == 404 {
        ui.error_heading_404
    } else {
        ui.error_heading_generic
    };
    let actions_html = if status == 401 {
        format!(
            r#"<a class="btn btn-primary" href="/login">{sign_in}</a>
          <a class="btn btn-secondary" href="/">{home_lbl}</a>
          <a class="btn btn-ghost" href="/guides">{guides_lbl}</a>"#,
            sign_in = esc(ui.auth_sign_in_btn),
            home_lbl = esc(ui.error_back_home),
            guides_lbl = esc(ui.error_browse_guides),
        )
    } else {
        format!(
            r#"<a class="btn btn-primary" href="/">{home_lbl}</a>
          <a class="btn btn-secondary" href="/guides">{guides_lbl}</a>
          <a class="btn btn-ghost" href="/tools">{tools_lbl}</a>"#,
            home_lbl = esc(ui.error_back_home),
            guides_lbl = esc(ui.error_browse_guides),
            tools_lbl = esc(ui.error_open_tools),
        )
    };
    let body = format!(
        r#"<section class="flow stack">
      <div class="error-page-card panel stack" role="alert">
        <p class="eyebrow">HTTP {status}</p>
        <h1>{heading}</h1>
        <p class="lead">{message}</p>
        <div class="cluster">
          {actions_html}
        </div>
      </div>
    </section>"#,
        status = status,
        heading = esc(heading),
        message = esc(message),
        actions_html = actions_html,
    );
    with_request_path("/_error", || layout(heading, "", "", "", None, &body))
}

pub fn render_counter_page(
    db: &Db,
    slug: &str,
    idx: usize,
    from: Option<&str>,
) -> ApiResult<String> {
    let g = guides::get_guide_by_slug(db, slug)?;
    if g.japanese_terms.is_empty() {
        return Err(ApiError::not_found("Guide has no counter phrases"));
    }
    let total = g.japanese_terms.len();
    let cur = idx % total;
    let prev = (cur + total - 1) % total;
    let next = (cur + 1) % total;
    let term = &g.japanese_terms[cur];

    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let ui_lang_attr = if lang == ReaderLang::Ja {
        String::new()
    } else {
        format!(r#" lang="{}""#, esc(lang.code()))
    };
    let tr = i18n::localized_guide_content(&g.slug, lang);
    let (guide_title, _) = localized_guide_copy(&g, lang);
    let phrase_meaning = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
        term.translations
            .get(lang.code())
            .map(|t| t.counter_phrase.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("")
    } else {
        term.counter_phrase_meaning(lang)
    };
    let counter_phrase_en_html = if phrase_meaning.trim().is_empty() {
        String::new()
    } else {
        format!(
            r#"<p class="counter-ref-phrase-en"{ui_lang_attr}>&ldquo;{}&rdquo;</p>"#,
            esc(phrase_meaning)
        )
    };
    let term_meaning = tr
        .and_then(|t| t.term_meanings.get(cur))
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            term.translations
                .get(lang.code())
                .map(|t| t.meaning.as_str())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| {
            if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
                ""
            } else {
                term.meaning(lang)
            }
        });
    let counter_term_en_html = if term_meaning.trim().is_empty()
        || (lang == ReaderLang::Ja && term_meaning.trim() == term.kanji.trim())
    {
        String::new()
    } else {
        format!(
            r#" <span class="counter-ref-en"{ui_lang_attr}>: {}</span>"#,
            esc(term_meaning)
        )
    };
    let counter_romaji_html = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans)
        || term.romaji.trim().is_empty()
    {
        String::new()
    } else {
        format!(
            r#"<div class="counter-ref-romaji"{ui_lang_attr}>{}</div>"#,
            esc(&term.romaji)
        )
    };

    let slug_enc = url_enc(&g.slug);
    let from_phrases = from == Some("phrases");
    let from_qs = if from_phrases { "?from=phrases" } else { "" };
    let nav_links_html = if from_phrases {
        format!(
            r#"<div class="cluster"{ui_lang_attr}>
        <a class="back-link" href="/phrases">&larr; {back_phrases}</a>
        <a class="back-link" href="/guides/{slug_enc}">{guide_lbl} &rarr;</a>
      </div>"#,
            back_phrases = esc(ui.back_to_phrasebook),
            guide_lbl = esc(ui.nav_guides),
        )
    } else {
        format!(
            r#"<a class="back-link"{ui_lang_attr} href="/guides/{slug_enc}">&larr; {back_guide}</a>"#,
            back_guide = esc(ui.back_to_guide),
        )
    };
    let actions_html = if total > 1 {
        format!(
            r#"<div class="counter-modal-actions"{ui_lang_attr}>
      <a class="btn btn-secondary btn-lg" href="/counter/{slug_enc}/{prev}{from_qs}">&larr; {prev_lbl}</a>
      <a class="btn btn-primary btn-lg" href="/counter/{slug_enc}/{next}{from_qs}">{next_lbl} &rarr;</a>
    </div>"#,
            prev_lbl = esc(ui.counter_prev),
            next_lbl = esc(ui.counter_next),
        )
    } else {
        String::new()
    };

    let active_theme = current_reader_theme();
    Ok(format!(
        r##"<!DOCTYPE html>
<html lang="ja"{theme_attr}>
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover" />
{theme_meta}
  <meta name="robots" content="noindex, nofollow" />
  <title>{header_hint}: {guide_title}</title>
{css_links}
</head>
<body class="counter-page">
  <a class="skip-link"{ui_lang_attr} href="#main-content">{skip_lbl}</a>
  <main class="counter-modal" id="main-content" tabindex="-1">
    <div class="counter-modal-top">
      <span lang="ja"><span class="hanko-seal" aria-hidden="true">窓口</span>窓口でお見せください &middot; <span{ui_lang_attr}>{header_hint}</span></span>
      {nav_links_html}
    </div>
    <div class="counter-modal-card">
      <span class="counter-progress">{num} / {total}</span>
      <h1 class="counter-modal-jp" lang="ja">{phrase}</h1>
      <div class="counter-modal-ref">
        {counter_phrase_en_html}
        <div class="counter-ref-term"><span lang="ja">{kanji} ({reading})</span>{counter_term_en_html}</div>
        {counter_romaji_html}
      </div>
    </div>
    {actions_html}
  </main>
</body>
</html>"##,
        header_hint = esc(ui.counter_header_hint),
        skip_lbl = esc(ui.skip_to_content),
        guide_title = esc(guide_title),
        nav_links_html = nav_links_html,
        num = cur + 1,
        total = total,
        phrase = esc(&term.counter_phrase),
        counter_phrase_en_html = counter_phrase_en_html,
        kanji = esc(&term.kanji),
        reading = esc(&term.reading),
        counter_term_en_html = counter_term_en_html,
        counter_romaji_html = counter_romaji_html,
        actions_html = actions_html,
        css_links = css_links_html(),
        theme_attr = active_theme.html_attr(),
        theme_meta = active_theme.head_color_meta_html(),
    ))
}

struct SituationMeta {
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    category: &'static str,
    fixed_channel: Option<&'static str>,
}

const SITUATIONS: &[SituationMeta] = &[
    SituationMeta {
        id: "door-knock",
        title: "Someone knocked on my door about my roof or house",
        desc: "\"Free inspection\", urgent repairs, a salesperson at the door",
        category: "door_to_door_inspection",
        fixed_channel: Some("door_to_door"),
    },
    SituationMeta {
        id: "big-quote",
        title: "I got a big renovation or exterior quote",
        desc: "Fences, driveways, walls, carports, repairs",
        category: "exterior_gaiko",
        fixed_channel: None,
    },
    SituationMeta {
        id: "solar",
        title: "A solar or battery company wants me to sign",
        desc: "Panels, home batteries, solar loans, subsidies",
        category: "solar_battery",
        fixed_channel: None,
    },
    SituationMeta {
        id: "house-build",
        title: "My house builder wants a quick signature or more money",
        desc: "New-build contracts, staged payments",
        category: "house_building",
        fixed_channel: Some("builder_bundle"),
    },
    SituationMeta {
        id: "deposit",
        title: "My landlord is keeping my deposit",
        desc: "Big move-out bill, cleaning or wallpaper charges",
        category: "rental_moveout",
        fixed_channel: Some("direct"),
    },
    SituationMeta {
        id: "message",
        title: "I got a suspicious tax, delivery or bank message",
        desc: "SMS, email or call asking you to pay or log in",
        category: "tax_payment_phishing",
        fixed_channel: None,
    },
    SituationMeta {
        id: "resign",
        title: "My employer is pushing me to resign",
        desc: "Asked to sign a resignation letter, sudden deadlines",
        category: "employment_contract",
        fixed_channel: Some("direct"),
    },
    SituationMeta {
        id: "real-estate-fees",
        title: "A real estate agent is charging high fees or key money",
        desc: "Full-month brokerage fee without consent, add-on fees, holding deposits",
        category: "real_estate_fees",
        fixed_channel: Some("direct"),
    },
    SituationMeta {
        id: "moving-quotes",
        title: "A moving company is asking for a huge fee or cancel penalty",
        desc: "Early cancellation charges, upfront deposits, day-of-move surcharges",
        category: "moving_quotes",
        fixed_channel: Some("direct"),
    },
    SituationMeta {
        id: "telecom-nhk",
        title: "An internet, phone or NHK salesperson is pressuring me",
        desc: "Doorstep fiber resellers, paid options, NHK visits when you have no TV",
        category: "telecom_nhk",
        fixed_channel: None,
    },
    SituationMeta {
        id: "job-offer",
        title: "A job offer, probation or non-compete clause looks unfair",
        desc: "Rescinded offer, probation firing threat, quit penalty or broad non-compete",
        category: "job_offer_noncompete",
        fixed_channel: Some("direct"),
    },
];

fn find_situation(id: &str) -> Option<&'static SituationMeta> {
    SITUATIONS.iter().find(|s| s.id == id || s.category == id)
}

fn route_free_text_situation(notes: &str) -> (&'static SituationMeta, &'static str) {
    let low = notes.to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|t| low.contains(t));

    let portal = has(&[
        "matching",
        "portal",
        "comparison site",
        "referral",
        "一括見積",
        "紹介サイト",
        "ソーラーパートナーズ",
    ]);
    let door = has(&[
        "knocked",
        "door to door",
        "door-to-door",
        "free inspection",
        "came to my door",
        "at my door",
        "訪問販売",
        "無料点検",
        "点検商法",
    ]);

    if has(&[
        "roof",
        "tile",
        "gutter",
        "free inspection",
        "knocked",
        "無料点検",
        "訪問販売",
        "点検商法",
        "瓦",
        "屋根",
    ]) {
        return (find_situation("door-knock").unwrap(), "door_to_door");
    }
    if has(&[
        "solar",
        "panel",
        "battery",
        "batteries",
        "kwh",
        "太陽光",
        "蓄電池",
        "ソーラー",
    ]) {
        let ch = if door {
            "door_to_door"
        } else if portal {
            "referral_portal"
        } else {
            "direct"
        };
        return (find_situation("solar").unwrap(), ch);
    }
    if has(&[
        "landlord",
        "deposit",
        "wallpaper",
        "move-out",
        "move out",
        "apartment",
        "cleaning fee",
        "敷金",
        "退去",
        "原状回復",
        "クロス",
    ]) {
        return (find_situation("deposit").unwrap(), "direct");
    }
    if has(&[
        "sms",
        "text message",
        "phishing",
        "tax",
        "delivery",
        "sagawa",
        "yamato",
        "gift card",
        "paypal",
        "fx",
        "currency",
        "bank",
        "国税庁",
        "未納",
        "差し押さえ",
    ]) {
        return (find_situation("message").unwrap(), "email_sms");
    }
    if has(&[
        "employer",
        "boss",
        "resign",
        "fired",
        "layoff",
        "overtime",
        "severance",
        "pip",
        "退職",
        "解雇",
        "残業",
    ]) {
        return (find_situation("resign").unwrap(), "direct");
    }
    if has(&[
        "real estate",
        "brokerage",
        "key money",
        "reikin",
        "disinfection",
        "仲介手数料",
        "申込金",
        "礼金",
    ]) {
        return (find_situation("real-estate-fees").unwrap(), "direct");
    }
    if has(&[
        "mover",
        "movers",
        "moving company",
        "hikkoshi",
        "引越し",
        "引っ越し",
    ]) {
        return (find_situation("moving-quotes").unwrap(), "direct");
    }
    if has(&[
        "nhk",
        "hikari",
        "fiber",
        "broadband",
        "internet salesperson",
        "光回線",
        "受信料",
    ]) {
        let ch = if door { "door_to_door" } else { "phone" };
        return (find_situation("telecom-nhk").unwrap(), ch);
    }
    if has(&[
        "naitei",
        "job offer",
        "probation",
        "non-compete",
        "noncompete",
        "visa repayment",
        "内定",
        "試用期間",
        "競業避止",
    ]) {
        return (find_situation("job-offer").unwrap(), "direct");
    }
    if has(&[
        "house builder",
        "custom house",
        "new build",
        "chumon",
        "注文住宅",
        "ハウスメーカー",
        "施主支給",
    ]) {
        return (find_situation("house-build").unwrap(), "builder_bundle");
    }

    let ch = if door {
        "door_to_door"
    } else if portal {
        "referral_portal"
    } else {
        "direct"
    };
    (find_situation("big-quote").unwrap(), ch)
}

pub fn parse_scam_form_to_json(pairs: &[(String, String)]) -> Value {
    let mut obj = serde_json::Map::new();
    let mut signals: Vec<Value> = Vec::new();
    let mut extra_notes: Vec<String> = Vec::new();
    let mut user_notes = String::new();
    let mut using_subsidy = false;
    let mut license_verified = false;
    let mut move_soon_signal = false;

    for (k, v) in pairs {
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match k.as_str() {
            "category" | "sales_channel" | "situation" | "signed_status" => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
            "notes" => {
                user_notes = val.to_string();
            }
            "quoted_total_jpy"
            | "monthly_rent_jpy"
            | "brokerage_fee_jpy"
            | "cancel_days_before"
            | "upfront_deposit_pct"
            | "cancel_fee_pct"
            | "solar_kw"
            | "battery_kwh"
            | "loan_apr_pct"
            | "planning_move_or_sell_within_years" => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
            "message_channel" => {
                let ch = match val {
                    "sms" => {
                        extra_notes.push("sms".to_string());
                        "email_sms"
                    }
                    "email" => "email_sms",
                    "phone" => "phone",
                    "letter" => "direct",
                    _ => "email_sms",
                };
                obj.insert("sales_channel".to_string(), Value::String(ch.to_string()));
            }
            "message_action" => match val {
                "bank_login" => signals.push(Value::String("urgent_sms_non_gov_link".to_string())),
                "gift_cards" => {
                    signals.push(Value::String("urgent_sms_non_gov_link".to_string()));
                    extra_notes.push("gift card urgent".to_string());
                }
                "call_number" => extra_notes.push("suspicious phone number".to_string()),
                _ => {}
            },
            "fx_fee" => {
                if val == "yes" {
                    extra_notes.push("fx fee currency conversion".to_string());
                }
            }
            "deposit_charge" => match val {
                "cleaning" => extra_notes.push("cleaning deposit".to_string()),
                "undamaged" => extra_notes.push("wear and tear deposit".to_string()),
                _ => {}
            },
            "tenancy_length" => match val {
                "2_to_6" => extra_notes.push("lived there 2-6 years".to_string()),
                "over_6" => extra_notes.push("lived there 6+ years wear and tear".to_string()),
                _ => {}
            },
            "resign_letter" => {
                if val == "yes" {
                    extra_notes.push("退職届".to_string());
                }
            }
            "unpaid_overtime" => {
                if val == "yes" {
                    extra_notes.push("unpaid overtime".to_string());
                }
            }
            key if key == "signal" || key.starts_with("signal_") => {
                if matches!(val, "no" | "unsure") {
                    continue;
                }
                if val == "using_subsidy" {
                    using_subsidy = true;
                } else if val == "license_verified" {
                    license_verified = true;
                } else {
                    if val == "moving_or_selling_soon" {
                        move_soon_signal = true;
                    }
                    signals.push(Value::String(val.to_string()));
                }
            }
            other => {
                // Preserve any unexpected key so My Number guard inspects it too.
                obj.insert(other.to_string(), Value::String(val.to_string()));
            }
        }
    }

    if move_soon_signal && !obj.contains_key("planning_move_or_sell_within_years") {
        obj.insert("planning_move_or_sell_within_years".to_string(), json!(5.0));
    }

    let combined_notes = match (user_notes.is_empty(), extra_notes.is_empty()) {
        (true, true) => String::new(),
        (false, true) => user_notes,
        (true, false) => extra_notes.join(" "),
        (false, false) => format!("{user_notes}\n{}", extra_notes.join(" ")),
    };
    if !combined_notes.is_empty() {
        obj.insert("notes".to_string(), Value::String(combined_notes));
    }

    if using_subsidy {
        obj.insert("using_subsidy".to_string(), Value::Bool(true));
    }
    if license_verified {
        obj.insert(
            "has_construction_license_verified".to_string(),
            Value::Bool(true),
        );
    }
    obj.insert("signals".to_string(), Value::Array(signals));
    Value::Object(obj)
}

fn t_ui(lang: ReaderLang, key: &str, en: &str) -> String {
    esc(i18n::tool_text(lang, key, en))
}

fn t_ui_term(lang: ReaderLang, key: &str, en: &str, ja_term: &str) -> String {
    let escaped = esc(i18n::tool_text(lang, key, en));
    let term_html = if lang == ReaderLang::Ja {
        esc(ja_term)
    } else {
        format!(r#"<span lang="ja">{}</span>"#, esc(ja_term))
    };
    escaped.replace("{term}", &term_html)
}

fn render_scam_step1(notice_msg: Option<&str>, prev_notes: &str) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut cards = String::new();
    for s in SITUATIONS {
        let t_key = format!("scam.sit.{}.title", s.id);
        let d_key = format!("scam.sit.{}.desc", s.id);
        cards.push_str(&format!(
            r#"<li>
              <a class="situation-card" href="/scam-check?situation={}">
                <span class="situation-title">{}</span>
                <span class="situation-desc">{}</span>
              </a>
            </li>"#,
            url_enc(s.id),
            t_ui(lang, &t_key, s.title),
            t_ui(lang, &d_key, s.desc)
        ));
    }

    let notice_html = match notice_msg {
        Some(msg) => format!(
            r#"<div class="notice notice-amber" role="alert">{}</div>"#,
            esc(msg)
        ),
        None => String::new(),
    };

    let heading_html = if lang == ReaderLang::En {
        "What&rsquo;s happening?".to_string()
    } else {
        esc(ui.scam_step1_heading)
    };

    format!(
        r#"<div class="flow">
      <div class="page-header">
        <p class="flow-step">{step_lbl}</p>
        <h1>{heading_html}</h1>
        <p class="lead">{lead}</p>
      </div>
      {notice_html}
      <ul class="situation-grid">
        {cards}
      </ul>
      <form method="POST" action="/scam-check" class="situation-card-free" autocomplete="off" data-form-type="other">
        <input type="hidden" name="situation" value="describe" />
        <label for="free-notes">{free_lbl}</label>
        <textarea id="free-notes" name="notes" rows="4" maxlength="4000" placeholder="{notes_ph}">{prev_notes}</textarea>
        <p class="field-hint">{notes_hint}</p>
        <button type="submit" class="btn btn-secondary">{check_btn}</button>
      </form>
    </div>"#,
        step_lbl = esc(ui.nav_scam_check),
        heading_html = heading_html,
        lead = esc(ui.scam_step1_lead),
        free_lbl = esc(ui.scam_free_label),
        notes_ph = t_ui(
            lang,
            "scam.step1.notes_ph",
            "For example: a roofer knocked on my door and said my tiles are loose and I need to sign today…"
        ),
        notes_hint = t_ui(
            lang,
            "scam.step1.notes_hint",
            "Skip names, addresses, card numbers and your My Number."
        ),
        prev_notes = esc(prev_notes),
        check_btn = esc(ui.scam_check_btn),
    )
}

fn prefill_has_signal(prefill: Option<&Value>, val: &str) -> bool {
    let Some(v) = prefill else {
        return false;
    };
    for key in ["signal", "signals"] {
        match v.get(key) {
            Some(Value::String(s)) if s == val => return true,
            Some(Value::Array(arr)) if arr.iter().any(|x| x.as_str() == Some(val)) => return true,
            _ => {}
        }
    }
    false
}

fn prefill_has_multi(prefill: Option<&Value>, key: &str, val: &str) -> bool {
    match prefill.and_then(|v| v.get(key)) {
        Some(Value::String(s)) => s == val,
        Some(Value::Array(arr)) => arr.iter().any(|x| x.as_str() == Some(val)),
        _ => false,
    }
}

fn render_yes_no_fieldset_html(
    prefill: Option<&Value>,
    name: &str,
    yes_val: &str,
    legend_html: &str,
    hint: Option<&str>,
) -> String {
    let hint_html = match hint {
        Some(h) => format!(r#"<p class="question-hint">{}</p>"#, esc(h)),
        None => String::new(),
    };
    let cur = form_val(prefill, name, "");
    let is_yes = cur == yes_val
        || (yes_val == "using_subsidy" && form_bool(prefill, "using_subsidy", false))
        || (yes_val == "license_verified"
            && form_bool(prefill, "has_construction_license_verified", false))
        || prefill_has_signal(prefill, yes_val);
    let is_no = cur == "no";
    let is_unsure = cur == "unsure";
    let lang = i18n::current_reader_lang();
    format!(
        r#"<fieldset class="question">
          <legend class="question-legend">{legend_html}</legend>
          {hint_html}
          <div class="option-list">
            <label class="option-card"><input type="radio" name="{name}" value="{yes_val}"{chk_yes} /><span class="option-text">{yes_lbl}</span></label>
            <label class="option-card"><input type="radio" name="{name}" value="no"{chk_no} /><span class="option-text">{no_lbl}</span></label>
            <label class="option-card"><input type="radio" name="{name}" value="unsure"{chk_un} /><span class="option-text">{unsure_lbl}</span></label>
          </div>
        </fieldset>"#,
        legend_html = legend_html,
        hint_html = hint_html,
        name = esc(name),
        yes_val = esc(yes_val),
        chk_yes = checked_attr(is_yes),
        chk_no = checked_attr(is_no),
        chk_un = checked_attr(is_unsure),
        yes_lbl = t_ui(lang, "common.yes", "Yes"),
        no_lbl = t_ui(lang, "common.no", "No"),
        unsure_lbl = t_ui(lang, "common.not_sure", "Not sure"),
    )
}

fn render_yes_no_fieldset(
    prefill: Option<&Value>,
    name: &str,
    yes_val: &str,
    legend: &str,
    hint: Option<&str>,
) -> String {
    render_yes_no_fieldset_html(prefill, name, yes_val, &esc(legend), hint)
}

fn render_scam_step2(
    sit: &SituationMeta,
    prefill: Option<&Value>,
    error: Option<&str>,
) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let fixed_channel_input = match sit.fixed_channel {
        Some(ch) => format!(r#"<input type="hidden" name="sales_channel" value="{ch}" />"#),
        None => String::new(),
    };
    let err_html = match error.map(str::trim).filter(|s| !s.is_empty()) {
        Some(msg) => format!(
            r#"<div class="error-summary" role="alert"><h2>{}</h2><p>{}</p></div>"#,
            t_ui(lang, "common.check_entries", "Please check your entries"),
            esc(msg)
        ),
        None => String::new(),
    };
    let v_total = esc(&form_val(prefill, "quoted_total_jpy", ""));
    let v_dep = esc(&form_val(prefill, "upfront_deposit_pct", ""));
    let v_kw = esc(&form_val(prefill, "solar_kw", ""));
    let v_apr = esc(&form_val(prefill, "loan_apr_pct", ""));
    let v_rent = esc(&form_val(prefill, "monthly_rent_jpy", ""));
    let v_fee = esc(&form_val(prefill, "brokerage_fee_jpy", ""));
    let v_days = esc(&form_val(prefill, "cancel_days_before", ""));
    let v_pct = esc(&form_val(prefill, "cancel_fee_pct", ""));
    let v_signed = form_val(prefill, "signed_status", "not_yet");
    let v_channel = form_val(prefill, "sales_channel", "");
    let v_msg_ch = form_val(prefill, "message_channel", "sms");
    let v_tenancy = form_val(prefill, "tenancy_length", "");
    let v_lic = form_val(prefill, "signal_license", "");
    let lic_yes = v_lic == "license_verified"
        || form_bool(prefill, "has_construction_license_verified", false);
    let sig = |token: &str| checked_attr(prefill_has_signal(prefill, token));
    let tick_any = t_ui(lang, "scam.step2.tick_any", "Tick any that apply.");
    let eg = t_ui(lang, "common.eg_prefix", "e.g.");

    let questions_html = match sit.id {
        "door-knock" => format!(
            r#"<input type="hidden" name="signal" value="unsolicited_free_inspection" />
            {q1}
            {q2}
            <div class="field">
              <label for="dk-total">{lbl_total}</label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="dk-total" name="quoted_total_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_total}" placeholder="{eg} 1500000" />
              </div>
            </div>
            <fieldset class="question">
              <legend class="question-legend">{signed_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="signed_status" value="not_yet"{s_no} /><span class="option-text">{s_no_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signed_status" value="within_8_days"{s_w8} /><span class="option-text">{s_w8_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signed_status" value="over_8_days"{s_o8} /><span class="option-text">{s_o8_lbl}</span></label>
              </div>
            </fieldset>"#,
            lbl_total = t_ui(lang, "scam.opt.quoted_amount_opt", "How much did they ask for? (optional)"),
            signed_legend = t_ui(lang, "scam.dk.signed_legend", "Have you signed or paid anything?"),
            s_no_lbl = t_ui(lang, "scam.dk.s_not_yet", "Not yet"),
            s_w8_lbl = t_ui(lang, "scam.dk.s_within8", "Yes, within the last 8 days"),
            s_o8_lbl = t_ui(lang, "scam.dk.s_over8", "Yes, more than 8 days ago"),
            q1 = render_yes_no_fieldset(
                prefill,
                "signal_pressure",
                "same_day_sign_pressure",
                i18n::tool_text(lang, "scam.dk.q_today", "Did they push you to decide or sign today?"),
                None
            ),
            q2 = render_yes_no_fieldset(
                prefill,
                "signal_rush",
                "scaffolding_or_rush_install",
                i18n::tool_text(lang, "scam.dk.q_booked", "Did they say work or scaffolding is already booked?"),
                None
            ),
            s_no = checked_attr(v_signed != "within_8_days" && v_signed != "over_8_days"),
            s_w8 = checked_attr(v_signed == "within_8_days"),
            s_o8 = checked_attr(v_signed == "over_8_days"),
        ),
        "big-quote" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{found_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="sales_channel" value="referral_portal"{c_rp} /><span class="option-text">{ch_rp}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="door_to_door"{c_dd} /><span class="option-text">{ch_dd}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="builder_bundle"{c_bb} /><span class="option-text">{ch_bb}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="direct"{c_dir} /><span class="option-text">{ch_dir}</span></label>
              </div>
            </fieldset>
            <div class="field-row">
              <div class="field">
                <label for="bq-total">{lbl_total}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="bq-total" name="quoted_total_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_total}" placeholder="{eg} 6000000" />
                </div>
              </div>
              <div class="field">
                <label for="bq-deposit">{lbl_dep}</label>
                <div class="input-affix">
                  <input id="bq-deposit" name="upfront_deposit_pct" type="number" min="0" max="100" step="1" inputmode="numeric" value="{v_dep}" placeholder="{eg} 50" />
                  <span>%</span>
                </div>
              </div>
            </div>
            <fieldset class="question">
              <legend class="question-legend">{fam_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="all_lump_sum_isshiki"{s1} /><span class="option-text">{opt_isshiki}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="contract_split_under_5m"{s2} /><span class="option-text">{opt_split}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="unexplained_back_clauses"{s3} /><span class="option-text">{opt_back}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="builder_warranty_conflict"{s4} /><span class="option-text">{opt_found}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="same_day_sign_pressure"{s5} /><span class="option-text">{opt_today}</span></label>
              </div>
            </fieldset>
            <fieldset class="question">
              <legend class="question-legend">{lic_legend}</legend>
              <p class="question-hint">{lic_hint}</p>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="signal_license" value="license_verified"{l_y} /><span class="option-text">{yes_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signal_license" value="no"{l_n} /><span class="option-text">{no_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signal_license" value="unsure"{l_u} /><span class="option-text">{unsure_lbl}</span></label>
              </div>
            </fieldset>"#,
            found_legend = t_ui(lang, "scam.bq.found_legend", "How did you find this company?"),
            ch_rp = t_ui(lang, "scam.bq.ch_portal", "A comparison or matching website"),
            ch_dd = t_ui(lang, "scam.bq.ch_door", "They came to my door"),
            ch_bb = t_ui(lang, "scam.bq.ch_builder", "My builder or realtor introduced them"),
            ch_dir = t_ui(lang, "scam.bq.ch_direct", "I found them myself"),
            lbl_total = t_ui(lang, "scam.opt.total_price_opt", "Total price (optional)"),
            lbl_dep = t_ui(lang, "scam.opt.deposit_pct_opt", "Deposit before work starts (optional)"),
            fam_legend = t_ui(lang, "scam.bq.familiar_legend", "Does any of this sound familiar?"),
            opt_isshiki = t_ui_term(lang, "scam.opt.isshiki_tpl", "Most lines just say {term} (lump sum) with no sizes or quantities", "一式"),
            opt_split = t_ui(lang, "scam.bq.split_contract", "They offered to split it into smaller contracts"),
            opt_back = t_ui(lang, "scam.opt.back_clauses", "Small print on the back that nobody explained, or a big cancellation fee"),
            opt_found = t_ui(lang, "scam.bq.foundation", "The work touches my house’s foundation or pipes"),
            opt_today = t_ui(lang, "scam.opt.sign_today", "They want me to sign today"),
            lic_legend = t_ui(lang, "scam.bq.lic_legend", "Have you checked their construction license?"),
            lic_hint = t_ui(lang, "scam.bq.lic_hint", "Jobs of ¥5 million or more need a government license. We’ll show you how to check."),
            yes_lbl = t_ui(lang, "common.yes", "Yes"),
            no_lbl = t_ui(lang, "common.no", "No"),
            unsure_lbl = t_ui(lang, "scam.opt.didnt_know_check", "I didn’t know I could"),
            c_rp = checked_attr(v_channel == "referral_portal"),
            c_dd = checked_attr(v_channel == "door_to_door"),
            c_bb = checked_attr(v_channel == "builder_bundle"),
            c_dir = checked_attr(
                !matches!(
                    v_channel.as_str(),
                    "referral_portal" | "door_to_door" | "builder_bundle"
                )
            ),
            s1 = sig("all_lump_sum_isshiki"),
            s2 = sig("contract_split_under_5m"),
            s3 = sig("unexplained_back_clauses"),
            s4 = sig("builder_warranty_conflict"),
            s5 = sig("same_day_sign_pressure"),
            l_y = checked_attr(lic_yes),
            l_n = checked_attr(v_lic == "no"),
            l_u = checked_attr(v_lic == "unsure"),
        ),
        "solar" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{contact_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="sales_channel" value="door_to_door"{c_dd} /><span class="option-text">{ch_dd}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="phone"{c_ph} /><span class="option-text">{ch_ph}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="referral_portal"{c_rp} /><span class="option-text">{ch_rp}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="online_ad"{c_ad} /><span class="option-text">{ch_ad}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="builder_bundle"{c_bb} /><span class="option-text">{ch_bb}</span></label>
              </div>
            </fieldset>
            <div class="field-row">
              <div class="field">
                <label for="sol-total">{quoted_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="sol-total" name="quoted_total_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_total}" placeholder="{eg} 2800000" />
                </div>
              </div>
              <div class="field">
                <label for="sol-kw">{kw_lbl}</label>
                <div class="input-affix">
                  <input id="sol-kw" name="solar_kw" type="number" min="0" step="any" inputmode="decimal" value="{v_kw}" placeholder="{eg} 5.5" />
                  <span>kW</span>
                </div>
                <p class="field-hint">{kw_hint}</p>
              </div>
            </div>
            {q_sub}
            {q_move}
            <details class="disclosure"{apr_open}>
              <summary>{loan_summary}</summary>
              <div class="field">
                <label for="sol-apr">{loan_apr_lbl}</label>
                <div class="input-affix">
                  <input id="sol-apr" name="loan_apr_pct" type="number" min="0" max="30" step="any" inputmode="decimal" value="{v_apr}" placeholder="{eg} 4.9" />
                  <span>{apr_unit}</span>
                </div>
              </div>
            </details>"#,
            contact_legend = t_ui(lang, "scam.opt.contact_legend", "How did they contact you?"),
            ch_dd = t_ui(lang, "scam.opt.ch_door", "At my door"),
            ch_ph = t_ui(lang, "scam.opt.ch_phone", "By phone"),
            ch_rp = t_ui(lang, "scam.opt.ch_portal", "Through a comparison or quote website"),
            ch_ad = t_ui(lang, "scam.opt.ch_ad", "Online ad or social media"),
            ch_bb = t_ui(lang, "scam.opt.ch_builder", "Through my house builder"),
            quoted_lbl = t_ui(lang, "scam.sol.quoted_label", "Quoted price (optional)"),
            kw_lbl = t_ui(lang, "scam.sol.kw_label", "System size in kW (optional)"),
            kw_hint = t_ui(lang, "scam.sol.kw_hint", "It’s on the quote, e.g. 5.5 kW."),
            loan_summary = t_ui(lang, "scam.sol.loan_summary", "Paying with a loan?"),
            loan_apr_lbl = t_ui(lang, "scam.sol.loan_apr_label", "Loan interest rate (optional)"),
            apr_unit = t_ui(lang, "scam.unit.apr", "% APR"),
            c_dd = checked_attr(v_channel == "door_to_door"),
            c_ph = checked_attr(v_channel == "phone"),
            c_rp = checked_attr(v_channel == "referral_portal"),
            c_ad = checked_attr(v_channel == "online_ad"),
            c_bb = checked_attr(v_channel == "builder_bundle"),
            apr_open = if v_apr.is_empty() { "" } else { " open" },
            q_sub = render_yes_no_fieldset(
                prefill,
                "signal_subsidy",
                "using_subsidy",
                i18n::tool_text(lang, "scam.sol.q_subsidy", "Is a government or city subsidy part of the deal?"),
                None
            ),
            q_move = render_yes_no_fieldset(
                prefill,
                "signal_move",
                "moving_or_selling_soon",
                i18n::tool_text(lang, "scam.sol.q_move", "Might you move or sell the house in the next 10 years?"),
                Some(i18n::tool_text(lang, "scam.sol.q_move_hint", "Some subsidies must be repaid if you sell or move early."))
            ),
        ),
        "house-build" => format!(
            r#"<div class="field-row">
              <div class="field">
                <label for="hb-total">{lbl_total}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="hb-total" name="quoted_total_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_total}" placeholder="{eg} 35000000" />
                </div>
              </div>
              <div class="field">
                <label for="hb-deposit">{lbl_dep}</label>
                <div class="input-affix">
                  <input id="hb-deposit" name="upfront_deposit_pct" type="number" min="0" max="100" step="1" inputmode="numeric" value="{v_dep}" placeholder="{eg} 40" />
                  <span>%</span>
                </div>
              </div>
            </div>
            <fieldset class="question">
              <legend class="question-legend">{fam_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="all_lump_sum_isshiki"{s1} /><span class="option-text">{opt_isshiki}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="unexplained_back_clauses"{s2} /><span class="option-text">{opt_back}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="builder_warranty_conflict"{s3} /><span class="option-text">{opt_war}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="same_day_sign_pressure"{s4} /><span class="option-text">{opt_today}</span></label>
              </div>
            </fieldset>
            <fieldset class="question">
              <legend class="question-legend">{lic_legend}</legend>
              <p class="question-hint">{lic_hint}</p>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="signal_license" value="license_verified"{l_y} /><span class="option-text">{yes_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signal_license" value="no"{l_n} /><span class="option-text">{no_lbl}</span></label>
                <label class="option-card"><input type="radio" name="signal_license" value="unsure"{l_u} /><span class="option-text">{unsure_lbl}</span></label>
              </div>
            </fieldset>"#,
            lbl_total = t_ui(lang, "scam.opt.total_price_opt", "Total price (optional)"),
            lbl_dep = t_ui(lang, "scam.opt.deposit_pct_opt", "Upfront deposit before work starts (optional)"),
            fam_legend = t_ui(lang, "scam.hb.familiar_legend", "Does any of this sound familiar?"),
            opt_isshiki = t_ui_term(lang, "scam.opt.isshiki_tpl", "Most lines just say {term} (lump sum) with no sizes or quantities", "一式"),
            opt_back = t_ui(lang, "scam.opt.back_clauses", "Small print on the back that nobody explained, or a big cancellation fee"),
            opt_war = t_ui(lang, "scam.hb.warranty", "Disagreement over waterproofing, foundation or warranty coverage"),
            opt_today = t_ui(lang, "scam.opt.sign_today", "They want me to sign today"),
            lic_legend = t_ui(lang, "scam.bq.lic_legend", "Have you checked their construction license?"),
            lic_hint = t_ui(lang, "scam.hb.lic_hint", "Builds of ¥5 million or more need an active government license."),
            yes_lbl = t_ui(lang, "common.yes", "Yes"),
            no_lbl = t_ui(lang, "common.no", "No"),
            unsure_lbl = t_ui(lang, "common.not_sure", "Not sure"),
            s1 = sig("all_lump_sum_isshiki"),
            s2 = sig("unexplained_back_clauses"),
            s3 = sig("builder_warranty_conflict"),
            s4 = sig("same_day_sign_pressure"),
            l_y = checked_attr(lic_yes),
            l_n = checked_attr(v_lic == "no"),
            l_u = checked_attr(v_lic == "unsure"),
        ),
        "deposit" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{charge_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="full_wallpaper_charge_normal_wear"{s1} /><span class="option-text">{opt_wall}</span></label>
                <label class="option-card"><input type="checkbox" name="deposit_charge" value="cleaning"{dc1} /><span class="option-text">{opt_clean}</span></label>
                <label class="option-card"><input type="checkbox" name="deposit_charge" value="undamaged"{dc2} /><span class="option-text">{opt_undam}</span></label>
              </div>
            </fieldset>
            <fieldset class="question">
              <legend class="question-legend">{tenancy_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="tenancy_length" value="under_2"{t1} /><span class="option-text">{t1_lbl}</span></label>
                <label class="option-card"><input type="radio" name="tenancy_length" value="2_to_6"{t2} /><span class="option-text">{t2_lbl}</span></label>
                <label class="option-card"><input type="radio" name="tenancy_length" value="over_6"{t3} /><span class="option-text">{t3_lbl}</span></label>
              </div>
            </fieldset>
            <div class="field">
              <label for="dep-total">{lbl_total}</label>
              <div class="input-affix">
                <span>&yen;</span>
                <input id="dep-total" name="quoted_total_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_total}" placeholder="{eg} 180000" />
              </div>
            </div>"#,
            charge_legend = t_ui(lang, "scam.dep.charge_legend", "What are they charging for?"),
            opt_wall = t_ui(lang, "scam.dep.wallpaper", "Replacing all wallpaper or flooring"),
            opt_clean = t_ui(lang, "scam.dep.cleaning", "Cleaning fee not in my contract"),
            opt_undam = t_ui(lang, "scam.dep.undamaged", "Damage I didn’t cause"),
            tenancy_legend = t_ui(lang, "scam.dep.tenancy_legend", "How long did you live there?"),
            t1_lbl = t_ui(lang, "scam.dep.t_under2", "Less than 2 years"),
            t2_lbl = t_ui(lang, "scam.dep.t_2_6", "2 to 6 years"),
            t3_lbl = t_ui(lang, "scam.dep.t_over6", "More than 6 years"),
            lbl_total = t_ui(lang, "scam.opt.quoted_amount_opt", "How much are they asking for? (optional)"),
            s1 = sig("full_wallpaper_charge_normal_wear"),
            dc1 = checked_attr(prefill_has_multi(prefill, "deposit_charge", "cleaning")),
            dc2 = checked_attr(prefill_has_multi(prefill, "deposit_charge", "undamaged")),
            t1 = checked_attr(v_tenancy == "under_2"),
            t2 = checked_attr(v_tenancy == "2_to_6"),
            t3 = checked_attr(v_tenancy == "over_6"),
        ),
        "message" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{arrive_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="message_channel" value="sms"{mc1} /><span class="option-text">{mc_sms}</span></label>
                <label class="option-card"><input type="radio" name="message_channel" value="email"{mc2} /><span class="option-text">{mc_email}</span></label>
                <label class="option-card"><input type="radio" name="message_channel" value="phone"{mc3} /><span class="option-text">{mc_phone}</span></label>
                <label class="option-card"><input type="radio" name="message_channel" value="letter"{mc4} /><span class="option-text">{mc_letter}</span></label>
              </div>
            </fieldset>
            <fieldset class="question">
              <legend class="question-legend">{asks_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="urgent_sms_non_gov_link"{s1} /><span class="option-text">{ma_pay}</span></label>
                <label class="option-card"><input type="checkbox" name="message_action" value="bank_login"{ma1} /><span class="option-text">{ma_login}</span></label>
                <label class="option-card"><input type="checkbox" name="message_action" value="gift_cards"{ma2} /><span class="option-text">{ma_gift}</span></label>
                <label class="option-card"><input type="checkbox" name="message_action" value="call_number"{ma3} /><span class="option-text">{ma_call}</span></label>
              </div>
            </fieldset>
            {q_fx}"#,
            arrive_legend = t_ui(lang, "scam.msg.arrive_legend", "How did it arrive?"),
            mc_sms = t_ui(lang, "scam.msg.sms", "Text message (SMS)"),
            mc_email = t_ui(lang, "scam.msg.email", "Email"),
            mc_phone = t_ui(lang, "scam.msg.phone", "Phone call"),
            mc_letter = t_ui(lang, "scam.msg.letter", "Letter in the mail"),
            asks_legend = t_ui(lang, "scam.msg.asks_legend", "What does it ask you to do?"),
            ma_pay = t_ui(lang, "scam.msg.click_pay", "Click a link and pay"),
            ma_login = t_ui(lang, "scam.msg.login", "Log in to my bank or tax account"),
            ma_gift = t_ui(lang, "scam.msg.gift_cards", "Buy gift cards or pay urgently"),
            ma_call = t_ui(lang, "scam.msg.call_number", "Call a phone number"),
            mc1 = checked_attr(!matches!(v_msg_ch.as_str(), "email" | "phone" | "letter")),
            mc2 = checked_attr(v_msg_ch == "email"),
            mc3 = checked_attr(v_msg_ch == "phone"),
            mc4 = checked_attr(v_msg_ch == "letter"),
            s1 = sig("urgent_sms_non_gov_link"),
            ma1 = checked_attr(prefill_has_multi(prefill, "message_action", "bank_login")),
            ma2 = checked_attr(prefill_has_multi(prefill, "message_action", "gift_cards")),
            ma3 = checked_attr(prefill_has_multi(prefill, "message_action", "call_number")),
            q_fx = render_yes_no_fieldset(
                prefill,
                "fx_fee",
                "yes",
                i18n::tool_text(lang, "scam.msg.q_fx", "Does it mention a fee in another currency?"),
                None
            ),
        ),
        "resign" => format!(
            r#"{q1}{q2}{q3}"#,
            q1 = render_yes_no_fieldset_html(
                prefill,
                "resign_letter",
                "yes",
                &t_ui_term(
                    lang,
                    "scam.res.q1",
                    "Have they asked you to sign a resignation letter ({term})?",
                    "退職届",
                ),
                None
            ),
            q2 = render_yes_no_fieldset(
                prefill,
                "signal_pressure",
                "same_day_sign_pressure",
                i18n::tool_text(lang, "scam.res.q2", "Did they give you a short deadline to decide?"),
                None
            ),
            q3 = render_yes_no_fieldset(
                prefill,
                "unpaid_overtime",
                "yes",
                i18n::tool_text(lang, "scam.res.q3", "Is unpaid overtime involved?"),
                None
            ),
        ),
        "real-estate-fees" => format!(
            r#"<div class="field-row">
              <div class="field">
                <label for="re-rent">{rent_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="re-rent" name="monthly_rent_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_rent}" placeholder="{eg} 150000" />
                </div>
              </div>
              <div class="field">
                <label for="re-fee">{fee_lbl}</label>
                <div class="input-affix">
                  <span>&yen;</span>
                  <input id="re-fee" name="brokerage_fee_jpy" type="number" min="0" step="1" inputmode="numeric" value="{v_fee}" placeholder="{eg} 165000" />
                </div>
              </div>
            </div>
            <fieldset class="question">
              <legend class="question-legend">{re_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="brokerage_over_half_month_no_consent"{s1} /><span class="option-text">{re_s1}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="mandatory_junk_fees"{s2} /><span class="option-text">{re_s2}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="refusing_application_deposit_refund"{s3} /><span class="option-text">{re_s3}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="same_day_sign_pressure"{s4} /><span class="option-text">{re_s4}</span></label>
              </div>
            </fieldset>"#,
            rent_lbl = t_ui(lang, "scam.re.rent_label", "Monthly rent (optional)"),
            fee_lbl = t_ui(lang, "scam.re.fee_label", "Brokerage fee quoted (optional)"),
            re_legend = t_ui(lang, "scam.re.legend", "What is the agent doing?"),
            re_s1 = t_ui(lang, "scam.re.brok_full", "Charging a full month’s rent as brokerage fee without asking my permission first"),
            re_s2 = t_ui(lang, "scam.re.junk", "Adding mandatory disinfection, pest spray or 24-hour support fees I didn’t ask for"),
            re_s3 = t_ui(lang, "scam.re.app_dep", "Refusing to refund an application deposit after I withdrew before signing the lease"),
            re_s4 = t_ui(lang, "scam.re.press", "Pushing me to sign or pay today"),
            s1 = sig("brokerage_over_half_month_no_consent"),
            s2 = sig("mandatory_junk_fees"),
            s3 = sig("refusing_application_deposit_refund"),
            s4 = sig("same_day_sign_pressure"),
        ),
        "moving-quotes" => format!(
            r#"<div class="field-row">
              <div class="field">
                <label for="mv-days">{mv_days_lbl}</label>
                <div class="input-affix">
                  <input id="mv-days" name="cancel_days_before" type="number" min="0" max="60" step="1" inputmode="numeric" value="{v_days}" placeholder="{eg} 5" />
                  <span>{mv_days_unit}</span>
                </div>
              </div>
              <div class="field">
                <label for="mv-pct">{mv_pct_lbl}</label>
                <div class="input-affix">
                  <input id="mv-pct" name="cancel_fee_pct" type="number" min="0" max="100" step="1" inputmode="numeric" value="{v_pct}" placeholder="{eg} 30" />
                  <span>%</span>
                </div>
              </div>
            </div>
            <fieldset class="question">
              <legend class="question-legend">{mv_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="illegal_cancel_fee_3days"{s1} /><span class="option-text">{mv_s1}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="upfront_deposit_demanded"{s2} /><span class="option-text">{mv_s2}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="in_home_sign_pressure"{s3} /><span class="option-text">{mv_s3}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="day_of_move_surcharge"{s4} /><span class="option-text">{mv_s4}</span></label>
              </div>
            </fieldset>"#,
            mv_days_lbl = t_ui(lang, "scam.mv.days_label", "Days before moving day (if cancelling, optional)"),
            mv_days_unit = t_ui(lang, "scam.unit.days", "days"),
            mv_pct_lbl = t_ui(lang, "scam.mv.pct_label", "Cancellation fee asked (optional)"),
            mv_legend = t_ui(lang, "scam.mv.legend", "Does any of this apply?"),
            mv_s1 = t_ui(lang, "scam.mv.cancel3", "Charging a cancellation fee more than 3 days before moving day"),
            mv_s2 = t_ui(lang, "scam.mv.upfront", "Asking for a deposit before the move"),
            mv_s3 = t_ui(lang, "scam.mv.inhome", "Pressuring me to sign during an in-home estimate (“today-only discount”)"),
            mv_s4 = t_ui(lang, "scam.mv.surcharge", "Adding surprise fees on moving day"),
            s1 = sig("illegal_cancel_fee_3days"),
            s2 = sig("upfront_deposit_demanded"),
            s3 = sig("in_home_sign_pressure"),
            s4 = sig("day_of_move_surcharge"),
        ),
        "telecom-nhk" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{contact_legend}</legend>
              <div class="option-list">
                <label class="option-card"><input type="radio" name="sales_channel" value="door_to_door"{c_dd} /><span class="option-text">{ch_door}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="phone"{c_ph} /><span class="option-text">{ch_phone}</span></label>
                <label class="option-card"><input type="radio" name="sales_channel" value="direct"{c_dir} /><span class="option-text">{ch_dir}</span></label>
              </div>
            </fieldset>
            <fieldset class="question">
              <legend class="question-legend">{tn_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="fiber_reseller_pitch"{s1} /><span class="option-text">{tn_s1}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="within_8_days_telecom"{s2} /><span class="option-text">{tn_s2}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="forced_paid_options"{s3} /><span class="option-text">{tn_s3}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="nhk_no_tv_pressure"{s4} /><span class="option-text">{tn_s4}</span></label>
              </div>
            </fieldset>"#,
            contact_legend = t_ui(lang, "scam.opt.contact_legend", "How did they contact you?"),
            ch_door = t_ui(lang, "scam.opt.ch_door", "At my door"),
            ch_phone = t_ui(lang, "scam.opt.ch_phone", "By phone"),
            ch_dir = t_ui(lang, "scam.opt.ch_direct", "In a store or online"),
            tn_legend = t_ui(lang, "scam.tn.legend", "What happened?"),
            tn_s1 = t_ui(lang, "scam.tn.fiber", "They claimed my building’s internet is switching or gave confusing fiber pricing"),
            tn_s2 = t_ui(lang, "scam.tn.within8", "I signed an internet or phone contract within the last 8 days and want to cancel"),
            tn_s3 = t_ui(lang, "scam.tn.options", "They bundled paid add-on options I don’t want"),
            tn_s4 = t_ui(lang, "scam.tn.nhk", "An NHK collector is pressuring me to sign even though I have no TV or tuner"),
            c_dd = checked_attr(!matches!(v_channel.as_str(), "phone" | "direct")),
            c_ph = checked_attr(v_channel == "phone"),
            c_dir = checked_attr(v_channel == "direct"),
            s1 = sig("fiber_reseller_pitch"),
            s2 = sig("within_8_days_telecom"),
            s3 = sig("forced_paid_options"),
            s4 = sig("nhk_no_tv_pressure"),
        ),
        "job-offer" => format!(
            r#"<fieldset class="question">
              <legend class="question-legend">{job_legend}</legend>
              <p class="question-hint">{tick_any}</p>
              <div class="option-list">
                <label class="option-card"><input type="checkbox" name="signal" value="naitei_rescinded"{s1} /><span class="option-text">{j_s1}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="probation_firing_threat"{s2} /><span class="option-text">{j_s2}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="broad_noncompete_no_pay"{s3} /><span class="option-text">{j_s3}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="quit_penalty_or_visa_repayment"{s4} /><span class="option-text">{j_s4}</span></label>
                <label class="option-card"><input type="checkbox" name="signal" value="excessive_notice_period"{s5} /><span class="option-text">{j_s5}</span></label>
              </div>
            </fieldset>"#,
            job_legend = t_ui(lang, "scam.job.legend", "What is happening with your offer or contract?"),
            j_s1 = t_ui_term(lang, "scam.job.naitei", "They cancelled a written job offer ({term}) after I accepted", "内定"),
            j_s2 = t_ui_term(lang, "scam.job.probation", "Threatening sudden dismissal during probation ({term}) without clear grounds", "試用期間"),
            j_s3 = t_ui(lang, "scam.job.noncompete", "Broad non-compete clause blocking my career with zero compensation"),
            j_s4 = t_ui(lang, "scam.job.penalty", "Penalty fine or visa/training repayment clause if I resign early"),
            j_s5 = t_ui(lang, "scam.job.notice", "Requiring 2–3 months’ resignation notice on a standard permanent contract"),
            s1 = sig("naitei_rescinded"),
            s2 = sig("probation_firing_threat"),
            s3 = sig("broad_noncompete_no_pay"),
            s4 = sig("quit_penalty_or_visa_repayment"),
            s5 = sig("excessive_notice_period"),
        ),
        _ => String::new(),
    };

    let sit_title_key = format!("scam.sit.{}.title", sit.id);
    format!(
        r#"<div class="flow">
      <a class="back-link" href="/scam-check">&larr; {back_lbl}</a>
      <div class="page-header">
        <p class="flow-step">{step_nav} &middot; {step_suffix}</p>
        <h1>{title}</h1>
      </div>
      {err_html}
      <form method="POST" action="/scam-check" class="flow-form" autocomplete="off" data-form-type="other">
        <input type="hidden" name="situation" value="{sit_id}" />
        <input type="hidden" name="category" value="{cat}" />
        {fixed_channel_input}
        {questions_html}
        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
        </div>
      </form>
    </div>"#,
        back_lbl = t_ui(lang, "scam.step2.back", "Choose a different situation"),
        step_nav = esc(ui.nav_scam_check),
        step_suffix = t_ui(lang, "scam.step2.step_suffix", "Step 2 of 2"),
        title = t_ui(lang, &sit_title_key, sit.title),
        err_html = err_html,
        sit_id = esc(sit.id),
        cat = esc(sit.category),
        fixed_channel_input = fixed_channel_input,
        questions_html = questions_html,
        submit_lbl = t_ui(lang, "scam.step2.submit", "See my result"),
    )
}

fn strip_verdict_prefix(headline: &str) -> &str {
    for prefix in [
        "Critical risk: ",
        "High risk: ",
        "Elevated caution: ",
        "No major statutory red flags detected: ",
        "Not enough details to assess: ",
    ] {
        if let Some(rest) = headline.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    headline.trim()
}

fn render_help_contacts(category: &str) -> String {
    let lang = i18n::current_reader_lang();
    let mut out = format!(
        r#"<div class="help-contact">
          <a class="help-number" href="tel:188">188</a>
          <div>
            <strong>{title}</strong>
            <p>{desc}</p>
          </div>
        </div>"#,
        title = t_ui_term(
            lang,
            "scam.help.188_title_tpl",
            "Consumer Hotline ({term})",
            "消費者ホットライン"
        ),
        desc = t_ui(
            lang,
            "scam.help.188_desc",
            "Free advice from your local city or ward consumer affairs office anywhere in Japan."
        ),
    );

    match category {
        "employment_contract" | "job_offer_noncompete" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <a class="help-number" href="tel:0120-531-401">0120-531-401</a>
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui_term(
                    lang,
                    "scam.help.labor_title_tpl",
                    "Labour Standards Inspection Office ({term})",
                    "労働基準監督署"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.labor_desc",
                    "Free consultation on unfair dismissal, rescinded offers, illegal penalty clauses and unpaid overtime."
                ),
            ));
        }
        "tax_payment_phishing" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <a class="help-number" href="tel:#9110">#9110</a>
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui_term(
                    lang,
                    "scam.help.police_title_tpl",
                    "Police Consultation Line ({term})",
                    "警察相談専用電話"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.police_desc",
                    "Non-emergency police advice line for suspected phishing, fake tax notices and financial scams."
                ),
            ));
        }
        "exterior_gaiko" | "house_building" | "door_to_door_inspection" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <div>
                    <strong>{title}</strong>
                    <p>{desc} <a href="https://etsuran2.mlit.go.jp/TAKKEN/" target="_blank" rel="noopener">{link}</a></p>
                  </div>
                </div>"#,
                title = t_ui(
                    lang,
                    "scam.help.const_title",
                    "Prefectural Construction Licensing Desk"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.const_desc",
                    "Check whether a contractor quoting ¥5 million or more holds an active government license before paying any deposit."
                ),
                link = t_ui(
                    lang,
                    "scam.help.const_link",
                    "Search the license registry →"
                ),
            ));
        }
        "solar_battery" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui_term(
                    lang,
                    "scam.help.env_title_tpl",
                    "Your City or Ward Environment Division ({term})",
                    "環境課"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.env_desc",
                    "Confirm solar and battery subsidy repayment rules directly with city hall, rather than relying solely on the installer."
                ),
            ));
        }
        "rental_moveout" | "real_estate_fees" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui(
                    lang,
                    "scam.help.housing_title",
                    "Prefectural Housing & Real Estate Consultation Desk"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.housing_desc",
                    "Free guidance on brokerage fee rules, deposit refunds and wear-and-tear guidelines."
                ),
            ));
        }
        "telecom_nhk" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui(
                    lang,
                    "scam.help.telecom_title",
                    "Ministry of Internal Affairs Telecom Consumer Advice"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.telecom_desc",
                    "Guidance on the 8-day Initial Contract Cancellation rule for phone and fiber contracts alongside Hotline 188."
                ),
            ));
        }
        "moving_quotes" => {
            out.push_str(&format!(
                r#"<div class="help-contact">
                  <div>
                    <strong>{title}</strong>
                    <p>{desc}</p>
                  </div>
                </div>"#,
                title = t_ui(
                    lang,
                    "scam.help.moving_title",
                    "Consumer Affairs Center & Transport Bureau"
                ),
                desc = t_ui(
                    lang,
                    "scam.help.moving_desc",
                    "Confirm standard moving cancellation limits (free up to 3 days before) and report unfair surcharges via Hotline 188."
                ),
            ));
        }
        _ => {}
    }

    out
}

fn render_scam_result(
    res: &Value,
    situation_id: Option<&str>,
    routed_situation: Option<&SituationMeta>,
    signed_status: Option<&str>,
    raw_input: Option<&Value>,
) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let risk_level = res.get("risk_level").and_then(Value::as_str).unwrap_or("low");
    let category = res
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("exterior_gaiko");
    let raw_headline = res
        .get("verdict_headline")
        .and_then(Value::as_str)
        .unwrap_or("");
    let stripped_body = strip_verdict_prefix(raw_headline);

    let (verdict_eyebrow, verdict_title, verdict_body) = match risk_level {
        "critical" => (
            i18n::tool_text(lang, "scam.result.crit_eyebrow", "Strong warning"),
            i18n::tool_text(
                lang,
                "scam.result.crit_title",
                "Stop: don't sign or pay anything yet",
            ),
            stripped_body,
        ),
        "high" => (
            i18n::tool_text(lang, "scam.result.high_eyebrow", "Caution"),
            i18n::tool_text(
                lang,
                "scam.result.high_title",
                "Pause before you sign or pay",
            ),
            stripped_body,
        ),
        "elevated" => (
            i18n::tool_text(lang, "scam.result.elev_eyebrow", "Worth checking"),
            i18n::tool_text(
                lang,
                "scam.result.elev_title",
                "A few things are worth checking first",
            ),
            stripped_body,
        ),
        "insufficient_data" => (
            i18n::tool_text(lang, "scam.result.insuf_eyebrow", "More details needed"),
            i18n::tool_text(
                lang,
                "scam.result.insuf_title",
                "We need more details to check this",
            ),
            i18n::tool_text(
                lang,
                "scam.result.insuf_body",
                "Add a quote amount, warning signs, or a brief note on what happened \u{2014} an empty check cannot rule out a scam.",
            ),
        ),
        _ => (
            i18n::tool_text(lang, "scam.result.low_eyebrow", "No matched patterns"),
            i18n::tool_text(
                lang,
                "scam.result.low_title",
                "No common red flags matched what you entered",
            ),
            i18n::tool_text(
                lang,
                "scam.result.low_body",
                "This is not a clean bill of health \u{2014} still check licenses, get an itemized written contract, and compare 2\u{2013}3 quotes before paying.",
            ),
        ),
    };

    let routed_notice = match routed_situation {
        Some(sit) => {
            let sit_key = format!("scam.sit.{}.title", sit.id);
            format!(
                r#"<div class="notice"><div>{prefix}<strong>{title}</strong>{mid}<a href="/scam-check?situation={id}">{cta} &rarr;</a></div></div>"#,
                prefix = t_ui(lang, "scam.result.routed_prefix", "This sounds like "),
                title = t_ui(lang, &sit_key, sit.title),
                mid = t_ui(lang, "scam.result.routed_mid", ". "),
                id = url_enc(sit.id),
                cta = t_ui(
                    lang,
                    "scam.result.routed_cta",
                    "Answer 3 quick questions for a sharper check"
                ),
            )
        }
        None => String::new(),
    };

    let co_elig = res
        .get("cooling_off")
        .and_then(|c| c.get("eligible"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let co_exp = res
        .get("cooling_off")
        .and_then(|c| c.get("explanation"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let cooling_off_html = if co_elig {
        let extra_status = match signed_status {
            Some("within_8_days") => i18n::tool_text(
                lang,
                "scam.result.co_w8",
                "Because you signed within the last 8 days, send your written cancellation notice right away.",
            ),
            Some("over_8_days") => i18n::tool_text(
                lang,
                "scam.result.co_o8",
                "Even if more than 8 days have passed, the clock does not start if required legal details were missing from the contract; call 188 to check.",
            ),
            Some("not_yet") => i18n::tool_text(
                lang,
                "scam.result.co_not_yet",
                "Because you haven't signed yet, you can simply decline or ask for everything in writing.",
            ),
            _ => "",
        };
        let extra_trimmed = extra_status.trim();
        let extra_sep = if extra_trimmed.is_empty() { "" } else { " " };
        format!(
            r#"<div class="notice notice-sage"><div><strong>{co_head}</strong><p>{co_exp}{extra_sep}{extra_status}</p></div></div>"#,
            co_head = t_ui_term(
                lang,
                "scam.result.co_head_tpl",
                "You may be able to cancel within 8 days of signing (cooling-off / {term}).",
                "クーリング・オフ"
            ),
            co_exp = esc(co_exp),
            extra_sep = extra_sep,
            extra_status = esc(extra_trimmed)
        )
    } else {
        String::new()
    };

    // 1. What to do now (first 4 in steps-list, rest in disclosure)
    let all_actions: Vec<&str> = res
        .get("recommended_actions")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut main_steps = String::new();
    for a in all_actions.iter().take(4) {
        main_steps.push_str(&format!("<li>{}</li>", esc(a)));
    }
    let more_steps_html = if all_actions.len() > 4 {
        let mut extra = String::new();
        for a in all_actions.iter().skip(4) {
            extra.push_str(&format!("<li>{}</li>", esc(a)));
        }
        format!(
            r#"<details class="disclosure"><summary>{summary}</summary><div><ol class="steps-list">{extra}</ol></div></details>"#,
            summary = t_ui(lang, "scam.result.more_steps", "More steps"),
            extra = extra,
        )
    } else {
        String::new()
    };

    // 2. Send this in Japanese
    let mut jp_html = String::new();
    if let Some(arr) = res
        .get("questions_to_ask_in_japanese")
        .and_then(Value::as_array)
    {
        for q in arr {
            let jp = q.get("japanese").and_then(Value::as_str).unwrap_or("");
            let en = q.get("english").and_then(Value::as_str).unwrap_or("");
            jp_html.push_str(&format!(
                r#"<div class="jp-message">
                  <div class="jp-message-head"><span>{}</span></div>
                  <textarea class="jp-message-text" readonly rows="3" lang="ja" aria-label="{}">{}</textarea>
                  <p class="jp-message-en">{}</p>
                </div>"#,
                t_ui(lang, "scam.result.copy_send_jp", "Copy and send in Japanese"),
                esc(ui.aria_jp_msg_send),
                esc(jp),
                esc(en)
            ));
        }
    }

    // 2b. Formal Japanese notice templates (printable & copyable)
    let mut templates_html = String::new();
    if let Some(arr) = res.get("notice_templates").and_then(Value::as_array) {
        if !arr.is_empty() {
            let mut blocks = String::new();
            for tpl in arr {
                let t_title = tpl.get("title").and_then(Value::as_str).unwrap_or("");
                let t_jp = tpl.get("japanese_title").and_then(Value::as_str).unwrap_or("");
                let t_when = tpl.get("when_to_use").and_then(Value::as_str).unwrap_or("");
                let t_body = tpl.get("japanese_body").and_then(Value::as_str).unwrap_or("");
                let t_jp_html = if t_jp.trim().is_empty()
                    || t_jp.trim() == t_title.trim()
                    || (lang == ReaderLang::Ja && t_title.contains(t_jp.trim()))
                {
                    String::new()
                } else {
                    format!(r#" <span lang="ja">({})</span>"#, esc(t_jp))
                };
                blocks.push_str(&format!(
                    r#"<div class="notice-template">
                      <div class="notice-template-head">
                        <span><strong>{}</strong>{t_jp_html}</span>
                        <span class="meta">{}</span>
                      </div>
                      <textarea class="notice-template-text" readonly rows="8" lang="ja" aria-label="{}">{}</textarea>
                    </div>"#,
                    esc(t_title),
                    esc(t_when),
                    esc(ui.aria_formal_jp_notice),
                    esc(t_body),
                ));
            }
            templates_html = format!(
                r#"<section class="result-section">
        <h2>{heading}</h2>
        <p class="meta no-print">{hint}</p>
        {blocks}
      </section>"#,
                heading = t_ui(
                    lang,
                    "scam.result.formal_tpls",
                    "Formal Japanese notice templates"
                ),
                hint = t_ui(
                    lang,
                    "scam.result.formal_tpls_hint",
                    "Fill in the bracketed fields, copy into an email or registered postcard, or print this page."
                ),
                blocks = blocks,
            );
        }
    }

    // 3. Why this matters
    let flags_arr = res
        .get("red_flags")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut flags_html = String::new();
    if flags_arr.is_empty() {
        flags_html.push_str(&format!(
            r#"<p class="meta">{}</p>"#,
            t_ui(
                lang,
                "scam.result.no_flags",
                "None of the warning signs we check for were triggered."
            )
        ));
    } else {
        let based_on = t_ui(lang, "scam.result.based_on_prefix", "Based on:");
        let basis_sep = if lang == ReaderLang::ZhHans { "" } else { " " };
        for f in &flags_arr {
            let raw_sev = f.get("severity").and_then(Value::as_str).unwrap_or("medium");
            let sev = match raw_sev {
                "critical" | "high" | "medium" => raw_sev,
                _ => "medium",
            };
            let title = f.get("title").and_then(Value::as_str).unwrap_or("");
            let exp = f.get("explanation").and_then(Value::as_str).unwrap_or("");
            let basis = f.get("legal_basis").and_then(Value::as_str).unwrap_or("");
            flags_html.push_str(&format!(
                r#"<div class="flag-card {}">
                  <span class="flag-title">{}</span>
                  <p class="flag-body">{}</p>
                  <p class="flag-basis">{}{}{}</p>
                </div>"#,
                sev,
                esc(title),
                esc(exp),
                based_on,
                basis_sep,
                esc(basis)
            ));
        }
    }

    // 4. Who can help
    let help_html = render_help_contacts(category);

    // 5. Disclosures: What we checked & Official sources
    let mut checks_disclosure = String::new();
    if let Some(arr) = res.get("price_and_rule_checks").and_then(Value::as_array) {
        if !arr.is_empty() {
            let mut rows = String::new();
            for c in arr {
                let status_raw = c.get("status").and_then(Value::as_str).unwrap_or("");
                let (pill_cls, status_label) = match status_raw {
                    "critical" => (
                        "pill pill-vermilion",
                        i18n::tool_text(lang, "scam.result.status_critical", "Needs attention"),
                    ),
                    "warning" => (
                        "pill pill-amber",
                        i18n::tool_text(lang, "scam.result.status_warning", "Worth checking"),
                    ),
                    "ok" | "verified" => (
                        "pill pill-sage",
                        i18n::tool_text(lang, "scam.result.status_ok", "Looks ok"),
                    ),
                    _ => ("pill", status_raw),
                };
                rows.push_str(&format!(
                    r#"<div class="check-row"><strong>{}</strong><span class="{}">{}</span><div>{}</div></div>"#,
                    esc(c.get("check").and_then(Value::as_str).unwrap_or("")),
                    pill_cls,
                    esc(status_label),
                    esc(c.get("detail").and_then(Value::as_str).unwrap_or(""))
                ));
            }
            checks_disclosure = format!(
                r#"<details class="disclosure"><summary>{summary}</summary><div>{rows}</div></details>"#,
                summary = t_ui(lang, "scam.result.what_checked", "What we checked"),
                rows = rows,
            );
        }
    }

    let mut src_rows = String::new();
    if let Some(arr) = res.get("official_sources").and_then(Value::as_array) {
        for s in arr {
            let url = s.get("url").and_then(Value::as_str).unwrap_or("");
            let title = s.get("title").and_then(Value::as_str).unwrap_or("");
            let auth = s
                .get("authority_type")
                .and_then(Value::as_str)
                .unwrap_or("");
            src_rows.push_str(&format!(
                r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{}</a><div class="source-meta">{}</div></div>"#,
                esc(url),
                esc(title),
                esc(human_authority(auth))
            ));
        }
    }

    // 6. Related guides
    let mut guides_html = String::new();
    if let Some(arr) = res.get("related_guides").and_then(Value::as_array) {
        for g in arr {
            let gslug = g.get("slug").and_then(Value::as_str).unwrap_or("");
            let gtitle = g.get("title").and_then(Value::as_str).unwrap_or("");
            let localized_title = i18n::localized_guide_title_summary(gslug, lang)
                .map(|(t, _)| t)
                .unwrap_or(gtitle);
            guides_html.push_str(&format!(
                r#"<a class="chip" href="/guides/{}">{}</a>"#,
                url_enc(gslug),
                esc(localized_title)
            ));
        }
    }

    let change_answers_html = match situation_id.and_then(find_situation) {
        Some(sit) => {
            let mut qs = format!("situation={}", url_enc(sit.id));
            if let Some(inp) = raw_input {
                for key in [
                    "sales_channel",
                    "signed_status",
                    "quoted_total_jpy",
                    "upfront_deposit_pct",
                    "solar_kw",
                    "loan_apr_pct",
                    "monthly_rent_jpy",
                    "brokerage_fee_jpy",
                    "cancel_days_before",
                    "cancel_fee_pct",
                    "using_subsidy",
                    "has_construction_license_verified",
                ] {
                    let val = form_val(Some(inp), key, "");
                    if !val.is_empty() && val != "false" {
                        qs.push_str(&format!("&amp;{}={}", key, url_enc(&val)));
                    }
                }
                if let Some(sigs) = inp.get("signals").and_then(Value::as_array) {
                    for s in sigs {
                        if let Some(st) = s.as_str() {
                            qs.push_str(&format!("&amp;signal={}", url_enc(st)));
                        }
                    }
                }
            }
            format!(
                r#"<a class="back-link" href="/scam-check?{qs}">&larr; {}</a>"#,
                esc(ui.scam_change_answers)
            )
        }
        None => String::new(),
    };

    let jp_section = if jp_html.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="result-section">
        <h2>{heading}</h2>
        {jp_html}
      </section>"#,
            heading = t_ui(lang, "common.send_in_jp", "Send this in Japanese"),
            jp_html = jp_html,
        )
    };
    let flags_section = if flags_html.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="result-section">
        <h2>{heading}</h2>
        {flags_html}
      </section>"#,
            heading = t_ui(lang, "scam.result.why_matters", "Why this matters"),
            flags_html = flags_html,
        )
    };
    let help_section = if help_html.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="result-section">
        <h2>{heading}</h2>
        {help_html}
      </section>"#,
            heading = t_ui(lang, "scam.result.who_helps", "Who can help"),
            help_html = help_html,
        )
    };
    let guides_section = if guides_html.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="result-section">
        <h2>{heading}</h2>
        <div class="suggestion-chips">{guides_html}</div>
      </section>"#,
            heading = t_ui(lang, "common.related_guides", "Related guides"),
            guides_html = guides_html,
        )
    };

    let verdict_tone = if risk_level == "insufficient_data" {
        "elevated"
    } else {
        risk_level
    };

    format!(
        r#"<div class="flow">
      <a class="back-link" href="/scam-check">&larr; {start_new}</a>
      <p class="flow-step">{step_lbl} &middot; {eyebrow_suffix}</p>

      <div class="verdict verdict-{verdict_tone}">
        <span class="verdict-eyebrow">{verdict_eyebrow}</span>
        <h1 class="verdict-title">{verdict_title}</h1>
        <p class="verdict-body">{verdict_body}</p>
      </div>

      {routed_notice}
      {cooling_off_html}

      <section class="result-section">
        <h2>{what_now}</h2>
        <ol class="steps-list">{main_steps}</ol>
        {more_steps_html}
      </section>

      {jp_section}
      {templates_html}
      {flags_section}
      {help_section}

      <section class="result-section">
        {checks_disclosure}
        <details class="disclosure">
          <summary>{official_sources}</summary>
          <div>{src_rows}</div>
        </details>
      </section>

      {guides_section}

      <div class="form-actions">
        <a class="btn btn-secondary" href="/scam-check">{check_other}</a>
        {change_answers_html}
      </div>
    </div>"#,
        start_new = esc(ui.scam_start_new),
        step_lbl = esc(ui.nav_scam_check),
        eyebrow_suffix = t_ui(lang, "scam.result.eyebrow_suffix", "Your result"),
        verdict_tone = esc(verdict_tone),
        verdict_eyebrow = esc(verdict_eyebrow),
        verdict_title = esc(verdict_title),
        verdict_body = esc(verdict_body),
        routed_notice = routed_notice,
        cooling_off_html = cooling_off_html,
        what_now = t_ui(lang, "scam.result.what_now", "What to do now"),
        main_steps = main_steps,
        more_steps_html = more_steps_html,
        jp_section = jp_section,
        templates_html = templates_html,
        flags_section = flags_section,
        help_section = help_section,
        checks_disclosure = checks_disclosure,
        official_sources = t_ui(lang, "common.official_sources", "Official sources"),
        src_rows = src_rows,
        guides_section = guides_section,
        check_other = t_ui(lang, "scam.result.check_other", "Check something else"),
        change_answers_html = change_answers_html,
    )
}

pub fn render_scam_check_page(
    db: &Db,
    situation_query: Option<&str>,
    prefill: Option<&Value>,
    post_input: Option<&Value>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let _ = db;
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);

    let body = if let Some(raw_input) = post_input {
        let post_sit = raw_input.get("situation").and_then(Value::as_str);
        let signed_status = raw_input.get("signed_status").and_then(Value::as_str);

        if post_sit == Some("describe") {
            let notes = raw_input
                .get("notes")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if notes.is_empty() {
                render_scam_step1(
                    Some(i18n::tool_text(
                        lang,
                        "scam.step1.empty_notes_err",
                        "Please write a sentence or two about what happened, or choose a situation above.",
                    )),
                    "",
                )
            } else {
                let (routed_sit, routed_ch) = route_free_text_situation(notes);
                let mut routed_val = raw_input.clone();
                if let Some(map) = routed_val.as_object_mut() {
                    map.insert(
                        "category".to_string(),
                        Value::String(routed_sit.category.to_string()),
                    );
                    map.insert(
                        "sales_channel".to_string(),
                        Value::String(routed_ch.to_string()),
                    );
                }
                match scam_check::analyze_scam_risk(&routed_val) {
                    Ok(analysis) => {
                        render_scam_result(&analysis, None, Some(routed_sit), None, Some(&routed_val))
                    }
                    Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => {
                        return Err(err);
                    }
                    Err(err) => render_scam_step1(Some(&err.message), notes),
                }
            }
        } else {
            match scam_check::analyze_scam_risk(raw_input) {
                Ok(analysis) => render_scam_result(
                    &analysis,
                    post_sit,
                    None,
                    signed_status,
                    Some(raw_input),
                ),
                Err(err) if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 => {
                    return Err(err);
                }
                Err(err) => match post_sit.and_then(find_situation) {
                    Some(sit) => render_scam_step2(sit, Some(raw_input), Some(&err.message)),
                    None => render_scam_step1(Some(&err.message), ""),
                },
            }
        }
    } else if let Some(sit) = situation_query.and_then(find_situation) {
        render_scam_step2(sit, prefill, None)
    } else {
        render_scam_step1(None, "")
    };

    Ok(layout_with_desc(
        ui.scam_page_title,
        "scam",
        "",
        "",
        viewer,
        Some(ui.home_scam_body),
        &body,
    ))
}

pub fn parse_request_form_to_json(pairs: &[(String, String)]) -> Value {
    let mut obj = serde_json::Map::new();
    for (k, v) in pairs {
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        obj.insert(k.clone(), Value::String(val.to_string()));
    }
    Value::Object(obj)
}

/// Parses URL query or form pairs, aggregating repeated keys (such as `interests` and
/// `child_ages`) into `Value::Array` while leaving single keys as `Value::String`.
pub fn parse_multi_form_to_json(pairs: &[(String, String)]) -> Value {
    let mut obj = serde_json::Map::new();
    for (k, v) in pairs {
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match obj.get_mut(k) {
            None => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
            Some(Value::String(prev)) => {
                let first = std::mem::take(prev);
                obj.insert(
                    k.clone(),
                    Value::Array(vec![Value::String(first), Value::String(val.to_string())]),
                );
            }
            Some(Value::Array(arr)) => {
                arr.push(Value::String(val.to_string()));
            }
            Some(_) => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
        }
    }
    Value::Object(obj)
}

/// Parses calculator URL query or form pairs like `parse_multi_form_to_json`,
/// preserving explicitly submitted empty strings so required fields reject
/// cleared inputs instead of silently falling back to sample presets.
pub fn parse_calculator_form_to_json(pairs: &[(String, String)]) -> Value {
    let mut obj = serde_json::Map::new();
    for (k, v) in pairs {
        let val = v.trim();
        match obj.get_mut(k) {
            None => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
            Some(Value::String(prev)) => {
                let first = std::mem::take(prev);
                obj.insert(
                    k.clone(),
                    Value::Array(vec![Value::String(first), Value::String(val.to_string())]),
                );
            }
            Some(Value::Array(arr)) => {
                arr.push(Value::String(val.to_string()));
            }
            Some(_) => {
                obj.insert(k.clone(), Value::String(val.to_string()));
            }
        }
    }
    Value::Object(obj)
}

fn ensure_guest_user_id(db: &Db) -> ApiResult<String> {
    let conn = db.lock();
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM users WHERE email = ?1",
            params![GUEST_USER_EMAIL],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(existing);
    }

    let id = uuid_v4();
    let now = now_iso8601();
    // Non-login sentinel password_hash: cannot match any valid password verifier.
    conn.execute(
        "INSERT INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
         VALUES (?1, ?2, 'Community Visitor', '!disabled-non-login!', 'member', ?3, ?4)",
        params![id, GUEST_USER_EMAIL, now, now],
    )?;
    Ok(id)
}

fn slugify_ascii_city(raw: &str) -> Option<String> {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() || trimmed.len() > 80 {
        None
    } else {
        Some(trimmed)
    }
}

pub struct RequestFormFeedback<'a> {
    pub is_success: bool,
    pub message: &'a str,
    pub prev_title: &'a str,
    pub prev_question: &'a str,
    pub prev_city: &'a str,
}

pub fn handle_requests_post(
    db: &Db,
    body: &Value,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let question = body
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let city = body
        .get("city")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");

    let lang = i18n::current_reader_lang();

    if title.is_empty() || question.is_empty() {
        let msg = match lang {
            ReaderLang::Ja => "「知りたいこと」と「詳細」の両方を入力してください。",
            ReaderLang::ZhHans => "请填写“想了解的问题”和“详细说明”。",
            ReaderLang::En => "Please fill in both what you want to know and a few details.",
        };
        let fb = RequestFormFeedback {
            is_success: false,
            message: msg,
            prev_title: title,
            prev_question: question,
            prev_city: city,
        };
        return render_requests_page(db, "recent", Some(&fb), viewer);
    }

    if title.len() > 200 || question.len() > 2000 || city.len() > 80 {
        let msg = match lang {
            ReaderLang::Ja => "テーマは200バイト以内、詳細は2,000バイト以内（市区町村は80バイト以内）で入力してください。",
            ReaderLang::ZhHans => "主题请控制在 200 字节以内，详细说明控制在 2,000 字节以内（市区町村 80 字节以内）。",
            ReaderLang::En => "Please keep your topic under 200 characters and details under 2,000 characters.",
        };
        let fb = RequestFormFeedback {
            is_success: false,
            message: msg,
            prev_title: title,
            prev_question: question,
            prev_city: city,
        };
        return render_requests_page(db, "recent", Some(&fb), viewer);
    }

    let author_id = match viewer {
        Some(v) => v.auth.user.id.clone(),
        None => ensure_guest_user_id(db)?,
    };
    let municipality = if city.is_empty() {
        None
    } else {
        slugify_ascii_city(city)
    };
    let final_question = if !city.is_empty() && municipality.is_none() {
        format!("{question}\n(City/ward: {city})")
    } else {
        question.to_string()
    };

    let mut payload = serde_json::Map::new();
    payload.insert("title".to_string(), Value::String(title.to_string()));
    payload.insert("question".to_string(), Value::String(final_question));
    payload.insert("region".to_string(), Value::String("kanto".to_string()));
    if let Some(m) = municipality {
        payload.insert("municipality".to_string(), Value::String(m));
    }

    if let Err(err) = requests::create_info_request(db, &author_id, &Value::Object(payload)) {
        if err.code == "MY_NUMBER_PROHIBITED" || err.status >= 500 {
            return Err(err);
        }
        let fb = RequestFormFeedback {
            is_success: false,
            message: &err.message,
            prev_title: title,
            prev_question: question,
            prev_city: city,
        };
        return render_requests_page(db, "recent", Some(&fb), viewer);
    }

    let ok_msg = match lang {
        ReaderLang::Ja => "ありがとうございます。質問をリストに追加しました。",
        ReaderLang::ZhHans => "感谢提问，已将您的问题加入列表。",
        ReaderLang::En => "Thanks, we've added your question to the list.",
    };
    let fb = RequestFormFeedback {
        is_success: true,
        message: ok_msg,
        prev_title: "",
        prev_question: "",
        prev_city: "",
    };
    render_requests_page(db, "recent", Some(&fb), viewer)
}

pub fn render_requests_page(
    db: &Db,
    sort: &str,
    feedback: Option<&RequestFormFeedback<'_>>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let filters = requests::RequestFilters {
        sort: Some(sort.to_string()),
        ..Default::default()
    };
    let reqs = requests::list_info_requests(db, &filters, viewer.map(|v| &v.auth))?;
    let props = proposals::list_proposals(db, None, None, false, viewer.map(|v| &v.auth))?;

    let mut req_html = String::new();
    if viewer.is_none() && !reqs.is_empty() {
        req_html.push_str(&format!(
            r#"<p class="meta"><a href="/login?next=%2Frequests">{}</a> {}</p>"#,
            esc(ui.requests_sign_in_upvote),
            match lang {
                ReaderLang::ZhHans => "以支持您同样想了解的问题。",
                ReaderLang::Ja => "して、取り上げてほしい質問に投票できます。",
                ReaderLang::En => "questions you also want covered.",
            },
        ));
    }
    if reqs.is_empty() {
        let empty_msg = match lang {
            ReaderLang::Ja => "まだ質問はありません。最初の質問を投稿してみましょう。",
            ReaderLang::ZhHans => "暂无提问，欢迎发布第一个问题。",
            ReaderLang::En => "Nobody has asked yet; be the first.",
        };
        req_html.push_str(&format!(r#"<div class="empty-state">{empty_msg}</div>"#));
    } else {
        req_html.push_str(r#"<ul class="request-list">"#);
        for r in &reqs {
            let place = r
                .municipality
                .as_deref()
                .or(r.prefecture.as_deref())
                .unwrap_or(&r.region);
            let place_label = title_case_slug(place);
            let status_label = human_request_status(&r.status);
            let vote_control = match viewer {
                Some(v) => {
                    let voted_cls = if r.viewer_has_voted { " voted" } else { "" };
                    let (vote_label, aria_lbl) = match (r.viewer_has_voted, lang) {
                        (true, ReaderLang::Ja) => ("投票済", "この質問の投票を取り消す"),
                        (false, ReaderLang::Ja) => ("投票", "この質問に投票する"),
                        (true, ReaderLang::ZhHans) => ("已投票", "取消对此问题的投票"),
                        (false, ReaderLang::ZhHans) => ("投票", "支持此问题"),
                        (true, ReaderLang::En) => ("voted", "Remove upvote for this topic"),
                        (false, ReaderLang::En) => ("upvote", "Upvote this topic"),
                    };
                    let aria_pressed = if r.viewer_has_voted { "true" } else { "false" };
                    let vote_action = if r.viewer_has_voted {
                        "remove"
                    } else {
                        "upvote"
                    };
                    format!(
                        r#"<form method="POST" action="/requests/{}/vote">
                          <input type="hidden" name="csrf_token" value="{}" />
                          <input type="hidden" name="sort" value="{}" />
                          <input type="hidden" name="action" value="{}" />
                          <button type="submit" class="vote-btn{}" aria-pressed="{}" aria-label="{}">{}<small>{}</small></button>
                        </form>"#,
                        url_enc(&r.id),
                        esc(&v.csrf_token),
                        esc(sort),
                        vote_action,
                        voted_cls,
                        aria_pressed,
                        aria_lbl,
                        r.vote_count,
                        vote_label
                    )
                }
                None => {
                    let (vote_aria, count_unit) = match lang {
                        ReaderLang::Ja => (format!("{} 件の投票", r.vote_count), "件"),
                        ReaderLang::ZhHans => (format!("{} 票", r.vote_count), "票"),
                        ReaderLang::En => (format!("{} votes", r.vote_count), "asked"),
                    };
                    format!(
                        r#"<span class="vote-count" aria-label="{}">{}<small>{count_unit}</small></span>"#,
                        esc(&vote_aria),
                        r.vote_count
                    )
                }
            };
            req_html.push_str(&format!(
                r#"<li class="request-row">
                  <div class="request-body">
                    <span class="request-title">{}</span>
                    <p class="request-question">{}</p>
                    <div class="request-meta">{} &middot; {}</div>
                  </div>
                  {}
                </li>"#,
                esc(&r.title),
                esc(&r.question),
                esc(&place_label),
                esc(status_label),
                vote_control
            ));
        }
        req_html.push_str("</ul>");
    }

    let active_props: Vec<_> = props
        .into_iter()
        .filter(|p| p.status != "rejected")
        .collect();
    let proposals_panel = if active_props.is_empty() {
        String::new()
    } else {
        let mut rows = String::new();
        for p in &active_props {
            rows.push_str(&format!(
                r#"<div class="proposal-row">
                  <div>
                    <span class="request-title">{}</span>
                    <div class="request-meta">{}</div>
                  </div>
                  <span class="pill">{}</span>
                </div>"#,
                esc(&p.title),
                esc(&title_case_slug(&p.target_slug)),
                esc(human_proposal_status(&p.status))
            ));
        }
        let props_heading = match lang {
            ReaderLang::Ja => "レビュー中のガイド改善提案",
            ReaderLang::ZhHans => "审核中的指南改进建议",
            ReaderLang::En => "Guide improvements in review",
        };
        format!(
            r#"<div class="panel">
              <h2 class="panel-title">{props_heading}</h2>
              {rows}
            </div>"#
        )
    };

    let (notice_html, prev_title, prev_question, prev_city) = match feedback {
        Some(fb) => {
            let cls = if fb.is_success {
                "notice notice-sage"
            } else {
                "notice notice-amber"
            };
            (
                format!(r#"<div class="{cls}">{}</div>"#, esc(fb.message)),
                fb.prev_title,
                fb.prev_question,
                fb.prev_city,
            )
        }
        None => (String::new(), "", "", ""),
    };

    let is_recent = sort == "recent";
    let votes_cls = if !is_recent { "active" } else { "" };
    let recent_cls = if is_recent { "active" } else { "" };
    let votes_aria = if !is_recent {
        r#" aria-current="page""#
    } else {
        ""
    };
    let recent_aria = if is_recent {
        r#" aria-current="page""#
    } else {
        ""
    };
    let csrf_input = match viewer {
        Some(v) => format!(
            r#"<input type="hidden" name="csrf_token" value="{}" />"#,
            esc(&v.csrf_token)
        ),
        None => String::new(),
    };

    let (
        req_title_lbl,
        req_title_ph,
        req_q_lbl,
        req_q_ph,
        req_q_hint,
        req_city_lbl,
        req_city_ph,
    ) = match lang {
        ReaderLang::Ja => (
            "知りたいこと",
            "例：横浜市の犬の登録と狂犬病予防注射",
            "詳細",
            "どのような手続きやルールを調べたいですか？",
            "どの言語でも記入できます。個人情報やマイナンバーは書かないでください。",
            "市区町村（任意）",
            "例：世田谷区、鎌倉市",
        ),
        ReaderLang::ZhHans => (
            "想了解的问题",
            "例如：横滨市宠物狗登记与狂犬病疫苗",
            "详细说明",
            "您遇到了什么情况，或想核实哪项规则？",
            "可用任意语言填写。请勿填写个人信息或个人编号（My Number）。",
            "市区町村（可选）",
            "例如：世田谷区、镰仓市",
        ),
        ReaderLang::En => (
            "What do you want to know?",
            "e.g. Dog registration and rabies shots in Yokohama",
            "Details",
            "What happened or what rule are you trying to check?",
            "Write in any language. Skip personal details and your My Number.",
            "City or ward (optional)",
            "e.g. Setagaya-ku, Kamakura",
        ),
    };

    let body = format!(
        r#"<section class="stack">
      <div class="page-header">
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>
      {notice_html}
      <div class="two-col">
        <div class="panel">
          <h2 class="panel-title">{suggest_title}</h2>
          <form method="POST" action="/requests" class="flow-form">
            {csrf_input}
            <div class="field">
              <label for="req-title">{req_title_lbl}</label>
              <input id="req-title" name="title" type="text" maxlength="200" required value="{prev_title}" placeholder="{req_title_ph}" />
            </div>
            <div class="field">
              <label for="req-question">{req_q_lbl}</label>
              <textarea id="req-question" name="question" rows="4" maxlength="2000" required placeholder="{req_q_ph}">{prev_question}</textarea>
              <p class="field-hint">{req_q_hint}</p>
            </div>
            <div class="field">
              <label for="req-city">{req_city_lbl}</label>
              <input id="req-city" name="city" type="text" maxlength="80" value="{prev_city}" placeholder="{req_city_ph}" />
            </div>
            <div class="form-actions">
              <button type="submit" class="btn btn-primary">{send_btn}</button>
            </div>
          </form>
        </div>

        <div class="panel">
          <div class="panel-head">
            <h2 class="panel-title">{list_title}</h2>
            <div class="segmented" role="group" aria-label="{aria_sort}">
              <a class="{votes_cls}"{votes_aria} href="/requests?sort=votes">{sort_votes}</a>
              <a class="{recent_cls}"{recent_aria} href="/requests?sort=recent">{sort_recent}</a>
            </div>
          </div>
          {req_html}
        </div>
      </div>
      {proposals_panel}
    </section>"#,
        page_title = esc(ui.requests_page_title),
        page_lead = esc(ui.requests_page_lead),
        suggest_title = esc(ui.requests_suggest_title),
        send_btn = esc(ui.requests_send_btn),
        list_title = esc(ui.requests_list_title),
        aria_sort = esc(ui.aria_sort_requests),
        sort_votes = esc(ui.requests_sort_votes),
        sort_recent = esc(ui.requests_sort_recent),
        notice_html = notice_html,
        prev_title = esc(prev_title),
        prev_question = esc(prev_question),
        prev_city = esc(prev_city),
        votes_cls = votes_cls,
        votes_aria = votes_aria,
        recent_cls = recent_cls,
        recent_aria = recent_aria,
        req_html = req_html,
        proposals_panel = proposals_panel,
    );

    Ok(layout_with_desc(
        ui.requests_page_title,
        "requests",
        "",
        "",
        viewer,
        Some(ui.requests_page_lead),
        &body,
    ))
}

pub fn render_vault_page(db: &Db, viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let _ = db;
    let vault_cta = if viewer.is_some() {
        r#"The vault currently works through the JapanHandbook desktop tool. <a href="/account">Create an API key in your account</a> to connect it."#
    } else {
        r#"The vault currently works through the JapanHandbook desktop tool. <a href="/login?next=%2Fvault">Sign in to connect your account</a> or <a href="/register?next=%2Fvault">create an account</a> to generate an API key."#
    };
    let body = r#"<section class="flow stack">
      <div class="page-header">
        <h1>Your private vault</h1>
        <p class="lead">Keep your contracts, quotes and tax papers locked with a passphrase only you know. We can&rsquo;t read them.</p>
      </div>

      <ul class="feature-list">
        <li class="feature-item">
          <div>
            <strong>Locked before it leaves your device</strong>
            <p class="meta">Files, filenames, and notes are encrypted on your computer before they are stored (the server sees only ciphertext envelopes, kind labels, sizes, and timestamps).</p>
          </div>
        </li>
        <li class="feature-item">
          <div>
            <strong>Only you hold the key</strong>
            <p class="meta">Lose the passphrase and nobody (including us) can recover it.</p>
          </div>
        </li>
        <li class="feature-item">
          <div>
            <strong>Match guides to your situation without sharing it</strong>
            <p class="meta">Check which rules and deadlines apply to your household locally, without sending personal details to our servers.</p>
          </div>
        </li>
      </ul>

      <div class="notice">
        <div>__VAULT_CTA__</div>
      </div>

      <details class="disclosure">
        <summary>Set-up instructions (technical)</summary>
        <div>
          <pre class="playbook-pre"># 1. Store an encrypted household note locally (pass API key via env/stdin; interactive passphrase prompt)
export JAPANHANDBOOK_API_KEY="YOUR_API_KEY"
japanhandbook --url https://japanhandbook.jp vault put-item \
  --kind profile_note \
  --json '{"municipality":"setagaya-ku","child_ages":[2],"homeowner":true}' \
  --passphrase-stdin

# 2. Encrypt and upload a contract or tax PDF (without secrets on argv)
printf '%s\n' "YOUR_API_KEY" "your-local-passphrase" | \
  japanhandbook --url https://japanhandbook.jp --api-key-stdin vault put-doc \
  --kind contract --file ./quote.pdf --mime application/pdf \
  --notes "Contractor quote review" \
  --passphrase-stdin

# 3. Match guides locally without sending personal details
japanhandbook match --profile-json '{"prefecture":"kanagawa","homeowner":true,"planning_solar_or_renovation":true}'</pre>
        </div>
      </details>
    </section>"#
        .replace("__VAULT_CTA__", vault_cta);

    Ok(layout(
        "Your private vault",
        "vault",
        "",
        "",
        viewer,
        &body,
    ))
}

pub fn render_login_page(
    error: Option<&str>,
    prev_email: &str,
    next: Option<&str>,
) -> ApiResult<String> {
    render_login_page_with_notice(error, None, prev_email, next)
}

pub fn render_login_page_with_notice(
    error: Option<&str>,
    notice: Option<&str>,
    prev_email: &str,
    next: Option<&str>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let mut err_html = match notice {
        Some(msg) => format!(
            r#"<div class="notice notice-sage" role="status">{}</div>"#,
            esc(msg)
        ),
        None => String::new(),
    };
    if let Some(msg) = error {
        err_html.push_str(&format!(
            r#"<div class="notice notice-vermilion" role="alert">{}</div>"#,
            esc(msg)
        ));
    }
    let next_hidden = match next.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!(r#"<input type="hidden" name="next" value="{}" />"#, esc(n)),
        None => String::new(),
    };
    let reg_href = match next.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!("/register?next={}", url_enc(n)),
        None => "/register".to_string(),
    };
    let forgot_lbl = match lang {
        ReaderLang::Ja => "パスワードをお忘れですか？",
        ReaderLang::ZhHans => "忘记密码？",
        ReaderLang::En => "Forgot password?",
    };
    let new_to_prompt = match lang {
        ReaderLang::Ja => "アカウントをお持ちでないですか？",
        ReaderLang::ZhHans => "还没有账户？",
        ReaderLang::En => "New to JapanHandbook?",
    };
    let body = format!(
        r#"<div class="auth-shell">
      <div class="panel">
        <div class="page-header">
          <h1>{title}</h1>
          <p class="lead">{lead}</p>
        </div>
        {err_html}
        <form method="POST" action="/login" class="flow-form">
          {next_hidden}
          <div class="field">
            <label for="login-email">{email_lbl}</label>
            <input id="login-email" name="email" type="email" autocomplete="email" required value="{email}" />
          </div>
          <div class="field">
            <label for="login-password">{pw_lbl}</label>
            <input id="login-password" name="password" type="password" autocomplete="current-password" required />
          </div>
          <button type="submit" class="btn btn-primary btn-block btn-lg">{sign_in_btn}</button>
        </form>
        <p class="auth-aux"><a href="/forgot-password">{forgot_lbl}</a></p>
        <p class="auth-switch">{new_to_prompt} <a href="{reg_href}">{create_lbl}</a></p>
      </div>
    </div>"#,
        title = esc(ui.auth_sign_in_title),
        lead = esc(ui.auth_sign_in_lead),
        err_html = err_html,
        next_hidden = next_hidden,
        email_lbl = esc(ui.auth_email_label),
        email = esc(prev_email),
        pw_lbl = esc(ui.auth_password_label),
        sign_in_btn = esc(ui.auth_sign_in_btn),
        forgot_lbl = esc(forgot_lbl),
        new_to_prompt = esc(new_to_prompt),
        reg_href = esc(&reg_href),
        create_lbl = esc(ui.auth_register_title),
    );
    Ok(layout(ui.auth_sign_in_title, "account", "", "", None, &body))
}

pub fn render_forgot_password_page(
    email_enabled: bool,
    reply_to: &str,
    error: Option<&str>,
    notice: Option<&str>,
    prev_email: &str,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let esc_reply_to = esc(reply_to);
    let (title, lead, submit_lbl, hint_lbl, unavailable_msg, back_lbl) = match lang {
        ReaderLang::Ja => (
            "パスワードの再設定".to_string(),
            "登録済みのメールアドレスを入力すると、1回限りの再設定リンクをお送りします。"
                .to_string(),
            "再設定リンクを送信".to_string(),
            "セキュリティのため、有効期限が切れる前にお早めにご利用ください。".to_string(),
            format!(
                "現在このサーバーでは自動パスワード再設定メールが利用できません。{esc_reply_to} までお問い合わせください。"
            ),
            "サインインに戻る".to_string(),
        ),
        ReaderLang::ZhHans => (
            "重置密码".to_string(),
            "输入您注册的电子邮箱，我们将向您发送一次性密码重置链接。".to_string(),
            "发送重置链接".to_string(),
            "出于安全考虑，重置链接仅在有限时间内有效且仅限使用一次。".to_string(),
            format!("当前服务器尚未配置密码重置邮件服务。如需帮助，请联系 {esc_reply_to}。"),
            "返回登录".to_string(),
        ),
        ReaderLang::En => (
            "Reset your password".to_string(),
            "Enter the email address on your account and we will send a single-use reset link."
                .to_string(),
            "Send reset link".to_string(),
            "Reset links expire automatically and can only be used once.".to_string(),
            format!(
                "Self-serve password reset email is not configured on this server. Please email {esc_reply_to} for help."
            ),
            "Back to sign in".to_string(),
        ),
    };

    let notice_html = match notice {
        Some(msg) => format!(
            r#"<div class="notice notice-sage" role="status">{}</div>"#,
            esc(msg)
        ),
        None => String::new(),
    };
    let err_html = match error {
        Some(msg) => format!(
            r#"<div class="notice notice-vermilion" role="alert">{}</div>"#,
            esc(msg)
        ),
        None => String::new(),
    };
    let form_action = if lang == ReaderLang::En {
        "/forgot-password".to_string()
    } else {
        format!("/forgot-password?lang={}", url_enc(lang.code()))
    };

    let main_html = if email_enabled {
        format!(
            r#"<form method="POST" action="{form_action}" class="flow-form">
          <div class="field">
            <label for="forgot-email">{email_lbl}</label>
            <input id="forgot-email" name="email" type="email" autocomplete="email" required value="{email}" />
            <p class="field-hint">{hint_lbl}</p>
          </div>
          <button type="submit" class="btn btn-primary btn-block btn-lg">{submit_lbl}</button>
        </form>"#,
            form_action = esc(&form_action),
            email_lbl = esc(ui.auth_email_label),
            email = esc(prev_email),
            hint_lbl = esc(&hint_lbl),
            submit_lbl = esc(&submit_lbl),
        )
    } else {
        format!(
            r#"<div class="notice notice-amber" role="status">{}</div>"#,
            unavailable_msg
        )
    };

    let body = format!(
        r#"<div class="auth-shell">
      <div class="panel">
        <div class="page-header">
          <h1>{title}</h1>
          <p class="lead">{lead}</p>
        </div>
        {notice_html}
        {err_html}
        {main_html}
        <p class="auth-switch"><a href="/login">{back_lbl}</a></p>
      </div>
    </div>"#,
        title = esc(&title),
        lead = esc(&lead),
        notice_html = notice_html,
        err_html = err_html,
        main_html = main_html,
        back_lbl = esc(&back_lbl),
    );

    Ok(layout(&title, "account", "", "", None, &body))
}

pub fn render_reset_password_page(
    token: Option<&str>,
    token_valid: bool,
    error: Option<&str>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let (title, lead, pw_lbl, pw_hint, confirm_lbl, submit_lbl, invalid_default, request_new_lbl, back_lbl) =
        match lang {
            ReaderLang::Ja => (
                "新しいパスワードの設定",
                "アカウント用の新しいパスワードを入力してください。",
                "新しいパスワード",
                "8文字以上で入力してください。",
                "新しいパスワード（確認）",
                "パスワードを更新",
                "このパスワード再設定リンクは無効か、すでに使用済みまたは期限切れです。",
                "新しい再設定リンクを請求する",
                "サインインに戻る",
            ),
            ReaderLang::ZhHans => (
                "设置新密码",
                "请为您的账户设置一个新密码。",
                "新密码",
                "密码长度至少需要 8 个字符。",
                "确认新密码",
                "更新密码",
                "此密码重置链接无效、已过期或已被使用。",
                "重新申请重置链接",
                "返回登录",
            ),
            ReaderLang::En => (
                "Choose a new password",
                "Enter a new password for your JapanHandbook account.",
                "New password",
                "Use at least 8 characters.",
                "Confirm new password",
                "Update password",
                "This password reset link is invalid, expired, or has already been used.",
                "Request a new reset link",
                "Back to sign in",
            ),
        };

    let clean_token = token.map(str::trim).filter(|s| !s.is_empty());
    let form_action = if lang == ReaderLang::En {
        "/reset-password".to_string()
    } else {
        format!("/reset-password?lang={}", url_enc(lang.code()))
    };
    let forgot_href = if lang == ReaderLang::En {
        "/forgot-password".to_string()
    } else {
        format!("/forgot-password?lang={}", url_enc(lang.code()))
    };
    let main_html = if token_valid {
        if let Some(tok) = clean_token {
            let err_html = match error {
                Some(msg) => format!(
                    r#"<div class="notice notice-vermilion" role="alert">{}</div>"#,
                    esc(msg)
                ),
                None => String::new(),
            };
            format!(
                r#"{err_html}
        <form method="POST" action="{form_action}" class="flow-form">
          <input type="hidden" name="token" value="{tok}" />
          <div class="field">
            <label for="reset-password">{pw_lbl}</label>
            <input id="reset-password" name="password" type="password" autocomplete="new-password" minlength="8" maxlength="128" required />
            <p class="field-hint">{pw_hint}</p>
          </div>
          <div class="field">
            <label for="reset-password-confirm">{confirm_lbl}</label>
            <input id="reset-password-confirm" name="password_confirm" type="password" autocomplete="new-password" minlength="8" maxlength="128" required />
          </div>
          <button type="submit" class="btn btn-primary btn-block btn-lg">{submit_lbl}</button>
        </form>"#,
                err_html = err_html,
                form_action = esc(&form_action),
                tok = esc(tok),
                pw_lbl = esc(pw_lbl),
                pw_hint = esc(pw_hint),
                confirm_lbl = esc(confirm_lbl),
                submit_lbl = esc(submit_lbl),
            )
        } else {
            let msg = error.unwrap_or(invalid_default);
            format!(
                r#"<div class="notice notice-vermilion" role="alert">{msg}</div>
        <p class="auth-aux"><a href="{forgot_href}">{request_new_lbl}</a></p>"#,
                msg = esc(msg),
                forgot_href = esc(&forgot_href),
                request_new_lbl = esc(request_new_lbl),
            )
        }
    } else {
        let msg = error.unwrap_or(invalid_default);
        format!(
            r#"<div class="notice notice-vermilion" role="alert">{msg}</div>
        <p class="auth-aux"><a href="{forgot_href}">{request_new_lbl}</a></p>"#,
            msg = esc(msg),
            forgot_href = esc(&forgot_href),
            request_new_lbl = esc(request_new_lbl),
        )
    };

    let body = format!(
        r#"<div class="auth-shell">
      <div class="panel">
        <div class="page-header">
          <h1>{title}</h1>
          <p class="lead">{lead}</p>
        </div>
        {main_html}
        <p class="auth-switch"><a href="/login">{back_lbl}</a></p>
      </div>
    </div>"#,
        title = esc(title),
        lead = esc(lead),
        main_html = main_html,
        back_lbl = esc(back_lbl),
    );

    Ok(layout(title, "account", "", "", None, &body))
}

pub fn render_register_page(
    error: Option<&str>,
    prev_email: &str,
    prev_name: &str,
    next: Option<&str>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let err_html = match error {
        Some(msg) => format!(
            r#"<div class="notice notice-vermilion" role="alert">{}</div>"#,
            esc(msg)
        ),
        None => String::new(),
    };
    let next_hidden = match next.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!(r#"<input type="hidden" name="next" value="{}" />"#, esc(n)),
        None => String::new(),
    };
    let login_href = match next.map(str::trim).filter(|s| !s.is_empty()) {
        Some(n) => format!("/login?next={}", url_enc(n)),
        None => "/login".to_string(),
    };
    let pw_hint = match lang {
        ReaderLang::Ja => "8文字以上で入力してください。",
        ReaderLang::ZhHans => "至少 8 个字符。",
        ReaderLang::En => "At least 8 characters.",
    };
    let already_prompt = match lang {
        ReaderLang::Ja => "すでにアカウントをお持ちですか？",
        ReaderLang::ZhHans => "已有账户？",
        ReaderLang::En => "Already have an account?",
    };
    let body = format!(
        r#"<div class="auth-shell">
      <div class="panel">
        <div class="page-header">
          <h1>{title}</h1>
          <p class="lead">{lead}</p>
        </div>
        {err_html}
        <form method="POST" action="/register" class="flow-form">
          {next_hidden}
          <div class="field">
            <label for="reg-name">{name_lbl}</label>
            <input id="reg-name" name="display_name" type="text" maxlength="120" autocomplete="name" value="{name}" placeholder="e.g. Alex" />
          </div>
          <div class="field">
            <label for="reg-email">{email_lbl}</label>
            <input id="reg-email" name="email" type="email" autocomplete="email" required value="{email}" />
          </div>
          <div class="field">
            <label for="reg-password">{pw_lbl}</label>
            <input id="reg-password" name="password" type="password" minlength="8" autocomplete="new-password" required />
            <p class="field-hint">{pw_hint}</p>
          </div>
          <button type="submit" class="btn btn-primary btn-block btn-lg">{create_btn}</button>
        </form>
        <p class="auth-switch">{already_prompt} <a href="{login_href}">{sign_in_lbl}</a></p>
      </div>
    </div>"#,
        title = esc(ui.auth_register_title),
        lead = esc(ui.auth_register_lead),
        err_html = err_html,
        next_hidden = next_hidden,
        name_lbl = esc(ui.auth_display_name_label),
        name = esc(prev_name),
        email_lbl = esc(ui.auth_email_label),
        email = esc(prev_email),
        pw_lbl = esc(ui.auth_password_label),
        pw_hint = esc(pw_hint),
        create_btn = esc(ui.auth_create_btn),
        already_prompt = esc(already_prompt),
        login_href = esc(&login_href),
        sign_in_lbl = esc(ui.auth_sign_in_title),
    );
    Ok(layout(ui.auth_register_title, "account", "", "", None, &body))
}

pub fn render_account_page(
    db: &Db,
    viewer: &ViewerSession,
    new_secret: Option<&str>,
    error: Option<&str>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let keys = auth::list_api_keys(db, &viewer.auth.user.id)?;

    let (
        page_title,
        sign_out_lbl,
        shortcuts_title,
        ask_upvote_lbl,
        suggest_edit_lbl,
        vault_lbl,
        review_queue_lbl,
        api_keys_title,
        api_keys_lead,
        copy_now_strong,
        copy_now_rest,
        no_keys_lbl,
        prefix_lbl,
        created_lbl,
        revoke_lbl,
        new_key_lbl,
        new_key_ph,
        perms_legend,
        perms_hint,
        create_key_lbl,
    ) = match lang {
        ReaderLang::Ja => (
            "アカウント",
            "ログアウト",
            "ショートカット",
            "リクエスト・投票",
            "ガイド修正を提案",
            "プライベート保管庫",
            "メンテナー承認キュー",
            "個人用 API キー",
            "デスクトップ保管庫ツールや AI エージェントを連携するための個人用キーを発行できます。",
            "新しい API キーを今すぐコピーしてください",
            "セキュリティのため、この画面を離れると二度と表示されません。",
            "有効な個人用キーはまだありません。",
            "プレフィックス",
            "作成日",
            "無効化",
            "新しいキーのラベル",
            "例：自宅PCの保管庫",
            "許可する権限",
            "デフォルトは最小権限です。保管庫の権限は必要な場合のみ選択してください。",
            "キーを作成",
        ),
        ReaderLang::ZhHans => (
            "我的账户",
            "退出登录",
            "常用快捷入口",
            "提问与投票",
            "提交指南修改建议",
            "私密保险箱",
            "维护者审核队列",
            "个人 API 密钥",
            "使用个人密钥连接 JapanHandbook 桌面保险箱工具或您自己的 AI 助手。",
            "请立即复制您的新 API 密钥",
            "出于安全原因，离开此页面后将不再显示。",
            "暂无启用中的个人密钥。",
            "前缀",
            "创建于",
            "撤销",
            "新密钥名称",
            "例如：家用电脑保险箱",
            "允许的权限范围",
            "默认遵循最小权限原则：除非手动勾选，否则不授予保险箱权限。",
            "创建密钥",
        ),
        ReaderLang::En => (
            "Your account",
            "Sign out",
            "Your shortcuts",
            "Ask us & upvote",
            "Suggest a guide edit",
            "Private vault",
            "Maintainer review queue",
            "Personal API keys",
            "Use a personal key to connect the JapanHandbook desktop vault tool or your own AI assistant.",
            "Copy your new API key now",
            "for your security it will not be shown again.",
            "No active personal keys yet.",
            "Prefix",
            "Created",
            "Revoke",
            "New key label",
            "e.g. Home laptop vault",
            "Allowed permissions",
            "Least privilege by default: vault scopes stay disabled unless selected.",
            "Create key",
        ),
    };

    let secret_html = match new_secret {
        Some(sec) => format!(
            r#"<div class="key-reveal">
              <p><strong>{copy_now_strong}</strong>: {copy_now_rest}</p>
              <input class="key-reveal-input" type="text" readonly value="{sec}" aria-label="{aria_key}" />
            </div>"#,
            copy_now_strong = esc(copy_now_strong),
            copy_now_rest = esc(copy_now_rest),
            aria_key = esc(i18n::ui(lang).aria_new_api_key),
            sec = esc(sec),
        ),
        None => String::new(),
    };
    let err_html = match error {
        Some(msg) => format!(r#"<div class="notice notice-vermilion">{}</div>"#, esc(msg)),
        None => String::new(),
    };

    let mut keys_html = String::new();
    let active_keys: Vec<_> = keys.iter().filter(|k| k.revoked_at.is_none()).collect();
    if active_keys.is_empty() {
        keys_html.push_str(&format!(r#"<div class="empty-state">{}</div>"#, esc(no_keys_lbl)));
    } else {
        keys_html.push_str(r#"<ul class="key-list">"#);
        for k in active_keys {
            let mut scope_pills = String::new();
            for s in &k.scopes {
                scope_pills.push_str(&format!(r#"<span class="pill">{}</span>"#, esc(s)));
            }
            keys_html.push_str(&format!(
                r#"<li class="key-row">
                  <div class="key-meta">
                    <strong>{name}</strong>
                    <span class="meta">{prefix_lbl} <code>{prefix}…</code> &middot; {created_lbl} {created}</span>
                    <div class="key-scopes">{scope_pills}</div>
                  </div>
                  <form method="POST" action="/account/api-keys/revoke">
                    <input type="hidden" name="csrf_token" value="{csrf}" />
                    <input type="hidden" name="key_id" value="{key_id}" />
                    <button type="submit" class="btn btn-secondary btn-sm">{revoke_lbl}</button>
                  </form>
                </li>"#,
                name = esc(&k.name),
                prefix_lbl = esc(prefix_lbl),
                prefix = esc(&k.key_prefix),
                created_lbl = esc(created_lbl),
                created = esc(k.created_at.get(..10).unwrap_or(&k.created_at)),
                scope_pills = scope_pills,
                csrf = esc(&viewer.csrf_token),
                key_id = esc(&k.id),
                revoke_lbl = esc(revoke_lbl),
            ));
        }
        keys_html.push_str("</ul>");
    }

    let review_btn = if viewer.auth.user.role == "maintainer" {
        format!(r#"<a class="btn btn-secondary" href="/review">{}</a>"#, esc(review_queue_lbl))
    } else {
        String::new()
    };
    let greeting = viewer
        .auth
        .user
        .display_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&viewer.auth.user.email);

    let body = format!(
        r#"<section class="flow stack">
      <div class="section-header">
        <div>
          <h1>{greeting}</h1>
          <p class="meta">{email}</p>
        </div>
        <form method="POST" action="/logout">
          <input type="hidden" name="csrf_token" value="{csrf}" />
          <button type="submit" class="btn btn-secondary btn-sm">{sign_out_lbl}</button>
        </form>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{shortcuts_title}</h2>
        <div class="cluster">
          <a class="btn btn-secondary" href="/requests">{ask_upvote_lbl}</a>
          <a class="btn btn-secondary" href="/contribute">{suggest_edit_lbl}</a>
          <a class="btn btn-secondary" href="/vault">{vault_lbl}</a>
          {review_btn}
        </div>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{api_keys_title}</h2>
        <p class="meta">{api_keys_lead}</p>
        {secret_html}
        {err_html}
        {keys_html}
        <form method="POST" action="/account/api-keys" class="flow-form">
          <input type="hidden" name="csrf_token" value="{csrf}" />
          <div class="field">
            <label for="key-name">{new_key_lbl}</label>
            <input id="key-name" name="name" type="text" maxlength="80" required placeholder="{new_key_ph}" />
          </div>
          <fieldset class="question">
            <legend class="field-label">{perms_legend}</legend>
            <div class="scope-grid">
              <label class="scope-option"><input type="checkbox" name="scopes" value="public:read" checked /> public:read</label>
              <label class="scope-option"><input type="checkbox" name="scopes" value="proposals:write" checked /> proposals:write</label>
              <label class="scope-option"><input type="checkbox" name="scopes" value="vault:read" /> vault:read</label>
              <label class="scope-option"><input type="checkbox" name="scopes" value="vault:write" /> vault:write</label>
            </div>
            <p class="field-hint">{perms_hint}</p>
          </fieldset>
          <div class="form-actions">
            <button type="submit" class="btn btn-primary">{create_key_lbl}</button>
          </div>
        </form>
      </div>
    </section>"#,
        greeting = esc(greeting),
        email = esc(&viewer.auth.user.email),
        csrf = esc(&viewer.csrf_token),
        sign_out_lbl = esc(sign_out_lbl),
        shortcuts_title = esc(shortcuts_title),
        ask_upvote_lbl = esc(ask_upvote_lbl),
        suggest_edit_lbl = esc(suggest_edit_lbl),
        vault_lbl = esc(vault_lbl),
        review_btn = review_btn,
        api_keys_title = esc(api_keys_title),
        api_keys_lead = esc(api_keys_lead),
        secret_html = secret_html,
        err_html = err_html,
        keys_html = keys_html,
        new_key_lbl = esc(new_key_lbl),
        new_key_ph = esc(new_key_ph),
        perms_legend = esc(perms_legend),
        perms_hint = esc(perms_hint),
        create_key_lbl = esc(create_key_lbl),
    );

    Ok(layout(
        page_title,
        "account",
        "",
        "",
        Some(viewer),
        &body,
    ))
}

pub fn render_contribute_page(
    db: &Db,
    viewer: Option<&ViewerSession>,
    target_slug: Option<&str>,
    feedback: Option<(bool, &str)>,
    prev: Option<&Value>,
) -> ApiResult<String> {
    let all_guides = guides::cached_all_guides(db)?;
    let selected_slug = prev
        .and_then(|v| v.get("target_slug"))
        .and_then(Value::as_str)
        .or(target_slug)
        .unwrap_or("");
    let prev_title = prev
        .and_then(|v| v.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let prev_details = prev
        .and_then(|v| v.get("details"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let prev_url = prev
        .and_then(|v| v.get("citation_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let prev_cit_title = prev
        .and_then(|v| v.get("citation_title"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let notice_html = match feedback {
        Some((true, msg)) => format!(r#"<div class="notice notice-sage">{}</div>"#, esc(msg)),
        Some((false, msg)) => format!(r#"<div class="notice notice-vermilion">{}</div>"#, esc(msg)),
        None => String::new(),
    };

    let form_or_signin = match viewer {
        None => {
            let next_contrib = if selected_slug.is_empty() {
                "/contribute".to_string()
            } else {
                format!("/contribute?guide={}", url_enc(selected_slug))
            };
            let next_enc = url_enc(&next_contrib);
            format!(
                r#"<div class="notice">
          <div>
            <strong>Sign in to suggest an update</strong>
            <p>Every guide edit is linked to an official government source and reviewed before publishing.</p>
            <div class="cluster">
              <a class="btn btn-primary btn-sm" href="/login?next={next_enc}">Sign in</a>
              <a class="btn btn-secondary btn-sm" href="/register?next={next_enc}">Create an account</a>
            </div>
          </div>
        </div>"#
            )
        }
        Some(v) => {
            let mut options = String::new();
            for g in all_guides.iter() {
                let sel = if g.slug == selected_slug { " selected" } else { "" };
                options.push_str(&format!(
                    r#"<option value="{}"{}>{}</option>"#,
                    esc(&g.slug),
                    sel,
                    esc(&g.title)
                ));
            }
            format!(
                r#"<form method="POST" action="/contribute" class="flow-form">
          <input type="hidden" name="csrf_token" value="{csrf}" />
          <div class="field">
            <label for="contrib-guide">Which guide needs an update?</label>
            <select id="contrib-guide" name="target_slug" required>{options}</select>
          </div>
          <div class="field">
            <label for="contrib-title">Short summary of the change</label>
            <input id="contrib-title" name="title" type="text" maxlength="200" required value="{prev_title}" placeholder="e.g. Updated 2026 bicycle fine amounts" />
          </div>
          <div class="field">
            <label for="contrib-details">What changed or should be added?</label>
            <textarea id="contrib-details" name="details" rows="5" maxlength="3000" required placeholder="Explain the updated rule, deadline or fee clearly.">{prev_details}</textarea>
            <p class="field-hint">Skip personal details and your My Number.</p>
          </div>
          <div class="field">
            <label for="contrib-url">Official source link</label>
            <input id="contrib-url" name="citation_url" type="url" required value="{prev_url}" placeholder="https://www.example.go.jp/..." />
            <p class="field-hint">Must be an official Japanese government or city website (.go.jp, .lg.jp or official public agency).</p>
          </div>
          <div class="field">
            <label for="contrib-cit-title">Source page title (optional)</label>
            <input id="contrib-cit-title" name="citation_title" type="text" maxlength="200" value="{prev_cit_title}" placeholder="e.g. National Police Agency: Bicycle Traffic Rules" />
          </div>
          <p class="field-hint">By submitting an edit, you agree to license your content contribution under CC BY-SA 4.0.</p>
          <div class="form-actions">
            <button type="submit" class="btn btn-primary btn-lg">Submit for review</button>
          </div>
        </form>"#,
                csrf = esc(&v.csrf_token),
                options = options,
                prev_title = esc(prev_title),
                prev_details = esc(prev_details),
                prev_url = esc(prev_url),
                prev_cit_title = esc(prev_cit_title),
            )
        }
    };

    let body = format!(
        r#"<div class="flow stack">
      <a class="back-link" href="/guides">&larr; All guides</a>
      <div class="page-header">
        <h1>Suggest a guide edit</h1>
        <p class="lead">Spotted an outdated rule, fee or deadline? Send an update with an official source link and a maintainer will review it.</p>
      </div>
      {notice_html}
      {form_or_signin}
    </div>"#
    );

    Ok(layout(
        "Suggest a guide edit",
        "requests",
        "",
        "",
        viewer,
        &body,
    ))
}

pub fn handle_contribute_post(
    db: &Db,
    viewer: &ViewerSession,
    body: &Value,
) -> ApiResult<String> {
    let target_slug = body
        .get("target_slug")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let details = body
        .get("details")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let citation_url = body
        .get("citation_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let citation_title = body
        .get("citation_title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Official government source");

    if target_slug.is_empty() || title.is_empty() || details.is_empty() || citation_url.is_empty() {
        return render_contribute_page(
            db,
            Some(viewer),
            Some(target_slug),
            Some((false, "Please fill in the guide, summary, details, and official source link.")),
            Some(body),
        );
    }

    let existing = match guides::get_guide_by_slug(db, target_slug) {
        Ok(g) => g,
        Err(_) => {
            return render_contribute_page(
                db,
                Some(viewer),
                None,
                Some((false, "We couldn't find that guide.")),
                Some(body),
            );
        }
    };

    let mut citations_json: Vec<Value> = existing
        .citations
        .iter()
        .map(|c| {
            json!({
                "url": c.url,
                "title": c.title,
                "language": c.language,
            })
        })
        .collect();
    if !existing.citations.iter().any(|c| c.url == citation_url) {
        citations_json.push(json!({
            "url": citation_url,
            "title": citation_title,
            "language": "ja",
        }));
    }

    let updated_body_md = format!(
        "{}\n\n### Update: {}\n- {}",
        existing.sections.body_markdown.trim_end(),
        title,
        details
    );

    let proposal_payload = json!({
        "proposal_type": "update_guide",
        "target_slug": existing.slug,
        "base_revision": existing.current_revision,
        "title": title,
        "rationale": details,
        "guide": {
            "title": existing.title,
            "summary": existing.summary,
            "category": existing.category,
            "region": existing.region,
            "scope": existing.scope,
            "topics": existing.topics,
            "japanese_terms": existing.japanese_terms,
            "sections": {
                "national_framework": existing.sections.national_framework,
                "local_lookup_playbook": existing.sections.local_lookup_playbook,
                "worked_examples": existing.sections.worked_examples,
                "common_traps": existing.sections.common_traps,
                "body_markdown": updated_body_md,
            },
            "citations": citations_json,
            "last_verified_at": today_ymd(),
        }
    });

    match proposals::create_proposal(db, &viewer.auth.user.id, &proposal_payload) {
        Ok(_) => render_contribute_page(
            db,
            Some(viewer),
            Some(target_slug),
            Some((true, "Thanks, your suggested edit is now in the review queue.")),
            None,
        ),
        Err(err) => render_contribute_page(
            db,
            Some(viewer),
            Some(target_slug),
            Some((false, &err.message)),
            Some(body),
        ),
    }
}

pub fn render_review_page(
    db: &Db,
    viewer: Option<&ViewerSession>,
    error: Option<&str>,
) -> ApiResult<String> {
    let body = match viewer {
        Some(v) if v.auth.user.role == "maintainer" => {
            let pending =
                proposals::list_proposals(db, Some("pending_review"), None, false, Some(&v.auth))?;
            let err_html = match error {
                Some(m) => format!(r#"<div class="notice notice-vermilion">{}</div>"#, esc(m)),
                None => String::new(),
            };
            let list_html = if pending.is_empty() {
                r#"<div class="empty-state">No guide updates are waiting for review right now.</div>"#
                    .to_string()
            } else {
                let mut cards = String::new();
                for p in &pending {
                    let mut cits = String::new();
                    for c in &p.citations {
                        cits.push_str(&format!(
                            r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{}</a></div>"#,
                            esc(&c.url),
                            esc(&c.title)
                        ));
                    }
                    let prop_title = p
                        .guide
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(&p.title);
                    let prop_summary = p
                        .guide
                        .get("summary")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let prop_nat = p
                        .guide
                        .pointer("/sections/national_framework")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let prop_local = p
                        .guide
                        .pointer("/sections/local_lookup_playbook")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let prop_body_raw = p
                        .guide
                        .pointer("/sections/body_markdown")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let prop_body = match prop_body_raw.char_indices().nth(1500) {
                        Some((idx, _)) => {
                            if let Some(upd_pos) = prop_body_raw.rfind("### Update:") {
                                let head_end = idx.min(upd_pos);
                                let head = prop_body_raw[..head_end].trim_end();
                                let tail_raw = &prop_body_raw[upd_pos..];
                                let tail = match tail_raw.char_indices().nth(1500) {
                                    Some((t_idx, _)) => format!("{}…", &tail_raw[..t_idx]),
                                    None => tail_raw.to_string(),
                                };
                                if head_end < upd_pos {
                                    format!("{head}…\n\n{tail}")
                                } else {
                                    format!("{head}\n\n{tail}")
                                }
                            } else {
                                format!("{}…", &prop_body_raw[..idx])
                            }
                        }
                        None => prop_body_raw.to_string(),
                    };
                    let traps_count = p
                        .guide
                        .pointer("/sections/common_traps")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    let examples_count = p
                        .guide
                        .pointer("/sections/worked_examples")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    let updated_at = esc(&p.updated_at);
                    cards.push_str(&format!(
                        r#"<div class="review-card">
                          <div class="review-meta">{} &middot; {} &middot; Submitted {}</div>
                          <h3>{}</h3>
                          <p>{}</p>
                          {cits}
                          <details class="review-preview">
                            <summary>Preview proposed guide content</summary>
                            <div class="review-preview-body">
                              <p><strong>Proposed title:</strong> {prop_title}</p>
                              <p><strong>Summary:</strong> {prop_summary}</p>
                              <p><strong>National framework:</strong> {prop_nat}</p>
                              <p><strong>Local lookup guide:</strong> {prop_local}</p>
                              <p><strong>Body markdown:</strong> {prop_body}</p>
                              <p class="meta">Worked examples: {examples_count} &middot; Common traps: {traps_count}</p>
                            </div>
                          </details>
                          <div class="review-actions">
                            <form method="POST" action="/review/{id}">
                              <input type="hidden" name="csrf_token" value="{csrf}" />
                              <input type="hidden" name="expected_updated_at" value="{updated_at}" />
                              <input type="hidden" name="action" value="approve_and_merge" />
                              <button type="submit" class="btn btn-primary btn-sm">Approve &amp; publish</button>
                            </form>
                            <form method="POST" action="/review/{id}">
                              <input type="hidden" name="csrf_token" value="{csrf}" />
                              <input type="hidden" name="expected_updated_at" value="{updated_at}" />
                              <input type="hidden" name="action" value="request_changes" />
                              <button type="submit" class="btn btn-secondary btn-sm">Request changes</button>
                            </form>
                            <form method="POST" action="/review/{id}">
                              <input type="hidden" name="csrf_token" value="{csrf}" />
                              <input type="hidden" name="expected_updated_at" value="{updated_at}" />
                              <input type="hidden" name="action" value="reject" />
                              <button type="submit" class="btn btn-secondary btn-sm">Decline</button>
                            </form>
                          </div>
                        </div>"#,
                        esc(&p.proposal_type),
                        esc(&p.target_slug),
                        esc(p.created_at.get(..10).unwrap_or(&p.created_at)),
                        esc(&p.title),
                        esc(&p.rationale),
                        cits = cits,
                        prop_title = esc(prop_title),
                        prop_summary = esc(prop_summary),
                        prop_nat = esc(prop_nat),
                        prop_local = esc(prop_local),
                        prop_body = esc(&prop_body),
                        examples_count = examples_count,
                        traps_count = traps_count,
                        updated_at = updated_at,
                        id = url_enc(&p.id),
                        csrf = esc(&v.csrf_token),
                    ));
                }
                cards
            };
            format!(
                r#"<section class="flow stack">
                  <div class="page-header">
                    <h1>Maintainer review queue</h1>
                    <p class="lead">Verify official government citations before publishing guide updates.</p>
                  </div>
                  {err_html}
                  {list_html}
                </section>"#
            )
        }
        Some(v) => format!(
            r#"<section class="flow stack">
          <div class="page-header">
            <h1>Maintainer review queue</h1>
            <p class="lead">This page is only available to signed-in maintainers.</p>
          </div>
          <div class="notice">
            <div>
              <p>You are currently signed in as <strong>{email}</strong> ({role}), which does not have maintainer permissions.</p>
              <div class="cluster">
                <a class="btn btn-secondary btn-sm" href="/account">Back to account</a>
                <form method="POST" action="/logout">
                  <input type="hidden" name="csrf_token" value="{csrf}" />
                  <button type="submit" class="btn btn-ghost btn-sm">Sign out to switch accounts</button>
                </form>
              </div>
            </div>
          </div>
        </section>"#,
            email = esc(&v.auth.user.email),
            role = esc(&v.auth.user.role),
            csrf = esc(&v.csrf_token),
        ),
        None => r#"<section class="flow stack">
          <div class="page-header">
            <h1>Maintainer review queue</h1>
            <p class="lead">This page is only available to signed-in maintainers.</p>
          </div>
          <div class="notice"><div><a href="/login?next=%2Freview">Sign in with a maintainer account</a> to review submitted updates.</div></div>
        </section>"#
            .to_string(),
    };

    Ok(layout("Review queue", "requests", "", "", viewer, &body))
}

pub fn render_developers_page(viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let body = r#"<section class="flow stack">
      <div class="page-header">
        <h1>Developers &amp; AI agents</h1>
        <p class="lead">Machine-readable endpoints, OpenAPI specification, and local encryption CLI for JapanHandbook.</p>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">Public knowledge &amp; agent endpoints</h2>
        <div class="source-item">
          <a class="source-link" href="/api/v1/agent/fact?q=Osaka&amp;format=md">GET /api/v1/agent/fact?q=...&amp;format=md</a>
          <div class="source-meta">Low-token single-call verified fact endpoint (~200 tokens, ETag/304, primary .go.jp/.lg.jp citations) for Claude, Gemini, and tool-using agents</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/llms.txt">GET /llms.txt</a>
          <div class="source-meta">Compact Markdown index of all endpoints and published Japan guides (also returned when sending Accept: text/markdown to /)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/llms-full.txt">GET /llms-full.txt</a>
          <div class="source-meta">Full concatenated Markdown corpus with YAML frontmatter and official citations</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/openapi.json">GET /openapi.json</a>
          <div class="source-meta">OpenAPI 3.1 specification</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/robots.txt">GET /robots.txt</a> &middot; <a class="source-link" href="/sitemap.xml">GET /sitemap.xml</a>
          <div class="source-meta">SEO crawler policy and XML Sitemap 0.9 covering all guides, municipal hubs, packets, and tools</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/guides">GET /api/v1/guides</a>
          <div class="source-meta">Filterable JSON or Markdown list (also supports /api/v1/guides/:slug.md and ETag/304)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/search?q=daycare">GET /api/v1/search?q=...</a>
          <div class="source-meta">Bilingual typo-tolerant search with targeted snippets, intent expansion, and related areas/packets/tools</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/areas">GET /api/v1/areas &amp; /api/v1/areas/:slug</a>
          <div class="source-meta">Ward &amp; City Hubs with city hall desks, English consultation lines, and local guide links</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/areas/compare?slugs=setagaya-ku,minato-ku">GET /api/v1/areas/compare</a>
          <div class="source-meta">Side-by-side comparison of 2–4 (or all) Ward &amp; City Hubs (?slugs=... or ?a=&amp;b=&amp;c=&amp;d=)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/packets">GET /api/v1/packets &amp; /api/v1/packets/:slug</a>
          <div class="source-meta">16 City Hall Counter Visit Packets with what to bring, steps, and Japanese counter phrases</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/tools">GET /api/v1/tools &amp; POST /api/v1/tools/*</a>
          <div class="source-meta">10 civic calculators &amp; checkers: POST /api/v1/tools/pr-points, /api/v1/tools/tax-residency, /api/v1/tools/moveout-cost, /api/v1/tools/loan-finder, /api/v1/tools/take-home, /api/v1/tools/furusato, /api/v1/tools/movein-cost, and GET|POST /api/v1/tools/mail-decoder, /api/v1/tools/medicine-checker, /api/v1/tools/form-helper</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/tools/mail-decoder?q=fuzaihyo">GET|POST /api/v1/tools/mail-decoder</a>
          <div class="source-meta">35 Japanese municipal letters, tax bills, delivery slips, and scam notices (?q=&amp;category=&amp;urgency=&amp;doc=)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/tools/medicine-checker?q=Concerta">GET|POST /api/v1/tools/medicine-checker</a>
          <div class="source-meta">47 overseas Rx &amp; OTC medications checked against MHLW NCD gram caps, bans, and Yunyu Kakunin-sho limits (?q=&amp;category=&amp;verdict=&amp;med=)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/tools/form-helper?western_year=2019&amp;month=5&amp;day=1">GET|POST /api/v1/tools/form-helper</a>
          <div class="source-meta">Exact Western/Wareki era converter (1868–2100) + field-by-field guides for 5 common Japanese government forms (?western_year=&amp;month=&amp;day=&amp;era=&amp;era_year=&amp;form=)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/phrases?q=juminhyo">GET /api/v1/phrases</a>
          <div class="source-meta">463 verified Japanese bureaucracy phrasebook flashcards with kanji, reading, romaji, and counter links (?q=&amp;category=)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/calendar">GET /api/v1/calendar &amp; GET /calendar.ics</a>
          <div class="source-meta">31 annual &amp; life-event civic deadlines (?category=&amp;kind=&amp;q=), annual RFC 5545 feed (/calendar.ics?filter=&amp;year=), and single event /calendar/event/:id.ics (?date=YYYY-MM-DD)</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/checklist?pref=tokyo&amp;mun=setagaya-ku">GET|POST /api/v1/checklist</a>
          <div class="source-meta">Zero-storage personalized household checklist matching guides, urgent deadlines, counter packets, and tools</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/api/v1/scam-check/categories">GET /api/v1/scam-check/categories &amp; /templates</a>
          <div class="source-meta">11 consumer-protection categories, Japanese objection templates, and POST /api/v1/scam-check/analyze</div>
        </div>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">AI-agent &amp; local encryption CLI (japanhandbook)</h2>
        <p class="meta">Run every JapanHandbook resource and calculator from the command line, or encrypt personal records locally before upload using a Personal API Key from <a href="/account">your account</a>.</p>
        <pre class="playbook-pre"># Search guides, areas, counter packets, phrases, calendar, and checklists
japanhandbook search "daycare setagaya"
japanhandbook guides get building-a-house-exterior-gaiko-kanto --format md
japanhandbook areas list --prefecture Tokyo
japanhandbook areas get setagaya-ku
japanhandbook areas compare --slugs setagaya-ku,minato-ku
japanhandbook packets list
japanhandbook packets get moving-in-ward-office
japanhandbook phrases --q juminhyo --category ward-office
japanhandbook calendar --category taxes --kind annual
japanhandbook calendar --ics --year 2026
japanhandbook calendar --event-id within-14-days-move-in-ward --date 2026-12-10 --ics
japanhandbook checklist --profile-json '{"prefecture":"tokyo","municipality":"setagaya-ku","years_in_japan":6,"interests":["daycare","solar"]}'

# Run civic calculators, mail decoder &amp; scam check directly from JSON
japanhandbook tools list
japanhandbook tools pr-points --payload-json '{"education":"masters","work_years":7,"annual_income_jpy":9000000,"age":34,"jlpt_level":"N1"}'
japanhandbook tools tax-residency --payload-json '{"years_in_japan_last_10_years":6,"visa_table":"table_2","overseas_assets_jpy":60000000}'
japanhandbook tools moveout-cost --payload-json '{"years_lived":5,"claimed_wallpaper_jpy":120000,"wallpaper_damage_cause":"normal_wear"}'
japanhandbook tools loan-finder --payload-json '{"purpose":"house_buy","visa_status":"work_visa_3plus","japanese_ability":"english_needed","loan_amount_jpy":50000000,"term_years":35,"quoted_apr_pct":2.8}'
japanhandbook tools take-home --payload-json '{"annual_gross_yen":6000000,"prefecture":"tokyo","employment_mode":"employee"}'
japanhandbook tools furusato --payload-json '{"mode":"quick","annual_salary_yen":7500000,"bonus_annual_yen":2000000,"already_donated_yen":50000,"municipalities_count":3}'
japanhandbook tools movein-cost --payload-json '{"monthly_rent_yen":120000,"management_fee_yen":8000,"lease_type":"standard"}'
japanhandbook tools mail-decoder --q "red envelope" --category tax-city-hall
japanhandbook tools medicine-checker --q "Concerta"
japanhandbook tools form-helper --western-year 2019 --month 5 --day 1 --form tennyu-todoke
japanhandbook scam-check --payload-json '{"category":"door_to_door_inspection","sales_channel":"door_to_door","signals":["unsolicited_free_inspection"]}'

# Zero-knowledge personal vault &amp; local matching (secrets via stdin / env / prompt)
printf '%s\n' "YOUR_API_KEY" "your-local-passphrase" | \
  japanhandbook --url https://japanhandbook.jp --api-key-stdin vault put-item \
  --kind profile_note \
  --json '{"municipality":"setagaya-ku","homeowner":true}' \
  --passphrase-stdin
japanhandbook match --profile-json '{"prefecture":"tokyo","child_ages":[2]}'</pre>
      </div>
    </section>"#;

    let deadline_count = crate::services::calendar::all_deadlines().len();
    let body = body.replace(
        "31 annual &amp; life-event civic deadlines",
        &format!("{deadline_count} annual &amp; life-event civic deadlines"),
    );

    Ok(layout(
        "Developers & AI agents",
        "developers",
        "",
        "",
        viewer,
        &body,
    ))
}

pub fn render_about_page(viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let (
        page_title,
        page_desc,
        lead,
        s1_title,
        s1_h1,
        s1_b1,
        s1_h2,
        s1_b2,
        s2_title,
        s2_h1,
        s2_b1,
        s2_h2,
        s2_b2,
        s3_title,
        s3_h1,
        s3_b1,
        s3_h2,
        s3_b2,
        s4_title,
        s4_email_lbl,
        s4_email_desc,
        s4_contrib_lbl,
        s4_contrib_desc,
        s4_req_lbl,
        s4_req_desc,
        s4_sec_lbl,
        s4_sec_desc,
        disclaimer_title,
        disclaimer_body,
    ) = match lang {
        ReaderLang::Ja => (
            "このサイトについて・編集方針と連絡先",
            "JapanHandbookの編集体制、一次情報（.go.jp / .lg.jp）の検証ルール、プライバシー保護・マイナンバー禁止方針、およびお問い合わせ先。",
            "日本に住む外国籍住民向けの手続き・暮らし情報を、日本の官公庁・自治体の一次情報に基づいて整理・検証する独立系シビックガイドです。",
            "1. 編集体制と更新ルール",
            "出典付きプルリクエストによる審査制（非Wiki型）",
            "すべての記事修正・追記は匿名で誰でも即時書き換えられるWiki形式ではなく、出典確認とメンテナー審査（/contribute → /review または GitHub Pull Request）を経て公開します。",
            "オープンソースとコンテンツライセンス",
            "ソフトウェアは Apache-2.0、解説コンテンツは CC BY-SA 4.0 ライセンスのもとで公開されています。",
            "2. 一次情報の検証と法改正・制度変更の監視",
            "官公庁・自治体・法定公開資料の一次出典を必須化",
            "各ガイド、市区町村ハブ、窓口手続きシート、各種シミュレーターの税率・控除・上限値は、.go.jp / .lg.jp または公的準政府機関の公開ページに紐づけて管理し、推測や出典不明の数値を掲載しません。",
            "毎週の自動ドリフト監視とリンク切れ検査",
            "デジタル庁の法令API（e-Gov）および関係省庁・自治体の公式ページを週次で自動点検し、リンク切れ（HTTP 404/410）や制度改正を検知しています。",
            "3. ゼロトラッキング・ゼロPII・マイナンバー厳禁方針",
            "ブラウザJavaScriptなし・サーバー非保存の計算設計",
            "厳格な CSP（script-src 'none'）によりトラッキング用スクリプトを一切読み込まず、給与・ふるさと納税・初期費用・永住ポイント等の試算入力はサーバーへ保存しません。暗号化ボルトは端末側で暗号化されます。",
            "マイナンバー（個人番号）の送信・保管を厳禁",
            "URLパス・ヘッダー・JSON・フォームを問わずマイナンバーに該当する番号や記述を検出した場合、HTTP 422（MY_NUMBER_PROHIBITED）で即時に拒否・破棄します。お問い合わせ時にも個人番号や本人確認書類は送らないでください。",
            "4. 連絡先・訂正依頼・セキュリティ報告",
            "メールでのお問い合わせ: hello@japanhandbook.jp",
            "誤りの緊急訂正、プライバシーに関するご相談、編集方針についてのご連絡窓口です。",
            "出典付きガイド修正提案（/contribute）",
            "官公庁・自治体の最新公式URLを添えて、既存ガイドの修正提案を送ることができます。",
            "取り上げてほしいテーマをリクエスト（/requests）",
            "追加してほしい手続きや疑問を共有し、住民からの要望に投票できます。",
            "セキュリティ脆弱性の報告（/.well-known/security.txt）",
            "技術的な脆弱性やセキュリティ上の懸念を発見された場合の手順を案内しています。",
            "ご利用にあたっての注意",
            "掲載内容は日本政府・自治体の公開資料を整理した一般情報であり、個別の法律・税務・在留資格に関する専門的助言ではありません。実際の申請や契約前には必ず金融機関・専門家・管轄窓口で最新条件をご確認ください。",
        ),
        ReaderLang::ZhHans => (
            "关于本站与编辑规范",
            "了解 JapanHandbook 的编辑维护机制、日本政府与自治体一次来源核验规则、隐私与个人番号禁止政策，以及纠错和安全联系渠道。",
            "面向在日外籍居民的独立公共生活手册，全部指南与计算器参数均对照日本中央省厅、地方自治体及法定公开资料核实。",
            "1. 编辑维护机制与内容规范",
            "基于一次来源审核的发布流程（非开放维基）",
            "本站不采用匿名直接改写的开放维基模式；每项指南补充或修改均须附带日本官方出处，并经由 /contribute 审核队列或 GitHub 拉取请求人工复核后方能上线。",
            "开源代码与内容双许可",
            "网站程序代码采用 Apache-2.0 许可，生活指南文本遵循 CC BY-SA 4.0 许可开放查阅。",
            "2. 一次来源核验与制度变动监测",
            "严格限定日本官方及法定权威出处",
            "所有生活指南、市区主页、窗口办事单以及薪资、故乡纳税、永住积分、租房费用和防骗自查规则，均绑定 .go.jp、.lg.jp 或准政府公共机构公开页面，严禁凭空编造税率或法定期限。",
            "每周自动法规漂移与死链检查",
            "自动化监测任务每周比对日本数字厅法令接口与相关省厅页面变化，并校验有效链接，及时发现 404 失效地址与税制、签证门槛调整。",
            "3. 零追踪、零个人敏感信息与严禁个人番号政策",
            "无浏览器脚本、计算数据不落库",
            "全站执行严苛内容安全策略（禁用脚本），不加载第三方追踪代码；各类计算器与清单填写内容不会保存在服务器中，私人保险库亦仅在本地客户端加密。",
            "严格禁止提交或存储个人番号",
            "任何请求路径、请求头、JSON 数据或表单内容中只要包含个人番号相关数字或字段，系统均会立即以 HTTP 422 拦截拒绝。联系我们时也请勿发送个人番号或证件影像。",
            "4. 联系渠道、纠错建议与安全报告",
            "编辑与紧急纠错邮箱：hello@japanhandbook.jp",
            "用于紧急内容纠错、隐私咨询、版权声明或编辑团队联络。",
            "提交带官方出处的指南修订（/contribute）",
            "附带日本中央或地方政府最新链接，直接提交指南修订建议。",
            "提交新主题与居民提问（/requests）",
            "分享需要补充的日本生活难题，或为高关注议题投票。",
            "安全漏洞披露规范（/.well-known/security.txt）",
            "查阅安全问题报告邮箱与协调披露说明。",
            "重要声明",
            "本站提供基于公开官方资料整理的一般性实用信息，不构成正式法律、税务或签证代理意见；涉及具体贷款、合同签署与申报，请以金融机构、执业专业人士及管辖役所窗口最新规定为准。",
        ),
        ReaderLang::En => (
            "About, editorial policy & contact",
            "How JapanHandbook is maintained, how guides and calculators are verified against official .go.jp and .lg.jp sources, zero-PII & My Number policy, and how to contact us.",
            "An independent, open-source civic handbook for foreign residents in Japan, checked against official Japanese national and municipal government sources.",
            "1. Editorial stewardship",
            "Reviewed Pull-Request model (non-wiki)",
            "JapanHandbook does not allow anonymous, unreviewed wiki edits. Every new guide or update requires primary Japanese government citations and passes review through /contribute → /review or a public GitHub Pull Request before publishing.",
            "Dual open-source licensing",
            "Software source code is licensed under Apache-2.0, and civic reference content is licensed under CC BY-SA 4.0.",
            "2. Primary-source verification & drift monitoring",
            "Strict .go.jp, .lg.jp & statutory citations",
            "Every guide, ward hub, City Hall counter packet, and calculator parameter is tied to live-verified official Japanese government or primary institutional disclosures. Rates, brackets, and deadlines are never invented.",
            "Automated weekly statutory drift & link checks",
            "Automated monitors check Japan Digital Agency e-Gov Law API revisions and official agency pages weekly, alongside live HTTP link verification, so broken links (404/410) and annual tax or visa revisions are caught quickly.",
            "3. Zero tracking, zero PII & My Number prohibition",
            "Zero browser JavaScript & stateless tools",
            "Enforced via Content-Security-Policy (script-src 'none'), with no analytics scripts or third-party trackers. Calculator, scam check, and household checklist inputs are not stored server-side; Personal Vault items are encrypted locally before upload.",
            "Strict My Number prohibition (HTTP 422)",
            "Requests matching My Number (個人番号) patterns in paths, headers, JSON, or HTML forms are rejected immediately with HTTP 422 MY_NUMBER_PROHIBITED and never logged or stored. Never send your My Number or ID scans in messages.",
            "4. Contact, corrections & security",
            "Direct contact: hello@japanhandbook.jp",
            "Reach the editorial team for urgent error reports, privacy requests, licensing questions, or general inquiries.",
            "Suggest a cited correction (/contribute)",
            "Propose an edit to any guide with an official Japanese government source URL for review.",
            "Request a topic or ask a question (/requests)",
            "Ask about an uncovered resident procedure or upvote existing resident requests.",
            "Report a security vulnerability (/.well-known/security.txt)",
            "Follow our RFC 9116 disclosure policy for reporting security issues.",
            "General information notice",
            "Content on JapanHandbook is general civic information summarizing public Japanese sources, not individualized legal, tax, or immigration advice. Always verify current terms directly with the relevant lender, agency, or City Hall counter.",
        ),
    };

    let body = format!(
        r#"<section class="flow stack">
      <div class="page-header">
        <h1>{page_title}</h1>
        <p class="lead">{lead}</p>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{s1_title}</h2>
        <div class="source-item">
          <strong>{s1_h1}</strong>
          <div class="source-meta">{s1_b1}</div>
        </div>
        <div class="source-item">
          <strong>{s1_h2}</strong>
          <div class="source-meta">{s1_b2}</div>
        </div>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{s2_title}</h2>
        <div class="source-item">
          <strong>{s2_h1}</strong>
          <div class="source-meta">{s2_b1}</div>
        </div>
        <div class="source-item">
          <strong>{s2_h2}</strong>
          <div class="source-meta">{s2_b2}</div>
        </div>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{s3_title}</h2>
        <div class="source-item">
          <strong>{s3_h1}</strong>
          <div class="source-meta">{s3_b1}</div>
        </div>
        <div class="source-item">
          <strong>{s3_h2}</strong>
          <div class="source-meta">{s3_b2}</div>
        </div>
      </div>

      <div class="panel stack">
        <h2 class="panel-title">{s4_title}</h2>
        <div class="source-item">
          <a class="source-link" href="mailto:hello@japanhandbook.jp">{s4_email_lbl}</a>
          <div class="source-meta">{s4_email_desc}</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/contribute">{s4_contrib_lbl}</a>
          <div class="source-meta">{s4_contrib_desc}</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/requests">{s4_req_lbl}</a>
          <div class="source-meta">{s4_req_desc}</div>
        </div>
        <div class="source-item">
          <a class="source-link" href="/.well-known/security.txt">{s4_sec_lbl}</a>
          <div class="source-meta">{s4_sec_desc}</div>
        </div>
      </div>

      <div class="notice">
        <div>
          <strong>{disclaimer_title}</strong>
          <p>{disclaimer_body}</p>
        </div>
      </div>
    </section>"#,
        page_title = esc(page_title),
        lead = esc(lead),
        s1_title = esc(s1_title),
        s1_h1 = esc(s1_h1),
        s1_b1 = esc(s1_b1),
        s1_h2 = esc(s1_h2),
        s1_b2 = esc(s1_b2),
        s2_title = esc(s2_title),
        s2_h1 = esc(s2_h1),
        s2_b1 = esc(s2_b1),
        s2_h2 = esc(s2_h2),
        s2_b2 = esc(s2_b2),
        s3_title = esc(s3_title),
        s3_h1 = esc(s3_h1),
        s3_b1 = esc(s3_b1),
        s3_h2 = esc(s3_h2),
        s3_b2 = if lang == ReaderLang::En {
            esc(s3_b2).replace("個人番号", r#"<span lang="ja">個人番号</span>"#)
        } else {
            esc(s3_b2)
        },
        s4_title = esc(s4_title),
        s4_email_lbl = esc(s4_email_lbl),
        s4_email_desc = esc(s4_email_desc),
        s4_contrib_lbl = esc(s4_contrib_lbl),
        s4_contrib_desc = esc(s4_contrib_desc),
        s4_req_lbl = esc(s4_req_lbl),
        s4_req_desc = esc(s4_req_desc),
        s4_sec_lbl = esc(s4_sec_lbl),
        s4_sec_desc = esc(s4_sec_desc),
        disclaimer_title = esc(disclaimer_title),
        disclaimer_body = esc(disclaimer_body),
    );

    Ok(layout_with_desc(
        page_title,
        "",
        "",
        "",
        viewer,
        Some(page_desc),
        &body,
    ))
}


pub fn render_areas_index_page(
    pref_filter: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let all = areas::all_areas();
    let active_pref = pref_filter
        .map(str::trim)
        .filter(|p| !p.is_empty() && areas::area_prefectures().iter().any(|ap| ap.eq_ignore_ascii_case(p)));
    let filtered = areas::list_areas_by_prefecture(active_pref);

    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all_active = if active_pref.is_none() {
        r#" active" aria-current="page"#
    } else {
        ""
    };
    let mut chips = format!(
        r#"<a class="filter-chip{all_active}" href="/areas">{} ({})</a>"#,
        esc(ui.filter_all),
        all.len()
    );
    for pref in areas::area_prefectures() {
        let count = all
            .iter()
            .filter(|a| a.prefecture.eq_ignore_ascii_case(pref))
            .count();
        let cls = if active_pref.map(|p| p.eq_ignore_ascii_case(pref)).unwrap_or(false) {
            r#" active" aria-current="page"#
        } else {
            ""
        };
        chips.push_str(&format!(
            r#"<a class="filter-chip{cls}" href="/areas?pref={}">{} ({count})</a>"#,
            url_enc(pref),
            esc(localized_prefecture_label(pref, lang))
        ));
    }

    let active_city = areas::current_reader_city();
    let return_path = match active_pref {
        Some(pref) => format!("/areas?pref={}", url_enc(pref)),
        None => "/areas".to_string(),
    };
    let return_enc = url_enc(&return_path);

    let saved_banner = match active_city {
        Some(saved) => {
            let banner_copy = match lang {
                ReaderLang::ZhHans => format!(
                    r#"您已保存的城市为 <strong>{}</strong>。本地指南搜索、市区役所信息、税后薪资费率与个人清单将自动预填。"#,
                    esc(localized_area_pill_name(saved, lang, false)),
                ),
                ReaderLang::Ja => format!(
                    r#"設定中の市区町村は <strong>{}</strong> です。自治体検索、役所窓口情報、協会けんぽ料率、チェックリストに自動反映されます。"#,
                    esc(&saved.japanese_name),
                ),
                ReaderLang::En => format!(
                    r#"Your saved city is <strong>{}</strong> (<span lang="ja">{}</span>). Local guide searches, City Hall details, take-home tax rates, and your checklist pre-fill automatically."#,
                    esc(&saved.name),
                    esc(&saved.japanese_name),
                ),
            };
            format!(
                r#"<div class="notice notice-sage">
              <div class="saved-city-banner">
                <span>{banner_copy}</span>
                <div class="cluster">
                  <a class="btn btn-secondary btn-sm" href="/areas/{}">{view_lbl}</a>
                  <a class="btn btn-ghost btn-sm" href="/set-city?city=clear&amp;next={}" rel="nofollow">{clr_lbl}</a>
                </div>
              </div>
            </div>"#,
                url_enc(&saved.slug),
                return_enc,
                view_lbl = esc(ui.areas_view_hub),
                clr_lbl = esc(ui.footer_city_clear),
            )
        }
        None => String::new(),
    };

    let mut cards = String::new();
    for a in &filtered {
        let area_tr = i18n::localized_area_content(&a.slug, lang);
        let area_name = area_tr
            .map(|t| t.name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&a.name);
        let area_pref = area_tr
            .map(|t| t.prefecture.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| localized_prefecture_label(&a.prefecture, lang));
        let area_summary = area_tr
            .map(|t| t.summary.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&a.summary);
        let jp_sub_html = if lang == ReaderLang::En {
            format!(r#"<div class="area-jp" lang="ja">{}</div>"#, esc(&a.japanese_name))
        } else {
            String::new()
        };
        let is_saved = active_city.is_some_and(|c| c.slug == a.slug);
        let slug_enc = url_enc(&a.slug);
        let city_action_html = if is_saved {
            format!(r#"<span class="pill pill-sage">{}</span>"#, esc(ui.areas_saved_city))
        } else {
            format!(
                r#"<a class="area-city-action" href="/set-city?city={slug_enc}&amp;next={return_enc}" rel="nofollow"><svg class="area-city-pin" viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 10c0 6.5-8 12-8 12s-8-5.5-8-12a8 8 0 0 1 16 0z"/><circle cx="12" cy="10" r="2.6"/></svg>{}</a>"#,
                esc(ui.areas_set_city),
            )
        };
        let area_svg = crate::web_ui_visuals::area_skyline_svg(&a.slug, &a.prefecture);
        cards.push_str(&format!(
            r#"<article class="area-card">
              <a class="area-card-link" href="/areas/{slug_enc}">
                <div class="stationery-head">
                  {area_svg}
                  <span class="pill">{}</span>
                </div>
                <div class="stationery-body">
                  <span class="area-name">{}</span>
                  {jp_sub_html}
                  <p class="area-summary">{}</p>
                </div>
              </a>
              <div class="area-card-footer">
                {city_action_html}
              </div>
            </article>"#,
            esc(area_pref),
            esc(area_name),
            esc(area_summary),
        ));
    }

    let body = format!(
        r#"<section class="stack">
      <div class="page-header">
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>
      {saved_banner}
      <div class="areas-toolbar">
        <nav class="filter-bar" aria-label="{aria_pref}">{chips}</nav>
        <a class="btn btn-secondary btn-sm" href="/areas/compare">{cmp_btn} &rarr;</a>
      </div>
      <div class="area-grid">{cards}</div>
    </section>"#,
        page_title = esc(ui.areas_page_title),
        page_lead = esc(ui.areas_page_lead),
        aria_pref = esc(ui.aria_filter_prefecture),
        cmp_btn = esc(ui.areas_compare_btn),
    );

    Ok(layout_with_desc(
        ui.areas_page_title,
        "areas",
        "",
        "",
        viewer,
        Some(ui.areas_page_lead),
        &body,
    ))
}

fn render_phone_link(phone: &str) -> String {
    let trimmed = phone.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tel_digits: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '#'))
        .collect();
    if tel_digits.len() >= 3 {
        format!(
            r#"<a class="desk-phone" href="tel:{}">{}</a>"#,
            esc(&tel_digits),
            esc(trimmed)
        )
    } else {
        format!(r#"<span class="desk-row">{}</span>"#, esc(trimmed))
    }
}

pub fn render_area_detail_page(slug: &str, viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let area = areas::find_area(slug).ok_or_else(|| ApiError::not_found("Area not found"))?;
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let area_tr = i18n::localized_area_content(&area.slug, lang);
    let checked_date = human_date(&area.last_verified_at);

    let area_name = area_tr
        .map(|t| t.name.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.name);
    let area_pref = area_tr
        .map(|t| t.prefecture.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| localized_prefecture_label(&area.prefecture, lang));
    let area_summary = area_tr
        .map(|t| t.summary.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.summary);
    let ch_name = area_tr
        .map(|t| t.city_hall_name.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.city_hall.name);
    let ch_addr = area_tr
        .map(|t| t.city_hall_address.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.city_hall.address);
    let ch_hours = area_tr
        .map(|t| t.city_hall_hours.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.city_hall.hours);
    let en_name = area_tr
        .map(|t| t.english_support_name.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.english_support.name);
    let en_details = area_tr
        .map(|t| t.english_support_details.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&area.english_support.details);

    let mut highlights_html = String::new();
    for (idx, h) in area.highlights.iter().enumerate() {
        let h_tr = area_tr.and_then(|t| t.highlights.get(idx));
        let topic = h_tr
            .map(|x| x.topic.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&h.topic);
        let summary = h_tr
            .map(|x| x.summary.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&h.summary);
        highlights_html.push_str(&format!(
            r#"<a class="highlight-card" href="/guides/{}">
              <span class="highlight-topic">{}</span>
              <span class="highlight-summary">{}</span>
            </a>"#,
            url_enc(&h.guide_slug),
            esc(topic),
            esc(summary),
        ));
    }

    let mut citations_html = String::new();
    for (idx, c) in area.citations.iter().enumerate() {
        let title = area_tr
            .and_then(|t| t.citation_titles.get(idx))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&c.title);
        citations_html.push_str(&format!(
            r#"<div class="source-item">
              <a class="source-link" href="{}" target="_blank" rel="noopener">{}</a>
              <div class="source-meta">{} &middot; {}</div>
            </div>"#,
            esc(&c.url),
            esc(title),
            esc(human_authority(&c.authority_type)),
            esc(human_language(&c.language)),
        ));
    }

    let slug_enc = url_enc(&area.slug);
    let pref_lower = url_enc(&area.prefecture.to_ascii_lowercase());
    let next_detail_enc = url_enc(&format!("/areas/{}", area.slug));
    let is_saved_city = areas::current_reader_city().is_some_and(|c| c.slug == area.slug);
    let my_city_cta = if is_saved_city {
        format!(
            r#"<span class="pill pill-sage">{saved_lbl}</span>
          <a class="btn btn-ghost btn-sm" href="/set-city?city=clear&amp;next={next_detail_enc}" rel="nofollow">{clr_lbl}</a>"#,
            saved_lbl = esc(ui.areas_saved_city),
            clr_lbl = esc(ui.footer_city_clear),
        )
    } else {
        format!(
            r#"<a class="btn btn-primary btn-sm" href="/set-city?city={slug_enc}&amp;next={next_detail_enc}" rel="nofollow">{set_lbl}</a>"#,
            set_lbl = esc(ui.areas_set_city),
        )
    };
    let cta_body = match lang {
        ReaderLang::Ja => "持ち物チェックリストと窓口で見せる日本語フレーズを印刷・保存して持参できます。",
        ReaderLang::ZhHans => "带上可打印的材料清单和窗口出示日语短语前往办理。",
        ReaderLang::En => "Bring a printable checklist and Japanese phrases to show at the counter.",
    };
    let jp_sub_html = if lang == ReaderLang::En {
        format!(r#"<div class="domain-jp" lang="ja">{}</div>"#, esc(&area.japanese_name))
    } else {
        String::new()
    };

    let body = format!(
        r#"<section class="stack">
      <nav class="breadcrumb" aria-label="{aria_breadcrumb}">
        <a href="/areas">{nav_areas}</a>
        <span aria-hidden="true">/</span>
        <a href="/areas?pref={pref_enc}">{pref}</a>
        <span class="muted">&middot; {checked_lbl} <time datetime="{checked_iso}">{checked_date}</time></span>
      </nav>

      <div class="page-header">
        <h1>{name}</h1>
        {jp_sub_html}
        <p class="lead">{summary}</p>
        <div class="cluster area-actions">
          {my_city_cta}
          <a class="btn btn-secondary btn-sm" href="/areas/compare?a={slug_enc}">{cmp_lbl} &rarr;</a>
          <a class="btn btn-secondary btn-sm" href="/checklist?pref={pref_lower}&amp;mun={slug_enc}">{chk_lbl} &rarr;</a>
        </div>
      </div>

      <div class="desk-grid">
        <div class="desk-card">
          <h2 class="desk-title">{ch_title}</h2>
          <p class="desk-row"><strong>{ch_name}</strong></p>
          <p class="desk-row">{ch_addr}</p>
          <p class="desk-row">{ch_hours}</p>
          {ch_phone}
        </div>
        <div class="desk-card">
          <h2 class="desk-title">{en_title}</h2>
          <p class="desk-row"><strong>{en_name}</strong></p>
          <p class="desk-row">{en_details}</p>
          {en_phone}
        </div>
      </div>

      <div>
        <div class="section-header">
          <h2>{local_title}</h2>
        </div>
        <div class="highlight-grid">{highlights_html}</div>
      </div>

      <a class="cta-card" href="/packets">
        <span class="cta-card-icon" aria-hidden="true">{CTA_ICON_PACKETS}</span>
        <span class="cta-card-text">
          <span class="cta-card-title">{cta_title}</span>
          <span class="cta-card-body">{cta_body}</span>
        </span>
      </a>

      <div class="panel">
        <h2 class="panel-title">{sources_title}</h2>
        {citations_html}
      </div>
    </section>"#,
        nav_areas = esc(ui.nav_areas),
        aria_breadcrumb = esc(ui.aria_breadcrumb),
        pref_enc = url_enc(&area.prefecture),
        pref = esc(area_pref),
        checked_lbl = esc(ui.checked_prefix),
        checked_iso = esc(&area.last_verified_at),
        checked_date = esc(&checked_date),
        name = esc(area_name),
        jp_sub_html = jp_sub_html,
        summary = esc(area_summary),
        cmp_lbl = esc(ui.footer_link_compare),
        chk_lbl = esc(ui.journey_build_checklist_btn),
        ch_title = esc(ui.areas_city_hall),
        ch_name = esc(ch_name),
        ch_addr = esc(ch_addr),
        ch_hours = esc(ch_hours),
        ch_phone = render_phone_link(&area.city_hall.phone),
        en_title = esc(ui.areas_english_support),
        en_name = esc(en_name),
        en_details = esc(en_details),
        en_phone = render_phone_link(&area.english_support.phone),
        local_title = esc(ui.areas_local_services),
        cta_title = esc(ui.guide_rail_city_hall_title),
        cta_body = esc(cta_body),
        sources_title = esc(ui.guide_official_sources),
        highlights_html = highlights_html,
        citations_html = citations_html,
    );

    let area_seo_title = match lang {
        ReaderLang::Ja => format!("{area_name}の役所窓口・英語相談・生活手続きガイド"),
        ReaderLang::ZhHans => format!("{area_name}役所窗口、外语咨询与生活手续指南"),
        ReaderLang::En => {
            if area_name.ends_with(" City") {
                format!("{area_name} Hall, Resident Services & Local Guide")
            } else if area_name.ends_with(" Ward") {
                format!("{area_name} Office, Resident Services & Local Guide")
            } else {
                format!("{area_name} City Hall, Resident Services & Local Guide")
            }
        }
    };

    Ok(layout_with_desc(
        &area_seo_title,
        "areas",
        "",
        "",
        viewer,
        Some(area_summary),
        &body,
    ))
}

pub fn render_packets_index_page(viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let all = packets::all_packets();
    let mut cards = String::new();
    for p in all {
        let pkt_tr = i18n::localized_packet_content(&p.slug, lang);
        let title = pkt_tr
            .map(|t| t.title.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| i18n::localized_packet_title(&p.slug, lang))
            .unwrap_or(&p.title);
        let deadline = pkt_tr
            .map(|t| t.deadline.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&p.deadline);
        let fee = pkt_tr
            .map(|t| t.typical_fee.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&p.typical_fee);
        let jp_title = if lang == ReaderLang::En {
            p.japanese_title.as_str()
        } else {
            ""
        };
        let href = format!("/packets/{}", url_enc(&p.slug));
        cards.push_str(&crate::web_ui_visuals::render_packet_card(
            &href,
            &p.slug,
            title,
            jp_title,
            deadline,
            fee,
        ));
    }

    let packets_lead = format!("{} {}", all.len(), ui.packets_lead_suffix);
    let body = format!(
        r#"<section class="stack">
      <a class="back-link" href="/tools">&larr; {}</a>
      <div class="page-header">
        <h1>{}</h1>
        <p class="lead">{}</p>
      </div>
      <div class="packet-grid">{cards}</div>
    </section>"#,
        esc(ui.back_all_tools),
        esc(ui.packets_page_title),
        esc(&packets_lead),
    );

    Ok(layout_with_desc(
        ui.packets_page_title,
        "tools",
        "",
        "",
        viewer,
        Some(&packets_lead),
        &body,
    ))
}

pub fn render_packet_detail_page(slug: &str, viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let pkt = packets::find_packet(slug)
        .ok_or_else(|| ApiError::not_found("Counter packet not found"))?;
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let pkt_tr = i18n::localized_packet_content(&pkt.slug, lang);
    let checked_date = human_date(&pkt.last_verified_at);

    let pkt_title = pkt_tr
        .map(|t| t.title.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| i18n::localized_packet_title(&pkt.slug, lang))
        .unwrap_or(&pkt.title);
    let where_to_go = pkt_tr
        .map(|t| t.where_to_go.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&pkt.where_to_go);
    let deadline = pkt_tr
        .map(|t| t.deadline.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&pkt.deadline);
    let typical_fee = pkt_tr
        .map(|t| t.typical_fee.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&pkt.typical_fee);
    let estimated_time = pkt_tr
        .map(|t| t.estimated_time.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&pkt.estimated_time);

    let active_bring: &[String] = pkt_tr
        .filter(|t| !t.what_to_bring.is_empty())
        .map(|t| t.what_to_bring.as_slice())
        .unwrap_or(pkt.what_to_bring.as_slice());
    let mut bring_html = String::new();
    for item in active_bring {
        bring_html.push_str(&format!(
            r#"<label class="bring-item"><input type="checkbox" /><span>{}</span></label>"#,
            esc(item)
        ));
    }

    let active_steps: &[String] = pkt_tr
        .filter(|t| !t.steps.is_empty())
        .map(|t| t.steps.as_slice())
        .unwrap_or(pkt.steps.as_slice());
    let mut steps_html = String::new();
    for step in active_steps {
        steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(step)));
    }

    let mut phrases_html = String::new();
    for (idx, ph) in pkt.counter_phrases.iter().enumerate() {
        let situation = pkt_tr
            .and_then(|t| t.phrase_situations.get(idx))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&ph.situation);
        let romaji_html = if matches!(lang, ReaderLang::Ja | ReaderLang::ZhHans) {
            String::new()
        } else {
            format!(r#"<div class="phrase-romaji">{}</div>"#, esc(&ph.romaji))
        };
        phrases_html.push_str(&format!(
            r#"<div class="phrase-card">
              <span class="phrase-situation">{}</span>
              <p class="phrase-jp" lang="ja">「{}」</p>
              <div class="phrase-reading" lang="ja">{}</div>
              {romaji_html}
            </div>"#,
            esc(situation),
            esc(&ph.japanese),
            esc(&ph.reading),
        ));
    }

    let active_watch: &[String] = pkt_tr
        .filter(|t| !t.watch_out.is_empty())
        .map(|t| t.watch_out.as_slice())
        .unwrap_or(pkt.watch_out.as_slice());
    let mut watch_html = String::new();
    for w in active_watch {
        if let Some((head, rest)) = i18n::split_colon_title(w) {
            watch_html.push_str(&format!(
                r#"<div class="trap-card"><strong class="trap-title">{}</strong><span class="trap-body">{}</span></div>"#,
                esc(head),
                esc(rest)
            ));
        } else {
            watch_html.push_str(&format!(
                r#"<div class="trap-card"><span class="trap-body">{}</span></div>"#,
                esc(w)
            ));
        }
    }

    let mut citations_html = String::new();
    for (idx, c) in pkt.citations.iter().enumerate() {
        let title = pkt_tr
            .and_then(|t| t.citation_titles.get(idx))
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&c.title);
        citations_html.push_str(&format!(
            r#"<div class="source-item">
              <a class="source-link" href="{}" target="_blank" rel="noopener">{}</a>
              <div class="source-meta">{} &middot; {}</div>
            </div>"#,
            esc(&c.url),
            esc(title),
            esc(human_authority(&c.authority_type)),
            esc(human_language(&c.language)),
        ));
    }

    let print_tip = match lang {
        ReaderLang::Ja => "ヒント：ブラウザの「印刷」または「PDFとして保存」で窓口に持参できるほか、スマホ画面でチェックを入れながら確認できます。",
        ReaderLang::ZhHans => "提示：可使用浏览器的“打印”或“另存为 PDF”带到窗口，或在手机上逐项勾选。",
        ReaderLang::En => "Tip: Use your browser\u{2019}s Print or Save as PDF to bring this sheet to the counter, or tick items off on your phone.",
    };
    let read_full_sub = match lang {
        ReaderLang::Ja => "全国ルール・自治体の実例・公式リンクの完全版を見る。",
        ReaderLang::ZhHans => "查看完整全国规则、地方实务案例与官方链接。",
        ReaderLang::En => "See complete rules, local worked examples, and official links.",
    };

    let body = format!(
        r#"<section class="stack">
      <div class="no-print">
        <nav class="breadcrumb" aria-label="{aria_breadcrumb}">
          <a href="/packets">{packets_lbl}</a>
          <span aria-hidden="true">/</span>
          <span>{title}</span>
          <span class="muted">&middot; {checked_lbl} <time datetime="{checked_iso}">{checked_date}</time></span>
        </nav>
        <p class="packet-print-tip">{print_tip}</p>
      </div>

      <article class="packet-sheet">
        <h1>{title}</h1>
        {pkt_jp_html}

        <div class="fact-strip">
          <div class="fact-item">
            <span class="fact-label">{where_lbl}</span>
            <span class="fact-value">{where_to_go}</span>
          </div>
          <div class="fact-item">
            <span class="fact-label">{deadline_lbl}</span>
            <span class="fact-value">{deadline}</span>
          </div>
          <div class="fact-item">
            <span class="fact-label">{fee_lbl}</span>
            <span class="fact-value">{fee}</span>
          </div>
          <div class="fact-item">
            <span class="fact-label">{est_lbl}</span>
            <span class="fact-value">{est_time}</span>
          </div>
        </div>

        <section class="result-section">
          <h2>{bring_lbl}</h2>
          <div class="bring-list">{bring_html}</div>
        </section>

        <section class="result-section">
          <h2>{steps_lbl}</h2>
          <ol class="steps-list">{steps_html}</ol>
        </section>

        <section class="result-section">
          <h2>{phrases_lbl}</h2>
          <div class="phrase-list">{phrases_html}</div>
        </section>

        <section class="result-section">
          <h2>{watch_lbl}</h2>
          {watch_html}
        </section>
      </article>

      <div class="no-print stack">
        <a class="cta-card cta-card-guide" href="/guides/{guide_slug}">
          <span class="cta-card-icon" aria-hidden="true">{CTA_ICON_BOOK}</span>
          <span class="cta-card-text">
            <span class="cta-card-title">{read_full_lbl}</span>
            <span class="cta-card-body">{read_full_sub}</span>
          </span>
        </a>
        <details class="disclosure">
          <summary>{sources_lbl}</summary>
          <div>{citations_html}</div>
        </details>
      </div>
    </section>"#,
        packets_lbl = esc(ui.footer_link_packets),
        aria_breadcrumb = esc(ui.aria_breadcrumb),
        title = esc(pkt_title),
        checked_lbl = esc(ui.checked_prefix),
        checked_iso = esc(&pkt.last_verified_at),
        checked_date = esc(&checked_date),
        print_tip = esc(print_tip),
        pkt_jp_html = if lang == ReaderLang::Ja || pkt_title.trim() == pkt.japanese_title.trim() {
            String::new()
        } else {
            format!(r#"<p class="packet-jp" lang="ja">{}</p>"#, esc(&pkt.japanese_title))
        },
        where_lbl = esc(ui.packet_where_to_go),
        where_to_go = esc(where_to_go),
        deadline_lbl = esc(ui.packet_deadline),
        deadline = esc(deadline),
        fee_lbl = esc(ui.packet_fee),
        fee = esc(typical_fee),
        est_lbl = esc(ui.packet_est_time),
        est_time = esc(estimated_time),
        bring_lbl = esc(ui.packet_what_to_bring),
        bring_html = bring_html,
        steps_lbl = esc(ui.guide_step_by_step),
        steps_html = steps_html,
        phrases_lbl = esc(ui.packet_phrases_title),
        phrases_html = phrases_html,
        watch_lbl = esc(ui.guide_watch_out),
        watch_html = watch_html,
        guide_slug = url_enc(&pkt.related_guide_slug),
        read_full_lbl = esc(ui.packet_read_full_guide),
        read_full_sub = esc(read_full_sub),
        sources_lbl = esc(ui.guide_official_sources),
        citations_html = citations_html,
    );

    let packet_seo_title = match lang {
        ReaderLang::Ja if !pkt_title.contains("持ち物") && pkt_title.chars().count() <= 28 => {
            if pkt_title.contains('（') || pkt_title.contains('(') {
                format!("{pkt_title}｜持ち物・手順")
            } else {
                format!("{pkt_title}（持ち物・手順）")
            }
        }
        ReaderLang::ZhHans if !pkt_title.contains("材料") && pkt_title.chars().count() <= 24 => {
            if pkt_title.contains('（') || pkt_title.contains('(') {
                format!("{pkt_title}｜所需材料与步骤")
            } else {
                format!("{pkt_title}（所需材料与步骤）")
            }
        }
        ReaderLang::En if pkt_title.chars().count() <= 48 => {
            format!("{pkt_title}: Checklist & Steps")
        }
        ReaderLang::En if pkt_title.chars().count() <= 58 => {
            format!("{pkt_title}: Checklist")
        }
        _ => pkt_title.to_string(),
    };
    let bring_count = active_bring.len();
    let step_count = active_steps.len();
    let phrase_count = pkt.counter_phrases.len();
    let packet_summary = match lang {
        ReaderLang::Ja => format!(
            "{pkt_title}の持ち物リスト（全{bring_count}点）・{step_count}ステップの手順・窓口フレーズ{phrase_count}選と注意点を公式出典つきで解説。"
        ),
        ReaderLang::ZhHans => format!(
            "{pkt_title}所需材料清单（共 {bring_count} 项）、{step_count} 步办理流程、{phrase_count} 条实用日语短句与注意事项，附官方来源。"
        ),
        ReaderLang::En => format!(
            "{pkt_title}: {bring_count}-item checklist, {step_count} step-by-step instructions, {phrase_count} Japanese phrases, and official sources."
        ),
    };
    Ok(layout_with_desc(
        &packet_seo_title,
        "tools",
        "",
        "",
        viewer,
        Some(&packet_summary),
        &body,
    ))
}

pub fn render_tools_index_page(viewer: Option<&ViewerSession>) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let tool_card = |href: &str, slug: &str, en_title: &str, en_desc: &str| {
        let (title, desc) = if lang != ReaderLang::En {
            i18n::localized_tool_title_summary(slug, lang).unwrap_or((en_title, en_desc))
        } else {
            (en_title, en_desc)
        };
        crate::web_ui_visuals::render_tool_card(href, slug, title, desc)
    };

    let money_list = [
        tool_card(
            "/tools/furusato",
            "furusato",
            "Furusato Nozei limit & remaining room calculator",
            "Calculate your 2026/2025 safe donation limit, remaining room after donations made, and One-Stop eligibility using salary or Gensen slip boxes.",
        ),
        tool_card(
            "/tools/take-home",
            "take-home",
            "Take-home pay & Furusato Nozei calculator",
            "Estimate monthly & annual net pay, Year-2 Resident Tax drop, prefectural Kyokai Kenpo, iDeCo, and safe Furusato Nozei limits.",
        ),
        tool_card(
            "/tools/movein-cost",
            "movein-cost",
            "Apartment move-in cost & affordability estimator",
            "Break down refundable deposit vs. sunk fees, compare UR \u{201C}4 Zeros\u{201D} savings, and flag 0.5-month brokerage caps.",
        ),
        tool_card(
            "/tools/loan-finder",
            "loan-finder",
            "Foreigner-friendly loan finder & rate comparator",
            "Compare verified Japan mortgage, solar/reform, car, education, and startup lenders by visa status, language, and total interest.",
        ),
        tool_card(
            "/tools/moveout-cost",
            "moveout-cost",
            "Rental move-out bill & depreciation estimator",
            "Check wallpaper depreciation after years lived and spot unfair wear-and-tear deductions before signing.",
        ),
        tool_card(
            "/tools/tax-residency",
            "tax-residency",
            "5-year tax residency & overseas assets checker",
            "Check Non-Permanent vs Permanent tax resident status, the ¥50M overseas asset report, and Exit Tax thresholds.",
        ),
    ];
    let money_count = money_list.len();
    let money_cards = money_list.concat();

    let health_list = [
        tool_card(
            "/tools/medicine-checker",
            "medicine-checker",
            "Japan medicine & prescription import checker",
            "Check ADHD meds, sleep aids, painkillers, and chronic prescriptions against MHLW NCD gram caps, bans, and Yunyu Kakunin-sho rules.",
        ),
        tool_card(
            "/tools/form-helper",
            "form-helper",
            "Wareki converter & Japanese paper-form helper",
            "Convert Western and Wareki era dates (Reiwa to Meiji) and view annotated field-by-field guides for key government forms.",
        ),
        tool_card(
            "/tools/mail-decoder",
            "mail-decoder",
            "Japanese mail & notice decoder",
            "Triage red/yellow envelopes, tax strips, delivery slips, NHK bills, and pension postcards with paper anatomy guides.",
        ),
        tool_card(
            "/tools/pr-points",
            "pr-points",
            "Permanent Residency & HSP points calculator",
            "Estimate your Highly Skilled Professional score (70 or 80 points) and check the 1-year, 3-year, or 10-year PR path.",
        ),
        tool_card(
            "/scam-check",
            "scam-check",
            "Am I being scammed? Contract & quote checker",
            "Check renovation quotes, solar loans, brokers, movers, NHK visits, job offers, and suspicious messages.",
        ),
    ];
    let health_count = health_list.len();
    let health_cards = health_list.concat();

    let plan_list = [
        tool_card(
            "/checklist",
            "checklist",
            "My Japan checklist",
            "Matched guides, urgent deadlines, counter packets, and city office links for your household.",
        ),
        tool_card(
            "/calendar",
            "calendar",
            "Resident calendar & deadlines",
            "Browse Jan\u{2013}Dec statutory dates and life-event action windows (14-day moving, 30-day baby visa) with .ics export.",
        ),
        tool_card(
            "/phrases",
            "phrases",
            "Japanese phrasebook & glossary",
            "Search kanji, kana, and romaji bureaucracy phrases and launch full-screen cards at any counter.",
        ),
        tool_card(
            "/packets",
            "packets",
            "Take this to City Hall",
            "Open printable visit sheets with what to bring, deadlines, step-by-step flow, and Japanese counter phrases.",
        ),
    ];
    let plan_count = plan_list.len();
    let plan_cards = plan_list.concat();

    let body = format!(
        r##"<section class="stack">
      <div class="page-header">
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
        <nav class="page-jump-links" aria-label="{page_title}">
          <a class="page-jump-link" href="#tools-money">{sec_money} ({money_count})</a>
          <a class="page-jump-link" href="#tools-health">{sec_health} ({health_count})</a>
          <a class="page-jump-link" href="#tools-plan">{sec_plan} ({plan_count})</a>
        </nav>
      </div>

      <section class="tool-section" id="tools-money">
        <div class="tool-section-head">
          <h2>{sec_money}</h2>
          <p>{sec_money_sub}</p>
        </div>
        <div class="tool-grid">{money_cards}</div>
      </section>

      <section class="tool-section" id="tools-health">
        <div class="tool-section-head">
          <h2>{sec_health}</h2>
          <p>{sec_health_sub}</p>
        </div>
        <div class="tool-grid">{health_cards}</div>
      </section>

      <section class="tool-section" id="tools-plan">
        <div class="tool-section-head">
          <h2>{sec_plan}</h2>
          <p>{sec_plan_sub}</p>
        </div>
        <div class="tool-grid">{plan_cards}</div>
      </section>
    </section>"##,
        page_title = esc(ui.tools_page_title),
        page_lead = esc(ui.tools_page_lead),
        sec_money = esc(ui.tools_sec_money_title),
        sec_money_sub = esc(ui.tools_sec_money_sub),
        sec_health = esc(ui.tools_sec_health_title),
        sec_health_sub = esc(ui.tools_sec_health_sub),
        sec_plan = esc(ui.tools_sec_plan_title),
        sec_plan_sub = esc(ui.tools_sec_plan_sub),
        money_cards = money_cards,
        health_cards = health_cards,
        plan_cards = plan_cards,
    );

    Ok(layout_with_desc(
        ui.tools_page_title,
        "tools",
        "",
        "",
        viewer,
        Some(ui.tools_page_lead),
        &body,
    ))
}

fn render_calc_result_blocks(res: &Value) -> String {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let level = res
        .get("verdict_level")
        .and_then(Value::as_str)
        .unwrap_or("elevated");
    let v_cls = match level {
        "low" | "elevated" | "high" | "critical" => level,
        _ => "elevated",
    };
    let headline = res
        .get("verdict_headline")
        .and_then(Value::as_str)
        .unwrap_or_else(|| i18n::tool_text(lang, "common.your_estimate", "Your estimate"));
    let summary = res
        .get("verdict_summary")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut stats_html = String::new();
    if let Some(arr) = res.get("stats").and_then(Value::as_array) {
        for st in arr {
            let lbl = st.get("label").and_then(Value::as_str).unwrap_or("");
            let val = st.get("value").and_then(Value::as_str).unwrap_or("");
            stats_html.push_str(&format!(
                r#"<div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{}</span></div>"#,
                esc(val),
                esc(lbl),
            ));
        }
    }

    let mut breakdown_html = String::new();
    if let Some(arr) = res
        .get("breakdown")
        .or_else(|| res.get("line_items"))
        .and_then(Value::as_array)
    {
        for row in arr {
            let label = row
                .get("label")
                .or_else(|| row.get("item"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let detail = row
                .get("detail")
                .or_else(|| row.get("explanation"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let right = if let Some(pts) = row.get("points").and_then(Value::as_i64) {
                if lang == ReaderLang::En {
                    format!("{pts} pts")
                } else {
                    format!("{pts}{}", i18n::tool_text(lang, "common.pts_unit", "pts"))
                }
            } else if let Some(val) = row.get("value").and_then(Value::as_str) {
                val.to_string()
            } else if let Some(fair) = row.get("estimated_fair_jpy").and_then(Value::as_u64) {
                let fair_sep = if lang == ReaderLang::ZhHans { "" } else { " " };
                format!(
                    "{}{}¥{}",
                    i18n::tool_text(lang, "common.est_fair_prefix", "Est. fair:"),
                    fair_sep,
                    crate::services::tools::format_yen(fair)
                )
            } else {
                String::new()
            };
            breakdown_html.push_str(&format!(
                r#"<div class="breakdown-row"><div><strong>{}</strong><div class="meta">{}</div></div><span>{}</span></div>"#,
                esc(label),
                esc(detail),
                esc(&right),
            ));
        }
    }

    let mut warnings_html = String::new();
    if let Some(arr) = res.get("warnings").and_then(Value::as_array) {
        for w in arr {
            if let Some(s) = w.as_str() {
                warnings_html.push_str(&format!(r#"<div class="notice notice-amber">{}</div>"#, esc(s)));
            }
        }
    }

    let mut steps_html = String::new();
    if let Some(arr) = res.get("next_steps").and_then(Value::as_array) {
        for s in arr {
            if let Some(txt) = s.as_str() {
                steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
            }
        }
    }

    let mut notice_tpl_html = String::new();
    if let Some(tpl) = res.get("japanese_notice_template").and_then(Value::as_object) {
        let t_title = tpl
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_else(|| {
                i18n::tool_text(lang, "common.jp_request_tpl", "Japanese request template")
            });
        let t_jp = tpl.get("japanese_title").and_then(Value::as_str).unwrap_or("");
        let t_body = tpl.get("japanese_body").and_then(Value::as_str).unwrap_or("");
        if !t_body.is_empty() {
            let t_jp_html = if t_jp.trim().is_empty()
                || t_jp.trim() == t_title.trim()
                || (lang == ReaderLang::Ja && t_title.contains(t_jp.trim()))
            {
                String::new()
            } else {
                format!(r#" <span lang="ja">{}</span>"#, esc(t_jp))
            };
            notice_tpl_html = format!(
                r#"<section class="result-section">
                  <h2>{}</h2>
                  <div class="notice-template">
                    <div class="notice-template-head"><span><strong>{}</strong>{t_jp_html}</span></div>
                    <textarea class="notice-template-text" readonly rows="8" lang="ja" aria-label="{}">{}</textarea>
                  </div>
                </section>"#,
                t_ui(lang, "common.send_in_jp", "Send this in Japanese"),
                esc(t_title),
                esc(ui.aria_jp_notice_tpl),
                esc(t_body),
            );
        }
    }

    let mut related_html = String::new();
    if let Some(arr) = res.get("related_guides").and_then(Value::as_array) {
        let guide_topic = t_ui(lang, "common.guide_topic", "Guide");
        for g in arr {
            let slug = g.get("slug").and_then(Value::as_str).unwrap_or("");
            let title = g.get("title").and_then(Value::as_str).unwrap_or("");
            if !slug.is_empty() {
                let localized_title = i18n::localized_guide_title_summary(slug, lang)
                    .map(|(t, _)| t)
                    .unwrap_or(title);
                related_html.push_str(&format!(
                    r#"<a class="related-card" href="/guides/{}"><span class="related-card-topic">{GUIDE_BOOK_ICON_SM}{}</span><strong class="related-card-title">{}</strong></a>"#,
                    url_enc(slug),
                    guide_topic,
                    esc(localized_title)
                ));
            }
        }
    }

    let mut sources_html = String::new();
    if let Some(arr) = res.get("official_sources").and_then(Value::as_array) {
        for s in arr {
            let url = s.get("url").and_then(Value::as_str).unwrap_or("");
            let title = s.get("title").and_then(Value::as_str).unwrap_or("");
            sources_html.push_str(&format!(
                r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{}</a></div>"#,
                esc(url),
                esc(title)
            ));
        }
    }

    format!(
        r#"<div class="verdict verdict-{v_cls}">
        <span class="verdict-eyebrow">{eyebrow}</span>
        <h2 class="verdict-title">{headline}</h2>
        <p class="verdict-body">{summary}</p>
      </div>
      <div class="calc-stat-grid">{stats_html}</div>
      {warnings_html}
      <section class="result-section">
        <h2>{breakdown_lbl}</h2>
        <div class="breakdown-list">{breakdown_html}</div>
      </section>
      <section class="result-section">
        <h2>{what_next_lbl}</h2>
        <ol class="steps-list">{steps_html}</ol>
      </section>
      {notice_tpl_html}
      <section class="result-section">
        <h2>{related_lbl}</h2>
        <div class="related-grid">{related_html}</div>
      </section>
      <details class="disclosure">
        <summary>{sources_lbl}</summary>
        <div>{sources_html}</div>
      </details>"#,
        eyebrow = t_ui(lang, "common.your_estimate", "Your estimate"),
        v_cls = v_cls,
        headline = esc(headline),
        summary = esc(summary),
        stats_html = stats_html,
        warnings_html = warnings_html,
        breakdown_lbl = t_ui(lang, "common.breakdown", "Breakdown"),
        breakdown_html = breakdown_html,
        what_next_lbl = t_ui(lang, "common.what_next", "What to do next"),
        steps_html = steps_html,
        notice_tpl_html = notice_tpl_html,
        related_lbl = t_ui(lang, "common.related_guides", "Related guides"),
        related_html = related_html,
        sources_lbl = t_ui(lang, "common.official_sources", "Official sources"),
        sources_html = sources_html,
    )
}

pub(crate) fn form_val(src: Option<&Value>, key: &str, default: &str) -> String {
    src.and_then(|v| v.get(key))
        .and_then(|x| {
            x.as_str()
                .map(ToString::to_string)
                .or_else(|| x.as_u64().map(|n| n.to_string()))
                .or_else(|| x.as_i64().map(|n| n.to_string()))
                .or_else(|| x.as_f64().map(|n| format!("{n}")))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

pub(crate) fn form_val_preserving_empty(src: Option<&Value>, key: &str, default: &str) -> String {
    match src.and_then(|v| v.get(key)) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(_) => form_val(src, key, default),
        None => default.to_string(),
    }
}

pub(crate) fn form_bool(src: Option<&Value>, key: &str, default: bool) -> bool {
    match src.and_then(|v| v.get(key)) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" | "y" => true,
            "false" | "0" | "no" | "off" | "n" => false,
            _ => default,
        },
        _ => default,
    }
}

pub(crate) fn checked_attr(active: bool) -> &'static str {
    if active {
        " checked"
    } else {
        ""
    }
}

pub(crate) fn selected_attr(active: bool) -> &'static str {
    if active {
        " selected"
    } else {
        ""
    }
}

fn render_calc_error_banner(error: Option<&str>) -> String {
    let lang = i18n::current_reader_lang();
    match error.map(str::trim).filter(|s| !s.is_empty()) {
        Some(msg) => format!(
            r#"<div class="error-summary" role="alert"><h2>{}</h2><p>{}</p></div>"#,
            t_ui(lang, "common.check_entries", "Please check your entries"),
            esc(msg)
        ),
        None => String::new(),
    }
}

pub fn render_pr_points_page(
    post_input: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let (page_title, page_lead) = i18n::localized_tool_title_summary("pr-points", lang).unwrap_or((
        "Permanent Residency & HSP points calculator",
        "Estimate your Highly Skilled Professional score under official Immigration Services Agency rules.",
    ));
    let err_html = render_calc_error_banner(error);
    let split_cls = if result.is_some() {
        " calc-workspace-split"
    } else {
        ""
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{} &darr;</a></div></div>"##,
            render_calc_result_blocks(res),
            t_ui(lang, "common.edit_inputs", "Edit inputs"),
        ),
        None => String::new(),
    };

    let cur_track = form_val(post_input, "track", "technical").to_ascii_lowercase();
    let cur_edu = form_val(post_input, "education", "bachelors").to_ascii_lowercase();
    let cur_age = form_val_preserving_empty(post_input, "age", "32");
    let cur_work = form_val_preserving_empty(post_input, "work_years", "7");
    let cur_income = form_val_preserving_empty(post_input, "annual_income_jpy", "9000000");
    let cur_years_jp = form_val_preserving_empty(post_input, "years_in_japan", "3");
    let cur_jlpt = form_val(post_input, "jlpt_level", "none").to_ascii_lowercase();
    let grad_jp = form_bool(post_input, "graduated_japan_university", false);
    let top_world = form_bool(post_input, "top_world_university", false);
    let dual_deg = form_bool(post_input, "dual_degree_bonus", false);

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>

      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}

        <div class="calc-form-pane panel">
          <form method="POST" action="/tools/pr-points#result" class="flow-form" id="edit-inputs" autocomplete="off" data-form-type="other">
        <fieldset class="question">
          <legend class="question-legend">{track_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="track" value="technical"{t_tech} /><span>{track_tech}</span></label>
            <label class="choice-pill"><input type="radio" name="track" value="research"{t_res} /><span>{track_res}</span></label>
            <label class="choice-pill"><input type="radio" name="track" value="management"{t_mgmt} /><span>{track_mgmt}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{edu_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="education" value="doctorate"{e_phd} /><span>{edu_phd}</span></label>
            <label class="choice-pill"><input type="radio" name="education" value="masters"{e_ms} /><span>{edu_ms}</span></label>
            <label class="choice-pill"><input type="radio" name="education" value="bachelors"{e_bs} /><span>{edu_bs}</span></label>
            <label class="choice-pill"><input type="radio" name="education" value="none"{e_none} /><span>{edu_none}</span></label>
          </div>
        </fieldset>

        <div class="field-row field-row-4">
          <div class="field">
            <label for="pr-age">{age_lbl}</label>
            <input id="pr-age" name="age" type="number" min="18" max="80" step="1" value="{cur_age}" required />
          </div>
          <div class="field">
            <label for="pr-work">{work_lbl}</label>
            <input id="pr-work" name="work_years" type="number" min="0" max="50" step="1" value="{cur_work}" required />
          </div>
          <div class="field">
            <label for="pr-income">{income_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="pr-income" name="annual_income_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_income}" required />
            </div>
          </div>
          <div class="field">
            <label for="pr-years-jp">{years_jp_lbl}</label>
            <input id="pr-years-jp" name="years_in_japan" type="number" min="0" max="60" step="any" value="{cur_years_jp}" />
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{jlpt_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="jlpt_level" value="N1"{j_n1} /><span>{jlpt_n1}</span></label>
            <label class="choice-pill"><input type="radio" name="jlpt_level" value="N2"{j_n2} /><span>{jlpt_n2}</span></label>
            <label class="choice-pill"><input type="radio" name="jlpt_level" value="none"{j_none} /><span>{jlpt_none}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{bonus_legend}</legend>
          <div class="calc-check-grid">
            <label class="option-card"><input type="checkbox" name="graduated_japan_university" value="true"{chk_jp} /><span class="option-text">{bonus_jp_uni}</span></label>
            <label class="option-card"><input type="checkbox" name="top_world_university" value="true"{chk_top} /><span class="option-text">{bonus_top_world}</span></label>
            <label class="option-card"><input type="checkbox" name="dual_degree_bonus" value="true"{chk_dual} /><span class="option-text">{bonus_dual}</span></label>
          </div>
        </fieldset>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/pr-points">{reset_lbl}</a>
        </div>
          </form>
        </div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        err_html = err_html,
        result_html = result_html,
        track_legend = t_ui(lang, "pr.track_legend", "Work track"),
        track_tech = t_ui(lang, "pr.track_tech", "Engineer / specialist"),
        track_res = t_ui(lang, "pr.track_res", "Academic research"),
        track_mgmt = t_ui(lang, "pr.track_mgmt", "Business management"),
        edu_legend = t_ui(lang, "pr.edu_legend", "Highest degree"),
        edu_phd = t_ui(lang, "pr.edu_phd", "Doctorate (PhD)"),
        edu_ms = t_ui(lang, "pr.edu_ms", "Master’s / MBA"),
        edu_bs = t_ui(lang, "pr.edu_bs", "Bachelor’s"),
        edu_none = t_ui(lang, "pr.edu_none", "No degree"),
        age_lbl = t_ui(lang, "pr.age_label", "Age"),
        work_lbl = t_ui(lang, "pr.work_label", "Experience (yrs)"),
        income_lbl = t_ui(lang, "pr.income_label", "Annual gross (¥)"),
        years_jp_lbl = t_ui(lang, "pr.years_jp_label", "Years in Japan"),
        jlpt_legend = t_ui(lang, "pr.jlpt_legend", "Japanese level (JLPT)"),
        jlpt_n1 = t_ui(lang, "pr.jlpt_n1", "JLPT N1 (+15 pts)"),
        jlpt_n2 = t_ui(lang, "pr.jlpt_n2", "JLPT N2 (+10 pts)"),
        jlpt_none = t_ui(lang, "pr.jlpt_none", "None / below N2"),
        bonus_legend = t_ui(lang, "pr.bonus_legend", "Bonus qualifications (optional)"),
        bonus_jp_uni = t_ui(lang, "pr.bonus_jp_uni", "Japanese university graduate (+10 pts)"),
        bonus_top_world = t_ui(lang, "pr.bonus_top_world", "ISA-listed top world university (+10 pts)"),
        bonus_dual = t_ui(lang, "pr.bonus_dual", "Multiple degrees in different fields (+5 pts)"),
        submit_lbl = t_ui(lang, "pr.submit", "Calculate my points"),
        t_tech = checked_attr(cur_track == "technical"),
        t_res = checked_attr(cur_track == "research"),
        t_mgmt = checked_attr(cur_track == "management"),
        e_phd = checked_attr(cur_edu == "doctorate"),
        e_ms = checked_attr(cur_edu == "masters"),
        e_bs = checked_attr(cur_edu == "bachelors"),
        e_none = checked_attr(cur_edu == "none"),
        cur_age = esc(&cur_age),
        cur_work = esc(&cur_work),
        cur_income = esc(&format_int_commas(&cur_income)),
        cur_years_jp = esc(&cur_years_jp),
        j_n1 = checked_attr(cur_jlpt == "n1"),
        j_n2 = checked_attr(cur_jlpt == "n2"),
        j_none = checked_attr(cur_jlpt != "n1" && cur_jlpt != "n2"),
        chk_jp = checked_attr(grad_jp),
        chk_top = checked_attr(top_world),
        chk_dual = checked_attr(dual_deg),
        reset_lbl = esc(ui.reset_btn),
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

pub fn render_tax_residency_page(
    post_input: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let (page_title, page_lead) =
        i18n::localized_tool_title_summary("tax-residency", lang).unwrap_or((
            "5-year tax residency & overseas assets checker",
            "Check whether Japan taxes your worldwide income, whether you must file an Overseas Asset Report, and whether Exit Tax could apply.",
        ));
    let err_html = render_calc_error_banner(error);
    let split_cls = if result.is_some() {
        " calc-workspace-split"
    } else {
        ""
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{} &darr;</a></div></div>"##,
            render_calc_result_blocks(res),
            t_ui(lang, "common.edit_inputs", "Edit inputs"),
        ),
        None => String::new(),
    };

    let cur_years = form_val_preserving_empty(post_input, "years_in_japan_last_10_years", "4");
    let cur_visa = form_val(post_input, "visa_table", "table_1").to_ascii_lowercase();
    let has_foreign = form_bool(post_input, "has_foreign_source_income", false);
    let remits = form_bool(post_input, "remits_to_japan", false);
    let cur_overseas = form_val(post_input, "overseas_assets_jpy", "");
    let cur_sec = form_val(post_input, "exit_tax_securities_jpy", "");

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>

      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}

        <div class="calc-form-pane panel">
          <form method="POST" action="/tools/tax-residency#result" class="flow-form" id="edit-inputs" autocomplete="off" data-form-type="other">
        <div class="field">
          <label for="tax-years">{years_lbl}</label>
          <input id="tax-years" name="years_in_japan_last_10_years" type="number" min="0" max="10" step="any" value="{cur_years}" required />
          <p class="field-hint">{years_hint}</p>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{visa_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="visa_table" value="table_1"{vt_1} /><span>{visa_t1}</span></label>
            <label class="choice-pill"><input type="radio" name="visa_table" value="table_2"{vt_2} /><span>{visa_t2}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{foreign_legend}</legend>
          <div class="calc-check-grid">
            <label class="option-card"><input type="checkbox" name="has_foreign_source_income" value="true"{chk_for} /><span class="option-text">{has_foreign_lbl}</span></label>
            <label class="option-card"><input type="checkbox" name="remits_to_japan" value="true"{chk_rem} /><span class="option-text">{remits_lbl}</span></label>
          </div>
        </fieldset>

        <div class="field-row">
          <div class="field">
            <label for="tax-overseas">{overseas_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="tax-overseas" name="overseas_assets_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_overseas}" placeholder="{overseas_ph}" />
            </div>
            <p class="field-hint">{overseas_hint}</p>
          </div>
          <div class="field">
            <label for="tax-sec">{sec_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="tax-sec" name="exit_tax_securities_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_sec}" placeholder="{sec_ph}" />
            </div>
            <p class="field-hint">{sec_hint}</p>
          </div>
        </div>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/tax-residency">{reset_lbl}</a>
        </div>
          </form>
        </div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        err_html = err_html,
        result_html = result_html,
        years_lbl = t_ui(lang, "tax.years_label", "Total years lived in Japan over the last 10 years"),
        years_hint = t_ui(lang, "tax.years_hint", "Crossing 5 years (60 months) within the last 10 years switches non-Japanese residents to Permanent Tax Resident status."),
        visa_legend = t_ui(lang, "tax.visa_legend", "Visa group"),
        visa_t1 = t_ui(lang, "tax.visa_t1", "Work, student or dependent (Table 1)"),
        visa_t2 = t_ui(lang, "tax.visa_t2", "PR, Spouse or Long-Term Resident (Table 2)"),
        foreign_legend = t_ui(lang, "tax.foreign_legend", "Foreign income & transfers"),
        has_foreign_lbl = t_ui(lang, "tax.has_foreign", "Overseas rental, dividend, interest or capital-gains income"),
        remits_lbl = t_ui(lang, "tax.remits", "Remit money or spend via foreign cards in Japan"),
        overseas_lbl = t_ui(lang, "tax.overseas_label", "Total overseas assets on Dec 31 (optional, ¥ JPY)"),
        overseas_ph = t_ui(lang, "tax.overseas_ph", "e.g. 60,000,000"),
        overseas_hint = t_ui(lang, "tax.overseas_hint", "Reporting applies above ¥50 million for Permanent Tax Residents."),
        sec_lbl = t_ui(lang, "tax.sec_label", "Financial securities subject to Exit Tax (optional, ¥ JPY)"),
        sec_ph = t_ui(lang, "tax.sec_ph", "e.g. 120,000,000"),
        sec_hint = t_ui(lang, "tax.sec_hint", "Applies at ¥100 million+ after 5+ years on a Table 2 visa."),
        submit_lbl = t_ui(lang, "tax.submit", "Check my tax status"),
        cur_years = esc(&cur_years),
        vt_1 = checked_attr(cur_visa != "table_2"),
        vt_2 = checked_attr(cur_visa == "table_2"),
        chk_for = checked_attr(has_foreign),
        chk_rem = checked_attr(remits),
        cur_overseas = esc(&format_int_commas(&cur_overseas)),
        cur_sec = esc(&format_int_commas(&cur_sec)),
        reset_lbl = esc(ui.reset_btn),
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

pub fn render_moveout_cost_page(
    post_input: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let (page_title, page_lead) =
        i18n::localized_tool_title_summary("moveout-cost", lang).unwrap_or((
            "Rental move-out bill & depreciation estimator",
            "Check your move-out invoice against national rental guidelines (6-year wallpaper depreciation and normal wear-and-tear rules).",
        ));
    let err_html = render_calc_error_banner(error);
    let split_cls = if result.is_some() {
        " calc-workspace-split"
    } else {
        ""
    };
    let result_html = match result {
        Some(res) => format!(
            r##"<div id="result" class="calc-result-pane stack">{}<div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{} &darr;</a></div></div>"##,
            render_calc_result_blocks(res),
            t_ui(lang, "common.edit_inputs", "Edit inputs"),
        ),
        None => String::new(),
    };

    let cur_years = form_val_preserving_empty(post_input, "years_lived", "4");
    let cur_dep = form_val(post_input, "deposit_paid_jpy", "");
    let cur_wall = form_val(post_input, "claimed_wallpaper_jpy", "");
    let cur_clean = form_val(post_input, "claimed_cleaning_jpy", "");
    let cur_cause =
        form_val(post_input, "wallpaper_damage_cause", "normal_wear").to_ascii_lowercase();
    let clean_clause = form_bool(post_input, "cleaning_clause_in_lease", false);
    let keys_lost = form_bool(post_input, "keys_lost", false);
    let cur_floor = form_val(post_input, "claimed_flooring_jpy", "");
    let cur_floor_cause =
        form_val(post_input, "flooring_damage_cause", "normal_wear").to_ascii_lowercase();
    let cur_key = form_val(post_input, "claimed_key_change_jpy", "");

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>

      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}

        <div class="calc-form-pane panel">
          <form method="POST" action="/tools/moveout-cost#result" class="flow-form" id="edit-inputs" autocomplete="off" data-form-type="other">
        <div class="field-row">
          <div class="field">
            <label for="mo-years">{years_lbl}</label>
            <input id="mo-years" name="years_lived" type="number" min="0" max="40" step="any" value="{cur_years}" required />
          </div>
          <div class="field">
            <label for="mo-deposit">{dep_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mo-deposit" name="deposit_paid_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_dep}" placeholder="{dep_ph}" />
            </div>
          </div>
        </div>

        <div class="field-row">
          <div class="field">
            <label for="mo-wall">{wall_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mo-wall" name="claimed_wallpaper_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_wall}" placeholder="{wall_ph}" />
            </div>
          </div>
          <div class="field">
            <label for="mo-clean">{clean_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mo-clean" name="claimed_cleaning_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_clean}" placeholder="{clean_ph}" />
            </div>
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{wall_cause_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="wallpaper_damage_cause" value="normal_wear"{wc_norm} /><span>{wall_norm}</span></label>
            <label class="choice-pill"><input type="radio" name="wallpaper_damage_cause" value="tenant_fault"{wc_ten} /><span>{wall_ten}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{extra_legend}</legend>
          <div class="calc-check-grid">
            <label class="option-card"><input type="checkbox" name="cleaning_clause_in_lease" value="true"{chk_clean} /><span class="option-text">{clean_clause_lbl}</span></label>
            <label class="option-card"><input type="checkbox" name="keys_lost" value="true"{chk_keys} /><span class="option-text">{keys_lost_lbl}</span></label>
          </div>
        </fieldset>

        <div class="field-row">
          <div class="field">
            <label for="mo-floor">{floor_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mo-floor" name="claimed_flooring_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_floor}" placeholder="{floor_ph}" />
            </div>
          </div>
          <div class="field">
            <label for="mo-key">{key_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="mo-key" name="claimed_key_change_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_key}" placeholder="{key_ph}" />
            </div>
          </div>
        </div>

        <fieldset class="question">
          <legend class="question-legend">{floor_cause_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="flooring_damage_cause" value="normal_wear"{fc_norm} /><span>{floor_norm}</span></label>
            <label class="choice-pill"><input type="radio" name="flooring_damage_cause" value="tenant_fault"{fc_ten} /><span>{floor_ten}</span></label>
          </div>
        </fieldset>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/moveout-cost">{reset_lbl}</a>
        </div>
          </form>
        </div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        err_html = err_html,
        result_html = result_html,
        years_lbl = t_ui(lang, "moveout.years_label", "Years lived there"),
        dep_lbl = t_ui(lang, "moveout.dep_label", "Security deposit paid (¥ JPY, optional)"),
        dep_ph = t_ui(lang, "moveout.dep_ph", "e.g. 200,000"),
        wall_lbl = t_ui(lang, "moveout.wall_label", "Wallpaper charge billed (¥ JPY, optional)"),
        wall_ph = t_ui(lang, "moveout.wall_ph", "e.g. 120,000"),
        clean_lbl = t_ui(lang, "moveout.clean_label", "Cleaning fee billed (¥ JPY, optional)"),
        clean_ph = t_ui(lang, "moveout.clean_ph", "e.g. 55,000"),
        wall_cause_legend = t_ui(lang, "moveout.wall_cause_legend", "Reason for wallpaper charge"),
        wall_norm = t_ui(lang, "moveout.wall_norm", "Normal wear & sunlight fading"),
        wall_ten = t_ui(lang, "moveout.wall_ten", "Smoking, pet scratches or accidental damage"),
        extra_legend = t_ui(lang, "moveout.extra_legend", "Extra charges"),
        clean_clause_lbl = t_ui(lang, "moveout.clean_clause", "Fixed tenant-paid cleaning clause in lease"),
        keys_lost_lbl = t_ui(lang, "moveout.keys_lost", "Lost a key (otherwise landlord’s cost)"),
        floor_lbl = t_ui(lang, "moveout.floor_label", "Flooring repair billed (¥ JPY, optional)"),
        floor_ph = t_ui(lang, "moveout.floor_ph", "e.g. 80,000"),
        key_lbl = t_ui(lang, "moveout.key_label", "Key exchange billed (¥ JPY, optional)"),
        key_ph = t_ui(lang, "moveout.key_ph", "e.g. 22,000"),
        floor_cause_legend = t_ui(lang, "moveout.floor_cause_legend", "Reason for flooring charge"),
        floor_norm = t_ui(lang, "moveout.floor_norm", "Normal furniture dents or sunlight fading"),
        floor_ten = t_ui(lang, "moveout.floor_ten", "Deep scratches, pet damage, or dropped-item gouges"),
        submit_lbl = t_ui(lang, "moveout.submit", "Estimate fair cost"),
        cur_years = esc(&cur_years),
        cur_dep = esc(&format_int_commas(&cur_dep)),
        cur_wall = esc(&format_int_commas(&cur_wall)),
        cur_clean = esc(&format_int_commas(&cur_clean)),
        wc_norm = checked_attr(cur_cause != "tenant_fault"),
        wc_ten = checked_attr(cur_cause == "tenant_fault"),
        chk_clean = checked_attr(clean_clause),
        chk_keys = checked_attr(keys_lost),
        cur_floor = esc(&format_int_commas(&cur_floor)),
        fc_norm = checked_attr(cur_floor_cause != "tenant_fault"),
        fc_ten = checked_attr(cur_floor_cause == "tenant_fault"),
        cur_key = esc(&format_int_commas(&cur_key)),
        reset_lbl = esc(ui.reset_btn),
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

pub(crate) fn format_int_commas(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return trimmed.to_string();
    }
    let body = trimmed.trim_start_matches(['¥', '￥']).trim();
    if body.is_empty() || body.starts_with('-') || body.starts_with('+') {
        return trimmed.to_string();
    }
    let mut digits = String::with_capacity(body.len());
    for ch in body.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if matches!(ch, ',' | ' ') {
            continue;
        } else {
            return trimmed.to_string();
        }
    }
    let Ok(val) = digits.parse::<u64>() else {
        return trimmed.to_string();
    };
    let s = val.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub(crate) fn format_yen_ui(amount: i64) -> String {
    let neg = amount < 0;
    let s = amount.unsigned_abs().to_string();
    let mut out = String::new();
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    let formatted: String = out.chars().rev().collect();
    if neg {
        format!("-¥{formatted}")
    } else {
        format!("¥{formatted}")
    }
}

pub fn render_loan_finder_page(
    post_input: Option<&Value>,
    result: Option<&Value>,
    error: Option<&str>,
    viewer: Option<&ViewerSession>,
) -> ApiResult<String> {
    let lang = i18n::current_reader_lang();
    let ui = i18n::ui(lang);
    let (page_title, page_lead) =
        i18n::localized_tool_title_summary("loan-finder", lang).unwrap_or((
            "Foreigner-friendly loan finder & rate comparator",
            "Compare Japanese lenders for mortgages, solar/renovation, auto, education, and startup loans by visa status, language requirements, LTV rules, and total interest.",
        ));
    let err_html = render_calc_error_banner(error);
    let cur_purpose = post_input
        .and_then(|v| v.get("purpose"))
        .and_then(Value::as_str)
        .unwrap_or("house_buy");
    let cur_visa = post_input
        .and_then(|v| v.get("visa_status"))
        .and_then(Value::as_str)
        .unwrap_or("work_visa_3plus");
    let cur_jp = post_input
        .and_then(|v| v.get("japanese_ability"))
        .and_then(Value::as_str)
        .unwrap_or("english_needed");
    let cur_amt = post_input
        .and_then(|v| v.get("loan_amount_jpy"))
        .and_then(|x| x.as_str().map(String::from).or_else(|| x.as_u64().map(|n| n.to_string())))
        .unwrap_or_default();
    let cur_term = post_input
        .and_then(|v| v.get("term_years"))
        .and_then(|x| x.as_str().map(String::from).or_else(|| x.as_u64().map(|n| n.to_string())))
        .unwrap_or_default();
    let cur_apr = post_input
        .and_then(|v| v.get("quoted_apr_pct"))
        .and_then(|x| x.as_str().map(String::from).or_else(|| x.as_f64().map(|n| format!("{n}"))))
        .unwrap_or_default();
    let cur_dp = post_input
        .and_then(|v| v.get("down_payment_pct"))
        .and_then(|x| x.as_str().map(String::from).or_else(|| x.as_f64().map(|n| format!("{n}"))))
        .unwrap_or_default();

    let result_html = match result {
        Some(res) => {
            let level = res
                .get("verdict_level")
                .and_then(Value::as_str)
                .unwrap_or("elevated");
            let v_cls = match level {
                "low" | "elevated" | "high" | "critical" => level,
                _ => "elevated",
            };
            let headline = res
                .get("verdict_headline")
                .and_then(Value::as_str)
                .unwrap_or_else(|| {
                    i18n::tool_text(lang, "loan.default_headline", "Verified loan options")
                });
            let summary = res
                .get("verdict_summary")
                .and_then(Value::as_str)
                .unwrap_or("");
            let purpose_label = res
                .get("purpose_label")
                .and_then(Value::as_str)
                .unwrap_or("");
            let purpose_jp = res
                .get("purpose_japanese")
                .and_then(Value::as_str)
                .unwrap_or("");
            let typical_apr = res
                .get("typical_apr_range_note")
                .and_then(Value::as_str)
                .unwrap_or("");
            let collateral_title = res
                .get("collateral_and_title")
                .and_then(Value::as_str)
                .unwrap_or("");

            let mut stats_html = String::new();
            if let Some(arr) = res.get("stats").and_then(Value::as_array) {
                for st in arr {
                    let lbl = st.get("label").and_then(Value::as_str).unwrap_or("");
                    let val = st.get("value").and_then(Value::as_str).unwrap_or("");
                    stats_html.push_str(&format!(
                        r#"<div class="calc-stat"><span class="calc-stat-value">{}</span><span class="calc-stat-label">{}</span></div>"#,
                        esc(val),
                        esc(lbl),
                    ));
                }
            }

            let mut warnings_html = String::new();
            if let Some(arr) = res.get("warnings").and_then(Value::as_array) {
                for w in arr {
                    if let Some(s) = w.as_str() {
                        let cls = if s.starts_with("ILLEGAL") {
                            "notice notice-vermilion"
                        } else {
                            "notice notice-amber"
                        };
                        warnings_html.push_str(&format!(r#"<div class="{cls}">{}</div>"#, esc(s)));
                    }
                }
            }

            let mut amort_html = String::new();
            if let Some(am) = res.get("amortization_comparison").and_then(Value::as_object) {
                let fmt_u64_yen =
                    |v: u64| format!("\u{00a5}{}", crate::services::tools::format_yen(v));
                let principal = am.get("loan_amount_jpy").and_then(Value::as_u64).unwrap_or(0);
                let years = am.get("term_years").and_then(Value::as_u64).unwrap_or(0);
                let q_apr = am.get("quoted_apr_pct").and_then(Value::as_f64).unwrap_or(0.0);
                let b_apr = am.get("benchmark_apr_pct").and_then(Value::as_f64).unwrap_or(0.0);
                let q_mo = am.get("quoted_monthly_jpy").and_then(Value::as_u64).unwrap_or(0);
                let b_mo = am.get("benchmark_monthly_jpy").and_then(Value::as_u64).unwrap_or(0);
                let q_int = am
                    .get("quoted_total_interest_jpy")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let b_int = am
                    .get("benchmark_total_interest_jpy")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let diff_int = am.get("interest_difference_jpy").and_then(Value::as_i64).unwrap_or(0);
                let note = am.get("note").and_then(Value::as_str).unwrap_or("");
                let years_str = years.to_string();
                let principal_val = t_ui(lang, "loan.amort_principal_val_tpl", "{amount} · {years} yrs")
                    .replace("{amount}", &esc(&fmt_u64_yen(principal)))
                    .replace("{years}", &years_str);
                let quoted_lbl = t_ui(lang, "loan.amort_quoted_tpl", "Quoted / higher rate ({apr}% APR)")
                    .replace("{apr}", &format!("{q_apr:.2}"));
                let bench_lbl = t_ui(lang, "loan.amort_benchmark_tpl", "Typical bank benchmark ({apr}% APR)")
                    .replace("{apr}", &format!("{b_apr:.2}"));
                let total_int_tpl = i18n::tool_text(lang, "loan.amort_total_int_tpl", "Total interest: {amount}");
                let mo_tpl = i18n::tool_text(lang, "loan.amort_mo_tpl", "{amount}/mo");
                let q_int_str = esc(&total_int_tpl.replace("{amount}", &fmt_u64_yen(q_int)));
                let b_int_str = esc(&total_int_tpl.replace("{amount}", &fmt_u64_yen(b_int)));
                let q_mo_str = esc(&mo_tpl.replace("{amount}", &fmt_u64_yen(q_mo)));
                let b_mo_str = esc(&mo_tpl.replace("{amount}", &fmt_u64_yen(b_mo)));
                amort_html = format!(
                    r#"<section class="result-section">
                      <h2>{amort_heading}</h2>
                      <div class="breakdown-list">
                        <div class="breakdown-row"><div><strong>{amort_principal}</strong><div class="meta">{amort_principal_meta}</div></div><span>{principal_val}</span></div>
                        <div class="breakdown-row"><div><strong>{quoted_lbl}</strong><div class="meta">{q_int_str}</div></div><span>{q_mo_str}</span></div>
                        <div class="breakdown-row"><div><strong>{bench_lbl}</strong><div class="meta">{b_int_str}</div></div><span>{b_mo_str}</span></div>
                        <div class="breakdown-row"><div><strong>{amort_diff}</strong><div class="meta">{note}</div></div><span>{diff_str}</span></div>
                      </div>
                    </section>"#,
                    amort_heading = t_ui(lang, "loan.amort_heading", "Repayment & total interest math"),
                    amort_principal = t_ui(lang, "loan.amort_principal", "Loan principal & term"),
                    amort_principal_meta = t_ui(lang, "loan.amort_principal_meta", "Level-payment amortization estimate"),
                    amort_diff = t_ui(lang, "loan.amort_diff", "Total interest difference"),
                    note = esc(note),
                    diff_str = esc(&format_yen_ui(diff_int)),
                );
            }

            let mut lenders_html = String::new();
            if let Some(arr) = res.get("eligible_lenders").and_then(Value::as_array) {
                let row_ltv = t_ui(lang, "loan.row_ltv", "LTV & down payment");
                let row_lang = t_ui(lang, "loan.row_lang", "Language support");
                let row_income = t_ui(lang, "loan.row_income", "Income & tenure");
                let row_rate = t_ui(lang, "loan.row_rate", "Rate & title notes");
                let official_lender = t_ui(lang, "loan.official_lender", "Official lender page");
                let checked_prefix = t_ui(lang, "loan.checked_prefix", "Checked");
                for l in arr {
                    let name = l.get("name").and_then(Value::as_str).unwrap_or("");
                    let jp = l.get("japanese_name").and_then(Value::as_str).unwrap_or("");
                    let status = l.get("eligibility_status").and_then(Value::as_str).unwrap_or("conditional");
                    let status_label = match status {
                        "eligible" => i18n::tool_text(lang, "loan.status_eligible", "Matches profile"),
                        "conditional" => i18n::tool_text(lang, "loan.status_conditional", "Conditional"),
                        _ => i18n::tool_text(lang, "loan.status_ineligible", "Likely ineligible"),
                    };
                    let elig_note = l.get("eligibility_note").and_then(Value::as_str).unwrap_or("");
                    let ltv = l.get("max_ltv_note").and_then(Value::as_str).unwrap_or("");
                    let eng = l.get("english_support_note").or_else(|| l.get("english_support")).and_then(Value::as_str).unwrap_or("");
                    let inc = l.get("min_income_note").and_then(Value::as_str).unwrap_or("");
                    let apr = l.get("typical_apr_range_note").and_then(Value::as_str).unwrap_or("");
                    let title_note = l.get("collateral_and_title").and_then(Value::as_str).unwrap_or("");
                    let src_url = l.get("source_url").and_then(Value::as_str).unwrap_or("");
                    let ver = l.get("verified_at").and_then(Value::as_str).unwrap_or("");

                    let mut l_traps = String::new();
                    if let Some(traps) = l.get("key_traps").and_then(Value::as_array) {
                        for tr in traps {
                            if let Some(ts) = tr.as_str() {
                                l_traps.push_str(&format!(r#"<li>{}</li>"#, esc(ts)));
                            }
                        }
                    }
                    let traps_block = if l_traps.is_empty() {
                        String::new()
                    } else {
                        format!(r#"<ul class="steps-list">{l_traps}</ul>"#)
                    };
                    let src_block = if src_url.is_empty() {
                        String::new()
                    } else {
                        format!(
                            r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{official_lender} &rarr;</a> <span class="meta">{checked_prefix} <time datetime="{}">{}</time></span></div>"#,
                            esc(src_url),
                            esc(ver),
                            esc(&localized_human_date(ver, lang))
                        )
                    };
                    let jp_html = if jp.trim().is_empty() || jp.trim() == name.trim() {
                        String::new()
                    } else {
                        format!(r#"<div class="meta" lang="ja">{}</div>"#, esc(jp))
                    };
                    lenders_html.push_str(&format!(
                        r#"<div class="review-card stack">
                          <div class="area-card-top">
                            <strong>{}</strong>
                            <span class="pill">{}</span>
                          </div>
                          {jp_html}
                          <p>{}</p>
                          <div class="breakdown-list">
                            <div class="breakdown-row"><div><strong>{row_ltv}</strong><div class="meta">{}</div></div></div>
                            <div class="breakdown-row"><div><strong>{row_lang}</strong><div class="meta">{}</div></div></div>
                            <div class="breakdown-row"><div><strong>{row_income}</strong><div class="meta">{}</div></div></div>
                            <div class="breakdown-row"><div><strong>{row_rate}</strong><div class="meta">{} &middot; {}</div></div></div>
                          </div>
                          {traps_block}
                          {src_block}
                        </div>"#,
                        esc(name),
                        esc(status_label),
                        esc(elig_note),
                        esc(ltv),
                        esc(eng),
                        esc(inc),
                        esc(apr),
                        esc(title_note),
                    ));
                }
            }

            let mut traps_html = String::new();
            if let Some(arr) = res.get("loan_type_traps").and_then(Value::as_array) {
                for t in arr {
                    if let Some(ts) = t.as_str() {
                        if let Some((h, b)) = ts.split_once(": ") {
                            traps_html.push_str(&format!(
                                r#"<div class="trap-card"><strong class="trap-title">{}</strong><span class="trap-body">{}</span></div>"#,
                                esc(h),
                                esc(b)
                            ));
                        } else {
                            traps_html.push_str(&format!(
                                r#"<div class="trap-card"><span class="trap-body">{}</span></div>"#,
                                esc(ts)
                            ));
                        }
                    }
                }
            }

            let mut steps_html = String::new();
            if let Some(arr) = res.get("next_steps").and_then(Value::as_array) {
                for s in arr {
                    if let Some(txt) = s.as_str() {
                        steps_html.push_str(&format!(r#"<li>{}</li>"#, esc(txt)));
                    }
                }
            }

            let mut related_html = String::new();
            if let Some(arr) = res.get("related_guides").and_then(Value::as_array) {
                let guide_topic = t_ui(lang, "common.guide_topic", "Guide");
                for g in arr {
                    let slug = g.get("slug").and_then(Value::as_str).unwrap_or("");
                    let title = g.get("title").and_then(Value::as_str).unwrap_or("");
                    if !slug.is_empty() {
                        let localized_title = i18n::localized_guide_title_summary(slug, lang)
                            .map(|(t, _)| t)
                            .unwrap_or(title);
                        related_html.push_str(&format!(
                            r#"<a class="related-card" href="/guides/{}"><span class="related-card-topic">{GUIDE_BOOK_ICON_SM}{}</span><strong class="related-card-title">{}</strong></a>"#,
                            url_enc(slug),
                            guide_topic,
                            esc(localized_title)
                        ));
                    }
                }
            }

            let mut sources_html = String::new();
            if let Some(arr) = res.get("official_sources").and_then(Value::as_array) {
                for s in arr {
                    let url = s.get("url").and_then(Value::as_str).unwrap_or("");
                    let title = s.get("title").and_then(Value::as_str).unwrap_or("");
                    sources_html.push_str(&format!(
                        r#"<div class="source-item"><a class="source-link" href="{}" target="_blank" rel="noopener">{}</a></div>"#,
                        esc(url),
                        esc(title)
                    ));
                }
            }

            let purpose_jp_html = if purpose_jp.trim().is_empty()
                || purpose_jp.trim() == purpose_label.trim()
            {
                String::new()
            } else {
                format!(r#" (<span lang="ja">{}</span>)"#, esc(purpose_jp))
            };
            format!(
                r##"<div id="result" class="calc-result-pane stack"><div class="verdict verdict-{v_cls}">
                <span class="verdict-eyebrow">{purpose_label}{purpose_jp_html}</span>
                <h2 class="verdict-title">{headline}</h2>
                <p class="verdict-body">{summary}</p>
              </div>
              <div class="calc-stat-grid">{stats_html}</div>
              <div class="panel">
                <div class="breakdown-list">
                  <div class="breakdown-row"><div><strong>{typical_rate_lbl}</strong><div class="meta">{typical_apr}</div></div></div>
                  <div class="breakdown-row"><div><strong>{collateral_lbl}</strong><div class="meta">{collateral_title}</div></div></div>
                </div>
              </div>
              {warnings_html}
              {amort_html}
              <section class="result-section stack">
                <h2>{lenders_heading}</h2>
                {lenders_html}
              </section>
              <section class="result-section stack">
                <h2>{traps_heading}</h2>
                {traps_html}
              </section>
              <section class="result-section">
                <h2>{what_next_lbl}</h2>
                <ol class="steps-list">{steps_html}</ol>
              </section>
              <section class="result-section">
                <h2>{related_lbl}</h2>
                <div class="related-grid">{related_html}</div>
              </section>
              <details class="disclosure">
                <summary>{gov_sources_lbl}</summary>
                <div>{sources_html}</div>
              </details>
              <div class="no-print calc-edit-jump"><a class="back-link" href="#edit-inputs">{edit_inputs} &darr;</a></div></div>"##,
                v_cls = v_cls,
                purpose_label = esc(purpose_label),
                headline = esc(headline),
                summary = esc(summary),
                stats_html = stats_html,
                typical_rate_lbl = t_ui(lang, "loan.typical_rate_band", "Typical rate band"),
                typical_apr = esc(typical_apr),
                collateral_lbl = t_ui(lang, "loan.collateral_rule", "Collateral & title rule"),
                collateral_title = esc(collateral_title),
                warnings_html = warnings_html,
                amort_html = amort_html,
                lenders_heading = t_ui(lang, "loan.lenders_heading", "Verified lenders & requirements"),
                lenders_html = lenders_html,
                traps_heading = t_ui(lang, "loan.traps_heading", "Traps to watch out for"),
                traps_html = traps_html,
                what_next_lbl = t_ui(lang, "common.what_next", "What to do next"),
                steps_html = steps_html,
                related_lbl = t_ui(lang, "common.related_guides", "Related guides"),
                related_html = related_html,
                gov_sources_lbl = t_ui(lang, "loan.official_gov_sources", "Official government sources"),
                sources_html = sources_html,
                edit_inputs = t_ui(lang, "common.edit_inputs", "Edit inputs"),
            )
        }
        None => String::new(),
    };

    let chk = |a: &str, b: &str| if a == b { " checked" } else { "" };
    let split_cls = if result.is_some() {
        " calc-workspace-split"
    } else {
        ""
    };

    let body = format!(
        r#"<section class="calc-shell stack">
      <a class="back-link" href="/tools">&larr; {back_tools}</a>
      <div class="page-header">
        <p class="flow-step">{nav_tools}</p>
        <h1>{page_title}</h1>
        <p class="lead">{page_lead}</p>
      </div>

      {err_html}
      <div class="calc-workspace{split_cls}">
        {result_html}

        <div class="calc-form-pane panel">
          <form method="POST" action="/tools/loan-finder#result" class="flow-form" id="edit-inputs" autocomplete="off" data-form-type="other">
        <fieldset class="question">
          <legend class="question-legend">{purpose_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="purpose" value="house_buy"{p_hb} /><span>{p_hb_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="purpose" value="house_build_exterior"{p_hbe} /><span>{p_hbe_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="purpose" value="solar_reform"{p_sr} /><span>{p_sr_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="purpose" value="car"{p_car} /><span>{p_car_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="purpose" value="education_personal"{p_edu} /><span>{p_edu_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="purpose" value="business_startup"{p_biz} /><span>{p_biz_lbl}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{visa_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="visa_status" value="pr"{v_pr} /><span>{v_pr_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="visa_status" value="spouse_jp_or_pr"{v_sp} /><span>{v_sp_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="visa_status" value="work_visa_3plus"{v_w3} /><span>{v_w3_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="visa_status" value="work_visa_under3"{v_wu3} /><span>{v_wu3_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="visa_status" value="student_dependent"{v_sd} /><span>{v_sd_lbl}</span></label>
          </div>
        </fieldset>

        <fieldset class="question">
          <legend class="question-legend">{jp_legend}</legend>
          <div class="choice-pill-group">
            <label class="choice-pill"><input type="radio" name="japanese_ability" value="english_needed"{j_en} /><span>{j_en_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="japanese_ability" value="basic"{j_ba} /><span>{j_ba_lbl}</span></label>
            <label class="choice-pill"><input type="radio" name="japanese_ability" value="fluent"{j_fl} /><span>{j_fl_lbl}</span></label>
          </div>
        </fieldset>

        <div class="field-row">
          <div class="field">
            <label for="lf-amount">{amt_lbl}</label>
            <div class="input-affix">
              <span>&yen;</span>
              <input id="lf-amount" name="loan_amount_jpy" type="text" inputmode="numeric" autocomplete="off" class="input-yen" value="{cur_amt}" placeholder="{amt_ph}" />
            </div>
            <p class="field-hint">{amt_hint}</p>
          </div>
          <div class="field">
            <label for="lf-term">{term_lbl}</label>
            <input id="lf-term" name="term_years" type="number" min="1" max="40" step="1" value="{cur_term}" placeholder="{term_ph}" />
          </div>
        </div>

        <div class="field-row">
          <div class="field">
            <label for="lf-apr">{apr_lbl}</label>
            <input id="lf-apr" name="quoted_apr_pct" type="number" min="0" max="50" step="any" value="{cur_apr}" placeholder="{apr_ph}" />
            <p class="field-hint">{apr_hint}</p>
          </div>
          <div class="field">
            <label for="lf-dp">{dp_lbl}</label>
            <input id="lf-dp" name="down_payment_pct" type="number" min="0" max="100" step="1" value="{cur_dp}" placeholder="{dp_ph}" />
          </div>
        </div>

        <div class="form-actions">
          <button type="submit" class="btn btn-primary btn-lg">{submit_lbl}</button>
          <a class="back-link" href="/tools/loan-finder">{reset_lbl}</a>
        </div>
          </form>
        </div>
      </div>
    </section>"#,
        back_tools = esc(ui.back_all_tools),
        nav_tools = esc(ui.nav_tools),
        page_title = esc(page_title),
        page_lead = esc(page_lead),
        err_html = err_html,
        result_html = result_html,
        purpose_legend = t_ui(lang, "loan.purpose_legend", "What are you financing?"),
        p_hb_lbl = t_ui(lang, "loan.p_house_buy", "Home / condo"),
        p_hbe_lbl = t_ui(lang, "loan.p_house_build", "Custom build & exterior"),
        p_sr_lbl = t_ui(lang, "loan.p_solar", "Solar / renovation"),
        p_car_lbl = t_ui(lang, "loan.p_car", "Car (bank vs dealer)"),
        p_edu_lbl = t_ui(lang, "loan.p_edu", "Education / personal"),
        p_biz_lbl = t_ui(lang, "loan.p_biz", "Startup (JFC)"),
        visa_legend = t_ui(lang, "loan.visa_legend", "Residency / visa status"),
        v_pr_lbl = t_ui(lang, "loan.v_pr", "Permanent Resident"),
        v_sp_lbl = t_ui(lang, "loan.v_spouse", "Spouse of JP / PR"),
        v_w3_lbl = t_ui(lang, "loan.v_work3", "Work visa (3+ yrs)"),
        v_wu3_lbl = t_ui(lang, "loan.v_worku3", "Work visa (<3 yrs)"),
        v_sd_lbl = t_ui(lang, "loan.v_student", "Student / Dependent"),
        jp_legend = t_ui(lang, "loan.jp_legend", "Japanese contract comfort"),
        j_en_lbl = t_ui(lang, "loan.j_en", "Need English support"),
        j_ba_lbl = t_ui(lang, "loan.j_basic", "Conversational only"),
        j_fl_lbl = t_ui(lang, "loan.j_fluent", "Fluent / JLPT N1"),
        amt_lbl = t_ui(lang, "loan.amt_label", "Loan amount (optional, ¥ JPY)"),
        amt_ph = t_ui(lang, "loan.amt_ph", "e.g. 50,000,000 or 3,000,000"),
        amt_hint = t_ui(lang, "loan.amt_hint", "Enter an amount to compare monthly payments and total interest."),
        term_lbl = t_ui(lang, "loan.term_label", "Loan term in years (optional)"),
        term_ph = t_ui(lang, "loan.term_ph", "e.g. 35 house, 10 solar, 5 car"),
        apr_lbl = t_ui(lang, "loan.apr_label", "Quoted APR you were offered (optional, %)"),
        apr_ph = t_ui(lang, "loan.apr_ph", "e.g. 4.5 or 1.2"),
        apr_hint = t_ui(lang, "loan.apr_hint", "We compare your quoted rate against typical bank rates and Japan’s legal interest caps."),
        dp_lbl = t_ui(lang, "loan.dp_label", "Down payment % (optional, for homes)"),
        dp_ph = t_ui(lang, "loan.dp_ph", "e.g. 10 or 20"),
        submit_lbl = t_ui(lang, "loan.submit", "Compare verified lenders"),
        p_hb = chk(cur_purpose, "house_buy"),
        p_hbe = chk(cur_purpose, "house_build_exterior"),
        p_sr = chk(cur_purpose, "solar_reform"),
        p_car = chk(cur_purpose, "car"),
        p_edu = chk(cur_purpose, "education_personal"),
        p_biz = chk(cur_purpose, "business_startup"),
        v_pr = chk(cur_visa, "pr"),
        v_sp = chk(cur_visa, "spouse_jp_or_pr"),
        v_w3 = chk(cur_visa, "work_visa_3plus"),
        v_wu3 = chk(cur_visa, "work_visa_under3"),
        v_sd = chk(cur_visa, "student_dependent"),
        j_en = chk(cur_jp, "english_needed"),
        j_ba = chk(cur_jp, "basic"),
        j_fl = chk(cur_jp, "fluent"),
        cur_amt = esc(&format_int_commas(&cur_amt)),
        cur_term = esc(&cur_term),
        cur_apr = esc(&cur_apr),
        cur_dp = esc(&cur_dp),
        reset_lbl = esc(ui.reset_btn),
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

#[cfg(test)]
mod prose_format_tests {
    use super::*;

    #[test]
    fn split_sentences_preserves_abbreviations_and_parentheses() {
        let sample = "File Tax Certificate No. 3 under Art. 46 (e.g. Tokyo vs. Kanagawa) by March 15. Keep ¥1.04 million rules in mind. Never sign early.";
        let sents = split_sentences(sample);
        assert_eq!(sents.len(), 3, "Unexpected split: {sents:?}");
        assert!(sents[0].contains("No. 3") && sents[0].contains("Art. 46"));
        assert!(sents[1].contains("¥1.04 million"));
        assert_eq!(sents[2], "Never sign early.");
    }

    #[test]
    fn render_national_framework_formats_numbered_and_narrative_guides() {
        let numbered = "Two core rules apply: (1) Housing Loans (Jutaku Ron): Most banks require PR. Check LTV early; (2) Car Loans (Bank My Car vs. Dealer): Compare APR <b>raw & check</b>.";
        let html = render_national_framework(numbered, &[]);
        assert!(html.contains(r#"<p class="prose-lead">Two core rules apply:</p>"#));
        assert!(html.contains(r#"<ol class="rule-list rule-list-numbered">"#));
        assert!(html.contains(r#"<span class="rule-num" aria-hidden="true">1</span>"#));
        assert!(html.contains(r#"<strong class="rule-title">Housing Loans (Jutaku Ron)</strong>"#));
        assert!(html.contains(r#"<strong class="rule-title">Car Loans (Bank My Car vs. Dealer)</strong>"#));
        assert!(!html.contains("<b>raw"));
        assert!(html.contains("&lt;b&gt;raw &amp; check&lt;/b&gt;"));

        let narrative = "National rules are overseen by MLIT. Every lot sits in a zoning zone (Yoto Chiiki). Brokers must disclose flood maps before signing.";
        let nar_html = render_national_framework(narrative, &[]);
        assert!(nar_html.contains(r#"<p class="prose-lead">National rules are overseen by MLIT.</p>"#));
        assert!(nar_html.contains(r#"<ul class="rule-list">"#));
        assert!(nar_html.contains(r#"<li class="rule-item">"#));
    }

    #[test]
    fn render_local_playbook_extracts_clickable_queries_portals_and_subtitles() {
        let raw = r#"Check license status on MLIT's portal (etsuran2.mlit.go.jp/TAKKEN/). Search "[市区町村名] 建築確認申請 景観条例 緑化" for local rules. Ask for "English support" if needed."#;
        let cits = vec![Citation {
            url: "https://etsuran2.mlit.go.jp/TAKKEN/".to_string(),
            title: "MLIT ETSURAN2: Official National Registry".to_string(),
            authority_type: "national_ministry".to_string(),
            language: "ja".to_string(),
        }];
        let html = render_local_playbook(raw, &cits, &[], ReaderLang::En, None);
        assert!(html.contains(r#"<div class="local-playbook-card">"#));
        assert!(html.contains(r#"class="inline-portal-link" href="https://etsuran2.mlit.go.jp/TAKKEN/""#));
        assert!(html.contains(r#"<div class="local-portals">"#));
        assert!(html.contains(r#"class="query-inline" href="https://www.google.com/search?q="#));
        assert!(html.contains(r#"class="search-chip" href="https://www.google.com/search?q="#));
        assert!(html.contains("site%3Alg.jp"));
        assert!(html.contains(r#"<span class="search-chip-sub">Your city · Building confirmation, landscape ordinance &amp; greening rules</span>"#));
        assert!(html.contains("Set your city to fill in local search terms automatically"));
        assert!(!html.contains(r#"<span class="search-chip-ja" lang="ja">English support</span>"#));
    }

    #[test]
    fn localize_query_and_local_playbook_personalize_for_saved_kanto_city() {
        let kamakura = areas::find_area("kamakura-shi").expect("kamakura-shi");
        let setagaya = areas::find_area("setagaya-ku").expect("setagaya-ku");

        assert_eq!(
            localize_query_for_city("[市区町村名] 建築確認申請 景観条例 緑化", Some(kamakura)),
            "鎌倉市 建築確認申請 景観条例 緑化"
        );
        assert_eq!(
            localize_query_for_city("[都道府県名] 労働局 雇用環境・均等部", Some(kamakura)),
            "神奈川県 労働局 雇用環境・均等部"
        );
        assert_eq!(
            localize_query_for_city("[都道府県警察] 外国免許 切替 予約", Some(kamakura)),
            "神奈川県警察 外国免許 切替 予約"
        );
        assert_eq!(
            localize_query_for_city("[都道府県警察] 外国免許 切替 予約", Some(setagaya)),
            "警視庁 外国免許 切替 予約"
        );
        assert_eq!(
            localize_query_for_city("[県名]警察 遺失物検索", Some(setagaya)),
            "警視庁 遺失物検索"
        );

        let url = google_search_url_for_city_query(
            "[市区町村名] 建築確認申請 景観条例 緑化",
            Some(kamakura),
        );
        assert!(url.contains(&url_enc("鎌倉市")));
        assert!(url.contains("site%3Alg.jp"));

        let raw = r#"Search "[市区町村名] 建築確認申請 景観条例 緑化" and "[都道府県警察] 外国免許 切替 予約" for local rules."#;
        let html = render_local_playbook(raw, &[], &[], ReaderLang::En, Some(kamakura));
        assert!(html.contains(r#"class="local-city-desk""#));
        assert!(html.contains("Kamakura City Hall"));
        assert!(html.contains("鎌倉市"));
        assert!(html.contains("href=\"tel:"));
        assert!(html.contains("/areas/kamakura-shi"));
        assert!(html.contains("鎌倉市 建築確認申請 景観条例 緑化"));
        assert!(html.contains("神奈川県警察 外国免許 切替 予約"));
        assert!(html.contains("Kamakura City · Building confirmation, landscape ordinance &amp; greening rules"));
        assert!(html.contains("Kanagawa police · Foreign driver&#39;s license conversion booking"));
        assert!(!html.contains("Set your city to fill in local search terms automatically"));

        let html_zh = render_local_playbook(raw, &[], &[], ReaderLang::ZhHans, Some(kamakura));
        assert!(html_zh.contains("已保存的城市"));
        assert!(html_zh.contains("鎌倉市 · 建筑确认申请、景观条例与绿化规定"));
        assert!(html_zh.contains("神奈川県警察 · 外国驾照换领日本驾照预约"));
        assert!(!html_zh.contains("您所在市区"));
        assert!(!html_zh.contains("您所在都道府县警察"));

        let html_ja = render_local_playbook(raw, &[], &[], ReaderLang::Ja, Some(kamakura));
        assert!(html_ja.contains("設定中の市区町村"));
        assert!(html_ja.contains("鎌倉市 ・ 建築確認申請・景観条例・緑化基準"));
        assert!(html_ja.contains("神奈川県警察 ・ 外国免許切替（外免切替）の予約案内"));
        assert!(!html_ja.contains("お住まいの市区町村"));
        assert!(!html_ja.contains("お住まいの都道府県警察"));
    }

    #[test]
    fn render_inline_md_autolinks_official_jp_urls_and_preserves_code_glosses() {
        let md = "Check `ncd.mhlw.go.jp/en/application2.html`, `impconf.mhlw.go.jp`, `map.bosai.metro.tokyo.lg.jp`, `data.jma.go.jp/multi/`, and (`etsuran2.mlit.go.jp/TAKKEN/`). Bare links like disaportal.gsi.go.jp, clair.or.jp, and houterasu.or.jp work too. Keep `一式`, `私道`, `.go.jp`, `example.com`, info@mhlw.go.jp, jaf.or.jp, http://www.nta.go.jp/, https://evil.example/?u=www.nta.go.jp, next=www.nta.go.jp, and ?host=www.nta.go.jp unlinked, and ignore [Evil](https://evil.example/phish) and [Proto](//evil.example/x). [NTA](https://www.nta.go.jp/) stays a normal link.";
        let html = render_inline_md(md);

        for expected in [
            r#"<a class="inline-portal-link" href="https://ncd.mhlw.go.jp/en/application2.html" target="_blank" rel="noopener">ncd.mhlw.go.jp/en/application2.html &nearr;</a>"#,
            r#"<a class="inline-portal-link" href="https://impconf.mhlw.go.jp" target="_blank" rel="noopener">impconf.mhlw.go.jp &nearr;</a>"#,
            r#"<a class="inline-portal-link" href="https://map.bosai.metro.tokyo.lg.jp" target="_blank" rel="noopener">map.bosai.metro.tokyo.lg.jp &nearr;</a>"#,
            r#"<a class="inline-portal-link" href="https://data.jma.go.jp/multi/" target="_blank" rel="noopener">data.jma.go.jp/multi/ &nearr;</a>"#,
            r#"(<a class="inline-portal-link" href="https://etsuran2.mlit.go.jp/TAKKEN/" target="_blank" rel="noopener">etsuran2.mlit.go.jp/TAKKEN/ &nearr;</a>)."#,
            r#"<a class="inline-portal-link" href="https://disaportal.gsi.go.jp" target="_blank" rel="noopener">disaportal.gsi.go.jp &nearr;</a>"#,
            r#"<a class="inline-portal-link" href="https://clair.or.jp" target="_blank" rel="noopener">clair.or.jp &nearr;</a>"#,
            r#"<a class="inline-portal-link" href="https://houterasu.or.jp" target="_blank" rel="noopener">houterasu.or.jp &nearr;</a>"#,
            "<code>一式</code>",
            "<code>私道</code>",
            "<code>.go.jp</code>",
            "<code>example.com</code>",
            "info@mhlw.go.jp, jaf.or.jp, http://www.nta.go.jp/, https://evil.example/?u=www.nta.go.jp, next=www.nta.go.jp, and ?host=www.nta.go.jp unlinked",
            r#"<a href="https://www.nta.go.jp/" target="_blank" rel="noopener">NTA</a>"#,
        ] {
            assert!(
                html.contains(expected),
                "Expected `{expected}` in rendered HTML: {html}"
            );
        }
        assert!(!html.contains(r#"href="http://"#));
        assert!(!html.contains(r#"href="https://jaf.or.jp"#));
        assert!(!html.contains(r#"href="https://evil.example"#));
        assert!(!html.contains(r#"href="//evil.example"#));
        assert!(!html.contains(r#"href="https://www.nta.go.jp""#));
        assert!(!html.contains(r#"href="https://.go.jp""#));
        assert!(!html.contains(r#"href="https://mhlw.go.jp""#));

        // Verify prose auto-linking enforces the exact same allowlist and boundary rules
        let mut portals = Vec::new();
        let prose_html = linkify_official_jp_urls(
            "See https://www.nta.go.jp/taxes/ and houterasu.or.jp, but not jaf.or.jp, http://www.nta.go.jp/, https://evil.example/?u=www.nta.go.jp, next=www.nta.go.jp, or ?host=www.nta.go.jp.",
            &[],
            &mut portals,
        );
        assert!(prose_html.contains(r#"href="https://www.nta.go.jp/taxes/""#));
        assert!(prose_html.contains(r#"href="https://houterasu.or.jp""#));
        assert!(!prose_html.contains(r#"href="http://"#));
        assert!(!prose_html.contains("href=\"https://jaf.or.jp"));
        assert!(!prose_html.contains(r#"href="https://www.nta.go.jp""#));
    }

    #[test]
    fn localized_human_date_formats_en_ja_and_zh_hans() {
        assert_eq!(localized_human_date("2026-12-18", ReaderLang::En), "18 Dec 2026");
        assert_eq!(localized_human_date("2026-12-18", ReaderLang::Ja), "2026年12月18日");
        assert_eq!(localized_human_date("2026-12-18", ReaderLang::ZhHans), "2026年12月18日");
        assert_eq!(localized_human_date("2026-04-05", ReaderLang::Ja), "2026年4月5日");
    }
}
