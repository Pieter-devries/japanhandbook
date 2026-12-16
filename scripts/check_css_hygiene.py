#!/usr/bin/env python3
"""Pure-CSS & Zero-JS SSR hygiene guard for JapanHandbook (zero external dependencies).

Verifies:
1. Balanced `{}` braces in web/tokens.css and web/handbook.css.
2. Zero undefined CSS custom properties (`var(--...)`) referenced in web/handbook.css.
3. Zero `<script` tags, zero `on*="..."` event attributes, and zero inline `style="..."`
   attributes emitted in `src/web_ui*.rs`.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOKEN_DEF_RE = re.compile(r"(--[a-zA-Z0-9_-]+)\s*:")
TOKEN_USE_RE = re.compile(r"var\(\s*(--[a-zA-Z0-9_-]+)")
INLINE_STYLE_RE = re.compile(r'\bstyle\s*=\s*"')
SCRIPT_TAG_RE = re.compile(r"<\s*script\b", re.IGNORECASE)
INLINE_EVENT_RE = re.compile(r'\bon(?:click|change|input|submit|load|error)\s*=', re.IGNORECASE)


def strip_css_comments(css: str) -> str:
    return re.sub(r"/\*.*?\*/", "", css, flags=re.DOTALL)


def main() -> int:
    errors: list[str] = []
    tokens_path = ROOT / "web" / "tokens.css"
    handbook_path = ROOT / "web" / "handbook.css"
    web_ui_paths = sorted((ROOT / "src").glob("web_ui*.rs"))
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

    if errors:
        for err in errors:
            print(f"[CSS/SSR HYGIENE FAIL] {err}", file=sys.stderr)
        return 1

    print(
        f"OK  CSS/SSR hygiene passed ({len(web_ui_paths)} SSR file(s), "
        f"tokens: {len(defined_tokens)}, handbook blocks: {handbook_css.count('{')}, "
        "0 undefined tokens, 0 inline styles, 0 JS)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
