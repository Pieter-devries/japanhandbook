use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::areas;
use crate::db::Db;
use crate::error::ApiResult;
use crate::i18n::{self, ReaderLang};
use crate::models::Guide;
use crate::packets;
use crate::services::guides::cached_all_guides;
use crate::services::{calendar, form_helper, mail_decoder, medicine_checker, phrases, tools};

const MAX_SEARCH_QUERY_CHARS: usize = 256;
const MAX_SEARCH_TOKENS: usize = 16;
const MAX_TYPO_TOKENS: usize = 8;

pub(crate) fn is_cjk_char(c: char) -> bool {
    !matches!(c, '\u{30FB}' | '\u{30FC}')
        && matches!(
            c,
            '\u{3040}'..='\u{30FF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{F900}'..='\u{FAFF}'
        )
}

/// Extracts overlapping 2-character CJK sub-terms from compound CJK tokens of
/// length >= 3 (e.g. `"父母签证"` -> `["父母", "母签", "签证"]`) so unspaced
/// Chinese and Japanese queries match multi-word localized titles and content.
pub(crate) fn extract_cjk_bigrams(tokens: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for tok in tokens {
        let chars: Vec<char> = tok.chars().collect();
        if chars.len() < 3 {
            continue;
        }
        for win in chars.windows(2) {
            if is_cjk_char(win[0]) && is_cjk_char(win[1]) {
                let bi: String = win.iter().collect();
                if !tokens.iter().any(|t| t == &bi) && seen.insert(bi.clone()) {
                    out.push(bi);
                    if out.len() >= 12 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

fn cap_search_query(raw: &str) -> &str {
    let trimmed = raw.trim();
    match trimmed.char_indices().nth(MAX_SEARCH_QUERY_CHARS) {
        Some((idx, _)) => trimmed[..idx].trim_end(),
        None => trimmed,
    }
}

struct IndexedGuide {
    title_low: String,
    title_tokens: HashSet<String>,
    slug_low: String,
    slug_parts: HashSet<String>,
    summary_low: String,
    cat_low: String,
    topics_low: Vec<String>,
    municipalities_low: Vec<String>,
    prefectures_low: Vec<String>,
    nat_low: String,
    local_low: String,
    body_low: String,
    traps_low: String,
    examples_low: String,
    terms_low: String,
    terms_en_low: String,
    localized_titles_low: String,
    localized_summaries_low: String,
    localized_body_low: String,
}

struct CachedSearchIndex {
    fingerprint: (usize, i64, String),
    vocab: Arc<HashMap<String, u32>>,
    indexed: Arc<Vec<IndexedGuide>>,
}

fn build_indexed_guides(guides: &[Guide]) -> Vec<IndexedGuide> {
    guides
        .iter()
        .map(|g| {
            let slug_low = g.slug.to_lowercase();
            let slug_parts: HashSet<String> = g.slug.split('-').map(str::to_string).collect();
            let examples_low = g
                .sections
                .worked_examples
                .iter()
                .map(|e| format!("{} {}", e.municipality, e.details))
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            let terms_low = g
                .japanese_terms
                .iter()
                .map(|t| {
                    format!(
                        "{} {} {} {} {}",
                        t.kanji, t.reading, t.romaji, t.search_query, t.counter_phrase
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            let terms_en_low = g
                .japanese_terms
                .iter()
                .map(|t| format!("{} {}", t.english, t.counter_phrase_english))
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            let mut loc_titles: Vec<String> = Vec::new();
            let mut loc_summaries: Vec<String> = Vec::new();
            let mut loc_bodies: Vec<String> = Vec::new();
            for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                if let Some((t, s)) = i18n::localized_guide_title_summary(&g.slug, lang) {
                    if !t.is_empty() {
                        loc_titles.push(t.to_lowercase());
                    }
                    if !s.is_empty() {
                        loc_summaries.push(s.to_lowercase());
                    }
                }
                if let Some(gt) = i18n::localized_guide_content(&g.slug, lang) {
                    if !gt.title.is_empty() {
                        loc_titles.push(gt.title.to_lowercase());
                    }
                    if !gt.summary.is_empty() {
                        loc_summaries.push(gt.summary.to_lowercase());
                    }
                    if !gt.term_meanings.is_empty() {
                        loc_summaries.push(gt.term_meanings.join(" ").to_lowercase());
                    }
                    let mut body_parts = Vec::with_capacity(6);
                    if !gt.national_framework.is_empty() {
                        body_parts.push(gt.national_framework.as_str());
                    }
                    if !gt.local_lookup_playbook.is_empty() {
                        body_parts.push(gt.local_lookup_playbook.as_str());
                    }
                    if !gt.body_markdown.is_empty() {
                        body_parts.push(gt.body_markdown.as_str());
                    }
                    let traps_joined = gt.common_traps.join(" ");
                    if !traps_joined.is_empty() {
                        body_parts.push(traps_joined.as_str());
                    }
                    let ex_joined = gt
                        .worked_examples
                        .iter()
                        .map(|e| format!("{} {}", e.municipality, e.details))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !ex_joined.is_empty() {
                        body_parts.push(ex_joined.as_str());
                    }
                    if !body_parts.is_empty() {
                        loc_bodies.push(body_parts.join(" ").to_lowercase());
                    }
                }
            }
            IndexedGuide {
                title_low: g.title.to_lowercase(),
                title_tokens: tokenize(&g.title).into_iter().collect(),
                slug_low,
                slug_parts,
                summary_low: g.summary.to_lowercase(),
                cat_low: g.category.to_lowercase(),
                topics_low: g.topics.iter().map(|t| t.to_lowercase()).collect(),
                municipalities_low: g
                    .scope
                    .municipalities
                    .iter()
                    .map(|m| m.to_lowercase())
                    .collect(),
                prefectures_low: g
                    .scope
                    .prefectures
                    .iter()
                    .map(|p| p.to_lowercase())
                    .collect(),
                nat_low: g.sections.national_framework.to_lowercase(),
                local_low: g.sections.local_lookup_playbook.to_lowercase(),
                body_low: g.sections.body_markdown.to_lowercase(),
                traps_low: g.sections.common_traps.join(" ").to_lowercase(),
                examples_low,
                terms_low,
                terms_en_low,
                localized_titles_low: loc_titles.join(" "),
                localized_summaries_low: loc_summaries.join(" "),
                localized_body_low: loc_bodies.join(" "),
            }
        })
        .collect()
}

fn cached_search_index(guides: &[Guide]) -> (Arc<HashMap<String, u32>>, Arc<Vec<IndexedGuide>>) {
    static CACHE: OnceLock<Mutex<Option<CachedSearchIndex>>> = OnceLock::new();
    let fp = (
        guides.len(),
        guides.iter().map(|g| g.current_revision).sum::<i64>(),
        guides
            .iter()
            .map(|g| g.updated_at.as_str())
            .max()
            .unwrap_or("")
            .to_string(),
    );
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_ref() {
            if entry.fingerprint == fp {
                return (Arc::clone(&entry.vocab), Arc::clone(&entry.indexed));
            }
        }
    }
    let vocab = Arc::new(build_vocabulary(guides));
    let indexed = Arc::new(build_indexed_guides(guides));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(CachedSearchIndex {
        fingerprint: fp,
        vocab: Arc::clone(&vocab),
        indexed: Arc::clone(&indexed),
    });
    (vocab, indexed)
}

const STOP_WORDS: &[&str] = &[
    "a", "an", "the", "to", "for", "of", "in", "on", "at", "by", "with", "from", "is", "are",
    "was", "be", "can", "do", "does", "how", "what", "where", "when", "why", "who", "my", "i",
    "me", "we", "our", "you", "your", "and", "or", "if", "get", "find", "apply", "japan",
    "foreigner", "foreigners", "need", "help", "about", "info", "guide", "having", "should",
    "want", "much", "many", "there", "here", "this", "that", "into", "out",
];

/// Curated bilingual intent & plain-English synonym expansions covering all 93 Kanto guides,
/// 10 Area Hubs, 16 Counter Packets, and 7 Tools so messy natural-language questions surface
/// exact Japanese statutory guides even without knowing Japanese terms.
const INTENT_RULES: &[(&[&str], &[&str])] = &[
    // --- Family & Parenting ---
    (
        &["baby", "pregnant", "pregnancy", "birth", "maternity", "paternity", "newborn", "expecting"],
        &["pregnancy", "childbirth", "child-allowance", "childcare-leave", "shussan", "boshi"],
    ),
    (
        &["prenatal", "epidural", "mutsu", "bunben", "obgyn", "ob-gyn", "maternity-hospital", "birth-plan", "ninpu"],
        &["prenatal", "epidural", "hospital", "birth-plan", "pregnancy", "vouchers"],
    ),
    (
        &["newborn", "shussho", "todoke", "30-day", "30-days", "baby-visa", "birth-certificate"],
        &["newborn", "birth-registration", "30-day-visa", "pregnancy", "family"],
    ),
    (
        &["daycare", "nursery", "preschool", "kindergarten", "childcare", "toddler", "hoikuen", "yochien", "保育园", "保育園", "幼儿园", "托儿所", "幼稚園"],
        &["daycare", "hoikuen", "ecec", "hokatsu", "childcare", "babysitters"],
    ),
    (
        &["babysitter", "babysitters", "nanny", "sitter"],
        &["babysitters", "childcare", "ninkagai", "family-support"],
    ),
    (
        &["sick-child", "byoji", "byoji-hoiku", "allergy", "allergies", "food-allergy", "epipen", "8000", "pediatric-hotline"],
        &["sick-child", "allergies", "child-safety", "byoji-hoiku", "pediatrics"],
    ),
    (
        &["after-school", "afterschool", "gakudo", "sho-ichi", "kyushoku", "school-lunch", "pta", "first-grade"],
        &["after-school", "gakudo", "pta", "school-lunches", "education"],
    ),
    (
        &["school", "schools", "elementary", "junior", "shogakko", "chugakko"],
        &["schools", "education", "gakudo", "nihongo-shido", "yochien"],
    ),
    (
        &["high-school", "koko", "entrance-exam", "university", "college", "scholarship", "scholarships", "jasso", "tuition-support"],
        &["high-school", "university", "scholarships", "jasso", "tuition", "education"],
    ),
    (
        &["international-school", "tuition", "pediatric", "pediatrics", "pediatrician", "vaccine", "vaccines", "vaccination", "kodomo", "iryohi", "medical-card"],
        &["international-schools", "tuition-subsidies", "pediatrics", "vaccines", "family"],
    ),
    (
        &["custody", "joint-custody", "kyodo", "shinken", "hague", "child-support", "yoikuhi", "rikon", "chotei", "family-court", "abduction"],
        &["divorce", "child-custody", "hague-convention", "custody", "family-court"],
    ),
    // --- Housing, Home Buying, Renting, Building & Moving ---
    (
        &["solar", "panel", "panels", "battery", "batteries", "pv", "roof", "fit", "coolnet", "clawback", "shinpan", "光伏", "太阳能", "蓄电池", "太陽光"],
        &["solar", "solar-panels", "batteries", "subsidies", "energy", "scam-check"],
    ),
    (
        &["exterior", "gaiko", "fence", "carport", "terrace", "concrete", "builder", "chumon", "jutaku", "seishushikyu", "isshiki", "建房", "自建房", "外构"],
        &["building-house", "exterior", "gaiko", "contractor", "construction-license", "scam-check"],
    ),
    (
        &["scam", "scammed", "fraud", "honeypot", "referral", "matching", "portal", "unlicensed", "cooling", "tenken", "phishing", "rip-off", "ripoff", "overcharged", "被骗", "诈骗", "防骗", "冷静期", "詐欺"],
        &["scam-check", "scam", "fraud", "contractor-traps", "cooling-off", "consumer-rights"],
    ),
    (
        &["renovate", "renovation", "renovations", "window", "windows", "insulation", "uchimado", "ecocute", "seismic", "remodel"],
        &["renovations", "insulation", "seismic", "subsidies", "homeowner"],
    ),
    (
        &["akiya", "used-house", "used-home", "home-inspection", "taishin", "shin-taishin", "termite", "asbestos", "1981", "old-house"],
        &["used-homes", "akiya", "inspections", "seismic", "homeowner", "real-estate"],
    ),
    (
        &["mortgage", "mortgages", "loan", "loans", "house", "home", "buy", "buying", "property", "flat35", "danshin", "买房", "购房", "房贷", "按揭", "住宅ローン"],
        &["mortgages", "loans", "real-estate", "flat-35", "homeowner"],
    ),
    (
        &["prestia", "shinsei", "tokyo-star", "zankure", "zan-kure", "ribo", "revolving", "mycar", "car-loan", "reform-loan", "jfc", "shoyuken", "soryo-kisei", "ltv", "borrow", "borrowing", "financing", "loan-finder"],
        &["loans", "mortgages", "prestia", "zankure", "car-loan", "solar-loan", "revolving", "finance"],
    ),
    (
        &["pair-loan", "co-buying", "cobuying", "joint-ownership", "mochibun", "rentai", "saimu", "joint-mortgage", "co-buy"],
        &["co-buying", "pair-loans", "joint-ownership", "mortgages", "gift-tax"],
    ),
    (
        &["broker", "brokerage", "realtor", "chukai", "tesuryo", "key-money", "reikin", "koshinryo", "renewal-fee", "guarantor", "hosho"],
        &["broker-fees", "key-money", "real-estate", "negotiation", "renting"],
    ),
    (
        &["hikkoshi", "mover", "movers", "moving-company", "moving-companies", "moving-quote", "yakkan", "change-of-address", "address-change"],
        &["moving-companies", "estimates", "change-of-address", "moving", "ward-office"],
    ),
    (
        &["typhoon", "roof-damage", "fire-insurance", "kasai", "risai", "shomeisho", "disaster-claim", "insurance-claim", "wind-damage", "hail"],
        &["disaster-insurance", "insurance-claims", "typhoon", "earthquake", "homeowner"],
    ),
    (
        &["ur", "sharehouse", "share-house", "furnished", "monthly-mansion", "minpaku", "short-term", "no-guarantor", "no-key-money"],
        &["short-term", "furnished-housing", "sharehouses", "ur", "renting"],
    ),
    (
        &["mold", "mould", "kabi", "leak", "leaking", "broken-ac", "aircon", "air-conditioner", "pest", "pests", "cockroach", "repair", "repairs", "landlord-repair", "rent-reduction"],
        &["mold", "pests", "landlord-repairs", "tenant-rights", "noise", "renting"],
    ),
    (
        &["rent", "renting", "rental", "apartment", "lease", "leases", "landlord", "deposit", "shikikin", "wallpaper", "evict", "tenant", "moveout", "move-out", "genjo", "押金", "退租", "退房", "租房", "房东", "敷金", "礼金"],
        &["renting", "contracts", "leases", "tenant-rights", "deposits", "disputes"],
    ),
    (
        &["trash", "garbage", "waste", "sofa", "furniture", "fridge", "refrigerator", "washer", "appliance", "recycle", "recycling", "sodai", "earthquake", "disaster", "shelter", "water", "gas", "electricity", "垃圾", "大型垃圾", "粗大垃圾", "水电煤", "粗大ごみ"],
        &["garbage", "sodai-gomi", "recycling", "utilities", "disaster-prep", "earthquake"],
    ),
    (
        &["sim", "esim", "mobile", "phone", "internet", "fiber", "hikari", "wifi", "nhk", "mnp", "telecom", "carrier"],
        &["mobile", "sim", "internet", "nhk", "fiber", "utilities"],
    ),
    (
        &["property-tax", "fixed-asset", "kotei", "shisanzei", "acquisition-tax", "fudosan", "shutokuzei", "toki", "scrivener", "earthquake-insurance"],
        &["property-tax", "real-estate", "registration", "earthquake-insurance", "homeowner"],
    ),
    (
        &["land", "hazard", "flood", "landslide", "disaportal", "ground", "jiban", "survey", "setback", "demolition", "zoning", "coverage"],
        &["buying-land", "hazard-maps", "ground-survey", "real-estate", "disaster-prep"],
    ),
    (
        &["sell", "selling", "capital-gains", "30m", "lien", "teitoken", "sale"],
        &["selling-house", "capital-gains", "real-estate", "taxes", "homeowner"],
    ),
    (
        &["condo", "mansion", "bylaws", "kanri", "kumiai", "shuzen", "reserve", "hoa", "strata", "management-association"],
        &["condo", "mansion", "management", "homeowner", "real-estate"],
    ),
    (
        &["pet", "pets", "dog", "dogs", "cat", "cats", "rabies", "microchip", "quarantine", "vet", "kyokenbyo"],
        &["pets", "dogs", "rabies", "quarantine", "microchip"],
    ),
    (
        &["noise", "neighbor", "neighbors", "neighbour", "neighbours", "evacuation", "bousai", "shelter"],
        &["neighborhood-disputes", "noise", "earthquakes", "evacuation", "disaster-prep"],
    ),
    // --- Immigration, Visas & Ward Office ---
    (
        &["visa", "visas", "pr", "permanent", "residency", "hsp", "points", "immigration", "shinagawa", "isa", "zairyu", "永住", "绿卡", "高度人才", "高度专门职", "永住権"],
        &["visas", "immigration", "permanent-residency", "hsp", "notifications"],
    ),
    (
        &["renew", "renewal", "change-status", "switch-job", "switching-jobs", "14-day", "14-days", "shuro", "shikaku", "notification"],
        &["visa-renewal", "change-status", "switching-jobs", "visas", "immigration"],
    ),
    (
        &["re-entry", "reentry", "minashi", "sainyukoku", "overseas-trip", "abroad", "leaving-temporarily", "keep-pr"],
        &["re-entry", "re-entry-permits", "overseas-trips", "immigration", "permanent-residency"],
    ),
    (
        &["lost-card", "stolen-card", "lost-residence", "lost-zairyu", "lost-passport", "stolen-passport", "reissue", "ishitsu"],
        &["lost-residence-card", "lost-passport", "residence-card", "immigration", "police"],
    ),
    (
        &["student", "student-visa", "ryugaku", "graduating", "graduation", "job-hunting", "shukatsu", "tokutei-katsudo"],
        &["student-visa", "job-hunting", "graduating", "part-time-work", "immigration"],
    ),
    (
        &["startup-visa", "business-manager", "keiei", "kanri", "j-find", "j-skip", "jfind", "jskip", "entrepreneur", "founder"],
        &["business-manager", "startup-visa", "entrepreneur", "immigration", "business"],
    ),
    (
        &["parents", "invite", "invitation", "visitor-visa", "tourist-visa", "short-term-stay", "elderly-parent", "family-visit", "父母", "探亲", "亲属访问", "老亲扶养", "短期滞在", "招へい"],
        &["bringing-parents", "visitor-visa", "short-term-stay", "invitations", "immigration"],
    ),
    (
        &["apostille", "notary", "notarize", "kosho", "yakuba", "translation", "translations", "embassy", "koin", "authentication"],
        &["apostille", "embassy", "translations", "notary", "immigration"],
    ),
    (
        &["dependent", "dependents", "28-hour", "28-hours", "part-time", "shikakugai", "katsudo", "family-visa", "103", "130"],
        &["dependent-visa", "part-time-work", "visas", "immigration"],
    ),
    (
        &["naturalization", "naturalize", "citizenship", "kika", "japanese-passport", "renounce"],
        &["naturalization", "kika", "permanent-residency", "immigration"],
    ),
    (
        &["maina", "mynaportal", "my-number-card", "maina-card", "health-card", "digital-certificate", "pin-reset", "个人番号", "个人编号卡", "迈纳卡", "マイナンバー"],
        &["maina-card", "mynaportal", "health-insurance", "ward-office", "immigration"],
    ),
    (
        &["marry", "married", "marriage", "wedding", "spouse", "wife", "husband", "divorce", "koseki", "konin", "结婚", "离婚", "配偶签证"],
        &["spouse-visa", "marriage", "divorce", "visas", "legal"],
    ),
    (
        &["move", "moving", "address", "ward", "yakusho", "cityhall", "juminhyo", "inkan", "hanko", "seal", "jitsuin", "stamp", "certificate", "tenshutsu", "tennyu", "搬家", "迁入", "转出", "住民票", "印章", "印鉴", "引越し", "転入", "転出"],
        &["ward-office", "moving", "juminhyo", "inkan", "certificates", "mynaportal"],
    ),
    // --- Taxes, Finance & Banking ---
    (
        &["tax", "taxes", "filing", "kakutei", "shinkoku", "nenmatsu", "gensen", "juminzei", "zeimusho", "overseas-assets", "etax", "non-permanent", "npr", "报税", "退税", "确定申告", "住民税", "確定申告"],
        &["taxes", "kakutei-shinkoku", "juminzei", "asset-reporting", "finance"],
    ),
    (
        &["wire", "transfer", "remit", "remittance", "remittances", "exchange", "currency", "yen", "usd", "dollar", "swift", "wise", "cash", "airport", "aml", "汇款", "换汇", "跨境转账"],
        &["currency-exchange", "remittances", "banking", "customs", "aml", "finance"],
    ),
    (
        &["bank", "banking", "bank-account", "credit-card", "cashless", "katakana", "middle-name", "paypay", "yucho", "furikomi", "银行卡", "银行开户", "开户", "信用卡", "銀行口座"],
        &["bank-account", "banking", "credit-cards", "cashless", "finance"],
    ),
    (
        &["credit-score", "credit-history", "cic", "jicc", "rejected", "rejection", "rejections", "credit-report", "kappu"],
        &["credit-cards", "credit-history", "cic", "rejections", "finance"],
    ),
    (
        &["nisa", "ideco", "invest", "investing", "stocks", "etf", "pension", "pensions", "nenkin"],
        &["nisa", "ideco", "pension", "investing", "retirement", "finance"],
    ),
    (
        &["lump-sum", "lumpsum", "dattai", "ichijikin", "totalization", "pension-refund", "withholding"],
        &["pension", "lump-sum", "totalization", "dattai-ichijikin", "leaving-japan"],
    ),
    (
        &["inheritance", "inherit", "gift-tax", "zoyo", "sozoku", "heirs", "estate", "overseas-inheritance"],
        &["inheritance-tax", "gift-tax", "taxes", "estate", "finance"],
    ),
    (
        &["side-income", "side-job", "fukugyo", "crypto", "bitcoin", "cryptocurrency", "200000", "zatsu", "rental-income"],
        &["side-income", "crypto", "rental-income", "taxes", "kakutei-shinkoku"],
    ),
    (
        &["invoice", "inboisu", "consumption-tax", "shohizei", "niwari", "kani-kazei", "qualified-invoice"],
        &["invoice-system", "consumption-tax", "freelancing", "taxes", "business"],
    ),
    (
        &["corporate-tax", "hojinzei", "business-bank", "corporate-bank", "yakuin", "hoshu", "director-salary", "kk", "gk"],
        &["business-bank", "corporate-taxes", "incorporation", "business", "finance"],
    ),
    (
        &["furusato", "nozei", "hometown", "donation", "medical-deduction", "iryohi"],
        &["furusato-nozei", "medical-deduction", "deductions", "taxes"],
    ),
    (
        &["rsu", "rsus", "stock-option", "stock-options", "equity", "vesting", "foreign-tax-credit", "amended", "shusei", "treaty", "cross-border"],
        &["cross-border-taxes", "rsus", "foreign-tax-credit", "taxes", "finance"],
    ),
    (
        &["life-insurance", "insurance-deduction", "seimei", "hoken", "kojo", "jishin"],
        &["life-insurance", "earthquake-insurance", "tax-deductions", "taxes", "finance"],
    ),
    // --- Work, Business & Retirement ---
    (
        &["job", "work", "employer", "fired", "dismissal", "resign", "resignation", "overtime", "leave", "vacation", "yukyu", "labor", "labour", "salary", "unpaid"],
        &["labor-law", "employment", "contracts", "unemployment", "hello-work", "disputes"],
    ),
    (
        &["naitei", "job-offer", "offer-letter", "probation", "shiyo", "non-compete", "noncompete", "kyogyo", "severance", "taishoku"],
        &["job-offers", "probation", "non-compete", "severance", "labor-law", "work"],
    ),
    (
        &["remote-work", "remote", "foreign-employer", "overseas-employer", "eor", "digital-nomad"],
        &["remote-work", "foreign-employer", "eor", "taxes", "work"],
    ),
    (
        &["rosai", "workers-comp", "work-injury", "workplace-injury", "injured", "commuting-accident", "tsukin"],
        &["workplace-injury", "workers-comp", "rosai", "labor-law", "healthcare"],
    ),
    (
        &["retire", "retiring", "retirement", "nenkin-net", "senior", "elderly", "pension-claim"],
        &["retiring", "retirement", "pension", "senior-benefits", "work"],
    ),
    (
        &["unemployment", "unemployed", "laid-off", "layoff", "hellowork", "reskilling", "nin-i", "keizoku", "kyoiku", "kunren"],
        &["unemployment", "hello-work", "job-loss", "reskilling", "health-insurance"],
    ),
    (
        &["harassment", "pawahara", "matahara", "maternity-leave", "paternity-leave", "caregiver", "kaigo-kyugyo", "ikukyuu", "childcare-leave"],
        &["harassment", "maternity-leave", "caregiver-leave", "labor-law", "work"],
    ),
    (
        &["freelance", "freelancing", "contractor", "sole", "proprietor", "kojin", "kaigyo", "aoiro", "blue-return", "incorporate", "company", "startup", "business", "jetro", "jfc"],
        &["freelancing", "sole-proprietor", "business", "incorporation", "invoice-system", "loans"],
    ),
    // --- Healthcare ---
    (
        &["doctor", "hospital", "clinic", "health", "insurance", "shakai", "nhi", "copay", "kogaku", "sick-leave", "shobyo", "看病", "医保", "医院", "健康保险", "健康保険"],
        &["healthcare", "health-insurance", "hospitals", "kogaku-ryoyohi", "sick-leave"],
    ),
    (
        &["english-doctor", "english-speaking", "referral", "shokaijo", "surcharge", "university-hospital", "iryo-joho", "himawari"],
        &["english-doctors", "referrals", "large-hospitals", "healthcare", "hospitals"],
    ),
    (
        &["chronic", "nanbyo", "intractable", "rare-disease", "cancer", "cancer-screening", "gan", "kenshin"],
        &["chronic-illness", "intractable-disease", "subsidies", "cancer-screening", "healthcare"],
    ),
    (
        &["glasses", "contacts", "contact-lens", "contact-lenses", "eye", "eyes", "ganka", "optometrist", "lasik", "hearing-aid", "ophthalmology"],
        &["eye-care", "glasses", "contact-lenses", "hearing-aids", "healthcare"],
    ),
    (
        &["flu", "covid", "shingles", "travel-vaccine", "travel-clinic", "forth", "immunization", "vaccination", "vaccinations"],
        &["vaccinations", "flu", "covid", "travel-clinics", "healthcare"],
    ),
    (
        &["hospitalization", "admitted", "surgery", "operation", "interpreter", "medical-interpreter", "gendogaku", "discharge", "inpatient"],
        &["hospitalization", "surgery", "medical-interpreters", "kogaku-ryoyohi", "healthcare"],
    ),
    (
        &["ambulance", "emergency", "emergencies", "119", "7119", "mental", "psychiatrist", "therapy", "depression", "anxiety", "fever"],
        &["emergencies", "ambulance", "mental-health", "7119", "healthcare"],
    ),
    (
        &["adhd", "concerta", "vyvanse", "adderall", "ritalin", "strattera", "intuniv", "atomoxetine", "guanfacine", "methylphenidate", "lisdexamfetamine", "stimulant", "refill", "patient-card", "controlled"],
        &["adhd", "concerta", "vyvanse", "medications", "prescriptions", "controlled-drugs", "healthcare"],
    ),
    (
        &["shogaisha", "techo", "disability-certificate", "mental-disability", "jiritsu", "seishin", "mirairo", "doji-shinsei", "copay", "10-percent"],
        &["disability-certificate", "shogaisha-techo", "jiritsu-shien-iryo", "mental-health", "tax-deduction", "transit-discounts", "healthcare"],
    ),
    (
        &["dentist", "dental", "tooth", "teeth", "prescription", "pharmacy", "medicine", "medication", "checkup", "kenko", "shindan", "okusuri", "yunyu", "kakuninsho", "yakkan", "带药", "处方药", "违禁药", "牙科", "体检", "薬監証明", "輸入確認書"],
        &["dentists", "medications", "prescriptions", "checkups", "importing-medicine", "healthcare"],
    ),
    (
        &["nursing", "kaigo", "long-term-care", "age-40", "disability", "care-insurance"],
        &["nursing-care", "kaigo-hoken", "disability", "disability-certificate", "healthcare"],
    ),
    // --- Mobility, Cars, Transit & Shipping ---
    (
        &["drive", "driving", "driver", "license", "licence", "gaimen", "kirikae", "car", "cars", "vehicle", "jibaiseki", "samezu", "fuchu", "carseat", "驾照", "换驾照", "开车", "運転免許", "外免切替"],
        &["driving", "drivers-license", "cars", "shaken", "insurance", "mobility"],
    ),
    (
        &["used-car", "kei", "kei-car", "white-plate", "shaken", "shako", "parking", "garage", "weight-tax", "auto-tax", "car-tax"],
        &["used-car", "shaken", "parking", "car-taxes", "cars", "mobility"],
    ),
    (
        &["gold-license", "blue-license", "license-renewal", "ticket", "tickets", "speeding", "violation", "dui", "suspension", "menkyo"],
        &["license-renewal", "gold-license", "traffic-tickets", "driving", "mobility"],
    ),
    (
        &["commuter", "teikiken", "suica", "pasmo", "shinkansen", "smartex", "ekinet", "etc", "toll", "tolls", "highway", "expressway", "train"],
        &["commuter-passes", "ic-cards", "etc", "highway-tolls", "mobility"],
    ),
    (
        &["shipping", "unaccompanied", "baggage", "bekko", "bekkohin", "c-5360", "c5360", "household-goods", "sea-freight", "freight"],
        &["international-shipping", "household-goods", "customs", "moving", "mobility"],
    ),
    (
        &["bike", "bicycle", "bicycles", "cycling", "mamachari", "blue-ticket", "helmet", "bohan", "toroku", "bicycle-insurance", "自行车", "单车", "自転車"],
        &["bicycles", "cycling", "traffic-fines", "bicycle-insurance", "mobility"],
    ),
    (
        &["mail", "package", "parcel", "delivery", "deliveries", "customs", "duty", "duties", "import", "importing", "fuzai", "redelivery", "forwarding", "tensou", "japan-post"],
        &["mail", "deliveries", "customs", "duties", "importing"],
    ),
    // --- Legal, Consumer Rights, Safety & Leaving Japan ---
    (
        &["small-claims", "shogaku", "sosho", "sue", "lawsuit", "court", "mediation", "minji-chotei", "600000", "summary-court"],
        &["small-claims", "civil-mediation", "disputes", "courts", "legal-exit"],
    ),
    (
        &["dv", "domestic-violence", "abuse", "stalking", "stalker", "emergency-shelter", "shien-sochi", "restraining-order", "hide-address"],
        &["domestic-violence", "stalking", "shelters", "safety", "legal-exit"],
    ),
    (
        &["subscription", "gym", "cancel-gym", "chargeback", "online-shopping", "dark-pattern", "esthetic", "auto-renew", "refund"],
        &["online-shopping", "subscriptions", "gym-cancellation", "consumer-rights", "legal-exit"],
    ),
    (
        &["defamation", "meiyo", "kison", "libel", "slander", "cyber", "cybercrime", "online-harassment", "romance-scam", "investment-scam", "privacy", "doxxing"],
        &["defamation", "privacy", "cyber-scams", "online-harassment", "legal-exit"],
    ),
    (
        &["death", "died", "funeral", "cremation", "shibo", "repatriation", "sosaihi", "bereavement", "passed-away"],
        &["death", "funerals", "repatriation", "legal-exit"],
    ),
    (
        &["police", "koban", "110", "9110", "lost", "wallet", "accident", "crash", "theft", "crime", "safety"],
        &["police", "lost-property", "traffic-accidents", "safety", "legal-exit"],
    ),
    (
        &["will", "wills", "igonsho", "iryubun", "probate"],
        &["wills", "estate-planning", "inheritance", "legal-exit"],
    ),
    (
        &["cooling", "cancel", "cancellation", "188", "consumer", "lawyer", "legal", "houterasu", "leave", "leaving", "depart", "departure", "exit", "nozei-kanrinin", "tax-agent"],
        &["consumer-rights", "cooling-off", "legal-aid", "leaving-japan", "exit-tax", "contracts"],
    ),
    // --- Kanto Neighborhoods -> Municipalities ---
    (&["sangenjaya", "futako", "shimokitazawa", "setagaya", "世田谷", "世田谷区"], &["setagaya-ku", "tokyo"]),
    (&["shibuya", "ebisu", "harajuku", "daikanyama", "yoyogi", "涩谷", "涩谷区", "渋谷", "渋谷区"], &["shibuya-ku", "tokyo"]),
    (&["shinjuku", "yotsuya", "takadanobaba", "kagurazaka", "okubo", "新宿", "新宿区"], &["shinjuku-ku", "tokyo"]),
    (&["roppongi", "azabu", "akasaka", "minato", "tamachi", "港区", "六本木", "麻布"], &["minato-ku", "tokyo"]),
    (&["meguro", "nakameguro", "jiyugaoka", "gakugei", "目黑", "目黑区", "目黒", "目黒区"], &["meguro-ku", "tokyo"]),
    (&["yokohama", "minatomirai", "kannai", "aoba", "横滨", "横滨市", "横浜", "横浜市"], &["yokohama-shi", "kanagawa"]),
    (&["kawasaki", "musashikosugi", "kosugi", "mizonokuchi", "川崎", "川崎市"], &["kawasaki-shi", "kanagawa"]),
    (&["kamakura", "ofuna", "hase", "yuigahama", "shonan", "镰仓", "镰仓市", "鎌倉", "鎌倉市"], &["kamakura-shi", "kanagawa"]),
    (&["saitama", "omiya", "urawa", "shintoshin", "埼玉", "埼玉市", "さいたま", "さいたま市"], &["saitama-shi", "saitama"]),
    (&["chiba", "makuhari", "kaihinmakuhari", "inage", "千叶", "千叶市", "千葉", "千葉市"], &["chiba-shi", "chiba"]),
    (&["osaka", "umeda", "namba", "tennoji", "nakanoshima", "大阪", "大阪市"], &["osaka-shi", "osaka", "kansai"]),
    (&["kyoto", "kokoka", "shijo", "karasuma", "京都", "京都市"], &["kyoto-shi", "kyoto", "kansai"]),
    (&["kobe", "sannomiya", "hyogo", "kicc", "rokko", "神戸", "神戸市", "神户", "神户市", "兵庫", "兵库"], &["kobe-shi", "hyogo", "kansai"]),
    (&["kansai", "kinki", "関西", "近畿", "关西"], &["osaka-shi", "kyoto-shi", "kobe-shi"]),
    // --- Calculators, Mail Decoder, Calendar, Phrasebook, Checklist & Area Compare ---
    (
        &["take-home", "takehome", "net-pay", "tedori", "paycheck", "shakai-hoken", "kyokai-kenpo", "withholding", "税后", "税后薪资", "到手工资", "手取り"],
        &["take-home", "taxes", "furusato-nozei", "health-insurance", "pension"],
    ),
    (
        &["furusato-nozei", "furusato", "hometown-tax", "gensen", "withholding-slip", "故乡纳税", "家乡税", "ふるさと納税", "源泉徴収票", "ワンストップ特例"],
        &["furusato", "furusato-nozei", "taxes", "deductions"],
    ),
    (
        &["move-in", "movein", "initial-cost", "upfront-cost", "shoki-hiyo", "初期费用", "初期費用"],
        &["movein-cost", "renting", "broker-fees", "key-money", "ur"],
    ),
    (
        &["envelope", "postcard", "hagaki", "fuzaihyo", "tokusokujo", "nofusho", "payment-slip", "red-envelope", "decode-mail", "信件解码", "日语信件", "不在票", "督促状", "催缴单", "郵便物"],
        &["mail-decoder", "deliveries", "taxes", "ward-office"],
    ),
    (
        &["calendar", "deadline", "deadlines", "ics", "ical", "schedule", "due-date", "日历", "截止日", "期限", "カレンダー"],
        &["calendar", "taxes", "ward-office", "visas"],
    ),
    (
        &["phrase", "phrases", "phrasebook", "vocabulary", "glossary", "flashcard", "flashcards", "词典", "常用语", "窗口日语", "フレーズ"],
        &["phrases", "counter", "ward-office"],
    ),
    (
        &["checklist", "personal-plan", "tailored", "household", "profile", "my-plan", "待办清单", "个人清单", "チェックリスト"],
        &["checklist", "ward-office", "moving"],
    ),
    (
        &["compare", "comparison", "side-by-side", "versus", "vs", "which-ward", "对比", "比较", "自治体比較"],
        &["areas-compare", "ward-office", "moving"],
    ),
    (
        &["sudafed", "pseudoephedrine", "ambien", "zolpidem", "xanax", "alprazolam", "valium", "diazepam", "lorazepam", "clonazepam", "modafinil", "vicks", "melatonin", "codeine", "oxycodone", "cbd", "medicine-checker", "带药入境", "药品查询", "药品检查", "持込薬"],
        &["importing-medicine", "medications", "controlled-drugs", "yunyu-kakuninsho", "healthcare"],
    ),
    (
        &["wareki", "reiwa", "heisei", "showa", "taisho", "meiji", "gannen", "era-converter", "paper-form", "form-helper", "和历", "年号", "公历", "纸质表格", "和暦", "書類"],
        &["ward-office", "moving", "taxes", "visa-renewal", "furusato-nozei"],
    ),
];

/// Optimal String Alignment (Damerau-Levenshtein) distance treating adjacent transpositions
/// (e.g. `panle` -> `panel`) as distance 1.
pub fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let n = a_chars.len();
    let m = b_chars.len();

    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }

    let cols = m + 1;
    let mut d = vec![0usize; (n + 1) * cols];
    for i in 0..=n {
        d[i * cols] = i;
    }
    for (j, cell) in d.iter_mut().enumerate().take(m + 1) {
        *cell = j;
    }

    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            let mut best = (d[(i - 1) * cols + j] + 1)
                .min(d[i * cols + (j - 1)] + 1)
                .min(d[(i - 1) * cols + (j - 1)] + cost);

            if i > 1
                && j > 1
                && a_chars[i - 1] == b_chars[j - 2]
                && a_chars[i - 2] == b_chars[j - 1]
            {
                best = best.min(d[(i - 2) * cols + (j - 2)] + 1);
            }
            d[i * cols + j] = best;
        }
    }
    d[n * cols + m]
}

fn tokenize(raw: &str) -> Vec<String> {
    raw.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .map(|t| t.trim_matches(['-', '_']).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

fn is_ascii_word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn build_vocabulary(guides: &[Guide]) -> HashMap<String, u32> {
    let mut vocab: HashMap<String, u32> = HashMap::new();

    let mut add = |word: &str, weight: u32| {
        let w = word.trim_matches(['-', '_']).to_lowercase();
        if w.len() >= 3 && is_ascii_word(&w) && !STOP_WORDS.contains(&w.as_str()) {
            *vocab.entry(w).or_insert(0) += weight;
        }
    };

    for (triggers, expansions) in INTENT_RULES {
        for &t in *triggers {
            add(t, 8);
            for part in t.split('-') {
                add(part, 5);
            }
        }
        for &e in *expansions {
            add(e, 6);
            for part in e.split('-') {
                add(part, 5);
            }
        }
    }

    for g in guides {
        for part in g.slug.split('-') {
            add(part, 10);
        }
        for tok in tokenize(&g.title) {
            add(&tok, 9);
        }
        for t in &g.topics {
            add(t, 10);
            for part in t.split('-') {
                add(part, 8);
            }
        }
        for p in &g.scope.prefectures {
            add(p, 9);
        }
        for m in &g.scope.municipalities {
            add(m, 9);
            for part in m.split('-') {
                add(part, 7);
            }
        }
        for term in &g.japanese_terms {
            for tok in tokenize(&term.romaji) {
                add(&tok, 8);
            }
            for tok in tokenize(&term.english) {
                add(&tok, 3);
            }
        }
        for tok in tokenize(&g.summary) {
            add(&tok, 2);
        }
    }

    // Include Area Hub, Counter Packet, Mail Decoder, and Calendar terms in vocabulary for typo correction
    for item in mail_decoder::all_mail_items() {
        for tok in tokenize(&item.title) {
            add(&tok, 4);
        }
        for kw in &item.keywords {
            for tok in tokenize(kw) {
                add(&tok, 5);
            }
        }
    }
    for d in calendar::all_deadlines() {
        for tok in tokenize(&d.title) {
            add(&tok, 4);
        }
    }
    for m in medicine_checker::all_medicines() {
        for tok in tokenize(&m.generic_name) {
            add(&tok, 6);
        }
        for b in &m.brand_names {
            for tok in tokenize(b) {
                add(&tok, 8);
            }
        }
    }
    for f in form_helper::all_paper_forms() {
        for tok in tokenize(&f.title) {
            add(&tok, 5);
        }
    }

    // Include Area Hub & Counter Packet terms in vocabulary for typo correction
    for a in areas::all_areas() {
        for part in a.slug.split('-') {
            add(part, 12);
        }
        for tok in tokenize(&a.name) {
            add(&tok, 10);
        }
        add(&a.prefecture, 10);
    }
    for p in packets::all_packets() {
        for part in p.slug.split('-') {
            add(part, 8);
        }
        for tok in tokenize(&p.title) {
            add(&tok, 7);
        }
    }

    // High-value English words & Kanto place names
    for extra in [
        "subsidy", "subsidies", "tokyo", "kanagawa", "saitama", "chiba", "yokohama", "kawasaki",
        "kamakura", "setagaya", "shibuya", "shinjuku", "minato", "meguro", "nerima", "sangenjaya",
        "panel", "panels", "solar", "battery", "daycare", "hoikuen", "babysitter", "mortgage",
        "contract", "deposit", "pension", "remittance", "currency", "exchange", "ambulance",
        "license", "freelance", "startup", "leaving", "cooling", "bicycle", "bicycles", "dentist",
        "dental", "medicine", "medication", "prescription", "adhd", "concerta", "vyvanse", "adderall",
        "strattera", "intuniv", "disability", "shogaisha", "techo", "jiritsu", "refill",
        "newborn", "naturalization", "dependent",
        "unemployment", "harassment", "customs", "delivery", "police", "accident", "inheritance",
        "evacuation", "condo", "mansion", "hazard", "quarantine", "rabies", "internet", "fiber",
        "mobile", "vaccines", "pediatrics", "tuition", "reskilling", "overtime", "renewal",
        "akiya", "brokerage", "broker", "hikkoshi", "moving", "typhoon", "sharehouse", "mold",
        "shaken", "shinkansen", "commuter", "shipping", "reentry", "passport", "apostille",
        "custody", "divorce", "epidural", "prenatal", "gakudo", "scholarship", "allergies",
        "credit", "totalization", "crypto", "invoice", "corporate", "naitei", "probation",
        "noncompete", "severance", "remote", "rosai", "retiring", "referral", "chronic",
        "glasses", "contacts", "hospitalization", "surgery", "interpreter", "lawsuit",
        "mediation", "stalking", "shelter", "subscription", "chargeback", "defamation",
        "funeral", "cremation", "repatriation", "calculator", "checklist", "packet",
        "prestia", "shinsei", "zankure", "revolving", "ribo", "mycar", "financing", "borrow",
        "furusato", "gensen", "tedori", "take-home", "movein", "fuzaihyo", "tokusokujo", "hagaki",
        "nofusho", "phrasebook", "calendar", "deadlines", "compare", "decoder", "decode",
        "wareki", "reiwa", "heisei", "showa", "taisho", "meiji", "gannen",
        "zolpidem", "ambien", "xanax", "alprazolam", "valium", "diazepam", "sudafed",
        "pseudoephedrine", "codeine", "oxycodone", "melatonin", "vicks", "modafinil",
    ] {
        add(extra, 12);
    }

    vocab
}

fn find_best_typo_correction(token: &str, vocab: &HashMap<String, u32>) -> Option<(String, usize)> {
    if !is_ascii_word(token) || token.len() < 4 || STOP_WORDS.contains(&token) {
        return None;
    }
    if vocab.contains_key(token) {
        return None;
    }
    if token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let max_dist = if token.len() <= 4 { 1 } else { 2 };
    let mut best: Option<(String, usize, bool, u32)> = None;

    for (cand, &freq) in vocab {
        if cand.len().abs_diff(token.len()) > max_dist {
            continue;
        }
        let dist = damerau_levenshtein(token, cand);
        if dist == 0 || dist > max_dist {
            continue;
        }
        let first_matches = token.as_bytes()[0] == cand.as_bytes()[0];
        if dist == 2 && !first_matches {
            continue;
        }
        let has_prefix3 = token
            .bytes()
            .zip(cand.bytes())
            .take_while(|(a, b)| a == b)
            .count()
            >= 3;

        let is_better = match &best {
            None => true,
            Some((_, best_dist, best_p3, best_freq)) => {
                dist < *best_dist
                    || (dist == *best_dist && has_prefix3 && !*best_p3)
                    || (dist == *best_dist && has_prefix3 == *best_p3 && freq > *best_freq)
            }
        };
        if is_better {
            best = Some((cand.clone(), dist, has_prefix3, freq));
        }
    }

    best.map(|(w, d, _, _)| (w, d))
}

fn extract_host(url: &str) -> String {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url)
        .trim_start_matches("www.")
        .to_string()
}

struct TargetedSnippet {
    text: String,
    section: Option<String>,
    anchor: Option<String>,
}

/// Strip markdown emphasis (`**bold**`, `*italic*`, `` `code` ``) cleanly for plain-text snippets.
pub fn strip_md_emphasis(raw: &str) -> String {
    let no_bold_code = raw.replace("**", "").replace('`', "");
    let chars: Vec<char> = no_bold_code.chars().collect();
    let mut out = String::with_capacity(no_bold_code.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '*' {
            // Find matching closing '*' for inline *italic* span (non-space right after opening '*')
            if i + 1 < chars.len() && !chars[i + 1].is_whitespace() {
                if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '*') {
                    let end = i + 1 + rel_end;
                    if end > i + 1 && !chars[end - 1].is_whitespace() {
                        for &c in &chars[i + 1..end] {
                            out.push(c);
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
            // Drop stray markdown bullet/emphasis asterisks at token boundaries
            let prev_ws = i == 0 || chars[i - 1].is_whitespace();
            let next_ws = i + 1 >= chars.len() || chars[i + 1].is_whitespace();
            if prev_ws || next_ws {
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn clean_md_line(line: &str) -> String {
    let trimmed = line
        .trim()
        .trim_start_matches('#')
        .trim_start_matches('-')
        .trim_start_matches('*')
        .trim();
    strip_md_emphasis(trimmed)
}

/// UTF-8-safe ~190-char excerpt centered around the first matched term.
fn extract_centered_window(text: &str, terms: &[String], max_chars: usize) -> String {
    let total_chars = text.chars().count();
    if total_chars <= max_chars {
        return text.trim().to_string();
    }

    let lower = text.to_lowercase();
    let mut first_char_pos: Option<usize> = None;
    for term in terms {
        if term.chars().count() < 2 {
            continue;
        }
        if let Some(byte_idx) = lower.find(term) {
            let char_idx = lower[..byte_idx].chars().count();
            first_char_pos = Some(match first_char_pos {
                Some(prev) => prev.min(char_idx),
                None => char_idx,
            });
        }
    }

    let anchor_pos = first_char_pos.unwrap_or(0);
    let lead_context = max_chars / 3;
    let start_char = anchor_pos.saturating_sub(lead_context);
    let end_char = (start_char + max_chars).min(total_chars);
    let adjusted_start = if end_char == total_chars {
        total_chars.saturating_sub(max_chars)
    } else {
        start_char
    };

    let chars: Vec<char> = text.chars().collect();
    let mut lo = adjusted_start;
    let mut hi = end_char;

    if lo > 0 && chars[lo].is_ascii_alphanumeric() && chars[lo - 1].is_ascii_alphanumeric() {
        while lo < hi && chars[lo] != ' ' {
            lo += 1;
        }
        while lo < hi && chars[lo] == ' ' {
            lo += 1;
        }
    }
    if hi < total_chars
        && hi > lo
        && chars[hi - 1].is_ascii_alphanumeric()
        && chars[hi].is_ascii_alphanumeric()
    {
        let mut back = hi;
        while back > lo && chars[back - 1] != ' ' {
            back -= 1;
        }
        if back > lo + 20 {
            hi = back;
        }
    }

    let slice: String = chars[lo..hi].iter().collect();
    let slice_trimmed = slice.trim();
    let mut out = String::new();
    if lo > 0 {
        out.push('…');
    }
    out.push_str(slice_trimmed);
    if hi < total_chars {
        out.push('…');
    }
    out
}

fn count_term_hits(text_lower: &str, terms: &[String]) -> usize {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut hits = 0usize;
    for term in terms {
        if term.chars().count() >= 2 && seen.insert(term.as_str()) && text_lower.contains(term.as_str()) {
            hits += 1;
        }
    }
    hits
}

fn build_targeted_snippet(guide: &Guide, core_terms: &[String], all_terms: &[String]) -> TargetedSnippet {
    let mut candidates: Vec<(usize, String, Option<String>, Option<String>)> = Vec::new();

    for trap in &guide.sections.common_traps {
        candidates.push((
            0,
            strip_md_emphasis(trap),
            Some("Watch out for".to_string()),
            Some("watch-out-for".to_string()),
        ));
    }
    for line in guide.sections.body_markdown.lines() {
        let cleaned = clean_md_line(line);
        if cleaned.chars().count() >= 20 {
            candidates.push((
                1,
                cleaned,
                Some("Step by step".to_string()),
                Some("step-by-step".to_string()),
            ));
        }
    }
    for ex in &guide.sections.worked_examples {
        candidates.push((
            2,
            strip_md_emphasis(&format!("{}: {}", ex.municipality, ex.details)),
            Some(ex.municipality.clone()),
            Some("real-examples".to_string()),
        ));
    }
    if !guide.sections.local_lookup_playbook.is_empty() {
        candidates.push((
            3,
            strip_md_emphasis(&guide.sections.local_lookup_playbook),
            Some("Check the rules in your city".to_string()),
            Some("local-rules".to_string()),
        ));
    }
    if !guide.sections.national_framework.is_empty() {
        candidates.push((
            4,
            strip_md_emphasis(&guide.sections.national_framework),
            Some("How it works in Japan".to_string()),
            Some("how-it-works".to_string()),
        ));
    }
    candidates.push((5, strip_md_emphasis(&guide.summary), None, None));

    struct BestCandidate {
        core_hits: usize,
        all_hits: usize,
        prio: usize,
        text: String,
        section: Option<String>,
        anchor: Option<String>,
    }

    let mut best: Option<BestCandidate> = None;
    for (prio, text, section, anchor) in candidates {
        let low = text.to_lowercase();
        let core_hits = count_term_hits(&low, core_terms);
        let all_hits = count_term_hits(&low, all_terms);
        if core_hits == 0 && all_hits == 0 {
            continue;
        }
        let is_better = match &best {
            None => true,
            Some(b) => {
                core_hits > b.core_hits
                    || (core_hits == b.core_hits && all_hits > b.all_hits)
                    || (core_hits == b.core_hits && all_hits == b.all_hits && prio < b.prio)
            }
        };
        if is_better {
            best = Some(BestCandidate {
                core_hits,
                all_hits,
                prio,
                text,
                section,
                anchor,
            });
        }
    }

    if let Some(b) = best {
        let win_terms = if core_terms.is_empty() { all_terms } else { core_terms };
        TargetedSnippet {
            text: extract_centered_window(&b.text, win_terms, 195),
            section: b.section,
            anchor: b.anchor,
        }
    } else {
        TargetedSnippet {
            text: truncate_chars(&strip_md_emphasis(&guide.summary), 195),
            section: None,
            anchor: None,
        }
    }
}

fn find_matched_jp_term(guide: &Guide, raw_query: &str, terms: &[String]) -> Option<Value> {
    let raw_low = raw_query.to_lowercase();
    for t in &guide.japanese_terms {
        let hay = format!("{} {} {}", t.kanji, t.reading, t.romaji).to_lowercase();
        let direct = raw_low.chars().count() >= 2 && hay.contains(&raw_low);
        let tok_hit = terms
            .iter()
            .any(|tok| tok.chars().count() >= 2 && hay.contains(tok.as_str()));
        if direct || tok_hit {
            return Some(json!({
                "kanji": t.kanji,
                "romaji": t.romaji,
            }));
        }
    }
    for t in &guide.japanese_terms {
        let hay_en = format!("{} {}", t.english, t.counter_phrase_english).to_lowercase();
        let direct = raw_low.chars().count() >= 3 && hay_en.contains(&raw_low);
        let tok_hit = terms
            .iter()
            .any(|tok| tok.chars().count() >= 3 && hay_en.contains(tok.as_str()));
        if direct || tok_hit {
            return Some(json!({
                "kanji": t.kanji,
                "romaji": t.romaji,
            }));
        }
    }
    None
}

/// Deterministically recommends up to `limit` related guides using:
/// +4 journey neighbor, +3 per shared topic, +2 per shared life_stage, +2 same category.
/// Surfaces at least 1 cross-category bridge if any cross-category guide scores >= 3.
pub fn find_related_guides<'a>(
    all_guides: &'a [Guide],
    current: &Guide,
    journey_neighbors: &[&str],
    limit: usize,
) -> Vec<&'a Guide> {
    let cur_topics: HashSet<&str> = current.topics.iter().map(String::as_str).collect();
    let cur_stages: HashSet<&str> = current.scope.life_stages.iter().map(String::as_str).collect();

    let mut ranked: Vec<(u32, bool, &'a Guide)> = Vec::new();
    for g in all_guides {
        if g.slug == current.slug {
            continue;
        }
        let mut score: u32 = 0;
        if journey_neighbors.contains(&g.slug.as_str()) {
            score += 4;
        }
        for t in &g.topics {
            if cur_topics.contains(t.as_str()) {
                score += 3;
            }
        }
        for ls in &g.scope.life_stages {
            if cur_stages.contains(ls.as_str()) {
                score += 2;
            }
        }
        let same_cat = g.category == current.category;
        if same_cat {
            score += 2;
        }
        if score > 0 {
            ranked.push((score, same_cat, g));
        }
    }

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.slug.cmp(&b.2.slug)));

    let mut out: Vec<&'a Guide> = ranked.iter().take(limit).map(|(_, _, g)| *g).collect();
    if limit > 0 && out.iter().all(|g| g.category == current.category) {
        if let Some((_, _, bridge)) = ranked.iter().find(|(score, same_cat, _)| !*same_cat && *score >= 3) {
            if out.len() == limit {
                out.pop();
            }
            out.push(*bridge);
        }
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn append_mail_entities(
    raw_low: &str,
    trimmed: &str,
    core_terms: &[String],
    cjk_bigrams: &[String],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let has_non_ascii = !raw_low.is_ascii();
    let mail_hint = core_terms.iter().any(|ct| {
        matches!(
            ct.as_str(),
            "mail"
                | "letter"
                | "envelope"
                | "notice"
                | "bill"
                | "slip"
                | "postcard"
                | "hagaki"
                | "fuzaihyo"
                | "tokusokujo"
                | "nofusho"
                | "decode"
                | "decoder"
        )
    }) || (has_non_ascii
        && ["信件", "信封", "明信片", "解码", "不在票", "督促状", "催缴", "郵便", "封筒", "はがき"]
            .iter()
            .any(|k| raw_low.contains(k)));
    let mail_zh = has_non_ascii.then(|| i18n::localized_mail_dataset(ReaderLang::ZhHans)).flatten();
    let mail_ja = has_non_ascii.then(|| i18n::localized_mail_dataset(ReaderLang::Ja)).flatten();
    let mut matches: Vec<(u32, String, Value)> = Vec::new();

    for item in mail_decoder::all_mail_items() {
        let mut score: u32 = 0;
        let title_low = item.title.to_lowercase();
        let romaji_low = item.romaji.to_lowercase();
        let sender_low = item.sender.to_lowercase();
        let clues_low = item.envelope_clues.to_lowercase();
        let kw_low: Vec<String> = item.keywords.iter().map(|k| k.to_lowercase()).collect();

        if item.id == raw_low || item.japanese_title == trimmed {
            score += 90;
        } else if raw_low.chars().count() >= 2
            && (title_low.contains(raw_low)
                || item.japanese_title.contains(trimmed)
                || kw_low.iter().any(|k| k == raw_low))
        {
            score += 55;
        }

        if has_non_ascii {
            for tr in [
                mail_zh.and_then(|d| d.items.get(&item.id)),
                mail_ja.and_then(|d| d.items.get(&item.id)),
            ]
            .into_iter()
            .flatten()
            {
                let tr_title = tr.title.to_lowercase();
                let tr_sum = tr.summary.to_lowercase();
                let tr_clues = tr.envelope_clues.join(" ").to_lowercase();
                if raw_low.chars().count() >= 2 && tr_title.contains(raw_low) {
                    score += 55;
                }
                for term in core_terms
                    .iter()
                    .filter(|t| !t.is_ascii() && t.chars().count() >= 2)
                {
                    if tr_title.contains(term.as_str()) {
                        score += 24;
                    } else if tr_sum.contains(term.as_str()) || tr_clues.contains(term.as_str()) {
                        score += 12;
                    }
                }
                for bi in cjk_bigrams {
                    if tr_title.contains(bi.as_str()) {
                        score += 14;
                    } else if tr_sum.contains(bi.as_str()) || tr_clues.contains(bi.as_str()) {
                        score += 6;
                    }
                }
            }
        }

        for term in core_terms {
            if kw_low.iter().any(|k| k == term) || romaji_low.contains(term.as_str()) {
                score += 32;
            } else if title_low.contains(term.as_str())
                || item.japanese_title.contains(term.as_str())
            {
                score += 22;
            } else if kw_low.iter().any(|k| k.contains(term.as_str()))
                || sender_low.contains(term.as_str())
                || clues_low.contains(term.as_str())
            {
                score += 12;
            }
        }
        if mail_hint && score > 0 {
            score += 18;
        }
        if score >= 36 {
            matches.push((
                score,
                format!("mail_item:{}", item.id),
                json!({
                    "kind": "mail_item",
                    "kind_label": "Mail decoder",
                    "slug": item.id,
                    "title": format!("{} ({})", item.title, item.japanese_title),
                    "summary": truncate_chars(&item.summary, 150),
                    "url": format!("/tools/mail-decoder?doc={}", item.id),
                    "score": score,
                }),
            ));
        }
    }

    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.extend(matches.into_iter().take(2));
}

fn append_medicine_entities(
    raw_low: &str,
    trimmed: &str,
    core_terms: &[String],
    cjk_bigrams: &[String],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let has_non_ascii = !raw_low.is_ascii();
    let med_hint = core_terms.iter().any(|t| {
        matches!(
            t.as_str(),
            "medicine" | "medication" | "import" | "yunyu" | "kakuninsho" | "yakkan" | "adhd"
                | "prescription" | "controlled" | "customs"
        )
    }) || (has_non_ascii
        && ["带药", "处方药", "药品", "违禁药", "精神类", "輸入確認書", "薬監証明", "持込薬"]
            .iter()
            .any(|k| raw_low.contains(k)));
    let med_zh = has_non_ascii
        .then(|| i18n::localized_medicine_dataset(ReaderLang::ZhHans))
        .flatten();
    let med_ja = has_non_ascii
        .then(|| i18n::localized_medicine_dataset(ReaderLang::Ja))
        .flatten();
    let mut matches: Vec<(u32, String, Value)> = Vec::new();
    for entry in medicine_checker::all_medicines() {
        let mut score: u32 = 0;
        let gen_low = entry.generic_name.to_lowercase();
        let brands_low: Vec<String> = entry.brand_names.iter().map(|b| b.to_lowercase()).collect();

        if brands_low.iter().any(|b| b == raw_low) || gen_low == raw_low {
            score += 95;
        } else if raw_low.chars().count() >= 3
            && (brands_low.iter().any(|b| b.contains(raw_low))
                || gen_low.contains(raw_low)
                || entry.japanese_name.contains(trimmed))
        {
            score += 60;
        }

        if has_non_ascii {
            for tr in [
                med_zh.and_then(|d| d.entries.get(&entry.id)),
                med_ja.and_then(|d| d.entries.get(&entry.id)),
            ]
            .into_iter()
            .flatten()
            {
                let lim = tr.limit_summary.to_lowercase();
                let act = tr.action_required.to_lowercase();
                let wat = tr.watch_out.to_lowercase();
                for term in core_terms.iter().filter(|t| !t.is_ascii()) {
                    if term.chars().count() >= 2
                        && (lim.contains(term.as_str())
                            || act.contains(term.as_str())
                            || wat.contains(term.as_str()))
                    {
                        score += 24;
                    }
                }
                for bi in cjk_bigrams {
                    if lim.contains(bi.as_str()) || wat.contains(bi.as_str()) {
                        score += 10;
                    }
                }
            }
        }

        for term in core_terms {
            if term.len() < 3 && term.is_ascii() {
                continue;
            }
            if brands_low.iter().any(|b| b == term) {
                score += 65;
            } else if brands_low.iter().any(|b| {
                b.split(|c: char| !c.is_alphanumeric())
                    .any(|p| p == term)
            }) || gen_low
                .split(|c: char| !c.is_alphanumeric())
                .any(|p| p == term)
            {
                score += 48;
            } else if entry.japanese_name.contains(term.as_str()) {
                score += 45;
            }
        }
        if med_hint && score > 0 {
            score += 18;
        }
        if score >= 45 {
            matches.push((
                score,
                format!("medicine_entry:{}", entry.id),
                json!({
                    "kind": "medicine",
                    "kind_label": "Medicine checker",
                    "slug": entry.id,
                    "title": format!("{} ({})", entry.generic_name, entry.brand_names.first().map(String::as_str).unwrap_or("")),
                    "summary": truncate_chars(&entry.limit_summary, 150),
                    "url": format!("/tools/medicine-checker?med={}#med-detail", entry.id),
                    "score": score,
                }),
            ));
        }
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.extend(matches.into_iter().take(2));
}

fn append_form_helper_entities(
    raw_low: &str,
    trimmed: &str,
    core_terms: &[String],
    cjk_bigrams: &[String],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let has_non_ascii = !raw_low.is_ascii();
    let wareki_triggers = [
        "wareki", "reiwa", "heisei", "showa", "taisho", "meiji", "gannen", "era", "和暦", "西暦",
        "和历", "公历", "年号", "纸质表格", "令和", "平成", "昭和", "元年", "paper-form", "form-helper",
    ];
    let mut wareki_score: u32 = 0;
    for tr in wareki_triggers {
        if core_terms.iter().any(|ct| ct == tr) || (tr.chars().count() >= 2 && raw_low.contains(tr))
        {
            wareki_score += 44;
        }
    }
    if wareki_score >= 44 {
        scored.push((
            wareki_score,
            "tool:form-helper".to_string(),
            json!({
                "kind": "tool",
                "kind_label": "Form helper",
                "slug": "form-helper",
                "title": "Wareki Era Converter & Japanese Paper-Form Helper",
                "summary": "Convert Western/Wareki dates (Meiji to Reiwa) and read field-by-field kanji cheat sheets for 5 recurring Japanese forms.",
                "url": "/tools/form-helper",
                "score": wareki_score,
            }),
        ));
    }

    let form_zh = has_non_ascii
        .then(|| i18n::localized_form_helper_dataset(ReaderLang::ZhHans))
        .flatten();
    let form_ja = has_non_ascii
        .then(|| i18n::localized_form_helper_dataset(ReaderLang::Ja))
        .flatten();
    let mut matches: Vec<(u32, String, Value)> = Vec::new();
    for f in form_helper::all_paper_forms() {
        let mut score: u32 = 0;
        let title_low = f.title.to_lowercase();
        let slug_parts: HashSet<&str> = f.id.split('-').collect();
        if raw_low.chars().count() >= 2
            && (title_low.contains(raw_low) || f.japanese_title.contains(trimmed))
        {
            score += 60;
        }
        if has_non_ascii {
            for tr in [
                form_zh.and_then(|d| d.forms.get(&f.id)),
                form_ja.and_then(|d| d.forms.get(&f.id)),
            ]
            .into_iter()
            .flatten()
            {
                let tr_title = tr.title.to_lowercase();
                let tr_where = tr.where_used.to_lowercase();
                if raw_low.chars().count() >= 2 && tr_title.contains(raw_low) {
                    score += 55;
                }
                for term in core_terms
                    .iter()
                    .filter(|t| !t.is_ascii() && t.chars().count() >= 2)
                {
                    if tr_title.contains(term.as_str()) {
                        score += 28;
                    } else if tr_where.contains(term.as_str()) {
                        score += 14;
                    }
                }
                for bi in cjk_bigrams {
                    if tr_title.contains(bi.as_str()) {
                        score += 14;
                    }
                }
            }
        }
        for term in core_terms {
            if slug_parts.contains(term.as_str()) || f.japanese_title.contains(term.as_str()) {
                score += 28;
            } else if title_low.contains(term.as_str()) {
                score += 18;
            }
        }
        if core_terms
            .iter()
            .any(|t| matches!(t.as_str(), "form" | "forms" | "paper" | "wareki" | "todoke"))
            && score > 0
        {
            score += 22;
        }
        if score >= 44 {
            matches.push((
                score,
                format!("paper_form:{}", f.id),
                json!({
                    "kind": "paper_form",
                    "kind_label": "Form guide",
                    "slug": f.id,
                    "title": format!("{} ({})", f.title, f.japanese_title),
                    "summary": truncate_chars(&f.where_used, 150),
                    "url": format!("/tools/form-helper?form={}", f.id),
                    "score": score,
                }),
            ));
        }
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.extend(matches.into_iter().take(1));
}

fn append_calendar_entities(
    raw_low: &str,
    trimmed: &str,
    core_terms: &[String],
    cjk_bigrams: &[String],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let has_non_ascii = !raw_low.is_ascii();
    let cal_triggers = [
        "calendar", "deadline", "deadlines", "ics", "ical", "schedule", "due-date", "window",
        "日历", "截止日", "期限", "カレンダー", "締切",
    ];
    let mut cal_hub_score: u32 = 0;
    for tr in cal_triggers {
        let len_ok = if tr.is_ascii() { tr.len() >= 5 } else { tr.chars().count() >= 2 };
        if core_terms.iter().any(|ct| ct == tr) || (len_ok && raw_low.contains(tr)) {
            cal_hub_score += 42;
        }
    }
    if cal_hub_score >= 42 {
        scored.push((
            cal_hub_score,
            "deadline:resident-calendar".to_string(),
            json!({
                "kind": "deadline",
                "kind_label": "Calendar",
                "slug": "resident-calendar",
                "title": "Japan Resident Calendar & .ics Deadlines",
                "summary": "Browse 31 verified annual tax/visa/school deadlines and life-event windows with RFC 5545 .ics calendar exports.",
                "url": "/calendar",
                "score": cal_hub_score,
            }),
        ));
    }

    let cal_zh = has_non_ascii
        .then(|| i18n::localized_deadlines_dataset(ReaderLang::ZhHans))
        .flatten();
    let cal_ja = has_non_ascii
        .then(|| i18n::localized_deadlines_dataset(ReaderLang::Ja))
        .flatten();
    let mut matches: Vec<(u32, String, Value)> = Vec::new();
    for d in calendar::all_deadlines() {
        let mut score: u32 = 0;
        let title_low = d.title.to_lowercase();
        let date_low = d.date_label.to_lowercase();
        let trigger_low = d.trigger.to_lowercase();
        let summary_low = d.summary.to_lowercase();

        if raw_low.chars().count() >= 2
            && (title_low.contains(raw_low) || d.japanese_title.contains(trimmed))
        {
            score += 55;
        }
        if has_non_ascii {
            for tr in [
                cal_zh.and_then(|ds| ds.deadlines.get(&d.id)),
                cal_ja.and_then(|ds| ds.deadlines.get(&d.id)),
            ]
            .into_iter()
            .flatten()
            {
                let tr_title = tr.title.to_lowercase();
                let tr_sum = tr.summary.to_lowercase();
                if raw_low.chars().count() >= 2 && tr_title.contains(raw_low) {
                    score += 50;
                }
                for term in core_terms
                    .iter()
                    .filter(|t| !t.is_ascii() && t.chars().count() >= 2)
                {
                    if tr_title.contains(term.as_str()) {
                        score += 24;
                    } else if tr_sum.contains(term.as_str()) {
                        score += 10;
                    }
                }
                for bi in cjk_bigrams {
                    if tr_title.contains(bi.as_str()) {
                        score += 12;
                    }
                }
            }
        }
        for term in core_terms {
            if d.id.split('-').any(|p| p == term) || title_low.contains(term.as_str()) {
                score += 26;
            } else if d.japanese_title.contains(term.as_str())
                || date_low.contains(term.as_str())
                || trigger_low.contains(term.as_str())
            {
                score += 16;
            } else if summary_low.contains(term.as_str()) {
                score += 8;
            }
        }
        if cal_hub_score > 0 && score > 0 {
            score += 16;
        }
        if score >= 38 {
            matches.push((
                score,
                format!("deadline:{}", d.id),
                json!({
                    "kind": "deadline",
                    "kind_label": "Deadline",
                    "slug": d.id,
                    "title": format!("{} ({})", d.title, d.date_label),
                    "summary": truncate_chars(&d.summary, 150),
                    "url": format!("/calendar?filter={}#{}", d.category, d.id),
                    "score": score,
                }),
            ));
        }
    }

    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.extend(matches.into_iter().take(2));
}

fn append_phrase_entities(
    raw_low: &str,
    trimmed: &str,
    core_terms: &[String],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let has_non_ascii = !raw_low.is_ascii();
    let phrase_triggers = [
        "phrase", "phrases", "phrasebook", "glossary", "vocabulary", "flashcard", "flashcards",
        "kanji", "romaji", "词典", "常用语", "窗口日语", "フレーズ", "用語集",
    ];
    let mut hub_score: u32 = 0;
    for tr in phrase_triggers {
        if raw_low.contains(tr) || core_terms.iter().any(|ct| ct == tr) {
            hub_score += 42;
        }
    }
    if hub_score >= 42 {
        scored.push((
            hub_score,
            "phrase:phrasebook".to_string(),
            json!({
                "kind": "phrase",
                "kind_label": "Phrasebook",
                "slug": "phrasebook",
                "title": "Japanese Civic Phrasebook & Glossary (463 Terms)",
                "summary": "Search all 463 kanji, reading, romaji, and counter phrases across ward offices, clinics, banks, and landlords.",
                "url": "/phrases",
                "score": hub_score,
            }),
        ));
    }

    let mut matches: Vec<(u32, String, Value)> = Vec::new();
    for p in phrases::all_phrases() {
        let mut score: u32 = 0;
        let en_low = p.english.to_lowercase();
        let romaji_low = p.romaji.to_lowercase();
        let cp_en_low = p.counter_phrase_english.to_lowercase();

        if raw_low.chars().count() >= 2
            && (en_low == raw_low || p.kanji == trimmed || romaji_low == raw_low)
        {
            score += 80;
        } else if raw_low.chars().count() >= 2
            && (en_low.contains(raw_low)
                || p.kanji.contains(trimmed)
                || romaji_low.contains(raw_low))
        {
            score += 48;
        }

        if has_non_ascii && raw_low.chars().count() >= 2 {
            for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                if let Some(meaning) = i18n::localized_guide_content(&p.guide_slug, lang)
                    .and_then(|gt| gt.term_meanings.get(p.term_index))
                {
                    if meaning.to_lowercase().contains(raw_low) {
                        score += 32;
                        break;
                    }
                }
            }
        }

        for term in core_terms {
            if term.chars().count() < 2 {
                continue;
            }
            if en_low
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == term)
                || romaji_low.split_whitespace().any(|w| w == term)
                || p.kanji.contains(term.as_str())
                || p.reading.contains(term.as_str())
            {
                score += 24;
            } else if cp_en_low.contains(term.as_str()) {
                score += 10;
            }
        }
        if hub_score > 0 && score > 0 {
            score += 16;
        }
        if score >= 46 {
            matches.push((
                score,
                format!("phrase:{}", p.id),
                json!({
                    "kind": "phrase",
                    "kind_label": "Phrase",
                    "slug": p.id,
                    "title": format!("{} ({} · {})", p.kanji, p.romaji, p.english),
                    "summary": truncate_chars(&p.counter_phrase_english, 150),
                    "url": p.counter_url,
                    "score": score,
                }),
            ));
        }
    }

    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.extend(matches.into_iter().take(2));
}

fn append_checklist_and_compare_entities(
    raw_low: &str,
    core_terms: &[String],
    matched_area_slugs: &[&str],
    scored: &mut Vec<(u32, String, Value)>,
) {
    let checklist_triggers = [
        "checklist", "personal-plan", "tailored", "household", "profile", "my-plan", "newcomer",
        "待办清单", "个人清单", "チェックリスト",
    ];
    let mut cl_score: u32 = 0;
    for tr in checklist_triggers {
        if raw_low.contains(tr) || core_terms.iter().any(|ct| ct == tr) {
            cl_score += 44;
        }
    }
    if cl_score >= 44 {
        scored.push((
            cl_score,
            "checklist:checklist".to_string(),
            json!({
                "kind": "checklist",
                "kind_label": "Checklist",
                "slug": "checklist",
                "title": "My Japan Checklist (Tailored Guides, Packets & Deadlines)",
                "summary": "Build a zero-storage personalized checklist matched to your ward, visa type, family, and upcoming deadlines.",
                "url": "/checklist",
                "score": cl_score,
            }),
        ));
    }

    let compare_triggers = [
        "compare", "comparison", "side-by-side", "versus", "vs", "which ward",
        "对比", "比较", "横向对比", "自治体比較",
    ];
    let mut cmp_score: u32 = 0;
    for tr in compare_triggers {
        let len_ok = if tr.is_ascii() { tr.len() >= 5 } else { tr.chars().count() >= 2 };
        if core_terms.iter().any(|ct| ct == tr) || (len_ok && raw_low.contains(tr)) {
            cmp_score += 42;
        }
    }
    if matched_area_slugs.len() >= 2 {
        cmp_score += 65;
    }
    if cmp_score >= 42 {
        let url = if matched_area_slugs.len() >= 2 {
            format!("/areas/compare?a={}&b={}", matched_area_slugs[0], matched_area_slugs[1])
        } else {
            "/areas/compare".to_string()
        };
        scored.push((
            cmp_score,
            "area_compare:areas-compare".to_string(),
            json!({
                "kind": "area_compare",
                "kind_label": "Compare wards",
                "slug": "areas-compare",
                "title": "Compare Wards & Cities Side-by-Side",
                "summary": "Compare ward office hours, Saturday/evening counters, English desks, daycare, subsidies, and hazard profiles across 13 Kanto & Kansai hubs.",
                "url": url,
                "score": cmp_score,
            }),
        ));
    }
}

/// Cross-entity search across Area Hubs (`/areas/:slug`), Counter Packets (`/packets/:slug`),
/// Calculators/Tools (`/tools/:slug`, `/scam-check`), Mail Decoder, Calendar, Phrasebook,
/// Checklist (`/checklist`), and Ward Comparison (`/areas/compare`).
pub fn search_related_entities(
    raw_query: &str,
    core_terms: &[String],
    expanded_intents: &[String],
    limit: usize,
) -> Vec<Value> {
    let trimmed = raw_query.trim();
    if trimmed.is_empty() || limit == 0 {
        return Vec::new();
    }
    let raw_low = trimmed.to_lowercase();
    let has_non_ascii = !raw_low.is_ascii();
    let cjk_bigrams = extract_cjk_bigrams(core_terms);
    let mut scored: Vec<(u32, String, Value)> = Vec::new();
    let mut matched_area_slugs: Vec<&'static str> = Vec::new();

    // 1. Area Hubs
    for a in areas::all_areas() {
        let mut score: u32 = 0;
        let name_low = a.name.to_lowercase();
        let slug_low = a.slug.to_lowercase();
        let pref_low = a.prefecture.to_lowercase();
        let sum_low = a.summary.to_lowercase();
        let hall_low = format!(
            "{} {} {} {}",
            a.city_hall.name, a.city_hall.address, a.english_support.name, a.english_support.details
        )
        .to_lowercase();

        if raw_low.chars().count() >= 2
            && (name_low.contains(&raw_low) || a.japanese_name.contains(trimmed))
        {
            score += 70;
        }
        if has_non_ascii {
            for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                if let Some(tr) = i18n::localized_area_content(&a.slug, lang) {
                    let tr_name = tr.name.to_lowercase();
                    let tr_pref = tr.prefecture.to_lowercase();
                    if raw_low.chars().count() >= 2 && tr_name.contains(&raw_low) {
                        score += 70;
                    }
                    for term in core_terms.iter().filter(|t| !t.is_ascii()) {
                        if term.chars().count() >= 2 {
                            if tr_name.contains(term.as_str()) {
                                score += 55;
                            } else if tr_pref.contains(term.as_str()) {
                                score += 22;
                            }
                        }
                    }
                    for bi in &cjk_bigrams {
                        if tr_name.contains(bi.as_str()) {
                            score += 48;
                        }
                    }
                }
            }
        }
        for term in core_terms {
            if slug_low.split('-').any(|p| p == term) || name_low.contains(term) {
                score += 48;
            } else if a.japanese_name.contains(term.as_str()) {
                score += 55;
            } else if pref_low == *term {
                score += 22;
            } else if hall_low.contains(term) || sum_low.contains(term) {
                score += 10;
            }
        }
        for intent in expanded_intents {
            if slug_low == *intent {
                score += 42;
            }
        }
        if score >= 48 {
            matched_area_slugs.push(a.slug.as_str());
        }
        if score >= 28 {
            scored.push((
                score,
                format!("area:{}", a.slug),
                json!({
                    "kind": "area",
                    "kind_label": "Area hub",
                    "slug": a.slug,
                    "title": format!("{} ({})", a.name, a.japanese_name),
                    "summary": truncate_chars(&a.summary, 150),
                    "url": format!("/areas/{}", a.slug),
                    "score": score,
                }),
            ));
        }
    }

    // 2. Counter Visit Packets
    for p in packets::all_packets() {
        let mut score: u32 = 0;
        let title_low = p.title.to_lowercase();
        let slug_parts: HashSet<&str> = p.slug.split('-').collect();
        let body_low = format!(
            "{} {} {} {}",
            p.where_to_go,
            p.what_to_bring.join(" "),
            p.steps.join(" "),
            p.counter_phrases
                .iter()
                .map(|cp| format!("{} {} {}", cp.situation, cp.japanese, cp.romaji))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .to_lowercase();

        if raw_low.chars().count() >= 2
            && (title_low.contains(&raw_low) || p.japanese_title.contains(trimmed))
        {
            score += 65;
        }
        if has_non_ascii {
            for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                if let Some(tr) = i18n::localized_packet_content(&p.slug, lang) {
                    let tr_title = tr.title.to_lowercase();
                    let tr_body = format!(
                        "{} {} {}",
                        tr.where_to_go,
                        tr.what_to_bring.join(" "),
                        tr.steps.join(" ")
                    )
                    .to_lowercase();
                    if raw_low.chars().count() >= 2 && tr_title.contains(&raw_low) {
                        score += 60;
                    }
                    for term in core_terms.iter().filter(|t| !t.is_ascii()) {
                        if term.chars().count() >= 2 {
                            if tr_title.contains(term.as_str()) {
                                score += 32;
                            } else if tr_body.contains(term.as_str()) {
                                score += 14;
                            }
                        }
                    }
                    for bi in &cjk_bigrams {
                        if tr_title.contains(bi.as_str()) {
                            score += 12;
                        }
                    }
                }
            }
        }
        let mut hits = 0usize;
        for term in core_terms {
            let mut h = false;
            if slug_parts.contains(term.as_str()) || title_low.contains(term) {
                score += 32;
                h = true;
            }
            if p.japanese_title.contains(term.as_str()) || body_low.contains(term) {
                score += 14;
                h = true;
            }
            if h {
                hits += 1;
            }
        }
        if core_terms.len() > 1 && hits == core_terms.len() {
            score += 20;
        }
        if core_terms
            .iter()
            .any(|t| matches!(t.as_str(), "packet" | "checklist" | "counter" | "bring" | "cityhall" | "yakusho"))
            && score > 0
        {
            score += 18;
        }
        for intent in expanded_intents {
            if p.slug.contains(intent) || title_low.contains(intent) {
                score += 14;
            }
        }
        if score >= 30 {
            scored.push((
                score,
                format!("packet:{}", p.slug),
                json!({
                    "kind": "packet",
                    "kind_label": "Counter packet",
                    "slug": p.slug,
                    "title": p.title,
                    "japanese_title": p.japanese_title,
                    "summary": format!("{} · {}", p.where_to_go, p.deadline),
                    "url": format!("/packets/{}", p.slug),
                    "score": score,
                }),
            ));
        }
    }

    // 3. Tools & Scam Check
    let tools_val = tools::list_tools();
    if let Some(arr) = tools_val.get("tools").and_then(Value::as_array) {
        for t in arr {
            let slug = t.get("slug").and_then(Value::as_str).unwrap_or("");
            let title = t.get("title").and_then(Value::as_str).unwrap_or("");
            let summary = t.get("summary").and_then(Value::as_str).unwrap_or("");
            let path = t.get("path").and_then(Value::as_str).unwrap_or("/tools");
            let kw: Vec<&str> = t
                .get("keywords")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();

            let mut score: u32 = 0;
            for k in &kw {
                let kl = k.to_lowercase();
                if raw_low.contains(&kl) {
                    score += 36;
                } else if core_terms.iter().any(|ct| ct == &kl || kl.contains(ct.as_str())) {
                    score += 22;
                }
            }
            if has_non_ascii {
                for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                    if let Some((lt, ls)) = i18n::localized_tool_title_summary(slug, lang) {
                        let lt_low = lt.to_lowercase();
                        let ls_low = ls.to_lowercase();
                        if raw_low.chars().count() >= 2 && lt_low.contains(&raw_low) {
                            score += 48;
                        }
                        for term in core_terms.iter().filter(|t| !t.is_ascii()) {
                            if term.chars().count() >= 2 {
                                if lt_low.contains(term.as_str()) {
                                    score += 30;
                                } else if ls_low.contains(term.as_str()) {
                                    score += 18;
                                }
                            }
                        }
                        for bi in &cjk_bigrams {
                            if lt_low.contains(bi.as_str()) {
                                score += 18;
                            } else if ls_low.contains(bi.as_str()) {
                                score += 10;
                            }
                        }
                    }
                }
            }
            for intent in expanded_intents {
                if slug == *intent {
                    score += 36;
                }
            }
            if core_terms.iter().any(|ct| ct == slug) {
                score += 40;
            }
            if core_terms
                .iter()
                .any(|ct| matches!(ct.as_str(), "calculator" | "calculate" | "checker" | "tool" | "estimate" | "points" | "decoder" | "decode"))
                && score > 0
            {
                score += 20;
            }
            if score >= 30 {
                scored.push((
                    score,
                    format!("tool:{slug}"),
                    json!({
                        "kind": "tool",
                        "kind_label": "Calculator",
                        "slug": slug,
                        "title": title,
                        "summary": truncate_chars(summary, 150),
                        "url": path,
                        "score": score,
                    }),
                ));
            }
        }
    }

    // Scam Check tool match
    let scam_triggers = [
        "scam", "scammed", "fraud", "honeypot", "cooling", "tenken", "phishing", "overcharged",
        "brokerage", "naitei", "nhk", "moving-quote", "rip-off", "ripoff",
        "被骗", "诈骗", "防骗", "冷静期", "报价单", "詐欺", "クーリングオフ",
    ];
    let mut scam_score: u32 = 0;
    for st in scam_triggers {
        if raw_low.contains(st) || core_terms.iter().any(|ct| ct == st) {
            scam_score += 34;
        }
    }
    if scam_score >= 34 {
        scored.push((
            scam_score,
            "tool:scam-check".to_string(),
            json!({
                "kind": "tool",
                "kind_label": "Checker",
                "slug": "scam-check",
                "title": "Am I Being Scammed? Contract & Quote Checker",
                "summary": "Check contractor quotes, roof pitches, deposits, brokerage fees, moving quotes, telecom/NHK, and job offers with copyable Japanese notices.",
                "url": "/scam-check",
                "score": scam_score,
            }),
        ));
    }

    append_mail_entities(&raw_low, trimmed, core_terms, &cjk_bigrams, &mut scored);
    append_medicine_entities(&raw_low, trimmed, core_terms, &cjk_bigrams, &mut scored);
    append_form_helper_entities(&raw_low, trimmed, core_terms, &cjk_bigrams, &mut scored);
    append_calendar_entities(&raw_low, trimmed, core_terms, &cjk_bigrams, &mut scored);
    append_phrase_entities(&raw_low, trimmed, core_terms, &mut scored);
    append_checklist_and_compare_entities(&raw_low, core_terms, &matched_area_slugs, &mut scored);

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, v)| v)
        .collect()
}

pub fn search_guides(db: &Db, raw_query: &str, limit: usize) -> ApiResult<Value> {
    let guides = cached_all_guides(db)?;
    let trimmed = cap_search_query(raw_query);
    if trimmed.is_empty() {
        return Ok(json!({
            "query": "",
            "corrected_query": Value::Null,
            "typo_corrected": false,
            "corrections": [],
            "did_you_mean": [],
            "expanded_intents": [],
            "suggested_terms": default_featured_terms(&guides),
            "related_entities": [],
            "total": 0,
            "results": [],
        }));
    }

    let (vocab, indexed_guides) = cached_search_index(&guides);
    let mut raw_tokens = tokenize(trimmed);
    raw_tokens.truncate(MAX_SEARCH_TOKENS);

    let mut corrected_tokens = Vec::with_capacity(raw_tokens.len());
    let mut corrections: Vec<Value> = Vec::new();
    let mut typo_corrected = false;

    for (idx, tok) in raw_tokens.iter().enumerate() {
        if idx < MAX_TYPO_TOKENS {
            if let Some((fixed, _dist)) = find_best_typo_correction(tok, &vocab) {
                typo_corrected = true;
                corrections.push(json!({ "original": tok, "corrected": fixed }));
                corrected_tokens.push(fixed);
                continue;
            }
        }
        corrected_tokens.push(tok.clone());
    }

    let corrected_query = if typo_corrected {
        Some(corrected_tokens.join(" "))
    } else {
        None
    };

    let mut core_terms: Vec<String> = corrected_tokens
        .iter()
        .filter(|t| !STOP_WORDS.contains(&t.as_str()))
        .cloned()
        .collect();
    if core_terms.is_empty() {
        core_terms = corrected_tokens.clone();
    }

    // Intent & synonym expansion
    let mut expanded_set: BTreeSet<String> = BTreeSet::new();
    let joined_corrected = corrected_tokens.join(" ");
    let joined_hyphen = corrected_tokens.join("-");
    for (triggers, expansions) in INTENT_RULES {
        let hit = triggers.iter().any(|&tr| {
            let tr_space = tr.replace('-', " ");
            core_terms.iter().any(|ct| ct == tr || (ct.starts_with(tr) && tr.len() >= 4))
                || (tr.len() >= 4 && joined_corrected.contains(&tr_space))
                || (tr.contains('-') && joined_hyphen.contains(tr))
        });
        if hit {
            for &exp in *expansions {
                if !core_terms.iter().any(|c| c == exp) {
                    expanded_set.insert(exp.to_string());
                }
            }
        }
    }
    let expanded_intents: Vec<String> = expanded_set.into_iter().collect();

    // Score every guide across weighted fields (deferring expensive snippet/JSON building to top-K)
    let mut scored: Vec<(u32, Vec<String>, &Guide)> = Vec::new();
    let full_needle = trimmed.to_lowercase();
    let full_non_ascii = !full_needle.is_ascii();
    let corrected_needle = corrected_query.as_deref().unwrap_or(&full_needle).to_lowercase();
    let cjk_bigrams = extract_cjk_bigrams(&core_terms);

    for (g, idx) in guides.iter().zip(indexed_guides.iter()) {
        let mut score: u32 = 0;
        let mut reasons: Vec<String> = Vec::new();
        let mut seen_reasons: HashSet<String> = HashSet::new();

        let title_low = idx.title_low.as_str();
        let title_tokens = &idx.title_tokens;
        let slug_parts = &idx.slug_parts;
        let summary_low = idx.summary_low.as_str();
        let slug_low = idx.slug_low.as_str();
        let cat_low = idx.cat_low.as_str();
        let nat_low = idx.nat_low.as_str();
        let local_low = idx.local_low.as_str();
        let body_low = idx.body_low.as_str();
        let traps_low = idx.traps_low.as_str();
        let examples_low = idx.examples_low.as_str();
        let terms_low = idx.terms_low.as_str();
        let terms_en_low = idx.terms_en_low.as_str();
        let loc_titles_low = idx.localized_titles_low.as_str();
        let loc_summaries_low = idx.localized_summaries_low.as_str();
        let loc_body_low = idx.localized_body_low.as_str();

        let mut push_reason = |r: String| {
            if seen_reasons.insert(r.clone()) && reasons.len() < 4 {
                reasons.push(r);
            }
        };

        if full_needle.chars().count() >= 2
            && (title_low.contains(&full_needle)
                || terms_low.contains(&full_needle)
                || (full_non_ascii && loc_titles_low.contains(&full_needle)))
        {
            score += 65;
            push_reason(format!("Exact phrase match: {trimmed}"));
        } else if full_non_ascii
            && full_needle.chars().count() >= 2
            && loc_summaries_low.contains(&full_needle)
        {
            score += 55;
            push_reason(format!("Exact phrase match: {trimmed}"));
        } else if corrected_needle.chars().count() >= 3
            && (title_low.contains(&corrected_needle) || summary_low.contains(&corrected_needle))
        {
            score += 55;
        }

        let mut core_hits = 0usize;
        let allow_single_cjk = core_terms.len() == 1;
        for term in &core_terms {
            let mut hit_this_term = false;
            let term_non_ascii = !term.is_ascii() && (allow_single_cjk || term.chars().count() >= 2);
            if idx
                .topics_low
                .iter()
                .any(|tl| tl == term || tl.split('-').any(|seg| seg == term))
            {
                score += 42;
                hit_this_term = true;
                push_reason(format!("Topic: {term}"));
            }
            if title_tokens.contains(term)
                || slug_parts.contains(term)
                || (!is_ascii_word(term)
                    && (title_low.contains(term)
                        || slug_low.contains(term)
                        || (term_non_ascii && loc_titles_low.contains(term))))
            {
                score += 36;
                hit_this_term = true;
                push_reason(format!("Title match: {term}"));
            } else if term.len() >= 5 && (title_low.contains(term) || slug_low.contains(term)) {
                score += 18;
                hit_this_term = true;
                push_reason(format!("Title match: {term}"));
            }
            if idx.municipalities_low.iter().any(|m| m.contains(term)) {
                score += 34;
                hit_this_term = true;
                push_reason(format!("Worked example municipality: {term}"));
            }
            if idx.prefectures_low.iter().any(|p| p == term) {
                score += 12;
                hit_this_term = true;
            }
            if cat_low == *term {
                score += 24;
                hit_this_term = true;
            }
            if terms_low.contains(term) {
                score += 30;
                hit_this_term = true;
                push_reason(format!("Japanese term match: {term}"));
            } else if terms_en_low.contains(term) {
                score += 6;
                hit_this_term = true;
            }
            if summary_low.contains(term)
                || (term_non_ascii && loc_summaries_low.contains(term))
            {
                score += 18;
                hit_this_term = true;
            }
            if examples_low.contains(term) || traps_low.contains(term) {
                score += 14;
                hit_this_term = true;
            }
            if nat_low.contains(term)
                || local_low.contains(term)
                || body_low.contains(term)
                || (term_non_ascii && loc_body_low.contains(term))
            {
                score += 10;
                hit_this_term = true;
            }
            if hit_this_term {
                core_hits += 1;
            }
        }

        if !cjk_bigrams.is_empty() {
            let mut strong_bi_hits = 0usize;
            for bi in &cjk_bigrams {
                let mut hit_strong = false;
                if loc_titles_low.contains(bi.as_str()) || terms_low.contains(bi.as_str()) {
                    score += 20;
                    hit_strong = true;
                    push_reason(format!("Title match: {bi}"));
                }
                if loc_summaries_low.contains(bi.as_str()) {
                    score += 10;
                    hit_strong = true;
                }
                if loc_body_low.contains(bi.as_str()) {
                    score += 5;
                }
                if hit_strong {
                    strong_bi_hits += 1;
                }
            }
            if strong_bi_hits >= 2 {
                score += 15;
            }
        }

        if core_terms.len() > 1 && core_hits == core_terms.len() {
            score += 28;
        }

        for intent in &expanded_intents {
            if idx.topics_low.iter().any(|t| t == intent) {
                score += 22;
                push_reason(format!("Related intent: {intent}"));
            } else if idx.municipalities_low.iter().any(|m| m == intent) {
                score += 22;
                push_reason(format!("Local area: {intent}"));
            } else if slug_low.contains(intent) || title_low.contains(intent) || terms_low.contains(intent) {
                score += 16;
            } else if summary_low.contains(intent) {
                score += 8;
            }
        }

        if score > 0 {
            scored.push((score, reasons, g));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.slug.cmp(&b.2.slug)));

    let mut suggested_terms: Vec<Value> = Vec::new();
    let mut seen_labels: HashSet<String> = HashSet::new();
    let top_score = scored.first().map(|(s, _, _)| *s).unwrap_or(0);
    let suggest_min_score = (top_score / 2).max(25);
    for (score, _, g) in scored.iter().take(3) {
        if *score < suggest_min_score {
            break;
        }
        for (term_idx, term) in g.japanese_terms.iter().take(2).enumerate() {
            if suggested_terms.len() >= 6 {
                break;
            }
            let label = if term.romaji.is_empty() {
                term.kanji.clone()
            } else {
                format!("{} · {}", term.kanji, term.romaji)
            };
            if seen_labels.insert(label.clone()) {
                suggested_terms.push(json!({
                    "label": label,
                    "query": term.kanji,
                    "kind": "japanese_term",
                    "slug": g.slug,
                    "term_index": term_idx,
                }));
            }
        }
    }
    for intent in expanded_intents.iter().take(3) {
        if suggested_terms.len() >= 8 {
            break;
        }
        let nice = intent.replace('-', " ");
        if seen_labels.insert(nice.clone()) {
            suggested_terms.push(json!({
                "label": nice,
                "query": nice,
                "kind": "intent",
            }));
        }
    }

    let related_entities = search_related_entities(trimmed, &core_terms, &expanded_intents, 4);
    let did_you_mean: Vec<String> = corrected_query.iter().cloned().collect();
    let total = scored.len();
    let mut all_match_terms = core_terms.clone();
    all_match_terms.extend(expanded_intents.iter().cloned());
    let results: Vec<Value> = scored
        .into_iter()
        .take(limit.clamp(1, 50))
        .map(|(score, reasons, g)| {
            let primary_domains: Vec<String> = g
                .citations
                .iter()
                .map(|c| extract_host(&c.url))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let targeted = build_targeted_snippet(g, &core_terms, &all_match_terms);
            let matched_jp_term = find_matched_jp_term(g, trimmed, &core_terms);
            json!({
                "slug": g.slug,
                "title": g.title,
                "summary": g.summary,
                "category": g.category,
                "region": g.region,
                "score": score,
                "matched_reasons": reasons,
                "snippet": targeted.text,
                "snippet_section": targeted.section,
                "snippet_anchor": targeted.anchor,
                "matched_jp_term": matched_jp_term,
                "topics": g.topics,
                "municipalities": g.scope.municipalities,
                "citation_count": g.citations.len(),
                "primary_domains": primary_domains,
                "last_verified_at": g.last_verified_at,
                "current_revision": g.current_revision,
                "md_url": format!("/api/v1/guides/{}.md", g.slug),
                "json_url": format!("/api/v1/guides/{}", g.slug),
            })
        })
        .collect();

    Ok(json!({
        "query": trimmed,
        "corrected_query": corrected_query,
        "typo_corrected": typo_corrected,
        "corrections": corrections,
        "did_you_mean": did_you_mean,
        "expanded_intents": expanded_intents,
        "suggested_terms": suggested_terms,
        "related_entities": related_entities,
        "total": total,
        "results": results,
    }))
}

pub fn suggest_terms(db: &Db, raw_query: &str, limit: usize) -> ApiResult<Value> {
    let guides = cached_all_guides(db)?;
    let trimmed = cap_search_query(raw_query);
    if trimmed.is_empty() {
        return Ok(json!({
            "query": "",
            "did_you_mean": [],
            "suggestions": default_featured_terms(&guides),
        }));
    }

    let (vocab, _) = cached_search_index(&guides);
    let mut tokens = tokenize(trimmed);
    tokens.truncate(MAX_SEARCH_TOKENS);
    let mut did_you_mean = Vec::new();
    let mut corrected_tokens = Vec::new();
    let mut changed = false;

    for (idx, tok) in tokens.iter().enumerate() {
        if idx < MAX_TYPO_TOKENS {
            if let Some((fixed, _)) = find_best_typo_correction(tok, &vocab) {
                changed = true;
                corrected_tokens.push(fixed);
                continue;
            }
        }
        corrected_tokens.push(tok.clone());
    }
    if changed {
        did_you_mean.push(corrected_tokens.join(" "));
    }

    let needle = corrected_tokens.last().map(String::as_str).unwrap_or(trimmed).to_lowercase();
    let mut suggestions: Vec<(u32, Value)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for (word, &weight) in vocab.iter() {
        if word.starts_with(&needle) && word != &needle && seen.insert(word.clone()) {
            suggestions.push((
                100 + weight,
                json!({
                    "label": word,
                    "query": word,
                    "kind": "word",
                }),
            ));
        }
    }

    let needle_non_ascii = !needle.is_ascii();
    for g in guides.iter() {
        let tl = g.title.to_lowercase();
        if (tl.contains(&needle) || g.slug.contains(&needle)) && seen.insert(g.slug.clone()) {
            suggestions.push((
                90,
                json!({
                    "label": g.title,
                    "query": g.title,
                    "slug": g.slug,
                    "kind": "guide",
                }),
            ));
        } else if needle_non_ascii {
            for lang in [ReaderLang::ZhHans, ReaderLang::Ja] {
                if let Some((lt, _)) = i18n::localized_guide_title_summary(&g.slug, lang) {
                    if lt.to_lowercase().contains(&needle) && seen.insert(g.slug.clone()) {
                        suggestions.push((
                            90,
                            json!({
                                "label": lt,
                                "query": lt,
                                "slug": g.slug,
                                "kind": "guide",
                            }),
                        ));
                        break;
                    }
                }
            }
        }
        for term in &g.japanese_terms {
            if term.kanji.contains(trimmed)
                || term.romaji.to_lowercase().contains(&needle)
                || term.reading.contains(trimmed)
            {
                let key = format!("jp:{}", term.kanji);
                if seen.insert(key) {
                    suggestions.push((
                        95,
                        json!({
                            "label": format!("{} ({})", term.kanji, term.romaji),
                            "query": term.kanji,
                            "slug": g.slug,
                            "kind": "japanese_term",
                        }),
                    ));
                }
            } else if term.english.to_lowercase().contains(&needle) {
                let key = format!("jp:{}", term.kanji);
                if seen.insert(key) {
                    suggestions.push((
                        85,
                        json!({
                            "label": format!("{} ({})", term.english, term.kanji),
                            "query": term.kanji,
                            "slug": g.slug,
                            "kind": "japanese_term",
                        }),
                    ));
                }
            }
        }
    }

    suggestions.sort_by_key(|a| std::cmp::Reverse(a.0));
    let out: Vec<Value> = suggestions
        .into_iter()
        .take(limit.clamp(1, 20))
        .map(|(_, v)| v)
        .collect();

    Ok(json!({
        "query": trimmed,
        "did_you_mean": did_you_mean,
        "suggestions": out,
    }))
}

fn default_featured_terms(guides: &[Guide]) -> Vec<Value> {
    let picks = [
        ("Daycare (Hoikuen)", "hoikuen daycare"),
        ("Solar Panel Subsidies", "solar panels Cool Net Tokyo"),
        ("Permanent Residency (HSP)", "permanent residency 80 points"),
        ("Kakutei Shinkoku & Taxes", "kakutei shinkoku"),
        ("Deposit Disputes (Genjo Kaifuku)", "rental deposit genjo kaifuku"),
        ("Setagaya City Hall", "setagaya ward"),
    ];
    let _ = guides;
    picks
        .iter()
        .map(|(label, q)| json!({ "label": label, "query": q, "kind": "featured" }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeds::all_kanto_guides;

    fn test_db() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.migrate().unwrap();
        db.seed_guides(&all_kanto_guides()).unwrap();
        db
    }

    #[test]
    fn search_indexes_new_tools_mail_calendar_phrases_checklist_and_area_compare() {
        let db = test_db();

        let th = search_guides(&db, "take-home furusato net pay", 5).unwrap();
        assert!(th["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "take-home"));

        let mv = search_guides(&db, "move-in initial cost ur", 5).unwrap();
        assert!(mv["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "tool" && e["slug"] == "movein-cost"));

        let mail = search_guides(&db, "fuzaihyo missed delivery slip", 5).unwrap();
        assert!(mail["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "mail_item" && e["slug"] == "missed-delivery-fuzaihyo"));

        let cal = search_guides(&db, "resident calendar deadlines ics", 5).unwrap();
        assert!(cal["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "deadline" && e["url"] == "/calendar"));

        let phr = search_guides(&db, "phrasebook flashcards", 5).unwrap();
        assert!(phr["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "phrase" && e["url"] == "/phrases"));

        let cl = search_guides(&db, "personal checklist profile", 5).unwrap();
        assert!(cl["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "checklist" && e["url"] == "/checklist"));

        let cmp = search_guides(&db, "compare setagaya minato", 5).unwrap();
        assert!(cmp["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "area_compare"));

        let sug = suggest_terms(&db, "certificate of residence", 10).unwrap();
        assert!(!sug["suggestions"].as_array().unwrap().is_empty());

        // "ics" and "vs" must match exact tokens only, never substrings in "basics" or "pediatrics"
        let basics = search_guides(&db, "banking basics", 5).unwrap();
        assert!(!basics["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["slug"] == "resident-calendar" || e["slug"] == "areas-compare"));

        let ped = search_guides(&db, "pediatrics", 5).unwrap();
        assert!(!ped["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["slug"] == "resident-calendar" || e["slug"] == "areas-compare"));

        let vs_cmp = search_guides(&db, "setagaya vs minato", 5).unwrap();
        assert!(vs_cmp["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "area_compare"));

        let med = search_guides(&db, "Adderall Concerta medicine import", 5).unwrap();
        assert!(med["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "medicine" || e["slug"] == "medicine-checker"));

        let wareki = search_guides(&db, "wareki heisei reiwa converter", 5).unwrap();
        assert!(wareki["related_entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["slug"] == "form-helper"));
    }
}
