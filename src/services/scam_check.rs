use serde_json::{json, Value};
use std::collections::HashSet;

use crate::error::{ApiError, ApiResult};

#[derive(Debug, Clone)]
struct RedFlag {
    code: &'static str,
    severity: &'static str, // "critical" | "high" | "medium"
    points: u32,
    title: String,
    explanation: String,
    legal_basis: &'static str,
}

#[derive(Debug, Clone)]
struct VerificationQuestion {
    english: &'static str,
    japanese: &'static str,
}

#[derive(Debug, Clone)]
struct NoticeTemplate {
    id: &'static str,
    title: &'static str,
    japanese_title: &'static str,
    when_to_use: &'static str,
    english_summary: &'static str,
    japanese_body: &'static str,
}

const TEMPLATE_COOLING_OFF: NoticeTemplate = NoticeTemplate {
    id: "cooling-off",
    title: "8-Day Cooling-Off Cancellation Notice",
    japanese_title: "クーリング・オフ通知書",
    when_to_use: "Send by email/web form (save a screenshot) or registered mail (簡易書留 / 特定記録郵便) within 8 days of receiving the contract after a door-to-door visit or cold call.",
    english_summary: "Unconditionally cancels a door-to-door or telemarketing contract under the Specified Commercial Transactions Act and requests full refund of any deposit.",
    japanese_body: "通知書（クーリング・オフ通知）\n\n\
契約日：令和◯年◯月◯日\n\
契約会社名：［会社名］ 御中\n\
担当者名：［担当者名］\n\
商品名・工事名：［工事名・商品名］\n\
契約金額：［金額］円\n\n\
上記日付の契約について、特定商取引法に基づきクーリング・オフ（契約解除）いたします。\n\
すでに支払った代金・申込金がある場合は、速やかに下記口座へご返金ください。\n\
また、引き渡された商品や足場・資材等がある場合は、貴社のご負担にてお引き取りください。\n\n\
令和◯年◯月◯日\n\
契約者住所：［ご住所］\n\
契約者氏名：［お名前］\n\
連絡先：［電話番号・メール］",
};

const TEMPLATE_MUTUAL_CANCEL: NoticeTemplate = NoticeTemplate {
    id: "mutual-cancellation",
    title: "Request for Penalty-Free Mutual Cancellation",
    japanese_title: "無償合意解除のお願い",
    when_to_use: "Use when cooling-off does not automatically apply (e.g., comparison site or showroom quote), before work starts, if key risks (license, subsidy clawback, itemized pricing) were not disclosed.",
    english_summary: "Politely requests mutual cancellation without penalty before work begins, citing the Consumer Contract Act and lack of prior explanation of key terms.",
    japanese_body: "件名：契約の無償合意解除のお願い\n\n\
［会社名］ ご担当者様\n\n\
お世話になっております。［お名前］です。\n\
先日の［契約日］の［工事名・契約名］につきまして、着工前に内容および重要事項を精査した結果、\
以下の点について事前の十分な説明・確認がなされていないことが判明いたしました。\n\
・［例：500万円以上工事の建設業許可の確認／補助金返還規定／明細見積および裏面条項の説明］\n\n\
つきましては、まだ着工・発注前であることから、消費者契約法の趣旨も踏まえ、\
違約金等なしでの合意解除（無償解約）および既払金のご返金をお願いしたくご連絡いたしました。\n\
工事・足場手配等はいったん全て停止していただき、書面またはメールにてご回答くださいますようお願い申し上げます。\n\n\
［お名前］\n［連絡先］",
};

const TEMPLATE_GENJO_KAIFUKU: NoticeTemplate = NoticeTemplate {
    id: "genjo-kaifuku",
    title: "Request for MLIT-Compliant Move-Out Breakdown",
    japanese_title: "原状回復明細の請求",
    when_to_use: "Send before signing or paying a move-out settlement when charged for wallpaper, normal wear and tear, cleaning without a special clause, or lock changes.",
    english_summary: "Requests an itemized move-out invoice following MLIT Genjo Kaifuku guidelines, excluding normal wear and tear and applying 6-year wallpaper depreciation.",
    japanese_body: "件名：原状回復費用の明細および減価償却計算のご提示依頼\n\n\
［管理会社名］ ご担当者様\n\n\
お世話になっております。［物件名・部屋番号］を退去いたしました［お名前］です。\n\
ご提示いただいた退去精算書につきまして、民法第621条および国土交通省\
「原状回復をめぐるトラブルとガイドライン」に基づき、以下をご提示いただけますでしょうか。\n\n\
1. 経年劣化・通常損耗（日焼け・家具跡・画鋲跡・通常清掃・鍵交換等）を除いた項目別の内訳\n\
2. クロス・畳等の張替費用について、居住年数に応じた6年定額法による減価償却計算および損傷写真\n\
3. 賃貸借契約書の該当特約条項および㎡単価・数量を明記した明細見積書\n\n\
上記を確認の上で適正額にて精算いたしたく、ご返信のほどよろしくお願い申し上げます。\n\n\
［お名前］\n［連絡先］",
};

const TEMPLATE_BROKERAGE_CAP: NoticeTemplate = NoticeTemplate {
    id: "brokerage-cap",
    title: "Brokerage Fee Cap & Optional Add-On Verification",
    japanese_title: "仲介手数料（0.5ヶ月原則）および付帯費用の確認依頼",
    when_to_use: "Send to a real estate agency before paying move-in fees when charged 1 full month's rent without prior written consent or bundled optional add-on fees.",
    english_summary: "Asks the real estate broker to confirm the MLIT 0.5-month default brokerage cap and remove optional add-on services such as antibacterial spray or 24h support.",
    japanese_body: "件名：初期費用見積書（仲介手数料・付帯費用）のご確認のお願い\n\n\
［不動産会社名］ ご担当者様\n\n\
お世話になっております。［物件名］の申込を進めております［お名前］です。\n\
ご提示いただいた初期費用見積書につきまして、以下の2点を確認させていただけますでしょうか。\n\n\
1. 仲介手数料について：宅地建物取引業法および国土交通省の報酬告示では、\
媒介依頼時の事前承諾がない限り借主負担は賃料0.5ヶ月分＋消費税が原則上限と承知しております。\
賃料0.5ヶ月分（税込0.55ヶ月分）へのご調整は可能でしょうか。\n\
2. 付帯費用について：［抗菌施工／24時間安心サポート／書類作成費 等］は任意オプションでしょうか。\
任意であれば外していただき、必須の項目のみに修正した見積書をご提示ください。\n\n\
お手数ですが、契約手続き前にメールにてご回答いただけますと幸いです。\n\n\
［お名前］",
};

const TEMPLATE_MOVING_CANCEL: NoticeTemplate = NoticeTemplate {
    id: "moving-cancel",
    title: "Moving Contract Cancellation Under MLIT Standard Terms",
    japanese_title: "標準引越運送約款に基づく引越契約の解約通知",
    when_to_use: "Send in writing as soon as you cancel or reschedule a move — free if sent 3+ days before moving day, or capped at 20% (2 days), 30% (1 day), 50% (same day).",
    english_summary: "Cancels a moving contract under MLIT Standard Moving Terms, noting the statutory free cancellation window (3+ days before) and fee caps.",
    japanese_body: "件名：引越契約の解約通知（標準引越運送約款）\n\n\
［引越会社名］ ご担当者様\n\n\
お世話になっております。［引越予定日］の引越を予約しております［お名前］（見積番号：［番号］）です。\n\
事情により、上記引越契約を解約いたしたくご連絡申し上げます。\n\n\
国土交通省「標準引越運送約款」に基づき、受取日の3日前までの解約は解約手数料無料\
（2日前は運賃・料金の20%以内、前日は30%以内、当日は50%以内。また3日前までの確認連絡がない場合は無料）\
と承知しております。\n\
解約手続きの完了および精算有無（未使用段ボールの返却方法等を含む）について、メールにてご返信ください。\n\n\
［お名前］\n［連絡先］",
};

const TEMPLATE_TELECOM_CANCEL: NoticeTemplate = NoticeTemplate {
    id: "telecom-initial-cancel",
    title: "8-Day Telecom Initial Contract Cancellation Notice",
    japanese_title: "初期契約解除通知書（電気通信事業法）",
    when_to_use: "Send within 8 days of receiving your fiber internet or mobile SIM contract document (or service start date, whichever is later).",
    english_summary: "Exercises your statutory 8-day Initial Contract Cancellation right under Telecommunications Business Act Art. 26-3 without early-termination penalties.",
    japanese_body: "初期契約解除通知書\n\n\
［通信事業者名］ 御中\n\n\
契約書面受領日（または利用開始日）：令和◯年◯月◯日\n\
契約者氏名：［お名前］\n\
契約ID・電話番号：［契約番号／電話番号］\n\
サービス名：［光回線・SIMプラン名］\n\n\
上記契約について、電気通信事業法第26条の3に基づく初期契約解除を通知いたします。\n\
違約金なしでの契約解除および付帯オプションの一括解約手続きをお願いいたします。\n\
なお、法令上の上限を超える費用の請求はご遠慮いただき、実費明細を書面またはメールにてご提示ください。\n\n\
令和◯年◯月◯日\n\
住所：［ご住所］\n\
氏名：［お名前］\n\
連絡先：［電話番号・メール］",
};

