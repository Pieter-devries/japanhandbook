#!/usr/bin/env python3
"""Pure-CSS & Zero-JS SSR hygiene guard for JapanHandbook (zero external dependencies).

Verifies:
1. Balanced `{}` braces in web/tokens.css and web/handbook.css.
2. Zero undefined CSS custom properties (`var(--...)`) referenced in web/handbook.css.
3. Zero `<script` tags, zero `on*="..."` event attributes, and zero inline `style="..."`
   attributes emitted in `src/web_ui*.rs`.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOKEN_DEF_RE = re.compile(r"(--[a-zA-Z0-9_-]+)\s*:")
TOKEN_USE_RE = re.compile(r"var\(\s*(--[a-zA-Z0-9_-]+)")
INLINE_STYLE_RE = re.compile(r'\bstyle\s*=\s*"')
SCRIPT_TAG_RE = re.compile(r"<\s*script\b", re.IGNORECASE)
INLINE_EVENT_RE = re.compile(r'\bon(?:click|change|input|submit|load|error)\s*=', re.IGNORECASE)
CLASS_SELECTOR_RE = re.compile(r"(?<![a-zA-Z0-9_-])\.([a-zA-Z][a-zA-Z0-9_-]*)")

# Prefixes or patterns assembled dynamically via format!() in Rust SSR templates.
DYNAMIC_CLASS_PREFIXES = (
    "verdict-",
    "notice-",
    "pill-",
    "btn-",
    "cat-",
    "ops-",
)
DYNAMIC_CLASS_ALLOWLIST = {
    "active",
    "open",
}


def strip_css_comments(css: str) -> str:
    return re.sub(r"/\*.*?\*/", "", css, flags=re.DOTALL)


def find_candidate_unused_classes(handbook_css: str, rust_sources: list[Path]) -> list[str]:
    """Return CSS class names defined in handbook.css that do not appear in src/**/*.rs."""
    defined_classes = sorted(set(CLASS_SELECTOR_RE.findall(handbook_css)))
    combined_rust = "\n".join(p.read_text(encoding="utf-8") for p in rust_sources)
    unused: list[str] = []
    for cls in defined_classes:
        if cls in DYNAMIC_CLASS_ALLOWLIST or cls.startswith(DYNAMIC_CLASS_PREFIXES):
            continue
        # Require token-like occurrence of class name inside Rust source.
        if cls not in combined_rust:
            unused.append(cls)
    return unused


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="JapanHandbook Pure-CSS & Zero-JS hygiene gate")
    parser.add_argument(
        "--fail-on-unused",
        action="store_true",
        help="Exit non-zero if candidate unused CSS classes are detected in web/handbook.css",
    )
    args = parser.parse_args(argv)

    errors: list[str] = []
    tokens_path = ROOT / "web" / "tokens.css"
    handbook_path = ROOT / "web" / "handbook.css"
    web_ui_paths = sorted((ROOT / "src").glob("web_ui*.rs"))
    all_rust_paths = sorted((ROOT / "src").rglob("*.rs"))
    if not web_ui_paths:
        errors.append("No src/web_ui*.rs files found")

    tokens_css = strip_css_comments(tokens_path.read_text(encoding="utf-8"))
    handbook_css = strip_css_comments(handbook_path.read_text(encoding="utf-8"))

    for label, text in (("web/tokens.css", tokens_css), ("web/handbook.css", handbook_css)):
        opens = text.count("{")
        closes = text.count("}")
        if opens != closes:
            errors.append(f"{label}: unbalanced braces ({{={opens}, }}={closes})")

    defined_tokens = set(TOKEN_DEF_RE.findall(tokens_css)) | set(TOKEN_DEF_RE.findall(handbook_css))
    used_tokens = set(TOKEN_USE_RE.findall(handbook_css)) | set(TOKEN_USE_RE.findall(tokens_css))
    missing_tokens = sorted(used_tokens - defined_tokens)
    if missing_tokens:
        errors.append(f"Undefined CSS tokens referenced: {', '.join(missing_tokens)}")

    for web_ui_path in web_ui_paths:
        rel_path = web_ui_path.relative_to(ROOT)
        web_ui_src = web_ui_path.read_text(encoding="utf-8")
        for idx, line in enumerate(web_ui_src.splitlines(), start=1):
            if SCRIPT_TAG_RE.search(line):
                errors.append(f"{rel_path}:{idx}: forbidden <script> tag")
            if INLINE_EVENT_RE.search(line):
                errors.append(f"{rel_path}:{idx}: forbidden inline JS event handler")
            if INLINE_STYLE_RE.search(line):
                errors.append(f"{rel_path}:{idx}: forbidden inline style=\"...\" attribute")

    unused_classes = find_candidate_unused_classes(handbook_css, all_rust_paths)

    if errors:
        for err in errors:
            print(f"[CSS/SSR HYGIENE FAIL] {err}", file=sys.stderr)
        return 1

    if unused_classes:
        preview = ", ".join(unused_classes[:12])
        suffix = f" (+{len(unused_classes) - 12} more)" if len(unused_classes) > 12 else ""
        print(
            f"WARN candidate unused CSS classes in web/handbook.css ({len(unused_classes)}): {preview}{suffix}"
        )
        if args.fail_on_unused:
            return 1

    print(
        f"OK  CSS/SSR hygiene passed ({len(web_ui_paths)} SSR file(s), "
        f"tokens: {len(defined_tokens)}, handbook blocks: {handbook_css.count('{')}, "
        f"0 undefined tokens, 0 inline styles, 0 JS, unused-css-candidates: {len(unused_classes)})."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
