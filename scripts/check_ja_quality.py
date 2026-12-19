#!/usr/bin/env python3
"""Zero-dependency Japanese (ja) translation quality & parity gate for JapanHandbook.

Enforces before commit / upload:
1. Full file & array-length parity across guides, areas, packets, datasets, and overlay.
2. Zero awkward calques or corrupted Japanese grammar (e.g. stacked `する[名詞]をする`,
   `ことを見落とすこと`, duplicated particles/endings).
3. Zero English-reader romaji italic parentheticals (`（*Shogai Fukushi-ka*）`) in Japanese text.
4. Zero accidental English sentence leakage in Japanese prose.
5. Verbatim preservation of quoted municipal search queries in `local_lookup_playbook`.
6. Zero accidental 12-digit My Number patterns.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JA_ROOT = ROOT / "translations" / "ja"

JA_SCRIPT_RE = re.compile(r"[\u3040-\u309f\u30a0-\u30ff\u4e00-\u9fff]")
CODE_OR_URL_RE = re.compile(r"`[^`]*`|https?://\S+|\b[a-z0-9.-]+\.(?:go|lg|or|ac|co|ne)\.jp\S*")
DOUBLE_SURU_CALQUE_RE = re.compile(r"する[\u4e00-\u9fff]{1,5}をする")
DOUBLE_KOTO_RE = re.compile(r"ことを見落とすこと|することを(?:する|します|して|行う|実施)")
DUP_PARTICLE_RE = re.compile(
    r"(?:をを|がが|にに|はは|(?<!ま)でで|ですです|てくださいください|してくださいして|であるです|からので|のでから|（、)"
)
ROMAJI_ITALIC_PAREN_RE = re.compile(
    r"（[^（）]*\*[A-Za-z][A-Za-z0-9 -]{2,}\*[^（）]*）|（(?:[A-Z][a-z]+(?:\s+[A-Z]?[a-z-]+)+)）"
)
ENGLISH_SENTENCE_RE = re.compile(r"\b(?:[A-Za-z]{2,}\s+){6,}[A-Za-z]{2,}\b")
QUOTED_QUERY_RE = re.compile(r'"([^"]+)"')
MY_NUMBER_12_RE = re.compile(r"(?<!\d)\d{4}[-\s]?\d{4}[-\s]?\d{4}(?!\d)")


ALLOWED_EN_PARENS = {
    "（Invest Tokyo）",
    "（Unaccompanied Baggage）",
    "（Individual Income Tax Filing）",
    "（Drug Facts）",
    "（Group Power Choice）",
    "（Family Support）",
}


def check_text(path_rel: str, field: str, text: str, errors: list[str], require_ja: bool = True) -> None:
    if not text.strip():
        errors.append(f"{path_rel} ({field}): empty translation string")
        return
    if require_ja and not JA_SCRIPT_RE.search(text):
        errors.append(f"{path_rel} ({field}): contains no Japanese characters")

    scrubbed = CODE_OR_URL_RE.sub(" ", text)

    for label, rx in (
        ("stacked suru calque", DOUBLE_SURU_CALQUE_RE),
        ("redundant koto phrasing", DOUBLE_KOTO_RE),
        ("duplicated particle/ending", DUP_PARTICLE_RE),
        ("English-reader romaji gloss in Japanese prose", ROMAJI_ITALIC_PAREN_RE),
    ):
        for m in rx.finditer(scrubbed):
            if label.startswith("English-reader") and m.group(0) in ALLOWED_EN_PARENS:
                continue
            s = max(0, m.start() - 12)
            e = min(len(scrubbed), m.end() + 12)
            errors.append(f"{path_rel} ({field}): {label}: ...{scrubbed[s:e]}...")
            break

    em = ENGLISH_SENTENCE_RE.search(scrubbed)
    if em:
        errors.append(f"{path_rel} ({field}): English sentence leak: '{em.group(0)}'")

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
                req_ja = not (tk == "scam.help.police_title_tpl" and tv == "{term}")
                check_text(rel, f".{tk}", tv, errors, require_ja=req_ja)
        return
    def walk_obj(obj, loc: str) -> None:
        if isinstance(obj, str):
            req_ja = (
                not loc.endswith(".example")
                and not loc.endswith(".phone")
                and not loc.endswith(".version")
                and not loc.endswith(".lang")
                and not loc.endswith(".language")
                and not loc.endswith(".weekday_hours")
            )
            check_text(rel, loc, obj, errors, require_ja=req_ja)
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
                print(f"[JA QUALITY FAIL] {err}", file=sys.stderr)
            return 1
        print(f"OK  Japanese check passed for {len(targets)} file(s).")
        return 0

    # 1. Guides parity + grammar hygiene
    guide_files = sorted((ROOT / "guides").glob("*/*.json"))
    overlay = load_json(JA_ROOT / "overlay.json")
    for sec in ("domains", "tools", "packets", "guides"):
        sec_obj = overlay.get(sec, {})
        if isinstance(sec_obj, dict):
            for key, val in sec_obj.items():
                if isinstance(val, str):
                    check_text("translations/ja/overlay.json", f"{sec}.{key}", val, errors)
                elif isinstance(val, dict):
                    for sk, sv in val.items():
                        if isinstance(sv, str):
                            check_text("translations/ja/overlay.json", f"{sec}.{key}.{sk}", sv, errors)
    overlay_guides = overlay.get("guides", {})

    for src_path in guide_files:
        src = load_json(src_path)
        slug = src["slug"]
        if slug not in overlay_guides:
            errors.append(f"translations/ja/overlay.json: missing guide '{slug}'")

        ja_path = JA_ROOT / "guides" / f"{slug}.json"
        if not ja_path.exists():
            errors.append(f"Missing Japanese guide translation: {ja_path.relative_to(ROOT)}")
            continue
        tr = load_json(ja_path)
        rel = str(ja_path.relative_to(ROOT))

        for k in ("title", "summary", "national_framework", "local_lookup_playbook", "body_markdown"):
            val = tr.get(k, "")
            if not isinstance(val, str):
                errors.append(f"{rel} ({k}): expected string")
            else:
                check_text(rel, k, val, errors)

        # Preserve verbatim municipal queries from English local_lookup_playbook
        src_queries = [
            q for q in QUOTED_QUERY_RE.findall(src["sections"].get("local_lookup_playbook", ""))
            if JA_SCRIPT_RE.search(q)
        ]
        ja_playbook = tr.get("local_lookup_playbook", "")
        for q in src_queries:
            if q not in ja_playbook:
                errors.append(f"{rel} (local_lookup_playbook): missing verbatim municipal query \"{q}\"")

        # Exact list-length parity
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

    # 2. Areas parity + hygiene
    area_files = sorted((ROOT / "areas").glob("*.json"))
    for src_path in area_files:
        src = load_json(src_path)
        slug = src["slug"]
        ja_path = JA_ROOT / "areas" / f"{slug}.json"
        if not ja_path.exists():
            errors.append(f"Missing Japanese area translation: {ja_path.relative_to(ROOT)}")
            continue
        tr = load_json(ja_path)
        rel = str(ja_path.relative_to(ROOT))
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
                    check_text(rel, f"compare_facts.{ck}", cv, errors, require_ja=(ck != "weekday_hours"))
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

    # 3. Packets parity + hygiene
    packet_files = sorted((ROOT / "packets").glob("*.json"))
    for src_path in packet_files:
        src = load_json(src_path)
        slug = src["slug"]
        ja_path = JA_ROOT / "packets" / f"{slug}.json"
        if not ja_path.exists():
            errors.append(f"Missing Japanese packet translation: {ja_path.relative_to(ROOT)}")
            continue
        tr = load_json(ja_path)
        rel = str(ja_path.relative_to(ROOT))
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

    # 4. Datasets parity + hygiene
    dataset_specs = [
        ("civic_deadlines.json", "deadlines", "deadlines", "id"),
        ("mail_decoder.json", "items", "items", "id"),
        ("medicine_import_rules.json", "entries", "entries", "id"),
        ("form_helper.json", "forms", "forms", "id"),
    ]
    for fname, src_key, tr_key, id_field in dataset_specs:
        src = load_json(ROOT / "data_sources" / fname)
        ja_path = JA_ROOT / "datasets" / fname
        if not ja_path.exists():
            errors.append(f"Missing Japanese dataset translation: {ja_path.relative_to(ROOT)}")
            continue
        tr = load_json(ja_path)
        rel = str(ja_path.relative_to(ROOT))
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
                    req_ja = not loc.endswith(".example")
                    check_text(rel, loc, obj, errors, require_ja=req_ja)
                elif isinstance(obj, list):
                    for i, x in enumerate(obj):
                        walk_obj(x, f"{loc}[{i}]")
                elif isinstance(obj, dict):
                    for k, x in obj.items():
                        walk_obj(x, f"{loc}.{k}")
            walk_obj(tr_map[item_id], f"{tr_key}.{item_id}")

    # 5. Tool UI dictionary check
    tool_ui_path = JA_ROOT / "tool_ui.json"
    if tool_ui_path.exists():
        tool_ui_data = load_json(tool_ui_path)
        for tk, tv in tool_ui_data.items():
            if not isinstance(tv, str):
                errors.append(f"translations/ja/tool_ui.json (.{tk}): expected string")
            else:
                req_ja = not (tk == "scam.help.police_title_tpl" and tv == "{term}")
                check_text("translations/ja/tool_ui.json", f".{tk}", tv, errors, require_ja=req_ja)

    if errors:
        for err in errors[:60]:
            print(f"[JA QUALITY FAIL] {err}", file=sys.stderr)
        if len(errors) > 60:
            print(f"... and {len(errors) - 60} more error(s).", file=sys.stderr)
        return 1

    print(
        f"OK  Japanese (ja) quality gate passed: {len(guide_files)} guides, "
        f"{len(area_files)} areas, {len(packet_files)} packets, 4 datasets, 0 grammar/calque/romaji leaks."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