const TEMPLATE_EMPLOYMENT_WRITTEN: NoticeTemplate = NoticeTemplate {
    id: "employment-written-grounds",
    title: "Written Confirmation of Employment Terms / Non-Resignation",
    japanese_title: "退職勧奨・内定・契約条件に関する書面確認のお願い",
    when_to_use: "Send if pressured to resign voluntarily, facing probation/naitei withdrawal, or asked to pay a quitting/visa penalty.",
    english_summary: "Places on written record that you are not resigning voluntarily and requests written legal grounds for any proposed dismissal, naitei rescission, or penalty.",
    japanese_body: "件名：雇用条件・面談内容の書面確認のお願い\n\n\
［会社名・人事部／上長］様\n\n\
お世話になっております。［お名前］です。\n\
先日の面談（またはご通知）の内容につきまして、認識の齟齬を防ぐため書面にて確認させていただきたくご連絡いたしました。\n\n\
1. 現時点において、私から自己都合による退職届を提出する意思はございません。\n\
2. 貴社より解雇・試用期間満了での本採用拒否・内定取消し等をご検討されている場合は、\
労働基準法第22条に基づき、その具体的な理由および適用される就業規則の条項を書面（解雇理由証明書等）にてご交付ください。\n\
3. 退職に伴う違約金・研修費・ビザ費用等の請求や競業避止条項については、\
労働基準法第16条（賠償予定の禁止）等の法令との整合性を確認の上、書面にてご説明ください。\n\n\
今後のご連絡は記録保持のためメールまたは書面にていただけますと幸いです。\n\n\
［お名前］",
};

pub fn list_notice_templates() -> Value {
    let all = [
        &TEMPLATE_COOLING_OFF,
        &TEMPLATE_MUTUAL_CANCEL,
        &TEMPLATE_GENJO_KAIFUKU,
        &TEMPLATE_BROKERAGE_CAP,
        &TEMPLATE_MOVING_CANCEL,
        &TEMPLATE_TELECOM_CANCEL,
        &TEMPLATE_EMPLOYMENT_WRITTEN,
    ];
    json!({
        "templates": all.iter().map(|t| json!({
            "id": t.id,
            "title": t.title,
            "japanese_title": t.japanese_title,
            "when_to_use": t.when_to_use,
            "english_summary": t.english_summary,
            "japanese_body": t.japanese_body,
        })).collect::<Vec<_>>()
    })
}

pub fn list_categories() -> Value {
    json!({
        "categories": [
            {
                "id": "exterior_gaiko",
                "name": "Exterior (Gaiko) & Renovation Contractors",
                "japanese": "外構工事・リフォーム請負契約",
                "description": "Checks MLIT ¥5M Construction Business License compliance, illegal sub-¥5M contract splitting, front-loaded deposits, all-'isshiki' lump-sum opacity, abusive reverse-side clauses, builder warranty conflicts, and matching-portal honeypot risks."
            },
            {
                "id": "solar_battery",
                "name": "Solar Panels, Home Batteries & Solar Loans",
                "japanese": "太陽光発電・蓄電池・ソーラーローン",
                "description": "Checks 17-year PV / 6-year battery subsidy property disposal clawbacks, METI residential price benchmarks, high-APR affiliate shinpan loans, provisional-contract/scaffolding pressure, mortgage cross-impact, and referral-portal commissions."
            },
            {
                "id": "house_building",
                "name": "Custom Home Building (Chumon Jutaku) & Direct Purchases",
                "japanese": "注文住宅・施主支給・分割融資",
                "description": "Checks builder markups vs. mortgage eligibility for direct purchases (seishushikyu), pre-construction rough-ins (conduits, backing, 200V), split-disbursement loan impacts, and 10-year defect warranties."
            },
            {
                "id": "door_to_door_inspection",
                "name": "Door-to-Door / Free Roof Inspection Scams (Tenken Shoho)",
                "japanese": "訪問販売・点検商法・電話勧誘",
                "description": "Evaluates unsolicited 'free inspection' pitches, urgency tactics, and statutory 8-day / 20-day Cooling-Off eligibility under the Specified Commercial Transactions Act."
            },
            {
                "id": "rental_moveout",
                "name": "Rental Move-Out Bills (Genjo Kaifuku) & Deposits",
                "japanese": "賃貸退去費用・原状回復・敷金精算",
                "description": "Checks move-out invoices against MLIT Genjo Kaifuku guidelines (6-year wallpaper depreciation, normal wear-and-tear exclusions, unfair cleaning/repair charges)."
            },
            {
                "id": "real_estate_fees",
                "name": "Real Estate Brokerage Fees & Move-In Add-Ons",
                "japanese": "仲介手数料・初期費用・付帯オプション",
                "description": "Checks MLIT's 0.5-month default brokerage fee cap (without prior consent), mandatory junk move-in add-ons (antibacterial spray, 24h support), and application deposit withholding."
            },
            {
                "id": "moving_quotes",
                "name": "Moving Quotes & Cancellation Fee Traps",
                "japanese": "引越見積もり・キャンセル料・手付金",
                "description": "Checks MLIT Standard Moving Terms cancellation caps (free 3+ days before, 20%/30%/50% caps), prohibited upfront deposits, and high-pressure in-home quote tactics."
            },
            {
                "id": "telecom_nhk",
                "name": "Internet, Mobile SIM & NHK Doorstep Contracts",
                "japanese": "光回線・携帯電話の初期契約解除・NHK契約",
                "description": "Checks 8-day Initial Contract Cancellation rights for fiber/SIM contracts, deceptive fiber reseller calls, forced paid options, and NHK Broadcast Act Art. 64 reception rules."
            },
            {
                "id": "tax_payment_phishing",
                "name": "Tax, Banking, FX Fees & Official Link Verification",
                "japanese": "税金納付・フィッシング・外貨手数料",
                "description": "Distinguishes official government-contracted payment portals (.go.jp / .gov linked) from tax/delivery phishing, and flags 3–4% hidden FX/DCC/PayPal conversion traps."
            },
            {
                "id": "employment_contract",
                "name": "Employment & Forced Resignation Traps",
                "japanese": "退職勧奨・解雇・残業代未払い",
                "description": "Flags pressured 'voluntary' resignation (taishoku kansho) that forfeits unemployment benefits, illegal penalty clauses, and unpaid overtime under the Labor Standards Act."
            },
            {
                "id": "job_offer_noncompete",
                "name": "Job Offers (Naitei), Probation & Non-Compete Traps",
                "japanese": "内定取消し・試用期間・競業避止・違約金",
                "description": "Evaluates rescinded formal job offers (naitei), unfair probation dismissal threats, overly broad uncompensated non-competes, illegal visa/training repayment penalties, and excessive notice periods."
            }
        ],
        "sales_channels": [
            { "id": "referral_portal", "label": "Multi-Quote / Matching Referral Portal (一括見積もり・紹介サイト)" },
            { "id": "door_to_door", "label": "Door-to-Door / Unsolicited Home Visit (訪問販売・点検商法)" },
            { "id": "phone", "label": "Telemarketing / Cold Call (電話勧誘)" },
            { "id": "builder_bundle", "label": "Bundled Through House Builder / Realtor (ハウスメーカー・不動産紹介)" },
            { "id": "online_ad", "label": "Online Ad / Social Media / Seminar (ネット広告・SNS)" },
            { "id": "email_sms", "label": "Email / SMS Payment or Tax Notice (メール・SMS通知)" },
            { "id": "direct", "label": "Direct Local Inquiry / Storefront (直接問い合わせ・店舗)" }
        ]
    })
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn has_ascii_token(haystack: &str, token: &str) -> bool {
    let bytes = haystack.as_bytes();
    let tbytes = token.as_bytes();
    if tbytes.is_empty() || bytes.len() < tbytes.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(token) {
        let idx = start + rel;
        let end = idx + tbytes.len();
        let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn clean_scam_numeric(raw: &str, allow_dot: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return None;
    }
    let inner = trimmed
        .trim_start_matches(['¥', '￥'])
        .trim_end_matches('%')
        .trim();
    if inner.is_empty() || inner.starts_with('-') || inner.starts_with('+') {
        return None;
    }
    let mut cleaned = String::with_capacity(inner.len());
    let mut seen_dot = false;
    for ch in inner.chars() {
        if ch.is_ascii_digit() {
            cleaned.push(ch);
        } else if allow_dot && ch == '.' && !seen_dot {
            seen_dot = true;
            cleaned.push(ch);
        } else if matches!(ch, ',' | '_' | ' ' | '\t') {
            continue;
        } else {
            return None;
        }
    }
    if cleaned.is_empty() || cleaned == "." {
        None
    } else {
        Some(cleaned)
    }
}

fn opt_u64(body: &Value, key: &str, label: &str, max_val: u64) -> ApiResult<Option<u64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::Number(n)) => {
            let v = n
                .as_u64()
                .or_else(|| {
                    n.as_f64()
                        .filter(|f| f.is_finite() && *f >= 0.0 && *f <= (u64::MAX as f64))
                        .map(|f| f.round() as u64)
                })
                .ok_or_else(|| {
                    ApiError::bad_request(format!(
                        "{label} must be between 0 and {}.",
                        format_yen(max_val)
                    ))
                })?;
            if v > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between 0 and {}.",
                    format_yen(max_val)
                )));
            }
            Ok(Some(v))
        }
        Some(Value::String(s)) => {
            let cleaned = clean_scam_numeric(s, false).ok_or_else(|| {
                ApiError::bad_request(format!("{label} must be a valid non-negative integer."))
            })?;
            let v = cleaned.parse::<u64>().ok().ok_or_else(|| {
                ApiError::bad_request(format!(
                    "{label} must be between 0 and {}.",
                    format_yen(max_val)
                ))
            })?;
            if v > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between 0 and {}.",
                    format_yen(max_val)
                )));
            }
            Ok(Some(v))
        }
        _ => Err(ApiError::bad_request(format!(
            "{label} must be a valid non-negative integer."
        ))),
    }
}

