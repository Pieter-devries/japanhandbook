#!/usr/bin/env python3
"""Unified upstream regulatory & statutory drift monitor for all JapanHandbook tools.

Checks:
1. Offline integrity (--offline): schema validity, authoritative HTTPS URLs,
   100% coverage of all 12 tools, and JSON dot-path resolution of every param_ref.
2. Live e-Gov Law API v2 (egov_law_revision): detects enforced law revision changes,
   newly promulgated upcoming amendments, scheduled amendments reaching today,
   repeal flags, and overdue review_by dates.
3. Live official HTML pages (html_pattern): charset-aware decoding (incl. Shift_JIS/cp932),
   NFKC normalization, soft-404 detection, expected statutory text/rate substrings,
   and overdue review_by dates.

Uses Python standard library only and reuses SSRF/redirect guards from check_live_links.py.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import datetime as dt
import html
import json
import re
import sys
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

_SCRIPTS_DIR = Path(__file__).resolve().parent
if str(_SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(_SCRIPTS_DIR))

from check_live_links import SafeRedirectHandler, validate_public_https_url  # noqa: E402

REPO_ROOT = _SCRIPTS_DIR.parent
DEFAULT_CONFIG = REPO_ROOT / "data_sources" / "upstream_watches.json"
DATA_SOURCES_DIR = REPO_ROOT / "data_sources"

REQUIRED_TOOLS = (
    "pr-points",
    "tax-residency",
    "moveout-cost",
    "loan-finder",
    "take-home",
    "furusato",
    "movein-cost",
    "mail-decoder",
    "medicine-checker",
    "form-helper",
    "scam-check",
    "calendar",
)

AUTHORITATIVE_SUFFIX_DOMAINS = (".go.jp", ".lg.jp")
AUTHORITATIVE_EXACT_OR_SUBDOMAINS = (
    "kyoukaikenpo.or.jp",
    "houterasu.or.jp",
    "ideco-koushiki.jp",
)

SOFT_404_MARKERS = (
    "お探しのページ",
    "ページが見つかりません",
    "該当するページはありません",
    "404 not found",
    "page not found",
    "the requested url was not found",
)

MAX_RESPONSE_BYTES = 4 * 1024 * 1024
DEFAULT_TIMEOUT_SECS = 20.0
JST = dt.timezone(dt.timedelta(hours=9))

_SCRIPT_STYLE_RE = re.compile(r"(?is)<(script|style)\b[^>]*>.*?</\1>")
_COMMENT_RE = re.compile(r"(?s)<!--.*?-->")
_INLINE_TAG_RE = re.compile(
    r"(?is)</?(?:a|b|em|font|i|mark|s|small|span|strong|sub|sup|u)\b[^>]*>"
)
_ANY_TAG_RE = re.compile(r"(?s)<[^>]+>")
_CT_CHARSET_RE = re.compile(r"charset\s*=\s*[\"']?([A-Za-z0-9._-]+)", re.IGNORECASE)
_META_CHARSET_RE = re.compile(
    rb"<meta[^>]+charset\s*=\s*[\"']?\s*([A-Za-z0-9._-]+)", re.IGNORECASE
)
_REF_SEGMENT_RE = re.compile(r"^([^\[\]]+)(?:\[(\d+)\])?$")


def jst_today() -> dt.date:
    return dt.datetime.now(JST).date()


def normalize_charset(name: str | None) -> str | None:
    if not name:
        return None
    cleaned = name.strip().strip("\"'").lower().replace("_", "-")
    if cleaned in {"shift-jis", "shiftjis", "sjis", "x-sjis", "ms932", "windows-31j", "cp932"}:
        return "cp932"
    if cleaned in {"euc-jp", "eucjp", "x-euc-jp"}:
        return "euc_jp"
    if cleaned in {"utf-8", "utf8"}:
        return "utf-8"
    return cleaned


def detect_html_charset(raw: bytes, content_type: str | None = None) -> str:
    if content_type:
        m = _CT_CHARSET_RE.search(content_type)
        if m:
            norm = normalize_charset(m.group(1))
            if norm:
                return norm
    head = raw[:8192]
    m = _META_CHARSET_RE.search(head)
    if m:
        norm = normalize_charset(m.group(1).decode("ascii", errors="ignore"))
        if norm:
            return norm
    return "utf-8"


def decode_html_bytes(raw: bytes, content_type: str | None = None) -> str:
    charset = detect_html_charset(raw, content_type)
    candidates = [charset]
    for fallback in ("utf-8", "cp932", "euc_jp"):
        if fallback not in candidates:
            candidates.append(fallback)
    for enc in candidates:
        try:
            return raw.decode(enc)
        except (LookupError, UnicodeDecodeError):
            continue
    return raw.decode("utf-8", errors="replace")


def normalize_nfkc_text(text: str) -> str:
    normalized = unicodedata.normalize("NFKC", text)
    return re.sub(r"\s+", " ", normalized).strip()


def html_to_normalized_text(html_doc: str) -> str:
    cleaned = _COMMENT_RE.sub(" ", html_doc)
    cleaned = _SCRIPT_STYLE_RE.sub(" ", cleaned)
    # Strip inline tags without adding whitespace so e.g. <span>17,920</span>円 stays "17,920円".
    cleaned = _INLINE_TAG_RE.sub("", cleaned)
    cleaned = _ANY_TAG_RE.sub(" ", cleaned)
    cleaned = html.unescape(cleaned)
    return normalize_nfkc_text(cleaned)


def is_authoritative_https_url(url: str) -> bool:
    if not isinstance(url, str) or any(ord(c) <= 32 for c in url):
        return False
    try:
        parsed = urllib.parse.urlparse(url)
    except ValueError:
        return False
    if parsed.scheme != "https" or not parsed.netloc:
        return False
    if parsed.username is not None or parsed.password is not None or parsed.port is not None:
        return False
    host = (parsed.hostname or "").lower().rstrip(".")
    if not host:
        return False
    if any(len(host) > len(suffix) and host.endswith(suffix) for suffix in AUTHORITATIVE_SUFFIX_DOMAINS):
        return True
    return any(host == d or host.endswith(f".{d}") for d in AUTHORITATIVE_EXACT_OR_SUBDOMAINS)


def resolve_param_ref(
    data_sources_dir: Path,
    ref: str,
    cache: dict[Path, Any] | None = None,
) -> Any:
    if "#" not in ref:
        raise ValueError(f"param_ref missing '#': {ref!r}")
    rel_file, dot_path = ref.split("#", 1)
    if not rel_file or not dot_path:
        raise ValueError(f"Invalid param_ref format: {ref!r}")
    json_path = (data_sources_dir / rel_file).resolve()
    if data_sources_dir.resolve() not in json_path.parents:
        raise ValueError(f"param_ref escapes data_sources directory: {ref!r}")
    if not json_path.is_file():
        raise ValueError(f"Referenced JSON file not found: {rel_file} (in {ref!r})")

    if cache is not None and json_path in cache:
        cur = cache[json_path]
    else:
        cur = json.loads(json_path.read_text(encoding="utf-8"))
        if cache is not None:
            cache[json_path] = cur

    for part in dot_path.split("."):
        m = _REF_SEGMENT_RE.match(part)
        if not m:
            raise ValueError(f"Invalid path segment {part!r} in param_ref {ref!r}")
        key, idx_str = m.group(1), m.group(2)
        if not isinstance(cur, dict) or key not in cur:
            raise ValueError(f"Missing key {key!r} at {part!r} in param_ref {ref!r}")
        cur = cur[key]
        if idx_str is not None:
            idx = int(idx_str)
            if not isinstance(cur, list) or idx < 0 or idx >= len(cur):
                raise ValueError(f"Index [{idx}] out of range at {part!r} in param_ref {ref!r}")
            cur = cur[idx]

    if cur is None:
        raise ValueError(f"param_ref resolved to null: {ref!r}")
    return cur


def _parse_iso_date(raw: Any, label: str) -> dt.date:
    if not isinstance(raw, str):
        raise ValueError(f"{label} must be YYYY-MM-DD string, got {type(raw).__name__}")
    try:
        return dt.date.fromisoformat(raw)
    except ValueError as exc:
        raise ValueError(f"Invalid ISO date for {label}: {raw!r}") from exc


def validate_config_offline(
    config_path: Path,
    data_sources_dir: Path = DATA_SOURCES_DIR,
) -> tuple[dict[str, Any], list[str]]:
    errors: list[str] = []
    if not config_path.is_file():
        return {}, [f"Watch config not found: {config_path}"]

    try:
        data = json.loads(config_path.read_text(encoding="utf-8"))
    except Exception as exc:  # noqa: BLE001
        return {}, [f"Failed to parse {config_path}: {exc}"]

    if not isinstance(data, dict):
        return {}, ["Watch config root must be a JSON object"]

    if data.get("schema_version") != 1:
        errors.append(f"Expected schema_version == 1, got {data.get('schema_version')!r}")

    try:
        _parse_iso_date(data.get("verified_at"), "verified_at")
    except ValueError as exc:
        errors.append(str(exc))

    tracked_tools = data.get("tracked_tools")
    if not isinstance(tracked_tools, list) or not all(isinstance(t, str) for t in tracked_tools):
        errors.append("tracked_tools must be a list of tool slugs")
        tracked_set: set[str] = set()
    else:
        tracked_set = set(tracked_tools)
        missing_required = sorted(set(REQUIRED_TOOLS) - tracked_set)
        if missing_required:
            errors.append(f"tracked_tools missing required tools: {', '.join(missing_required)}")

    watches = data.get("watches")
    if not isinstance(watches, list) or not watches:
        errors.append("watches must be a non-empty list")
        return data, errors

    seen_ids: set[str] = set()
    covered_tools: set[str] = set()
    json_cache: dict[Path, Any] = {}

    for idx, watch in enumerate(watches):
        prefix = f"watches[{idx}]"
        if not isinstance(watch, dict):
            errors.append(f"{prefix} must be a JSON object")
            continue

        wid = watch.get("id")
        if not isinstance(wid, str) or not wid.strip():
            errors.append(f"{prefix}.id must be a non-empty string")
            wid = prefix
        elif wid in seen_ids:
            errors.append(f"Duplicate watch id: {wid!r}")
        else:
            seen_ids.add(wid)

        kind = watch.get("kind")
        if kind not in {"egov_law_revision", "html_pattern"}:
            errors.append(f"{wid}: unsupported kind {kind!r}")

        for req_str in ("title", "authority", "authority_type", "url"):
            val = watch.get(req_str)
            if not isinstance(val, str) or not val.strip():
                errors.append(f"{wid}: {req_str} must be a non-empty string")

        url = watch.get("url", "")
        if isinstance(url, str) and not is_authoritative_https_url(url):
            errors.append(f"{wid}: non-authoritative or non-HTTPS url {url!r}")

        try:
            _parse_iso_date(watch.get("review_by"), f"{wid}.review_by")
        except ValueError as exc:
            errors.append(str(exc))

        tools = watch.get("tools")
        if not isinstance(tools, list) or not tools or not all(isinstance(t, str) and t for t in tools):
            errors.append(f"{wid}: tools must be a non-empty list of strings")
        else:
            covered_tools.update(tools)
            unknown = sorted(set(tools) - tracked_set) if tracked_set else []
            if unknown:
                errors.append(f"{wid}: references untracked tool(s): {', '.join(unknown)}")

        param_refs = watch.get("param_refs")
        if not isinstance(param_refs, list) or not param_refs:
            errors.append(f"{wid}: param_refs must be a non-empty list")
        else:
            for ref in param_refs:
                if not isinstance(ref, str):
                    errors.append(f"{wid}: param_ref must be string, got {type(ref).__name__}")
                    continue
                try:
                    resolve_param_ref(data_sources_dir, ref, cache=json_cache)
                except ValueError as exc:
                    errors.append(f"{wid}: {exc}")

        if kind == "egov_law_revision":
            law_id = watch.get("law_id")
            exp_rev = watch.get("expected_current_revision_id")
            for field, val in (("law_id", law_id), ("expected_current_revision_id", exp_rev)):
                if not isinstance(val, str) or not val.strip():
                    errors.append(f"{wid}: {field} must be a non-empty string")
            if isinstance(law_id, str) and law_id.strip():
                expected_api_url = f"https://laws.e-gov.go.jp/api/2/law_revisions/{law_id}"
                if url != expected_api_url:
                    errors.append(f"{wid}: url must equal {expected_api_url!r}, got {url!r}")
                if isinstance(exp_rev, str) and exp_rev.strip() and not exp_rev.startswith(f"{law_id}_"):
                    errors.append(
                        f"{wid}: expected_current_revision_id {exp_rev!r} must start with '{law_id}_'"
                    )
            upcoming = watch.get("known_upcoming_revision_ids")
            if not isinstance(upcoming, list) or not all(isinstance(x, str) and x for x in upcoming):
                errors.append(f"{wid}: known_upcoming_revision_ids must be a list of strings")
            elif isinstance(law_id, str) and law_id.strip():
                for item in upcoming:
                    if not item.startswith(f"{law_id}_"):
                        errors.append(
                            f"{wid}: known_upcoming_revision_ids entry {item!r} must start with '{law_id}_'"
                        )
        elif kind == "html_pattern":
            subs = watch.get("expected_substrings")
            if not isinstance(subs, list) or not subs or not all(isinstance(s, str) and s for s in subs):
                errors.append(f"{wid}: expected_substrings must be a non-empty list of strings")

    uncovered = sorted(set(REQUIRED_TOOLS) - covered_tools)
    if uncovered:
        errors.append(f"Uncovered required tool(s) with zero watches: {', '.join(uncovered)}")

    return data, errors


def evaluate_html_watch(
    watch: dict[str, Any],
    body_bytes: bytes,
    content_type: str | None,
    today: dt.date,
) -> dict[str, Any]:
    decoded = decode_html_bytes(body_bytes, content_type)
    norm_text = html_to_normalized_text(decoded)
    norm_lower = norm_text.casefold()

    issues: list[dict[str, str]] = []

    for marker in SOFT_404_MARKERS:
        if marker in norm_lower:
            issues.append(
                {
                    "type": "soft_404",
                    "detail": f"Soft-404 marker detected in page text: {marker!r}",
                }
            )
            break

    missing = []
    for sub in watch.get("expected_substrings", []):
        norm_sub = normalize_nfkc_text(sub)
        if norm_sub.casefold() not in norm_lower:
            missing.append(norm_sub)
    if missing:
        issues.append(
            {
                "type": "missing_pattern",
                "detail": f"Expected pattern(s) missing from page text: {', '.join(missing)}",
            }
        )

    review_by = _parse_iso_date(watch["review_by"], f"{watch['id']}.review_by")
    if today > review_by:
        issues.append(
            {
                "type": "review_by_overdue",
                "detail": f"Manual review_by date {review_by.isoformat()} has passed (today={today.isoformat()})",
            }
        )

    return {
        "id": watch["id"],
        "kind": watch["kind"],
        "title": watch["title"],
        "authority": watch["authority"],
        "url": watch["url"],
        "tools": watch["tools"],
        "param_refs": watch["param_refs"],
        "review_by": watch["review_by"],
        "status": "drift" if issues else "ok",
        "issues": issues,
    }


def _extract_enforcement_date(rev: dict[str, Any]) -> dt.date | None:
    for key in ("amendment_enforcement_date", "amendment_scheduled_enforcement_date"):
        val = rev.get(key)
        if isinstance(val, str) and len(val) == 10:
            try:
                return dt.date.fromisoformat(val)
            except ValueError:
                pass
    rev_id = rev.get("law_revision_id", "")
    parts = rev_id.split("_") if isinstance(rev_id, str) else []
    if len(parts) >= 2 and len(parts[1]) == 8 and parts[1].isdigit():
        try:
            return dt.date(int(parts[1][:4]), int(parts[1][4:6]), int(parts[1][6:8]))
        except ValueError:
            return None
    return None


def evaluate_egov_watch(
    watch: dict[str, Any],
    payload: dict[str, Any],
    today: dt.date,
) -> dict[str, Any]:
    issues: list[dict[str, str]] = []
    revisions = payload.get("revisions") if isinstance(payload, dict) else None
    if not isinstance(revisions, list) or not revisions:
        issues.append(
            {
                "type": "invalid_egov_response",
                "detail": "e-Gov Law API response did not contain a non-empty 'revisions' list",
            }
        )
    else:
        current_revs = [
            r for r in revisions if isinstance(r, dict) and r.get("current_revision_status") == "CurrentEnforced"
        ]
        if not current_revs:
            issues.append(
                {
                    "type": "missing_current_revision",
                    "detail": "No revision with current_revision_status == 'CurrentEnforced' in e-Gov response",
                }
            )
        else:
            cur = current_revs[0]
            cur_id = cur.get("law_revision_id")
            expected_id = watch["expected_current_revision_id"]
            if cur_id != expected_id:
                enf_date = cur.get("amendment_enforcement_date") or "unknown"
                law_title = cur.get("amendment_law_title") or ""
                issues.append(
                    {
                        "type": "current_revision_changed",
                        "detail": (
                            f"CurrentEnforced revision changed from {expected_id} to {cur_id} "
                            f"(enforced {enf_date}; {law_title})"
                        ).strip(),
                    }
                )
            repeal = cur.get("repeal_status")
            if repeal not in (None, "", "None"):
                issues.append(
                    {
                        "type": "law_repealed",
                        "detail": f"CurrentEnforced revision carries repeal_status={repeal!r}",
                    }
                )

        known_upcoming = set(watch.get("known_upcoming_revision_ids", []))
        for rev in revisions:
            if not isinstance(rev, dict):
                continue
            if rev.get("current_revision_status") != "UnEnforced":
                continue
            rev_id = rev.get("law_revision_id", "")
            enf = _extract_enforcement_date(rev)
            amendment_title = rev.get("amendment_law_title") or ""
            if rev_id not in known_upcoming:
                issues.append(
                    {
                        "type": "new_upcoming_amendment",
                        "detail": (
                            f"Newly promulgated UnEnforced revision detected: {rev_id} "
                            f"(enforcement {enf.isoformat() if enf else 'TBD'}; {amendment_title})"
                        ),
                    }
                )
            if enf is not None and enf <= today:
                issues.append(
                    {
                        "type": "upcoming_revision_due",
                        "detail": (
                            f"Upcoming revision {rev_id} reached enforcement date {enf.isoformat()} "
                            f"(today={today.isoformat()}); review statutory parameters"
                        ),
                    }
                )

    review_by = _parse_iso_date(watch["review_by"], f"{watch['id']}.review_by")
    if today > review_by:
        issues.append(
            {
                "type": "review_by_overdue",
                "detail": f"Manual review_by date {review_by.isoformat()} has passed (today={today.isoformat()})",
            }
        )

    return {
        "id": watch["id"],
        "kind": watch["kind"],
        "title": watch["title"],
        "authority": watch["authority"],
        "url": watch["url"],
        "tools": watch["tools"],
        "param_refs": watch["param_refs"],
        "review_by": watch["review_by"],
        "status": "drift" if issues else "ok",
        "issues": issues,
    }


class AuthoritativeRedirectHandler(SafeRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):  # type: ignore[override]
        new_req = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new_req is not None and not is_authoritative_https_url(new_req.full_url):
            raise ValueError(
                f"Blocked redirect to non-authoritative domain: {new_req.full_url!r}"
            )
        return new_req


def fetch_url_bytes(
    url: str,
    accept: str,
    timeout: float = DEFAULT_TIMEOUT_SECS,
) -> tuple[bytes, str | None]:
    if not is_authoritative_https_url(url):
        raise ValueError(f"Non-authoritative or invalid URL: {url!r}")
    validate_public_https_url(url)
    opener = urllib.request.build_opener(AuthoritativeRedirectHandler())
    req = urllib.request.Request(
        url,
        method="GET",
        headers={
            "User-Agent": "JapanHandbookDriftMonitor/1.0 (+https://japanhandbook.jp)",
            "Accept": accept,
        },
    )
    with opener.open(req, timeout=timeout) as resp:
        final_url = resp.geturl()
        if not is_authoritative_https_url(final_url):
            raise ValueError(f"Final URL is not authoritative: {final_url!r}")
        validate_public_https_url(final_url)
        content_type = resp.headers.get("Content-Type")
        body = resp.read(MAX_RESPONSE_BYTES + 1)
        if len(body) > MAX_RESPONSE_BYTES:
            raise ValueError(f"Response exceeded {MAX_RESPONSE_BYTES} byte limit for {url}")
        return body, content_type


def run_live_watch(
    watch: dict[str, Any],
    today: dt.date,
    strict_network: bool = False,
) -> dict[str, Any]:
    accept = (
        "application/json"
        if watch["kind"] == "egov_law_revision"
        else "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"
    )
    try:
        body, content_type = fetch_url_bytes(watch["url"], accept=accept)
    except urllib.error.HTTPError as exc:
        is_dead = exc.code in (404, 410)
        status = "drift" if (is_dead or strict_network) else "network_warning"
        return {
            "id": watch["id"],
            "kind": watch["kind"],
            "title": watch["title"],
            "authority": watch["authority"],
            "url": watch["url"],
            "tools": watch["tools"],
            "param_refs": watch["param_refs"],
            "review_by": watch["review_by"],
            "status": status,
            "issues": [
                {
                    "type": "http_dead" if is_dead else "network_error",
                    "detail": f"HTTP {exc.code} fetching {watch['url']}",
                }
            ],
        }
    except ValueError as exc:
        return {
            "id": watch["id"],
            "kind": watch["kind"],
            "title": watch["title"],
            "authority": watch["authority"],
            "url": watch["url"],
            "tools": watch["tools"],
            "param_refs": watch["param_refs"],
            "review_by": watch["review_by"],
            "status": "drift",
            "issues": [
                {
                    "type": "security_or_redirect_error",
                    "detail": str(exc),
                }
            ],
        }
    except Exception as exc:  # noqa: BLE001
        status = "drift" if strict_network else "network_warning"
        return {
            "id": watch["id"],
            "kind": watch["kind"],
            "title": watch["title"],
            "authority": watch["authority"],
            "url": watch["url"],
            "tools": watch["tools"],
            "param_refs": watch["param_refs"],
            "review_by": watch["review_by"],
            "status": status,
            "issues": [
                {
                    "type": "network_error",
                    "detail": f"Network fetch failed: {exc}",
                }
            ],
        }

    if watch["kind"] == "egov_law_revision":
        try:
            payload = json.loads(body.decode("utf-8"))
        except Exception as exc:  # noqa: BLE001
            return {
                "id": watch["id"],
                "kind": watch["kind"],
                "title": watch["title"],
                "authority": watch["authority"],
                "url": watch["url"],
                "tools": watch["tools"],
                "param_refs": watch["param_refs"],
                "review_by": watch["review_by"],
                "status": "drift",
                "issues": [
                    {
                        "type": "invalid_egov_json",
                        "detail": f"Failed to decode e-Gov JSON: {exc}",
                    }
                ],
            }
        return evaluate_egov_watch(watch, payload, today)

    return evaluate_html_watch(watch, body, content_type, today)


def render_markdown_report(report: dict[str, Any]) -> str:
    lines = [
        f"## Upstream Regulatory Drift Report ({report['checked_date']})",
        "",
        f"- **Mode**: `{report['mode']}`",
        f"- **Overall status**: `{report['status']}`",
        f"- **Watches checked**: `{report['watches_checked']}` "
        f"(ok: `{report['ok_count']}`, drift: `{report['drift_count']}`, "
        f"network warnings: `{report['network_warning_count']}`)",
        "",
    ]

    if report.get("offline_errors"):
        lines.append("### Offline Config / Schema / Parameter Reference Errors")
        lines.append("")
        for err in report["offline_errors"]:
            lines.append(f"- {err}")
        lines.append("")

    drift_items = [r for r in report.get("results", []) if r["status"] == "drift"]
    if drift_items:
        lines.append("### Detected Upstream Drift / Dead Links / Overdue Reviews")
        lines.append("")
        for item in drift_items:
            tools_str = ", ".join(f"`{t}`" for t in item["tools"])
            refs_str = ", ".join(f"`{p}`" for p in item["param_refs"])
            lines.append(f"#### `{item['id']}` — {item['title']}")
            lines.append(f"- **Authority**: {item['authority']}")
            lines.append(f"- **Source**: {item['url']}")
            lines.append(f"- **Tools**: {tools_str}")
            lines.append(f"- **Parameters (`param_refs`)**: {refs_str}")
            for issue in item["issues"]:
                lines.append(f"- **[{issue['type']}]** {issue['detail']}")
            lines.append("")

    warn_items = [r for r in report.get("results", []) if r["status"] == "network_warning"]
    if warn_items:
        lines.append("### Transient Network Warnings")
        lines.append("")
        for item in warn_items:
            detail = "; ".join(i["detail"] for i in item["issues"])
            lines.append(f"- `{item['id']}` ({item['url']}): {detail}")
        lines.append("")

    results = report.get("results", [])
    if results:
        lines.append("### Watch Summary")
        lines.append("")
        lines.append("| Watch ID | Kind | Status | Tools | Review By |")
        lines.append("| --- | --- | --- | --- | --- |")
        for item in results:
            tools_str = ", ".join(item["tools"])
            lines.append(
                f"| `{item['id']}` | `{item['kind']}` | `{item['status']}` | "
                f"{tools_str} | `{item['review_by']}` |"
            )
        lines.append("")

    return "\n".join(lines)


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Monitor official Japanese statutory & agency sources for upstream drift."
    )
    parser.add_argument(
        "--config",
        type=Path,
        default=DEFAULT_CONFIG,
        help="Path to upstream_watches.json",
    )
    parser.add_argument(
        "--offline",
        action="store_true",
        help="Validate watch schema, 12-tool coverage, and param_refs locally without HTTP calls.",
    )
    parser.add_argument(
        "--today",
        type=str,
        default=None,
        help="Override evaluation date (YYYY-MM-DD, defaults to current JST date).",
    )
    parser.add_argument(
        "--watch",
        action="append",
        default=[],
        help="Filter to specific watch ID(s) (repeatable or comma-separated).",
    )
    parser.add_argument(
        "--json-out",
        type=Path,
        default=None,
        help="Optional path to write JSON report.",
    )
    parser.add_argument(
        "--markdown-out",
        type=Path,
        default=None,
        help="Optional path to write Markdown summary report.",
    )
    parser.add_argument(
        "--strict-network",
        action="store_true",
        help="Treat transient HTTP/network failures as drift failures.",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_arg_parser()
    args = parser.parse_args(argv)

    try:
        today = _parse_iso_date(args.today, "--today") if args.today else jst_today()
    except ValueError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2

    config_path = args.config.resolve()
    data_sources_dir = config_path.parent
    config, offline_errors = validate_config_offline(config_path, data_sources_dir)

    watch_filter: list[str] = []
    for raw in args.watch:
        for item in raw.split(","):
            stripped = item.strip()
            if stripped:
                watch_filter.append(stripped)

    watches = config.get("watches", []) if isinstance(config, dict) else []
    if watch_filter:
        filter_set = set(watch_filter)
        watches = [w for w in watches if w.get("id") in filter_set]
        if not watches and not offline_errors:
            offline_errors.append(f"--watch filter matched 0 watches: {', '.join(watch_filter)}")

    results: list[dict[str, Any]] = []
    if not offline_errors and not args.offline:
        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
            futures = [
                pool.submit(run_live_watch, w, today, args.strict_network) for w in watches
            ]
            # Preserve configured watch order in output
            results = [f.result() for f in futures]

    ok_count = sum(1 for r in results if r["status"] == "ok")
    drift_count = sum(1 for r in results if r["status"] == "drift")
    warn_count = sum(1 for r in results if r["status"] == "network_warning")

    if not args.offline and not offline_errors and results and warn_count == len(results):
        # Every single live probe failing usually means environment offline / blocked DNS.
        for r in results:
            r["status"] = "drift"
        drift_count = len(results)
        warn_count = 0

    overall_fail = bool(offline_errors) or drift_count > 0
    if args.offline:
        status = "fail" if overall_fail else "pass"
        checked = len(watches)
        ok_count = 0 if offline_errors else len(watches)
    else:
        status = "fail" if overall_fail else ("warn" if warn_count > 0 else "pass")
        checked = len(results)

    report = {
        "schema_version": 1,
        "mode": "offline" if args.offline else "live",
        "status": status,
        "checked_date": today.isoformat(),
        "watches_checked": checked,
        "ok_count": ok_count,
        "drift_count": drift_count,
        "network_warning_count": warn_count,
        "offline_errors": offline_errors,
        "results": results,
    }

    markdown = render_markdown_report(report)
    if args.json_out is not None:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(
            json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    if args.markdown_out is not None:
        args.markdown_out.parent.mkdir(parents=True, exist_ok=True)
        args.markdown_out.write_text(markdown, encoding="utf-8")

    print(
        f"Upstream drift check ({report['mode']}, date={report['checked_date']}): "
        f"{report['status'].upper()} — {checked} watch(es), "
        f"{ok_count} ok, {drift_count} drift, {warn_count} warning(s), "
        f"{len(offline_errors)} config error(s)."
    )
    for err in offline_errors:
        print(f"  [CONFIG] {err}", file=sys.stderr)
    for r in results:
        if r["status"] == "drift":
            for issue in r["issues"]:
                print(
                    f"  [DRIFT] {r['id']} ({', '.join(r['tools'])}) [{issue['type']}]: {issue['detail']}",
                    file=sys.stderr,
                )
        elif r["status"] == "network_warning":
            for issue in r["issues"]:
                print(f"  [WARN] {r['id']}: {issue['detail']}")

    return 1 if overall_fail else 0


if __name__ == "__main__":
    raise SystemExit(main())
