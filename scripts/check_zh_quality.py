#!/usr/bin/env python3
"""Zero-dependency Simplified Chinese (zh-Hans) translation quality & parity gate for JapanHandbook.

Enforces before commit / upload:
1. 100% file & array-length parity across all guides, areas, packets, datasets, and overlay.
2. Simplified Chinese script purity: rejects Traditional Chinese (繁體) characters outside
   verbatim quoted Japanese terms (`...`, "...", 「...」, 『...』, （...）).
3. Rejects Japanese kana (hiragana/katakana) leaking into bare Chinese prose outside quotes.
4. Rejects English sentence leakage, unnecessary parenthetical English/romaji glosses
   (`（Maina Card）`, `（Pair Loan）`, `（Yucho）`), and stray English-reader romaji
   italics in Chinese prose.
5. Rejects duplicated Chinese particles/typos (`的的`, `了了`, `在在`, `是是`, `和和`) and
   stray Japanese polite endings (`です。`, `ます。`) in Chinese text.
6. Verifies verbatim preservation of quoted Japanese municipal search queries in
   `local_lookup_playbook`.
7. Rejects accidental 12-digit My Number patterns.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ZH_ROOT = ROOT / "translations" / "zh-Hans"

CJK_HAN_RE = re.compile(r"[\u4e00-\u9fff]")
JA_SCRIPT_RE = re.compile(r"[\u3040-\u309f\u30a0-\u30ff\u4e00-\u9fff]")
JA_KANA_RE = re.compile(r"[\u3041-\u3096\u30a1-\u30f6]")

# Strip verbatim Japanese terms, search queries, code spans, parenthetical original terms, and URLs
# before checking Simplified Chinese script/kana purity.
QUOTED_JP_OR_URL_RE = re.compile(
    r"`[^`]*`|\"[^\"]*\"|“[^”]*”|「[^」]*」|『[^』]*』|（[^（）]*）|\([^()]*\)|https?://\S+|\b[a-z0-9.-]+\.(?:go|lg|or|ac|co|ne)\.jp\S*"
)
CODE_OR_URL_ONLY_RE = re.compile(
    r"`[^`]*`|https?://\S+|\b[a-z0-9.-]+\.(?:go|lg|or|ac|co|ne)\.jp\S*"
)

# Valid Mainland Simplified / common Japan-context Han characters outside 1980 GB2312
# (`埼` for 埼玉县; everything else outside GB2312 in unquoted prose is rejected as
# Traditional Chinese or unquoted Japanese Shinjitai/Kokuji).
SIMPLIFIED_GB2312_EXTRA_OK = set("埼啰呗堺邨麹")


def find_non_simplified_char(prose: str) -> tuple[int, str] | None:
    for idx, ch in enumerate(prose):
        if "\u4e00" <= ch <= "\u9fff" and ch not in SIMPLIFIED_GB2312_EXTRA_OK:
            try:
                ch.encode("gb2312")
            except UnicodeEncodeError:
                return idx, ch
    return None

DUP_ZH_PARTICLE_RE = re.compile(
    r"(?:的的|了了|在在(?!留|日(?!本)|校|职|籍|场|线|华)|是是|和和|与与|为为|对对(?!方|象|策|应|账|比|照|话|接|待|口|外|内|面)|请请)"
)
JA_POLITE_END_RE = re.compile(r"(?:です|ます|ください|でした|ました)[。！\n]")
ROMAJI_ITALIC_PAREN_RE = re.compile(r"（[^（）]*\*[A-Za-z][A-Za-z0-9 -]{2,}\*[^（）]*）")
ENGLISH_SENTENCE_RE = re.compile(r"\b(?:[A-Za-z]{2,}\s+){6,}[A-Za-z]{2,}\b")
LATIN_PAREN_RE = re.compile(r"[（(]([A-Za-z][A-Za-z0-9\s/.'&-]{1,50})[）)]")
ACRONYM_OR_CODE_PAREN_RE = re.compile(r"^[A-Z0-9][A-Z0-9\s/&.+-]*$|^No\.\s*\d+$")
ZH_ALLOWED_LATIN_PARENS = {
    "e-Tax",
    "e-Gov",
    "iDeCo",
    "J-Find",
    "J-Skip",
    "J-LIS",
    "Flat 35",
    "Cool Net Tokyo",
    "Hello Work",
    "Mynaportal",
    "MynaPortal",
    "Invest Tokyo",
    "kokoka",
    "Apostille",
    "PayPay",
    "Suica",
    "PASMO",
    "SmartEX",
    "Wi-Fi",
    "eSIM",
    "V2H",
    "Adderall",
    "Concerta",
    "Vyvanse",
    "Ritalin",
    "Strattera",
    "Intuniv",
    "EpiPen",
    "HbA1c",
    "kW",
    "kWh",
    "URL",
    "PDF",
    "XML",
    "NFC",
    "IC",
    "QR",
    "SIM",
    "SMS",
    "SNS",
    "AI",
    "API",
    "OECD",
    "NATO",
}
QUOTED_QUERY_RE = re.compile(r'"([^"]+)"')
MY_NUMBER_12_RE = re.compile(r"(?<!\d)\d{4}[-\s]?\d{4}[-\s]?\d{4}(?!\d)")


def check_text(path_rel: str, field: str, text: str, errors: list[str], require_zh: bool = True) -> None:
    if not text.strip():
        errors.append(f"{path_rel} ({field}): empty translation string")
        return
    if require_zh and not CJK_HAN_RE.search(text):
        errors.append(f"{path_rel} ({field}): contains no Chinese characters")

    prose = QUOTED_JP_OR_URL_RE.sub(" ", text)
    scrubbed = CODE_OR_URL_ONLY_RE.sub(" ", text)

    non_simp = find_non_simplified_char(prose)
    if non_simp is not None:
        pos, ch = non_simp
        s = max(0, pos - 10)
        e = min(len(prose), pos + 10)
        errors.append(
            f"{path_rel} ({field}): Non-Simplified (Traditional or Japanese-only) char '{ch}' in zh-Hans prose (use Simplified Chinese or wrap verbatim Japanese terms in quotes/parens): ...{prose[s:e]}..."
        )

    km = JA_KANA_RE.search(prose)
    if km:
        s = max(0, km.start() - 10)
        e = min(len(prose), km.end() + 10)
        errors.append(
            f"{path_rel} ({field}): unquoted Japanese kana '{km.group(0)}' in Chinese prose (wrap Japanese terms in quotes/backticks/parens): ...{prose[s:e]}..."
        )

    for label, rx in (
        ("duplicated Chinese particle", DUP_ZH_PARTICLE_RE),
        ("stray Japanese polite ending", JA_POLITE_END_RE),
        ("English-reader romaji italic in Chinese prose", ROMAJI_ITALIC_PAREN_RE),
    ):
        m = rx.search(scrubbed)
        if m:
            s = max(0, m.start() - 10)
            e = min(len(scrubbed), m.end() + 10)
            errors.append(f"{path_rel} ({field}): {label}: ...{scrubbed[s:e]}...")

    em = ENGLISH_SENTENCE_RE.search(scrubbed)
    if em:
        errors.append(f"{path_rel} ({field}): English sentence leak: '{em.group(0)}'")

    for m in LATIN_PAREN_RE.finditer(scrubbed):
        inner = m.group(1).strip()
        if (
            not ACRONYM_OR_CODE_PAREN_RE.match(inner)
            and inner not in ZH_ALLOWED_LATIN_PARENS
            and ".jp" not in inner
            and ".com" not in inner
            and ".org" not in inner
        ):
            errors.append(
                f"{path_rel} ({field}): unnecessary English/romaji parenthetical '（{inner}）' in zh-Hans text (use natural Simplified Chinese or official Japanese kanji/kana instead)"
            )

    if MY_NUMBER_12_RE.search(text):
        errors.append(f"{path_rel} ({field}): forbidden 12-digit My Number pattern")


def load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def check_single_file(path: Path, errors: list[str]) -> None:
    try:
        rel = str(path.relative_to(ROOT))
    except ValueError:
        rel = str(path)
    if not path.is_file():
        errors.append(f"Missing file: {rel}")
        return
    tr = load_json(path)
    if path.name == "tool_ui.json" and isinstance(tr, dict):
        for tk, tv in tr.items():
            if not isinstance(tv, str):
                errors.append(f"{rel} (.{tk}): expected string")
            else:
                req_zh = not (tk == "scam.result.routed_mid" and tv == "”。")
                check_text(rel, f".{tk}", tv, errors, require_zh=req_zh)
        return
    def walk_obj(obj, loc: str) -> None:
        if isinstance(obj, str):
            req_zh = (
                not loc.endswith(".example")
                and not loc.endswith(".phone")
                and not loc.endswith(".version")
                and not loc.endswith(".lang")
                and not loc.endswith(".language")
                and not loc.endswith(".weekday_hours")
            )
            check_text(rel, loc, obj, errors, require_zh=req_zh)
        elif isinstance(obj, list):
            for i, x in enumerate(obj):
                walk_obj(x, f"{loc}[{i}]")
        elif isinstance(obj, dict):
            for k, x in obj.items():
                walk_obj(x, f"{loc}.{k}")
    walk_obj(tr, "")


def main() -> int:
    errors: list[str] = []

    if len(sys.argv) >= 2 and sys.argv[1] == "--files":
        targets = [Path(p).resolve() for p in sys.argv[2:]]
        for p in targets:
            check_single_file(p, errors)
        if errors:
            for err in errors[:60]:
                print(f"[ZH-HANS QUALITY FAIL] {err}", file=sys.stderr)
            return 1
        print(f"OK  Simplified Chinese check passed for {len(targets)} file(s).")
        return 0

    # 1. Guides parity + Simplified Chinese quality
    guide_files = sorted((ROOT / "guides").glob("*/*.json"))
    overlay = load_json(ZH_ROOT / "overlay.json")
    for sec in ("domains", "tools", "packets", "guides"):
        sec_obj = overlay.get(sec, {})
        if isinstance(sec_obj, dict):
            for key, val in sec_obj.items():
                if isinstance(val, str):
                    check_text("translations/zh-Hans/overlay.json", f"{sec}.{key}", val, errors)
                elif isinstance(val, dict):
                    for sk, sv in val.items():
                        if isinstance(sv, str):
                            check_text("translations/zh-Hans/overlay.json", f"{sec}.{key}.{sk}", sv, errors)
    overlay_guides = overlay.get("guides", {})

    for src_path in guide_files:
        src = load_json(src_path)
        slug = src["slug"]
        if slug not in overlay_guides:
            errors.append(f"translations/zh-Hans/overlay.json: missing guide '{slug}'")

        zh_path = ZH_ROOT / "guides" / f"{slug}.json"
        if not zh_path.exists():
            errors.append(f"Missing Simplified Chinese guide translation: {zh_path.relative_to(ROOT)}")
            continue
        tr = load_json(zh_path)
        rel = str(zh_path.relative_to(ROOT))

        for k in ("title", "summary", "national_framework", "local_lookup_playbook", "body_markdown"):
            val = tr.get(k, "")
            if not isinstance(val, str):
                errors.append(f"{rel} ({k}): expected string")
            else:
                check_text(rel, k, val, errors)

        src_queries = [
            q for q in QUOTED_QUERY_RE.findall(src["sections"].get("local_lookup_playbook", ""))
            if JA_SCRIPT_RE.search(q)
        ]
        zh_playbook = tr.get("local_lookup_playbook", "")
        for q in src_queries:
            if q not in zh_playbook:
                errors.append(f"{rel} (local_lookup_playbook): missing verbatim municipal query \"{q}\"")

        for field, src_len in (
            ("worked_examples", len(src["sections"].get("worked_examples", []))),
            ("common_traps", len(src["sections"].get("common_traps", []))),
            ("term_meanings", len(src.get("japanese_terms", []))),
            ("citation_titles", len(src.get("citations", []))),
        ):
            items = tr.get(field, [])
            if len(items) != src_len:
                errors.append(f"{rel} ({field}): expected {src_len} items, got {len(items)}")
                continue
            for idx, item in enumerate(items):
                if isinstance(item, dict):
                    for sub_k, sub_v in item.items():
                        if isinstance(sub_v, str):
                            check_text(rel, f"{field}[{idx}].{sub_k}", sub_v, errors)
                elif isinstance(item, str):
                    check_text(rel, f"{field}[{idx}]", item, errors)

    # 2. Areas parity + quality
    area_files = sorted((ROOT / "areas").glob("*.json"))
    for src_path in area_files:
        src = load_json(src_path)
        slug = src["slug"]
        zh_path = ZH_ROOT / "areas" / f"{slug}.json"
        if not zh_path.exists():
            errors.append(f"Missing Simplified Chinese area translation: {zh_path.relative_to(ROOT)}")
            continue
        tr = load_json(zh_path)
        rel = str(zh_path.relative_to(ROOT))
        for k in ("name", "prefecture", "summary"):
            check_text(rel, k, tr.get(k, ""), errors)
        for obj_k in ("city_hall", "english_support"):
            obj = tr.get(obj_k, {})
            for sub_k, sub_v in obj.items():
                if sub_k != "phone" and isinstance(sub_v, str):
                    check_text(rel, f"{obj_k}.{sub_k}", sub_v, errors)
        cf = tr.get("compare_facts", {})
        if isinstance(cf, dict):
            for ck, cv in cf.items():
                if isinstance(cv, str):
                    check_text(rel, f"compare_facts.{ck}", cv, errors, require_zh=(ck != "weekday_hours"))
                elif isinstance(cv, list):
                    for ci, item in enumerate(cv):
                        if isinstance(item, str):
                            check_text(rel, f"compare_facts.{ck}[{ci}]", item, errors)
        if len(tr.get("highlights", [])) != len(src.get("highlights", [])):
            errors.append(f"{rel} (highlights): length mismatch")
        for idx, h in enumerate(tr.get("highlights", [])):
            check_text(rel, f"highlights[{idx}].topic", h.get("topic", ""), errors)
            check_text(rel, f"highlights[{idx}].summary", h.get("summary", ""), errors)
        if len(tr.get("citation_titles", [])) != len(src.get("citations", [])):
            errors.append(f"{rel} (citation_titles): length mismatch")
        for idx, ct in enumerate(tr.get("citation_titles", [])):
            check_text(rel, f"citation_titles[{idx}]", ct, errors)

    # 3. Packets parity + quality
    packet_files = sorted((ROOT / "packets").glob("*.json"))
    for src_path in packet_files:
        src = load_json(src_path)
        slug = src["slug"]
        zh_path = ZH_ROOT / "packets" / f"{slug}.json"
        if not zh_path.exists():
            errors.append(f"Missing Simplified Chinese packet translation: {zh_path.relative_to(ROOT)}")
            continue
        tr = load_json(zh_path)
        rel = str(zh_path.relative_to(ROOT))
        for k in ("title", "where_to_go", "deadline", "typical_fee", "estimated_time"):
            check_text(rel, k, tr.get(k, ""), errors)
        for list_k, src_k in (
            ("what_to_bring", "what_to_bring"),
            ("steps", "steps"),
            ("watch_out", "watch_out"),
            ("citation_titles", "citations"),
        ):
            items = tr.get(list_k, [])
            if len(items) != len(src.get(src_k, [])):
                errors.append(f"{rel} ({list_k}): length mismatch")
            for idx, s in enumerate(items):
                check_text(rel, f"{list_k}[{idx}]", s, errors)

    # 4. Datasets parity + quality
    dataset_specs = [
        ("civic_deadlines.json", "deadlines", "deadlines", "id"),
        ("mail_decoder.json", "items", "items", "id"),
        ("medicine_import_rules.json", "entries", "entries", "id"),
        ("form_helper.json", "forms", "forms", "id"),
    ]
    for fname, src_key, tr_key, id_field in dataset_specs:
        src = load_json(ROOT / "data_sources" / fname)
        zh_path = ZH_ROOT / "datasets" / fname
        if not zh_path.exists():
            errors.append(f"Missing Simplified Chinese dataset translation: {zh_path.relative_to(ROOT)}")
            continue
        tr = load_json(zh_path)
        rel = str(zh_path.relative_to(ROOT))
        for meta_k in ("safety_notice", "disclaimer"):
            if meta_k in tr and isinstance(tr[meta_k], str):
                check_text(rel, meta_k, tr[meta_k], errors)
        for map_k in ("categories", "verdicts"):
            if isinstance(tr.get(map_k), dict):
                for mk, mv in tr[map_k].items():
                    if isinstance(mv, dict):
                        for sk, sv in mv.items():
                            if isinstance(sv, str):
                                check_text(rel, f"{map_k}.{mk}.{sk}", sv, errors)
        tr_map = tr.get(tr_key, {})
        for item in src.get(src_key, []):
            item_id = item[id_field]
            if item_id not in tr_map:
                errors.append(f"{rel}: missing entry '{item_id}'")
                continue
            def walk_obj(obj, loc: str) -> None:
                if isinstance(obj, str):
                    req_zh = not loc.endswith(".example")
                    check_text(rel, loc, obj, errors, require_zh=req_zh)
                elif isinstance(obj, list):
                    for i, x in enumerate(obj):
                        walk_obj(x, f"{loc}[{i}]")
                elif isinstance(obj, dict):
                    for k, x in obj.items():
                        walk_obj(x, f"{loc}.{k}")
            walk_obj(tr_map[item_id], f"{tr_key}.{item_id}")

    # 5. Tool UI dictionary parity + quality
    tool_ui_path = ZH_ROOT / "tool_ui.json"
    if tool_ui_path.exists():
        ja_tool_ui_path = ROOT / "translations" / "ja" / "tool_ui.json"
        tool_ui_data = load_json(tool_ui_path)
        ja_tool_ui_data = load_json(ja_tool_ui_path) if ja_tool_ui_path.exists() else {}
        if ja_tool_ui_data and set(tool_ui_data.keys()) != set(ja_tool_ui_data.keys()):
            errors.append("translations/zh-Hans/tool_ui.json: key mismatch with translations/ja/tool_ui.json")
        for tk, tv in tool_ui_data.items():
            if not isinstance(tv, str):
                errors.append(f"translations/zh-Hans/tool_ui.json (.{tk}): expected string")
            else:
                req_zh = not (tk == "scam.result.routed_mid" and tv == "”。")
                check_text("translations/zh-Hans/tool_ui.json", f".{tk}", tv, errors, require_zh=req_zh)

    if errors:
        for err in errors[:60]:
            print(f"[ZH-HANS QUALITY FAIL] {err}", file=sys.stderr)
        if len(errors) > 60:
            print(f"... and {len(errors) - 60} more error(s).", file=sys.stderr)
        return 1

    print(
        f"OK  Simplified Chinese (zh-Hans) quality gate passed: {len(guide_files)} guides, "
        f"{len(area_files)} areas, {len(packet_files)} packets, 4 datasets, 0 Traditional/kana/English leaks."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