fn opt_f64(body: &Value, key: &str, label: &str, max_val: f64) -> ApiResult<Option<f64>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::Number(n)) => {
            let f = n
                .as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .ok_or_else(|| {
                    ApiError::bad_request(format!(
                        "{label} must be between 0 and {max_val}."
                    ))
                })?;
            if f > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between 0 and {max_val}."
                )));
            }
            Ok(Some(f))
        }
        Some(Value::String(s)) => {
            let cleaned = clean_scam_numeric(s, true).ok_or_else(|| {
                ApiError::bad_request(format!("{label} must be a valid non-negative number."))
            })?;
            let f = cleaned
                .parse::<f64>()
                .ok()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .ok_or_else(|| {
                    ApiError::bad_request(format!(
                        "{label} must be between 0 and {max_val}."
                    ))
                })?;
            if f > max_val {
                return Err(ApiError::bad_request(format!(
                    "{label} must be between 0 and {max_val}."
                )));
            }
            Ok(Some(f))
        }
        _ => Err(ApiError::bad_request(format!(
            "{label} must be a valid non-negative number."
        ))),
    }
}

fn opt_bool(body: &Value, key: &str) -> Option<bool> {
    match body.get(key) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

pub fn analyze_scam_risk(body: &Value) -> ApiResult<Value> {
    let category = body
        .get("category")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("exterior_gaiko");

    let valid_categories = [
        "exterior_gaiko",
        "solar_battery",
        "house_building",
        "door_to_door_inspection",
        "rental_moveout",
        "real_estate_fees",
        "moving_quotes",
        "telecom_nhk",
        "tax_payment_phishing",
        "employment_contract",
        "job_offer_noncompete",
    ];
    if !valid_categories.contains(&category) {
        return Err(ApiError::bad_request(
            "Invalid category. Fetch GET /api/v1/scam-check/categories for allowed values.",
        ));
    }

    let sales_channel = match body.get("sales_channel") {
        None | Some(Value::Null) => "direct",
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                "direct"
            } else if matches!(
                trimmed,
                "referral_portal"
                    | "door_to_door"
                    | "phone"
                    | "builder_bundle"
                    | "online_ad"
                    | "email_sms"
                    | "direct"
            ) {
                trimmed
            } else {
                return Err(ApiError::bad_request(
                    "Invalid sales_channel. Fetch GET /api/v1/scam-check/categories for allowed values.",
                ));
            }
        }
        _ => {
            return Err(ApiError::bad_request(
                "Invalid sales_channel. Fetch GET /api/v1/scam-check/categories for allowed values.",
            ));
        }
    };

    let quoted_total_jpy = opt_u64(body, "quoted_total_jpy", "Quoted total (¥)", 10_000_000_000)?;
    let upfront_deposit_pct = opt_f64(body, "upfront_deposit_pct", "Upfront deposit (%)", 100.0)?;
    let solar_kw = opt_f64(body, "solar_kw", "Solar system size (kW)", 500.0)?;
    let battery_kwh = opt_f64(body, "battery_kwh", "Battery capacity (kWh)", 500.0)?;
    let loan_apr_pct = opt_f64(body, "loan_apr_pct", "Loan APR (%)", 100.0)?;
    let move_within_years = opt_f64(
        body,
        "planning_move_or_sell_within_years",
        "Planned move/sell timeframe (years)",
        100.0,
    )?;
    let using_subsidy = opt_bool(body, "using_subsidy").unwrap_or(false);
    let license_verified = opt_bool(body, "has_construction_license_verified");
    let monthly_rent_jpy = opt_u64(body, "monthly_rent_jpy", "Monthly rent (¥)", 100_000_000)?;
    let brokerage_fee_jpy = opt_u64(body, "brokerage_fee_jpy", "Brokerage fee (¥)", 100_000_000)?;
    let cancel_days_before = opt_u64(body, "cancel_days_before", "Cancellation days before move", 365)?;
    let cancel_fee_pct = opt_f64(body, "cancel_fee_pct", "Cancellation fee (%)", 100.0)?;

    let notes_raw = body
        .get("notes")
        .and_then(Value::as_str)
        .unwrap_or("");
    if notes_raw.len() > 8000 {
        return Err(ApiError::bad_request("notes must be 8000 characters or fewer"));
    }
    let notes = notes_raw.to_lowercase();

    let mut signals: HashSet<String> = HashSet::new();
    if let Some(arr) = body.get("signals").and_then(Value::as_array) {
        for v in arr {
            if let Some(s) = v.as_str() {
                signals.insert(s.trim().to_ascii_lowercase());
            }
        }
    }

    let mut flags: Vec<RedFlag> = Vec::new();
    let mut checks: Vec<Value> = Vec::new();
    let mut questions: Vec<VerificationQuestion> = Vec::new();
    let mut actions: Vec<String> = Vec::new();
    let mut templates: Vec<&'static NoticeTemplate> = Vec::new();

    let mut push_template = |tpl: &'static NoticeTemplate| {
        if !templates.iter().any(|t| t.id == tpl.id) {
            templates.push(tpl);
        }
    };

    // -------------------------------------------------------------------------
    // Universal Channel Checks (Referral Portal Honeypot & Door-to-Door/Phone)
    // -------------------------------------------------------------------------
    let portal_hit = sales_channel == "referral_portal"
        || signals.contains("referral_portal")
        || has_any(
            &notes,
            &[
                "一括見積",
                "紹介サイト",
                "マッチング",
                "solar partners",
                "ソーラーパートナーズ",
                "referral portal",
                "matching site",
                "quote portal",
                "routing firm",
                "lead site",
            ],
        );
    if portal_hit {
        flags.push(RedFlag {
            code: "REFERRAL_PORTAL_HONEYPOT",
            severity: "high",
            points: 20,
            title: "Comparison site introductions aren't independently vetted".to_string(),
            explanation: "Contractor matching websites often advertise free introductions and strict screening, but they are funded by referral commissions paid by the contractors. Being listed on a comparison site does not guarantee the company holds a government construction license for jobs of ¥5 million or more, nor does it check for unfair contract terms. Treat any matched company as unvetted and never sign at the first meeting.".to_string(),
            legal_basis: "Consumer Contract Act (Consumer Affairs Agency)",
        });
        questions.push(VerificationQuestion {
            english: "What is the exact registered legal entity name on the contract, and can I take the full contract (front and back) home to review before signing?",
            japanese: "契約主体となる正確な法人名をご教示ください。また、署名前に契約書（表面・裏面条項とも）を持ち帰って確認させてください。",
        });
    }

    let same_day_pressure = signals.contains("same_day_sign_pressure")
        || signals.contains("in_home_sign_pressure")
        || has_any(
            &notes,
            &[
                "today only",
                "sign today",
                "sign now",
                "rushed",
                "hurry",
                "仮契約",
                "本日限り",
                "今すぐ契約",
                "急いで署名",
                "今日決めれば",
            ],
        );
    if same_day_pressure {
        flags.push(RedFlag {
            code: "SAME_DAY_PRESSURE",
            severity: "high",
            points: 18,
            title: "Pressure to sign today".to_string(),
            explanation: "Pushing you to sign on the spot with a 'today-only discount' or a quick temporary contract before you can read the small print or compare quotes is a classic high-pressure tactic. Reliable companies always let you take the full quote and contract home to read calmly.".to_string(),
            legal_basis: "Consumer Contract Act Art. 4",
        });
    }

    // -------------------------------------------------------------------------
    // Cooling-Off Eligibility Analysis
    // -------------------------------------------------------------------------
    let is_door_or_phone = matches!(sales_channel, "door_to_door" | "phone")
        || category == "door_to_door_inspection"
        || signals.contains("unsolicited_free_inspection")
        || has_any(
            &notes,
            &[
                "door to door",
                "knocked on",
                "free inspection",
                "無料点検",
                "訪問販売",
                "点検商法",
                "電話勧誘",
                "roof tile",
                "瓦がずれ",
            ],
        );

    let rules = crate::rules::calculator_rules_api()?;
    let scam_rules = &rules.scam_check;

    let telecom_8day_eligible = category == "telecom_nhk"
        && (signals.contains("within_8_days_telecom")
            || signals.contains("fiber_reseller_pitch")
            || has_any(
                &notes,
                &["fiber", "hikari", "光回線", "sim", "mobile", "internet", "転用", "事業者変更", "初期契約解除"],
            ));

    let cooling_off_eligible = if is_door_or_phone && category != "telecom_nhk" {
        push_template(&TEMPLATE_COOLING_OFF);
        json!({
            "eligible": true,
            "window_days": scam_rules.cooling_off_standard_days,
            "mlm_window_days": scam_rules.cooling_off_mlm_business_days,
            "explanation": format!(
                "Contracts agreed after an unsolicited door visit, free roof inspection or cold phone call qualify for an unconditional {}-day cooling-off right ({} days for multi-level marketing / specified continuous business contracts). If required legal details were missing from the paperwork, the clock has not started yet. Send your cancellation in writing (email or web form with a screenshot, or registered mail).",
                scam_rules.cooling_off_standard_days,
                scam_rules.cooling_off_mlm_business_days
            )
        })
    } else if telecom_8day_eligible {
        push_template(&TEMPLATE_TELECOM_CANCEL);
        json!({
            "eligible": true,
            "window_days": scam_rules.telecom_initial_cancel_days,
            "explanation": format!(
                "Fiber internet and most mobile SIM contracts carry a statutory {}-day Initial Contract Cancellation right (初期契約解除制度) under the Telecommunications Business Act — you can cancel in writing within {} days of receiving the contract or service start without early-termination penalties (capped actual usage/admin/completed-construction fees may apply).",
                scam_rules.telecom_initial_cancel_days,
                scam_rules.telecom_initial_cancel_days
            )
        })
    } else {
        json!({
            "eligible": false,
            "window_days": Value::Null,
            "explanation": "Contracts signed voluntarily at a company's office or after you contacted them online usually do not have an automatic 8-day cooling-off period. However, you can still challenge or cancel a contract if key risks were hidden, terms were misrepresented, cancellation fees are excessive, or a ¥5 million+ contractor was unlicensed."
        })
    };

    // -------------------------------------------------------------------------
    // Domain 1: Exterior (Gaiko) & Renovation Contractors
    // -------------------------------------------------------------------------
    if matches!(category, "exterior_gaiko" | "house_building") {
        if let Some(total) = quoted_total_jpy {
            if total >= scam_rules.construction_license_threshold_yen {
                let status = match license_verified {
                    Some(true) => "verified",
                    _ => "warning",
                };
                checks.push(json!({
                    "check": "Government construction license (¥5 million or more)",
                    "status": status,
                    "detail": format!("A quote of ¥{} meets or exceeds ¥5 million (tax included). Under Japanese law, the contracting company must hold an active Construction Business License (建設業許可).", format_yen(total))
                }));
                if license_verified != Some(true) {
                    flags.push(RedFlag {
                        code: "UNVERIFIED_OR_MISSING_5M_LICENSE",
                        severity: "critical",
                        points: 35,
                        title: "Contract of ¥5 million or more without a verified license".to_string(),
                        explanation: "In Japan, any exterior or renovation job of ¥5 million or more (including tax) legally requires the contracting company to hold an active Construction Business License (建設業許可). Ask for their license number and look up the exact company name in the official government registry before paying anything.".to_string(),
                        legal_basis: "Construction Business Act Art. 3",
                    });
                    questions.push(VerificationQuestion {
                        english: "Because this contract is ¥5 million or more (tax included), please share the contracting company's Construction Business License number so we can check it in the official government registry.",
                        japanese: "税込500万円以上の請負工事となるため、契約主体法人の建設業許可番号（許可業種・有効期限）をご提示いただけますでしょうか。",
                    });
                }
            }
        }

        let contract_split_hit = signals.contains("contract_split_under_5m")
            || has_any(
                &notes,
                &[
                    "split",
                    "two contracts",
                    "divide",
                    "500万に分け",
                    "分割契約",
                    "第二期工事",
                    "under 5m",
                    "under 5 million",
                ],
            );
        if contract_split_hit {
            flags.push(RedFlag {
                code: "ILLEGAL_CONTRACT_SPLITTING",
                severity: "critical",
                points: 40,
                title: "Splitting a job to stay under the ¥5 million license rule".to_string(),
                explanation: "Offering to split a ¥5 million+ job into two smaller contracts (such as 'Phase 1' and 'Phase 2') to avoid needing a Construction Business License is illegal under Japanese law — split contracts for the same project are counted together. Walk away from any company that suggests this.".to_string(),
                legal_basis: "Construction Business Act Enforcement Order Art. 1-2(3)",
            });
        }

        if let Some(pct) = upfront_deposit_pct {
            if pct >= 45.0 {
                checks.push(json!({
                    "check": "Upfront deposit before work starts",
                    "status": "critical",
                    "detail": format!("They asked for {:.0}% upfront before work starts. Typical terms keep deposits around 10–30% and hold 30–50% until after the final completion inspection.", pct)
                }));
                flags.push(RedFlag {
                    code: "EXTREME_UPFRONT_DEPOSIT",
                    severity: "critical",
                    points: 30,
                    title: format!("Very large upfront deposit ({:.0}% before work starts)", pct),
                    explanation: "Asking for around half the total price upfront — especially months before work begins — puts your money at serious risk if the contractor delays, does poor work, or goes out of business. Don't transfer half the project cost ahead of construction.".to_string(),
                    legal_basis: "Ministry of Land, Infrastructure, Transport and Tourism contracting guidelines",
                });
            } else if pct >= 35.0 {
                checks.push(json!({
                    "check": "Upfront deposit before work starts",
                    "status": "warning",
                    "detail": format!("They asked for {:.0}% upfront. Ask for milestone payments tied to real progress and final inspection.", pct)
                }));
                flags.push(RedFlag {
                    code: "HIGH_UPFRONT_DEPOSIT",
                    severity: "medium",
                    points: 12,
                    title: format!("Higher-than-usual upfront deposit ({:.0}%)", pct),
                    explanation: "Deposits above 30% reduce your leverage once work begins. Ask for a balanced three-stage schedule with at least 30% due only after you inspect the finished work together.".to_string(),
                    legal_basis: "Ministry of Land, Infrastructure, Transport and Tourism contracting guidelines",
                });
            }
        }

        let lump_sum_hit = signals.contains("all_lump_sum_isshiki")
            || has_any(
                &notes,
                &["一式", "isshiki", "lump sum", "no breakdown", "no sqm", "no sku", "品番なし"],
            );
        if lump_sum_hit {
            flags.push(RedFlag {
                code: "OPAQUE_LUMP_SUM_QUOTE",
                severity: "high",
                points: 18,
                title: "Lump-sum quote with no itemized sizes or products".to_string(),
                explanation: "When every line just says 'lump sum' (一式) without measurements, concrete thickness, or exact manufacturer product codes, you can't check whether the price is fair or verify the materials being used.".to_string(),
                legal_basis: "Construction Business Act Art. 20 (Itemized Estimate Obligation)",
            });
            questions.push(VerificationQuestion {
                english: "Please send an itemized estimate showing measurements, unit prices and exact manufacturer product codes instead of lump sums (一式).",
                japanese: "「一式」表記ではなく、数量（㎡・m・箇所）・単価・使用部材のメーカーおよび品番を明記した明細見積書をご提出いただけますか。",
            });
        }

        let bad_clauses_hit = signals.contains("no_completion_walkthrough")
            || signals.contains("unexplained_back_clauses")
            || signals.contains("flat_high_cancel_fee")
            || has_any(
                &notes,
                &[
                    "立ち合い",
                    "walkthrough",
                    "10mm",
                    "クラック",
                    "crack",
                    "裏面",
                    "back of contract",
                    "20%",
                    "50%",
                    "キャンセル料",
                    "cancellation fee",
                    "违约金",
                    "違約金",
                ],
            );
        if bad_clauses_hit {
            flags.push(RedFlag {
                code: "ABUSIVE_CONTRACT_CLAUSES",
                severity: "critical",
                points: 28,
                title: "Unfair or unexplained small print on the contract".to_string(),
                explanation: "Hidden clauses on the back of a contract — such as waiving the final walkthrough, excluding large cracks from warranty, or charging flat 20–50% cancellation fees before work starts — are serious warning signs. Under Japan's Consumer Contract Act, cancellation penalties that exceed the company's average actual losses are legally void.".to_string(),
                legal_basis: "Consumer Contract Act Art. 8 & Art. 9",
            });
        }

        let warranty_interface_hit = signals.contains("builder_warranty_conflict")
            || has_any(
                &notes,
                &[
                    "基礎パッキン",
                    "水切り",
                    "シロアリ",
                    "termite",
                    "waterproof",
                    "防水",
                    "テラス",
                    "terrace",
                    "排水管",
                    "汚水枡",
                ],
            );
        if warranty_interface_hit {
            flags.push(RedFlag {
                code: "HOUSE_WARRANTY_INTERFACE_RISK",
                severity: "high",
                points: 15,
                title: "Work near your foundation could affect your house warranty".to_string(),
                explanation: "Building raised terraces or steps against your home's outer walls without your main house builder checking the drawings can block foundation vents or flashing and void waterproofing and termite warranties. Share the exterior plans with your house builder first.".to_string(),
                legal_basis: "Housing Quality Assurance Act (10-Year Defect Warranty)",
            });
        }

        if !flags.is_empty() {
            push_template(&TEMPLATE_MUTUAL_CANCEL);
        }
    }

    // -------------------------------------------------------------------------
    // Domain 2: Solar Panels, Home Batteries & Solar Loans
    // -------------------------------------------------------------------------
    if category == "solar_battery" {
        if let Some(total) = quoted_total_jpy {
            let pv_kw = solar_kw.unwrap_or(0.0);
            let bat_kwh = battery_kwh.unwrap_or(0.0);
            if pv_kw > 0.0 || bat_kwh > 0.0 {
                let expected_low = (pv_kw * 250_000.0 + bat_kwh * 125_000.0) as u64;
                let expected_high = (pv_kw * 310_000.0 + bat_kwh * 175_000.0) as u64;
                let over_threshold = (expected_high as f64 * 1.15) as u64;
                if total > over_threshold && expected_high > 0 {
                    checks.push(json!({
                        "check": "Typical Kanto solar & battery installed price",
                        "status": "warning",
                        "detail": format!("Quoted ¥{} compared with a typical Kanto range of about ¥{}–¥{} for {:.2} kW solar and {:.1} kWh battery. Get at least two independent quotes.", format_yen(total), format_yen(expected_low), format_yen(expected_high), pv_kw, bat_kwh)
                    }));
                    flags.push(RedFlag {
                        code: "SOLAR_PRICE_ABOVE_BENCHMARK",
                        severity: "high",
                        points: 20,
                        title: "Quote is well above typical Kanto solar prices".to_string(),
                        explanation: "This total sits noticeably above typical installed prices in Kanto for the system size. Inflated quotes often hide referral fees or padded 'subsidy' pricing. Get at least two itemized quotes directly from local installers.".to_string(),
                        legal_basis: "Ministry of Economy, Trade and Industry residential solar benchmarks",
                    });
                } else {
                    checks.push(json!({
                        "check": "Typical Kanto solar & battery installed price",
                        "status": "ok",
                        "detail": format!("Quoted ¥{} sits within the typical Kanto range (about ¥{}–¥{}) for {:.2} kW solar and {:.1} kWh battery. Still check warranty, loan interest and subsidy rules.", format_yen(total), format_yen(expected_low), format_yen(expected_high), pv_kw, bat_kwh)
                    }));
                }
            }
        }

        let clawback_risk = (using_subsidy || has_any(&notes, &["補助金", "subsidy", "grant"]))
            && (move_within_years.map(|y| y < 6.0).unwrap_or(false)
                || signals.contains("moving_or_selling_soon")
                || has_any(
                    &notes,
                    &[
                        "sell",
                        "moving",
                        "relocate",
                        "new house",
                        "移設",
                        "売却",
                        "新居",
                        "財産処分",
                    ],
                ));
        if clawback_risk {
            checks.push(json!({
                "check": "Subsidy repayment rule if you sell or move early",
                "status": "critical",
                "detail": "Government and city solar grants require keeping the system in place for its statutory useful life (17 years for solar panels, 6 years for batteries). Moving or selling early without written confirmation can trigger large grant repayments plus removal costs."
            }));
            flags.push(RedFlag {
                code: "SUBSIDY_CLAWBACK_UNDISCLOSED",
                severity: "critical",
                points: 40,
                title: "You may have to repay the subsidy if you move or sell early".to_string(),
                explanation: "Government and municipal solar subsidies carry strict retention periods (17 years for panels, 6 years for batteries). Selling or moving early can require paying back most of the grant, on top of removal costs and lost manufacturer warranties. Call your city or ward environment office directly — not just the installer — and pause roof work until they confirm the rule in writing.".to_string(),
                legal_basis: "Subsidy Budget Execution Act & Consumer Contract Act Art. 4(2)",
            });
            questions.push(VerificationQuestion {
                english: "If I relocate or sell the home within 1–5 years and file a Property Disposal Approval Application (財産処分承認申請), is repayment ¥0 (返還不要) or will prorated repayment be charged?",
                japanese: "法定耐用年数内（1〜5年程度）に移設または売却を行う場合、財産処分承認申請が承認されても残存年数に応じた補助金の返還（納付金）は発生しますか？返還不要（0円）になる規定はありますか？",
            });
            push_template(&TEMPLATE_MUTUAL_CANCEL);
        }

        if let Some(apr) = loan_apr_pct {
            if apr >= 3.5 {
                checks.push(json!({
                    "check": "Solar loan interest rate",
                    "status": "warning",
                    "detail": format!("Quoted {:.2}% APR. Installer-arranged loans around 4–5.5% variable often cost much more than a regular bank renovation loan.", apr)
                }));
                flags.push(RedFlag {
                    code: "HIGH_APR_SOLAR_LOAN",
                    severity: "high",
                    points: 18,
                    title: format!("High-interest solar loan ({:.2}% APR)", apr),
                    explanation: "Installer-arranged solar loans at 4–5.5% variable interest (often with early-repayment fees) can wipe out much of your electricity savings. Compare with your own bank's renovation loan — and check with your mortgage bank in writing before taking any separate loan during a home build.".to_string(),
                    legal_basis: "Installment Sales Act",
                });
            }
        }
    }

    // Scaffolding / rush installation pressure across solar, roofing, and exterior work
    if matches!(
        category,
        "solar_battery" | "door_to_door_inspection" | "exterior_gaiko" | "house_building"
    ) {
        let scaffolding_rush = signals.contains("scaffolding_or_rush_install")
            || has_any(
                &notes,
                &["足場", "scaffolding", "tomorrow", "cannot cancel", "解約できない", "着工"],
            );
        if scaffolding_rush {
            flags.push(RedFlag {
                code: "SCAFFOLDING_RUSH_PRESSURE",
                severity: "high",
                points: 20,
                title: "Rushing work because scaffolding is already scheduled".to_string(),
                explanation: "Even if scaffolding (足場) is already booked or set up, don't let anyone start drilling into your roof or doing irreversible work until pricing, terms and any subsidy rules are confirmed in writing. Resolving a scheduling delay costs far less than getting stuck in a bad contract.".to_string(),
                legal_basis: "Consumer Contract Act",
            });
        }
    }

    // -------------------------------------------------------------------------
    // Domain 3: Door-to-Door / Free Roof Inspection Scams (Tenken Shoho)
    // -------------------------------------------------------------------------
    if is_door_or_phone && category != "telecom_nhk" {
        flags.push(RedFlag {
            code: "TENKEN_SHOHO_DOOR_TO_DOOR",
            severity: "critical",
            points: 35,
            title: "Classic door-to-door 'free inspection' scam pattern".to_string(),
            explanation: "Unsolicited visits claiming 'your roof tiles look loose' or offering a 'free inspection while we work nearby' are Japan's most common homeowner scam. Never let unscheduled visitors onto your roof. If you already signed, you have an 8-day cooling-off right to cancel in writing.".to_string(),
            legal_basis: "Specified Commercial Transactions Act (8-day cooling-off)",
        });
        push_template(&TEMPLATE_COOLING_OFF);
    }

    // -------------------------------------------------------------------------
    // Domain 4: Rental Move-Out Overbilling (Genjo Kaifuku)
    // -------------------------------------------------------------------------
    if category == "rental_moveout" {
        let unfair_moveout = signals.contains("full_wallpaper_charge_normal_wear")
            || has_any(
                &notes,
                &[
                    "wallpaper",
                    "クロス",
                    "flooring",
                    "sunlight",
                    "wear and tear",
                    "deposit",
                    "敷金",
                    "原状回復",
                    "cleaning",
                ],
            );
        if unfair_moveout {
            flags.push(RedFlag {
                code: "MLIT_GENJO_KAIFUKU_VIOLATION",
                severity: "high",
                points: 28,
                title: "Move-out bill likely overcharges for normal wear and tear".to_string(),
                explanation: "Under national rental guidelines, landlords cannot charge you for normal wear and tear (such as sun-faded flooring, furniture marks or standard pinholes), and wallpaper depreciates to ¥1 after 6 years. Ask for an itemized invoice showing depreciation and don't sign an unfair move-out sheet on the spot.".to_string(),
                legal_basis: "Civil Code Art. 621 & National Rental Restoration Guidelines",
            });
            questions.push(VerificationQuestion {
                english: "Please provide an itemized move-out breakdown following national guidelines, showing depreciation (such as 6-year wallpaper value) and excluding normal wear and tear.",
                japanese: "国土交通省の「原状回復をめぐるトラブルとガイドライン」に基づき、経年劣化・通常損耗を除いた減価償却計算の明細をご提示ください。",
            });
        }
        push_template(&TEMPLATE_GENJO_KAIFUKU);
    }

    // -------------------------------------------------------------------------
    // Domain 5 (NEW): Real Estate Brokerage Fees & Move-In Add-Ons
    // -------------------------------------------------------------------------
    if category == "real_estate_fees" {
        let mut over_half_month = signals.contains("brokerage_over_half_month_no_consent")
            || has_any(
                &notes,
                &[
                    "1 month",
                    "one month",
                    "1.1",
                    "full month",
                    "仲介手数料",
                    "1ヶ月",
                    "brokerage",
                    "agency fee",
                ],
            );

        if let (Some(rent), Some(fee)) = (monthly_rent_jpy, brokerage_fee_jpy) {
            let tax_mult = rules.movein_cost.consumption_tax_multiplier;
            let default_cap =
                ((rent as f64) * rules.movein_cost.brokerage_default_months * tax_mult).round()
                    as u64;
            let hard_cap =
                ((rent as f64) * rules.movein_cost.brokerage_max_months_with_consent * tax_mult)
                    .round() as u64;
            if fee > hard_cap {
                over_half_month = true;
                checks.push(json!({
                    "check": "MLIT statutory brokerage fee cap",
                    "status": "critical",
                    "detail": format!("Brokerage fee of ¥{} exceeds even the absolute 1.1× rent maximum (¥{}) for ¥{} rent. Charging over 1 month + tax is illegal.", format_yen(fee), format_yen(hard_cap), format_yen(rent))
                }));
                flags.push(RedFlag {
                    code: "ILLEGAL_BROKERAGE_OVER_STATUTORY_MAX",
                    severity: "critical",
                    points: 40,
                    title: "Brokerage fee exceeds Japan's strict 1-month legal maximum".to_string(),
                    explanation: "Under the Building Lots and Buildings Transaction Business Act Art. 46, a broker can never charge a residential tenant more than 1 month's rent + 10% tax (1.1× rent) in total — and even that requires your prior consent before brokerage begins.".to_string(),
                    legal_basis: "Building Lots and Buildings Transaction Business Act Art. 46",
                });
            } else if fee > default_cap {
                over_half_month = true;
                checks.push(json!({
                    "check": "MLIT 0.5-month default brokerage cap",
                    "status": "warning",
                    "detail": format!("Brokerage fee of ¥{} exceeds the 0.5-month + tax default cap (¥{}) for ¥{} rent. The broker may only charge up to 1 month + tax if you explicitly consented before requesting brokerage.", format_yen(fee), format_yen(default_cap), format_yen(rent))
                }));
            } else {
                checks.push(json!({
                    "check": "MLIT 0.5-month default brokerage cap",
                    "status": "ok",
                    "detail": format!("Brokerage fee of ¥{} is within the 0.5-month + tax default cap (¥{}).", format_yen(fee), format_yen(default_cap))
                }));
            }
        }

        if over_half_month {
            flags.push(RedFlag {
                code: "BROKERAGE_OVER_HALF_MONTH_DEFAULT",
                severity: "high",
                points: 25,
                title: "Brokerage fee above the 0.5-month default legal cap".to_string(),
                explanation: "Under MLIT's Remuneration Notification, residential rental brokerage fees are capped at 0.5 month's rent + tax (0.55× rent) per side BY DEFAULT. An agency can only charge a full 1 month's rent + tax if you gave explicit prior consent when you requested their brokerage service — not tucked into the final move-in invoice.".to_string(),
                legal_basis: "Building Lots and Buildings Transaction Business Act Art. 46 & MLIT Notification",
            });
            questions.push(VerificationQuestion {
                english: "Under MLIT rules the default tenant brokerage fee is 0.5 month's rent + tax unless agreed beforehand. Can we adjust the brokerage fee to 0.5 month + tax?",
                japanese: "国土交通省の報酬規定では事前承諾がない限り借主の仲介手数料は賃料0.5ヶ月分＋消費税が原則上限と承知しております。0.5ヶ月分へ調整いただけますでしょうか。",
            });
        }

        let junk_fees = signals.contains("mandatory_junk_fees")
            || has_any(
                &notes,
                &[
                    "antibacterial",
                    "disinfect",
                    "spray",
                    "抗菌",
                    "消臭",
                    "安心サポート",
                    "24h support",
                    "24-hour",
                    "document fee",
                    "書類作成",
                    "事務手数料",
                    "簡易消火",
                    "fire extinguisher",
                ],
            );
        if junk_fees {
            flags.push(RedFlag {
                code: "OPTIONAL_MOVEIN_JUNK_FEES",
                severity: "high",
                points: 20,
                title: "Padded move-in add-on fees (antibacterial spray, 24h support, document fees)".to_string(),
                explanation: "Agencies frequently pad initial move-in invoices with ¥15,000–¥50,000 of optional services such as 'antibacterial spray' (抗菌施工), '24-hour support' (安心サポート), or 'document preparation fees' (書類作成費). Many are agency upsells rather than landlord requirements — ask in writing which items are optional and have them removed.".to_string(),
                legal_basis: "Building Lots and Buildings Transaction Business Act Art. 46 & Consumer Contract Act",
            });
        }

        let withheld_app_deposit = signals.contains("refusing_application_deposit_refund")
            || has_any(
                &notes,
                &["application fee", "申込金", "預り金", "non-refundable", "keep my deposit", "before signing"],
            );
        if withheld_app_deposit {
            flags.push(RedFlag {
                code: "UNLAWFUL_APPLICATION_DEPOSIT_RETENTION",
                severity: "critical",
                points: 35,
                title: "Refusing to refund an application deposit before a lease is signed".to_string(),
                explanation: "Under the Real Estate Brokerage Act Art. 47-2, if you withdraw a rental application before signing the formal lease contract, the real estate agency is legally prohibited from refusing to return any application deposit (申込証拠金 / 預り金).".to_string(),
                legal_basis: "Building Lots and Buildings Transaction Business Act Art. 47-2",
            });
        }

        push_template(&TEMPLATE_BROKERAGE_CAP);
    }

    // -------------------------------------------------------------------------
    // Domain 6 (NEW): Moving Quotes & Cancellation Fee Traps
    // -------------------------------------------------------------------------
    if category == "moving_quotes" {
        let mut illegal_cancel = signals.contains("illegal_cancel_fee_3days")
            || has_any(
                &notes,
                &[
                    "cancel fee",
                    "cancellation fee",
                    "キャンセル料",
                    "解約料",
                    "100%",
                    "week before",
                    "days before",
                    "3日前",
                ],
            );

        if let Some(days) = cancel_days_before {
            let max_allowed_pct = if days >= 3 {
                0.0
            } else if days == 2 {
                20.0
            } else if days == 1 {
                30.0
            } else {
                50.0
            };
            let charged = cancel_fee_pct.unwrap_or(0.0);
            if charged > max_allowed_pct {
                illegal_cancel = true;
                checks.push(json!({
                    "check": "MLIT Standard Moving Terms cancellation cap",
                    "status": "critical",
                    "detail": format!("Canceling {days} day(s) before the move is capped at {:.0}% under MLIT Standard Moving Terms (they asked for {:.0}%).", max_allowed_pct, charged)
                }));
            } else {
                checks.push(json!({
                    "check": "MLIT Standard Moving Terms cancellation cap",
                    "status": "ok",
                    "detail": format!("For canceling {days} day(s) before moving day, MLIT Standard Moving Terms allow up to {:.0}% (provided the mover confirmed details 3 days prior).", max_allowed_pct)
                }));
            }
        }

        if illegal_cancel {
            flags.push(RedFlag {
                code: "MLIT_MOVING_CANCEL_FEE_VIOLATION",
                severity: "critical",
                points: 35,
                title: "Moving cancellation fee exceeds MLIT Standard Moving Terms".to_string(),
                explanation: "Under MLIT's Standard Moving Terms (標準引越運送約款), canceling or rescheduling 3 or more days before moving day is FREE (¥0). Later caps are strictly 20% (2 days before), 30% (1 day before), and 50% (day of move) — and if the mover failed to contact you 3 days prior to confirm, they cannot charge a cancellation fee at all.".to_string(),
                legal_basis: "MLIT Standard Moving Terms Art. 21 (標準引越運送約款)",
            });
            questions.push(VerificationQuestion {
                english: "Under MLIT Standard Moving Terms, cancellation is free up to 3 days before the move (and capped at 20%/30%/50% afterward). Please confirm the statutory fee in writing.",
                japanese: "国土交通省の標準引越運送約款では、3日前までの解約は無料（2日前20%・前日30%・当日50%上限）と定められています。約款に基づく精算額を書面でご提示ください。",
            });
        }

        let upfront_deposit = signals.contains("upfront_deposit_demanded")
            || upfront_deposit_pct.map(|p| p > 0.0).unwrap_or(false)
            || has_any(&notes, &["deposit", "手付金", "upfront", "pay in advance", "前払い"]);
        if upfront_deposit {
            flags.push(RedFlag {
                code: "PROHIBITED_MOVING_UPFRONT_DEPOSIT",
                severity: "high",
                points: 25,
                title: "Demanding an upfront deposit (tetsukekin) for a moving quote".to_string(),
                explanation: "MLIT's Standard Moving Terms expressly prohibit movers from charging a deposit (手付金) to lock in a moving reservation. You normally pay on moving day after loading/delivery. Treat demands for non-refundable booking deposits as a major warning sign.".to_string(),
                legal_basis: "MLIT Standard Moving Terms Art. 5",
            });
        }

        let day_of_surcharge = signals.contains("day_of_move_surcharge")
            || has_any(&notes, &["extra charge", "surcharge", "追加料金", "当日", "truck full", "refused to load"]);
        if day_of_surcharge {
            flags.push(RedFlag {
                code: "SURPRISE_MOVING_DAY_SURCHARGE",
                severity: "high",
                points: 22,
                title: "Unexpected day-of-move price increase".to_string(),
                explanation: "If the mover already inspected your belongings during the estimate and your inventory did not materially change, they cannot unilaterally jack up the price on moving day. Keep your written itemized quote (見積書) handy and call Consumer Hotline 188 if pressured.".to_string(),
                legal_basis: "MLIT Standard Moving Terms Art. 4 & Consumer Contract Act",
            });
        }

        push_template(&TEMPLATE_MOVING_CANCEL);
    }

    // -------------------------------------------------------------------------
    // Domain 7 (NEW): Telecom, Fiber Internet & NHK Contracts
    // -------------------------------------------------------------------------
    if category == "telecom_nhk" {
        let fiber_scam = signals.contains("fiber_reseller_pitch")
            || matches!(sales_channel, "door_to_door" | "phone")
            || has_any(
                &notes,
                &[
                    "ntt",
                    "flets",
                    "フレッツ",
                    "転用",
                    "事業者変更",
                    "cheaper",
                    "building line",
                    "router",
                    "光回線",
                    "fiber",
                    "reseller",
                ],
            );
        if fiber_scam {
            flags.push(RedFlag {
                code: "DECEPTIVE_FIBER_RESELLER_PITCH",
                severity: "critical",
                points: 35,
                title: "Likely deceptive fiber-internet reseller call or doorstep pitch".to_string(),
                explanation: "Aggressive callers or visitors claiming 'your building's NTT line is switching' or 'your internet bill will drop automatically' are usually third-party resellers trying to switch your contract via a tenyo/transfer number. You have an 8-day statutory Initial Contract Cancellation right (初期契約解除) to cancel in writing without penalty.".to_string(),
                legal_basis: "Telecommunications Business Act Art. 26-3 & Art. 27-2",
            });
            questions.push(VerificationQuestion {
                english: "Please state your exact company name (not just 'NTT'), monthly cost after any promo ends, and confirm my 8-day Initial Contract Cancellation address in writing.",
                japanese: "御社の正式な法人名、割引終了後の月額料金、および電気通信事業法に基づく初期契約解除の送付先を書面でご提示ください。",
            });
            push_template(&TEMPLATE_TELECOM_CANCEL);
        }

        let forced_options = signals.contains("forced_paid_options")
            || has_any(&notes, &["option", "オプション", "antivirus", "support pack", "bundle", "tablet", "water server"]);
        if forced_options {
            flags.push(RedFlag {
                code: "FORCED_TELECOM_PAID_OPTIONS",
                severity: "high",
                points: 20,
                title: "Bundled paid add-on options hidden in a mobile or fiber signup".to_string(),
                explanation: "Retail shops and resellers often add paid support packs, antivirus, or unrelated subscriptions as a 'condition' of cashback or signup. Check your contract summary immediately and cancel unwanted options before the free trial ends — or use the 8-day Initial Contract Cancellation right.".to_string(),
                legal_basis: "Telecommunications Business Act Art. 26 (Explanation Obligation)",
            });
            push_template(&TEMPLATE_TELECOM_CANCEL);
        }

        let nhk_pressure = signals.contains("nhk_no_tv_pressure")
            || has_any(&notes, &["nhk", "受信料", "broadcast", "no tv", "don't own a tv", "monitor", "smartphone", "ワンセグ"]);
        if nhk_pressure {
            flags.push(RedFlag {
                code: "NHK_UNWARRANTED_CONTRACT_PRESSURE",
                severity: "high",
                points: 25,
                title: "NHK Broadcast Act Art. 64 only applies if you own TV reception equipment".to_string(),
                explanation: "Under Broadcast Act Art. 64, you only have a legal duty to sign an NHK reception contract if you have equipment capable of receiving NHK broadcasts (a television, a 1-seg TV-tuner phone, or a car navigation unit with a TV tuner). Standard iPhones/modern smartphones without TV tuners and PC monitors do NOT require an NHK contract. Never sign or hand over your bank card under doorstep pressure.".to_string(),
                legal_basis: "Broadcast Act Art. 64 (放送法第64条)",
            });
            questions.push(VerificationQuestion {
                english: "I do not own a television or any TV-tuner reception device, so Broadcast Act Art. 64 does not apply. Please leave any information in my mailbox.",
                japanese: "テレビおよびテレビ受信機能付き機器を所有していないため、放送法第64条の契約義務はありません。ご案内はポストへお願いいたします。",
            });
        }

        if signals.contains("within_8_days_telecom") {
            push_template(&TEMPLATE_TELECOM_CANCEL);
        }
    }

    // -------------------------------------------------------------------------
    // Domain 8: Tax / Banking / FX / Official Link Verification
    // -------------------------------------------------------------------------
    if category == "tax_payment_phishing" {
        let phishing_hit = sales_channel == "email_sms"
            || signals.contains("urgent_sms_non_gov_link")
            || has_ascii_token(&notes, "etc")
            || has_any(
                &notes,
                &[
                    "sms",
                    "gift card",
                    "urgent",
                    "国税庁",
                    "未納",
                    "差し押さえ",
                    "sagawa",
                    "yamato",
                ],
            );
        if phishing_hit {
            flags.push(RedFlag {
                code: "TAX_OR_DELIVERY_PHISHING",
                severity: "critical",
                points: 40,
                title: "Likely fake tax, bank or delivery message".to_string(),
                explanation: "Japan's National Tax Agency (国税庁), Immigration and banks never demand urgent payment through text message links or gift cards. Never click a link inside an unexpected message — instead, type the official website address yourself or call the number on the back of your card.".to_string(),
                legal_basis: "National Tax Agency anti-phishing guidance",
            });
        }
        if has_any(&notes, &["paypal", "fx", "currency", "usd", "conversion", "prestia", "外貨", "手数料"]) {
            flags.push(RedFlag {
                code: "HIDDEN_FX_CONVERSION_MARKUP",
                severity: "medium",
                points: 15,
                title: "Hidden 3–4% currency conversion markup".to_string(),
                explanation: "Paying overseas bills using default JPY conversion on payment wallets or multi-currency cards often adds a quiet 3–4% markup. Choose to pay in the local currency and let your card issuer handle the exchange rate, and compare flat debit fees against percentage card fees.".to_string(),
                legal_basis: "Cross-border payment consumer guidance",
            });
        }
    }

    // -------------------------------------------------------------------------
    // Domain 9: Employment / Forced Resignation
    // -------------------------------------------------------------------------
    if category == "employment_contract"
        && (has_any(
            &notes,
            &["resign", "退職届", "退職勧奨", "pip", "sign today", "unpaid", "overtime", "残業"],
        ) || signals.contains("same_day_sign_pressure"))
    {
        flags.push(RedFlag {
            code: "FORCED_RESIGNATION_TRAP",
            severity: "critical",
            points: 35,
            title: "Pressure to sign a 'voluntary' resignation".to_string(),
            explanation: "In Japan, firing an employee is legally difficult, so employers sometimes pressure staff to sign a voluntary resignation letter (退職届). Signing voluntarily can weaken your severance negotiation and delay Hello Work unemployment benefits by 1 to 2 months. Don't sign on the spot — talk to the Labour Standards Inspection Office or an employment lawyer first.".to_string(),
            legal_basis: "Labor Contract Act Art. 16",
        });
        push_template(&TEMPLATE_EMPLOYMENT_WRITTEN);
    }

    // -------------------------------------------------------------------------
    // Domain 10 (NEW): Job Offers (Naitei), Probation & Non-Compete Traps
    // -------------------------------------------------------------------------
    if category == "job_offer_noncompete" {
        let naitei_hit = signals.contains("naitei_rescinded")
            || has_any(&notes, &["naitei", "内定", "rescind", "offer withdrawn", "offer revoked", "内定取消"]);
        if naitei_hit {
            flags.push(RedFlag {
                code: "UNLAWFUL_NAITEI_RESCISSION",
                severity: "critical",
                points: 38,
                title: "Formal job offers (naitei) are legally binding in Japan".to_string(),
                explanation: "Once you accept a formal written job offer (内定), Japanese courts treat it as a formed labor contract. An employer cannot casually withdraw it due to 'changing headcount' or 'fit' — rescinding a naitei requires objectively reasonable, socially acceptable grounds similar to firing a regular employee. Do not sign a mutual-withdrawal waiver before getting legal advice.".to_string(),
                legal_basis: "Labor Contract Act Art. 16 & Supreme Court Precedent (Dai Nippon Printing)",
            });
        }

        let probation_hit = signals.contains("probation_firing_threat")
            || has_any(&notes, &["probation", "試用期間", "本採用拒否", "let go during probation", "trial period"]);
        if probation_hit {
            flags.push(RedFlag {
                code: "PROBATION_DISMISSAL_MISCONCEPTION",
                severity: "high",
                points: 28,
                title: "Probation is NOT 'at-will firing' in Japan".to_string(),
                explanation: format!(
                    "Japanese employers often claim they can terminate freely during a 3–6 month probation period (試用期間). In reality, after {} days of employment, standard {}-day dismissal notice (or pay in lieu) and strict Labor Contract Act Art. 16 justification rules still apply. Ask for the exact grounds in writing (解雇理由証明書).",
                    scam_rules.probation_notice_exempt_days,
                    scam_rules.dismissal_notice_days
                ),
                legal_basis: "Labor Standards Act Art. 20–21 & Labor Contract Act Art. 16",
            });
        }

        let noncompete_hit = signals.contains("broad_noncompete_no_pay")
            || has_any(&notes, &["non-compete", "noncompete", "競業避止", "competitor", "2 years", "cannot work in"]);
        if noncompete_hit {
            flags.push(RedFlag {
                code: "UNENFORCEABLE_BROAD_NONCOMPETE",
                severity: "high",
                points: 22,
                title: "Overly broad or uncompensated non-compete clause".to_string(),
                explanation: "Under Article 22 of Japan's Constitution (freedom to choose one's occupation), post-employment non-compete clauses (競業避止義務) are frequently ruled invalid when they cover an entire industry, last more than 6–12 months, apply to non-executive staff, or provide NO financial compensation (代償措置) during the restricted period.".to_string(),
                legal_basis: "Constitution of Japan Art. 22 & Civil Code Art. 90",
            });
        }

        let penalty_hit = signals.contains("quit_penalty_or_visa_repayment")
            || has_any(&notes, &["penalty", "repay visa", "repay training", "training cost", "違約金", "賠償", "quit early", "forfeit"]);
        if penalty_hit {
            flags.push(RedFlag {
                code: "ILLEGAL_LABOR_PENALTY_CLAUSE",
                severity: "critical",
                points: 35,
                title: "Illegal fixed penalty or visa/training repayment clause".to_string(),
                explanation: "Article 16 of Japan's Labor Standards Act strictly prohibits employers from setting a predetermined monetary penalty (賠償予定の禁止) for quitting early, resigning during probation, or recouping routine visa sponsorship or onboarding costs.".to_string(),
                legal_basis: "Labor Standards Act Art. 16 (賠償予定の禁止)",
            });
        }

        let notice_hit = signals.contains("excessive_notice_period")
            || has_any(&notes, &["3 months notice", "two months notice", "2 months notice", "90 days", "60 days", "won't let me quit"]);
        if notice_hit {
            flags.push(RedFlag {
                code: "EXCESSIVE_RESIGNATION_NOTICE_CLAUSE",
                severity: "medium",
                points: 15,
                title: "Mandatory 2-week statutory resignation right overrides long handbook notice periods".to_string(),
                explanation: "Even if a company handbook asks for 2–3 months' notice, Article 627 of Japan's Civil Code guarantees permanent (indefinite-term) employees the right to resign with 2 weeks' written notice.".to_string(),
                legal_basis: "Civil Code Art. 627",
            });
        }

        if !flags.is_empty() {
            questions.push(VerificationQuestion {
                english: "Could you please provide the exact legal basis and company rule in writing so I can review it carefully before signing anything?",
                japanese: "署名・回答の前に内容を確認したいため、具体的な根拠および該当する就業規則の条項を書面またはメールにてご提示いただけますでしょうか。",
            });
            push_template(&TEMPLATE_EMPLOYMENT_WRITTEN);
        }
    }

    // Compute overall score & verdict
    let has_substantive_input = !notes_raw.trim().is_empty()
        || !signals.is_empty()
        || sales_channel != "direct"
        || quoted_total_jpy.is_some()
        || upfront_deposit_pct.is_some()
        || solar_kw.is_some()
        || battery_kwh.is_some()
        || loan_apr_pct.is_some()
        || move_within_years.is_some()
        || using_subsidy
        || license_verified == Some(true)
        || monthly_rent_jpy.is_some()
        || brokerage_fee_jpy.is_some()
        || cancel_days_before.is_some()
        || cancel_fee_pct.is_some();

    let raw_score: u32 = flags.iter().map(|f| f.points).sum();
    let risk_score = raw_score.min(100);
    let risk_level = if flags.is_empty() && !has_substantive_input {
        "insufficient_data"
    } else if risk_score >= 60
        || flags
            .iter()
            .any(|f| f.severity == "critical" && risk_score >= 35)
    {
        "critical"
    } else if risk_score >= 35 {
        "high"
    } else if risk_score >= 15 {
        "elevated"
    } else {
        "low"
    };

    let verdict_headline = match risk_level {
        "insufficient_data" => "NOT ENOUGH DETAILS TO ASSESS — Add what happened, quoted amounts, or warning signs so we can check for known traps.",
        "critical" => "CRITICAL RISK — Hold off on any bank transfer, don't sign or let work start, and check with official sources first.",
        "high" => "HIGH RISK — Pause before signing or paying, and check the company's license, itemized pricing and contract terms independently.",
        "elevated" => "ELEVATED CAUTION — Clarify the points below in writing and get at least one independent comparison quote before deciding.",
        _ => "NO MAJOR STATUTORY RED FLAGS DETECTED — Still check credentials, read the small print, and compare 2–3 quotes before signing.",
    };

    // Build concrete action plan
    if matches!(risk_level, "critical" | "high") {
        actions.push("Hold off on sending any deposit or signing any waiver until every concern is resolved in writing.".to_string());
    }
    if is_door_or_phone && category != "telecom_nhk" {
        actions.push("If you signed within the last 8 days (or received incomplete paperwork), send a written cooling-off cancellation notice right away by email or registered mail.".to_string());
    }
    if telecom_8day_eligible {
        actions.push("Send an 8-day Initial Contract Cancellation notice (初期契約解除通知) in writing within 8 days of receiving the contract or service start, and keep a screenshot or postal receipt.".to_string());
    }
    if matches!(category, "exterior_gaiko" | "house_building") {
        actions.push("Look up the exact company name in the government Construction Business License registry (linked in Official sources below) before paying any deposit on a job of ¥5 million or more.".to_string());
    }
    if category == "solar_battery" {
        actions.push("Call your city or ward environment office directly — not just the installer — to confirm subsidy repayment rules in writing.".to_string());
    }
    if category == "real_estate_fees" {
        actions.push("Reply by email asking to adjust brokerage to the 0.5-month default cap and to strike optional move-in add-ons before paying initial fees.".to_string());
    }
    if category == "moving_quotes" {
        actions.push("Keep your itemized written moving quote and send any cancellation notice in writing at least 3 days before moving day for ¥0 fee.".to_string());
    }
    if matches!(category, "employment_contract" | "job_offer_noncompete") {
        actions.push("Contact the Labour Standards Inspection Office (労働基準監督署) or the General Labor Consultation Corner (総合労働相談コーナー — free, multilingual support available) before signing anything.".to_string());
    } else {
        actions.push(format!(
            "Call Japan's free Consumer Hotline on {} to speak with your local consumer affairs office before negotiating alone.",
            scam_rules.consumer_hotline
        ));
    }
    actions.push("Save copies of all emails, itemized estimates and photos of the back of the contract so you have a clear record if you need legal advice.".to_string());

    if questions.is_empty() {
        questions.push(VerificationQuestion {
            english: "Please send the full itemized quote and reverse-side contract terms by email so I can review them calmly before deciding.",
            japanese: "検討のため、明細見積書および契約書の裏面条項を含めた全文をメールにてお送りいただけますでしょうか。",
        });
    }

    let related_guides: Vec<Value> = match category {
        "exterior_gaiko" | "house_building" => vec![
            json!({ "slug": "building-a-house-exterior-gaiko-kanto", "title": "Building a Custom House (Chumon Jutaku) & Exterior (Gaiko) Contracts in Kanto" }),
            json!({ "slug": "scam-detection-contractor-contract-traps-kanto", "title": "Am I Being Scammed? Contractor Traps, Subsidy Clawbacks, Cooling-Off & Red Flags in Kanto" }),
            json!({ "slug": "mortgages-home-loans-buying-property-kanto", "title": "Mortgages, Home Loans & Buying Property in Kanto" }),
        ],
        "solar_battery" => vec![
            json!({ "slug": "solar-panels-subsidies-kanto", "title": "Solar Panels, Home Batteries & Subsidy Stacking in Kanto" }),
            json!({ "slug": "scam-detection-contractor-contract-traps-kanto", "title": "Am I Being Scammed? Contractor Traps, Subsidy Clawbacks, Cooling-Off & Red Flags in Kanto" }),
            json!({ "slug": "building-a-house-exterior-gaiko-kanto", "title": "Building a Custom House (Chumon Jutaku) & Exterior (Gaiko) Contracts in Kanto" }),
        ],
        "rental_moveout" => vec![
            json!({ "slug": "rental-contracts-tenant-rights-disputes-kanto", "title": "Rental Contracts, Tenant Rights & Move-Out Disputes in Kanto" }),
            json!({ "slug": "scam-detection-contractor-contract-traps-kanto", "title": "Am I Being Scammed? Contractor Traps, Subsidy Clawbacks, Cooling-Off & Red Flags in Kanto" }),
        ],
        "real_estate_fees" => vec![
            json!({ "slug": "real-estate-broker-fees-key-money-negotiation-kanto", "title": "Real Estate Broker Fees, Key Money & Negotiation in Kanto" }),
            json!({ "slug": "rental-contracts-tenant-rights-disputes-kanto", "title": "Rental Contracts, Tenant Rights & Move-Out Disputes in Kanto" }),
        ],
        "moving_quotes" => vec![
            json!({ "slug": "moving-companies-estimates-change-of-address-kanto", "title": "Moving Companies, Estimates & Change of Address in Kanto" }),
            json!({ "slug": "ward-office-juminhyo-inkan-moving-kanto", "title": "Ward Office Registration, Juminhyo, Inkan & Moving in Kanto" }),
        ],
        "telecom_nhk" => vec![
            json!({ "slug": "mobile-sim-home-internet-nhk-kanto", "title": "Mobile SIMs, Home Fiber Internet & NHK Rules in Kanto" }),
            json!({ "slug": "consumer-rights-cooling-off-leaving-japan-kanto", "title": "Consumer Rights (Cooling-Off / 188), Legal Aid & Leaving Japan Permanently" }),
        ],
        "tax_payment_phishing" => vec![
            json!({ "slug": "taxes-kakutei-shinkoku-banking-kanto", "title": "Income Tax (Kakutei Shinkoku), Resident Tax, Asset Reporting & Banking in Kanto" }),
            json!({ "slug": "currency-exchange-overseas-remittances-kanto", "title": "Currency Exchange, Overseas Remittances & Cash Rules in Kanto" }),
        ],
        "employment_contract" => vec![
            json!({ "slug": "labor-law-employment-contracts-disputes-kanto", "title": "Labor Law, Employment Contracts & Workplace Disputes in Kanto" }),
            json!({ "slug": "job-offers-probation-non-compete-severance-kanto", "title": "Job Offers (Naitei), Probation, Non-Competes & Severance in Kanto" }),
        ],
        "job_offer_noncompete" => vec![
            json!({ "slug": "job-offers-probation-non-compete-severance-kanto", "title": "Job Offers (Naitei), Probation, Non-Competes & Severance in Kanto" }),
            json!({ "slug": "labor-law-employment-contracts-disputes-kanto", "title": "Labor Law, Employment Contracts & Workplace Disputes in Kanto" }),
        ],
        _ => vec![
            json!({ "slug": "scam-detection-contractor-contract-traps-kanto", "title": "Am I Being Scammed? Contractor Traps, Subsidy Clawbacks, Cooling-Off & Red Flags in Kanto" }),
            json!({ "slug": "consumer-rights-cooling-off-leaving-japan-kanto", "title": "Consumer Rights (Cooling-Off / 188), Legal Aid & Leaving Japan Permanently" }),
        ],
    };

    let mut official_sources =
        crate::rules::CalculatorRules::sources_to_json(&scam_rules.official_sources_core);
    let source_key = match category {
        "exterior_gaiko" | "house_building" | "solar_battery" | "door_to_door_inspection" => {
            Some("exterior_gaiko")
        }
        "telecom_nhk" => Some("door_sales_telecom"),
        "employment_contract" | "job_offer_noncompete" => Some("job_offer"),
        "rental_moveout" | "real_estate_fees" => Some("rental_housing"),
        "home_purchase" => Some("home_purchase"),
        _ => None,
    };
    if let Some(extra) = source_key.and_then(|k| scam_rules.official_sources_by_category.get(k)) {
        official_sources.extend(crate::rules::CalculatorRules::sources_to_json(extra));
    }

    Ok(json!({
        "category": category,
        "sales_channel": sales_channel,
        "risk_level": risk_level,
        "risk_score": risk_score,
        "verdict_headline": verdict_headline,
        "cooling_off": cooling_off_eligible,
        "price_and_rule_checks": checks,
        "red_flags": flags.into_iter().map(|f| json!({
            "code": f.code,
            "severity": f.severity,
            "title": f.title,
            "explanation": f.explanation,
            "legal_basis": f.legal_basis,
        })).collect::<Vec<_>>(),
        "questions_to_ask_in_japanese": questions.into_iter().map(|q| json!({
            "english": q.english,
            "japanese": q.japanese,
        })).collect::<Vec<_>>(),
        "notice_templates": templates.into_iter().map(|t| json!({
            "id": t.id,
            "title": t.title,
            "japanese_title": t.japanese_title,
            "when_to_use": t.when_to_use,
            "english_summary": t.english_summary,
            "japanese_body": t.japanese_body,
        })).collect::<Vec<_>>(),
        "recommended_actions": actions,
        "related_guides": related_guides,
        "official_sources": official_sources,
    }))
}

fn format_yen(amount: u64) -> String {
    let s = amount.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}
