#!/usr/bin/env python3
"""Playwright & AI-Agent Persona Dogfood Suite for JapanHandbook.

100% Pure Python (zero JS/TS/Node in repository) driving real headless Chromium
across Desktop (1440x900) and Mobile (390x844) viewports, top-searched 2025/2026
foreign-resident CUJs, modern AI-agent retrieval flows (/llms.txt,
/api/v1/agent/fact, Accept: text/markdown, ETag/304), and end-to-end gap filing
(Playwright /requests form submission + deduplicated zero-PII GitHub Issues).

Usage:
  ./scripts/dev.sh dogfood                              # local release server, all 8 personas
  ./scripts/dev.sh dogfood --url https://...            # target live deployment
  ./scripts/dev.sh dogfood --persona claude             # run matching persona(s) only
  ./scripts/dev.sh dogfood --file-github-issues --max-issues 2  # file real deduped GH issues
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_REPORT_DIR = Path("/tmp/japanhandbook-dogfood")
DEFAULT_GH_REPO = "Pieter-devries/japanhandbook"

MY_NUMBER_RE = re.compile(r"(?<!\d)(?:[\d０-９]{3,4}[-\s.・]?){2,3}[\d０-９]{3,4}(?!\d)")
MY_NUMBER_KW_RE = re.compile(r"(?i)my\s*number|マイナンバー|個人番号")
EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
MENTION_RE = re.compile(r"(?<!\w)@([A-Za-z0-9_-]{1,39})")


@dataclass
class CheckResult:
    persona: str
    step: str
    passed: bool
    detail: str
    url: str = ""
    screenshot: str = ""


@dataclass
class GapProbeResult:
    topic_slug: str
    issue_title: str
    region: str
    question: str
    query: str
    status: int
    tokens_est: int
    top_title: str
    top_url: str
    has_primary_citation: bool
    matched_keywords: int
    expected_keywords: int
    verdict: str  # "covered" | "partial" | "gap"
    filed_request: bool = False
    filed_issue_url: str = ""


@dataclass
class DogfoodState:
    base_url: str
    report_dir: Path
    is_local: bool
    rotate_offset: int = 0
    checks: list[CheckResult] = field(default_factory=list)
    gap_probes: list[GapProbeResult] = field(default_factory=list)
    metrics: dict[str, Any] = field(default_factory=dict)

    def record(
        self,
        persona: str,
        step: str,
        passed: bool,
        detail: str,
        url: str = "",
        screenshot: str = "",
    ) -> None:
        self.checks.append(
            CheckResult(
                persona=persona,
                step=step,
                passed=passed,
                detail=detail,
                url=url,
                screenshot=screenshot,
            )
        )
        badge = "PASS" if passed else "FAIL"
        print(f"  [{badge}] {persona} :: {step} — {detail}")


def find_cached_chromium() -> str | None:
    """Reuse an already-installed Playwright Chromium binary if present."""
    cache_root = Path.home() / ".cache" / "ms-playwright"
    if not cache_root.exists():
        return None
    patterns = [
        str(
            cache_root
            / "chromium_headless_shell-*"
            / "chrome-headless-shell-linux64"
            / "chrome-headless-shell"
        ),
        str(cache_root / "chromium-*" / "chrome-linux64" / "chrome"),
        str(cache_root / "chromium-*" / "chrome-linux" / "chrome"),
    ]
    for pat in patterns:
        matches = sorted(glob.glob(pat), reverse=True)
        for m in matches:
            if os.access(m, os.X_OK):
                return m
    return None


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def is_loopback_url(url: str) -> bool:
    parsed = urllib.parse.urlparse(url)
    return parsed.hostname in ("127.0.0.1", "localhost", "::1")


def http_fetch(
    url: str,
    headers: dict[str, str] | None = None,
    timeout: float = 12.0,
) -> tuple[int, dict[str, str], bytes]:
    req = urllib.request.Request(url, headers=headers or {}, method="GET")
    opener = (
        urllib.request.build_opener(urllib.request.ProxyHandler({}))
        if is_loopback_url(url)
        else urllib.request.build_opener()
    )
    try:
        with opener.open(req, timeout=timeout) as resp:
            hdrs = {k.lower(): v for k, v in resp.headers.items()}
            return resp.status, hdrs, resp.read()
    except urllib.error.HTTPError as e:
        hdrs = {k.lower(): v for k, v in e.headers.items()} if e.headers else {}
        return e.code, hdrs, e.read()


def scrub_pii(text: str) -> str:
    """Enforce zero-PII / zero-My-Number / defanged-@mention hygiene before filing."""
    cleaned = MY_NUMBER_RE.sub("[REDACTED-ID]", text)
    cleaned = MY_NUMBER_KW_RE.sub("[REDACTED-POLICY]", cleaned)
    cleaned = EMAIL_RE.sub("[REDACTED-EMAIL]", cleaned)
    cleaned = MENTION_RE.sub("@\u200b\\1", cleaned)
    return cleaned.strip()


class LocalServer:
    """Starts the compiled Pure-Rust release server on an ephemeral localhost port."""

    def __init__(self, skip_build: bool = False) -> None:
        self.skip_build = skip_build
        self.port = pick_free_port()
        self.base_url = f"http://127.0.0.1:{self.port}"
        self.tmpdir = tempfile.TemporaryDirectory(prefix="japanhandbook_dogfood_")
        self.proc: subprocess.Popen[bytes] | None = None
        self._stderr_file: Any = None

    def __enter__(self) -> "LocalServer":
        target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or (ROOT / "target"))
        bin_path = target_dir / "release" / "japanhandbook-server"
        if not self.skip_build or not bin_path.exists():
            subprocess.run(
                [
                    "cargo",
                    "build",
                    "--release",
                    "--locked",
                    "--offline",
                    "--bin",
                    "japanhandbook-server",
                ],
                cwd=ROOT,
                stdout=subprocess.DEVNULL,
                check=True,
            )
        env = os.environ.copy()
        env["HOST"] = "127.0.0.1"
        env["PORT"] = str(self.port)
        env["DATA_DIR"] = self.tmpdir.name
        env["CONTENT_DIR"] = str(ROOT)
        env["RATE_LIMIT_MAX_REQUESTS"] = "2000"
        env["LOG_LEVEL"] = "warn"
        stderr_path = Path(self.tmpdir.name) / "server.stderr.log"
        self._stderr_file = open(stderr_path, "wb")
        try:
            self.proc = subprocess.Popen(
                [str(bin_path)],
                cwd=ROOT,
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=self._stderr_file,
            )
            deadline = time.time() + 15.0
            while time.time() < deadline:
                try:
                    status, _, _ = http_fetch(f"{self.base_url}/health", timeout=1.5)
                    if status == 200:
                        return self
                except Exception:
                    pass
                if self.proc.poll() is not None:
                    self._stderr_file.flush()
                    err = stderr_path.read_text(encoding="utf-8", errors="replace")[-800:]
                    raise RuntimeError(f"Local japanhandbook-server exited early: {err}")
                time.sleep(0.15)
            raise RuntimeError("Timed out waiting for local japanhandbook-server /health")
        except Exception:
            self.__exit__(None, None, None)
            raise

    def __exit__(self, *_: Any) -> None:
        if self.proc is not None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
            self.proc = None
        if self._stderr_file is not None:
            try:
                self._stderr_file.close()
            except Exception:
                pass
            self._stderr_file = None
        self.tmpdir.cleanup()


def assert_page_hygiene(
    state: DogfoodState,
    page: Any,
    persona: str,
    step: str,
    response: Any,
    expected_lang: str | None = None,
    forbidden_substrings: list[str] | None = None,
    required_substrings: list[str] | None = None,
    console_errors: list[str] | None = None,
) -> bool:
    url = page.url
    problems: list[str] = []

    if response is not None:
        status = response.status
        if status >= 400:
            problems.append(f"HTTP {status}")
        csp = response.headers.get("content-security-policy", "")
        if "script-src 'none'" not in csp:
            problems.append(f"missing strict CSP (got {csp!r})")

    html = page.content()
    body_text = page.locator("body").inner_text()

    if "<script" in html.lower():
        problems.append("DOM contains <script> tag")
    if 'style="' in html:
        problems.append('DOM contains inline style="..."')

    if console_errors:
        problems.append(f"console/page errors: {console_errors[:2]}")
        console_errors.clear()

    if expected_lang:
        html_lang = page.locator("html").get_attribute("lang") or ""
        if html_lang != expected_lang:
            problems.append(f"expected <html lang='{expected_lang}'>, got '{html_lang}'")

    overflow_px = page.evaluate(
        "() => Math.ceil(document.documentElement.scrollWidth - window.innerWidth)"
    )
    if overflow_px > 2:
        problems.append(f"horizontal overflow +{overflow_px}px")

    if required_substrings:
        for req in required_substrings:
            if req not in html and req not in body_text:
                problems.append(f"missing expected text {req!r}")

    if forbidden_substrings:
        for bad in forbidden_substrings:
            if bad in body_text:
                problems.append(f"leaked forbidden text {bad!r}")

    shot_path = ""
    if problems:
        safe = re.sub(r"[^a-z0-9]+", "_", f"{persona}_{step}".lower()).strip("_")
        shot_file = state.report_dir / f"fail_{safe}.png"
        try:
            page.screenshot(path=str(shot_file), full_page=True)
            shot_path = str(shot_file)
        except Exception:
            pass
        state.record(
            persona, step, False, "; ".join(problems), url=url, screenshot=shot_path
        )
        return False

    rel = url.replace(state.base_url, "") or "/"
    state.record(persona, step, True, f"200 OK, 0 overflow, CSP strict ({rel})", url=url)
    return True


def run_rotated_story_specs(
    state: DogfoodState,
    page: Any,
    persona: str,
    expected_lang: str,
    errs: list[str],
    specs: list[tuple[str, str, list[str], list[str]]],
) -> None:
    """Run a persona's story list sequentially, rotated by state.rotate_offset."""
    if not specs:
        return
    off = state.rotate_offset % len(specs)
    ordered = specs[off:] + specs[:off]
    for label, rel_url, required, forbidden in ordered:
        resp = page.goto(f"{state.base_url}{rel_url}", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            persona,
            label,
            resp,
            expected_lang=expected_lang,
            required_substrings=required or None,
            forbidden_substrings=forbidden or None,
            console_errors=errs,
        )


def open_context(
    browser: Any, viewport: dict[str, int], locale: str = "en-US"
) -> tuple[Any, Any, list[str]]:
    ctx = browser.new_context(viewport=viewport, locale=locale)
    page = ctx.new_page()
    errors: list[str] = []
    page.on("pageerror", lambda err: errors.append(f"pageerror: {err}"))
    page.on(
        "console",
        lambda msg: errors.append(f"console.{msg.type}: {msg.text}")
        if msg.type == "error"
        else None,
    )
    return ctx, page, errors


def run_persona_alex(browser: Any, state: DogfoodState) -> None:
    """Persona 1: Alex — Week-1 New Arrival in Setagaya (EN, Mobile 390x844)."""
    name = "1-Alex (EN Arrival Mobile)"
    ctx, page, errs = open_context(browser, {"width": 390, "height": 844}, "en-US")
    try:
        resp = page.goto(f"{state.base_url}/", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "Homepage load", resp, expected_lang="en", console_errors=errs
        )

        # Top search: pink delivery slip / Japanese mail decoder
        page.locator('.search-input-wrap input[name="q"]').fill("fuzaihyo")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.search-input-wrap button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Search 'fuzaihyo' instant mail card",
            nav.value,
            expected_lang="en",
            required_substrings=["instant-answer", "Redelivery"],
            console_errors=errs,
        )

        # Save city Setagaya -> /guides compact mobile ledger
        resp = page.goto(
            f"{state.base_url}/set-city?city=setagaya-ku&next=/guides",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Set city Setagaya -> /guides mobile ledger",
            resp,
            expected_lang="en",
            required_substrings=["guides-jump-strip", "guide-ledger-row", "guides-featured"],
            console_errors=errs,
        )
        card_count = page.locator(".guide-card").count()
        ledger_count = page.locator(".guide-ledger-row").count()
        mobile_h = page.evaluate("() => document.documentElement.scrollHeight")
        state.metrics["guides_mobile_scroll_height_px"] = mobile_h
        state.record(
            name,
            "/guides mobile compaction",
            card_count == 0 and ledger_count >= 90 and mobile_h < 12000,
            f"ledger_rows={ledger_count}, guide_cards={card_count}, scrollHeight={mobile_h}px",
            url=page.url,
        )

        # Inline filter on /guides for 'ward office' & open personalized guide
        page.locator(".guides-search-input").fill("ward office")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.guides-search-form button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Inline /guides?q=ward office",
            nav.value,
            expected_lang="en",
            required_substrings=[
                "guides-filter-status",
                "ward-office-juminhyo-inkan-moving-kanto",
            ],
            console_errors=errs,
        )
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('a[href="/guides/ward-office-juminhyo-inkan-moving-kanto"]').first.click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Ward office guide personalized for Setagaya",
            nav.value,
            expected_lang="en",
            required_substrings=["Setagaya"],
            console_errors=errs,
        )

        # Counter packet + move-in upfront fees (top renting pain point)
        resp = page.goto(
            f"{state.base_url}/packets/moving-in-ward-office",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "City Hall 14-day move-in counter packet",
            resp,
            expected_lang="en",
            required_substrings=["転入届"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/tools/movein-cost", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "Move-in cost tool load", resp, expected_lang="en", console_errors=errs
        )
        page.locator('input[name="monthly_rent_yen"]').fill("150000")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('form[action="/tools/movein-cost"] button[type="submit"]').first.click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Move-in cost submit (¥150,000 + UR savings)",
            nav.value,
            expected_lang="en",
            required_substrings=["UR"],
            console_errors=errs,
        )

        # Rotating stories (completing 10 sequential stories for Alex)
        run_rotated_story_specs(
            state,
            page,
            name,
            "en",
            errs,
            [
                ("Story: Just-moved 14-day journey", "/journeys/just-moved", ["journey-step-card"], []),
                ("Story: Personal move-in checklist", "/checklist", ["checklist"], []),
                ("Story: Setagaya ward hub hours & English desk", "/areas/setagaya-ku", ["Setagaya"], []),
                ("Story: Phrasebook search 'juminhyo'", "/phrases?q=juminhyo", ["住民票"], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_mei(browser: Any, state: DogfoodState) -> None:
    """Persona 2: Mei — Expecting Mom in Yokohama (zh-Hans, Mobile 390x844)."""
    name = "2-Mei (zh-Hans Family Mobile)"
    ctx, page, errs = open_context(browser, {"width": 390, "height": 844}, "zh-CN")
    try:
        resp = page.goto(
            f"{state.base_url}/set-lang?lang=zh-Hans&next=/", wait_until="domcontentloaded"
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Homepage in zh-Hans (zero EN leak)",
            resp,
            expected_lang="zh-Hans",
            required_substrings=["按生活场景开始", "查看全部"],
            forbidden_substrings=["Just moved to Kanto", "Having a baby", "Step-by-step guide lists"],
            console_errors=errs,
        )

        page.locator('.search-input-wrap input[name="q"]').fill("保育园")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.search-input-wrap button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Search '保育园' (Simplified Chinese intent)",
            nav.value,
            expected_lang="zh-Hans",
            required_substrings=["daycare-hoikuen-kanto"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/journeys/having-a-baby", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "Journey /journeys/having-a-baby (zh-Hans)",
            resp,
            expected_lang="zh-Hans",
            required_substrings=["分步指南", "返回首页"],
            forbidden_substrings=["Step-by-step guide", "Back to home"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/guides", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "/guides compact ledger (zh-Hans)",
            resp,
            expected_lang="zh-Hans",
            required_substrings=["常用指南", "紧凑列表", "摘要视图"],
            forbidden_substrings=["Most used", "View density"],
            console_errors=errs,
        )
        page.locator(".guides-search-input").fill("押金")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.guides-search-form button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Inline /guides?q=押金 (zh-Hans)",
            nav.value,
            expected_lang="zh-Hans",
            required_substrings=["rental-contracts-tenant-rights-disputes-kanto", "相关的指南"],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/guides/daycare-hoikuen-kanto", wait_until="domcontentloaded"
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Daycare guide full-body zh-Hans parity",
            resp,
            expected_lang="zh-Hans",
            forbidden_substrings=["简体中文模式已开启"],
            console_errors=errs,
        )

        # Rotating stories (completing 10 sequential stories for Mei in zh-Hans)
        run_rotated_story_specs(
            state,
            page,
            name,
            "zh-Hans",
            errs,
            [
                ("Story: Newborn counter packet (zh-Hans)", "/packets/registering-newborn-baby", ["出生届"], []),
                ("Story: Yokohama area hub (zh-Hans)", "/areas/yokohama-shi", ["横滨"], []),
                ("Story: Tools & calculators hub (zh-Hans)", "/tools", ["实用计算器与查询工具"], []),
                ("Story: Civic calendar deadlines (zh-Hans)", "/calendar", ["年度固定", "人生事件"], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_yuki(browser: Any, state: DogfoodState) -> None:
    """Persona 3: Yuki — Building a House in Kamakura (ja, Desktop 1440x900)."""
    name = "3-Yuki (JA Homeowner Desktop)"
    ctx, page, errs = open_context(browser, {"width": 1440, "height": 900}, "ja-JP")
    try:
        resp = page.goto(f"{state.base_url}/set-lang?lang=ja&next=/", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "Homepage in Japanese",
            resp,
            expected_lang="ja",
            required_substrings=["日本の暮らし手続きを、わかりやすく。"],
            forbidden_substrings=["Just moved to Kanto", "Build my checklist"],
            console_errors=errs,
        )

        page.locator('.search-input-wrap input[name="q"]').fill("外構 500万")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.search-input-wrap button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Search '外構 500万' finds custom build guide",
            nav.value,
            expected_lang="ja",
            required_substrings=["building-a-house-exterior-gaiko-kanto"],
            console_errors=errs,
        )

        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('a[href="/guides/building-a-house-exterior-gaiko-kanto"]').first.click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Building guide full-body JA (zero EN leak)",
            nav.value,
            expected_lang="ja",
            required_substrings=["建設業法", "分割契約"],
            forbidden_substrings=[
                "Under this law, any specialty construction",
                "Commission-driven contractor matching portals",
                "分割する提案する",
            ],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/areas/compare?areas=kamakura-shi,yokohama-shi,setagaya-ku",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Area compare Kamakura vs Yokohama vs Setagaya (JA)",
            resp,
            expected_lang="ja",
            required_substrings=["鎌倉市", "横浜市", "世田谷区"],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/tools/take-home?annual_gross_yen=8000000&prefecture=kanagawa",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Take-home calculator ¥8M Kanagawa (JA)",
            resp,
            expected_lang="ja",
            required_substrings=["神奈川"],
            console_errors=errs,
        )

        # Rotating stories (completing 10 sequential stories for Yuki in JA)
        run_rotated_story_specs(
            state,
            page,
            name,
            "ja",
            errs,
            [
                ("Story: Scam check contract protection (JA)", "/scam-check", ["詐欺"], []),
                ("Story: /guides compact ledger & filter (JA)", "/guides?q=%E5%A4%AA%E9%99%BD%E5%85%89", ["solar-panels-subsidies-kanto"], []),
                ("Story: Solar subsidies guide (JA)", "/guides/solar-panels-subsidies-kanto", ["太陽光"], []),
                ("Story: Buying or building journey (JA)", "/journeys/buying-or-building", ["ステップ別ガイド"], []),
                ("Story: Kamakura City area hub (JA)", "/areas/kamakura-shi", ["鎌倉市"], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_priya(browser: Any, state: DogfoodState) -> None:
    """Persona 4: Priya — Senior Engineer Relocating to Osaka / Kansai (EN, Desktop 1440x900)."""
    name = "4-Priya (EN Kansai Desktop)"
    ctx, page, errs = open_context(browser, {"width": 1440, "height": 900}, "en-US")
    try:
        resp = page.goto(f"{state.base_url}/guides", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "/guides desktop ledger & sticky rail",
            resp,
            expected_lang="en",
            required_substrings=["guides-toc-rail", "guides-featured", "guide-ledger-row"],
            console_errors=errs,
        )
        rail_visible = page.locator(".guides-toc-rail").is_visible()
        desktop_h = page.evaluate("() => document.documentElement.scrollHeight")
        state.metrics["guides_desktop_scroll_height_px"] = desktop_h
        state.record(
            name,
            "/guides desktop scroll budget (<5500px) & visible sticky rail",
            rail_visible and desktop_h < 5500,
            f"toc_rail_visible={rail_visible}, scrollHeight={desktop_h}px",
            url=page.url,
        )

        page.locator(".guides-search-input").fill("Osaka")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('.guides-search-form button[type="submit"]').click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Inline /guides?q=Osaka finds Kansai guide",
            nav.value,
            expected_lang="en",
            required_substrings=["moving-living-kansai-osaka-kyoto-kobe"],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/areas/compare?areas=osaka-shi,kyoto-shi,kobe-shi",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Kansai compare: Osaka vs Kyoto vs Kobe",
            resp,
            expected_lang="en",
            required_substrings=["Osaka", "Kyoto", "Kobe"],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/tools/take-home?annual_gross_yen=8000000&prefecture=osaka",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Take-home ¥8M Osaka (Kyokai Kenpo)",
            resp,
            expected_lang="en",
            required_substrings=["Osaka", "Furusato"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/tools/pr-points", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "PR points calculator load", resp, expected_lang="en", console_errors=errs
        )
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('form[action^="/tools/pr-points"] button[type="submit"]').first.click()
        assert_page_hygiene(
            state,
            page,
            name,
            "PR points calculation submit",
            nav.value,
            expected_lang="en",
            required_substrings=["points"],
            console_errors=errs,
        )

        # Rotating stories (completing 10 sequential stories for Priya in Kansai)
        run_rotated_story_specs(
            state,
            page,
            name,
            "en",
            errs,
            [
                ("Story: Osaka City hub (24 wards)", "/areas/osaka-shi", ["Osaka"], []),
                ("Story: Kyoto City hub", "/areas/kyoto-shi", ["Kyoto"], []),
                ("Story: Kobe City hub", "/areas/kobe-shi", ["Kobe"], []),
                ("Story: PR application counter packet", "/packets/permanent-residency-application", ["永住"], []),
                ("Story: Immigration topic hub (rich cards)", "/topics/immigration", ['class="guide-card"'], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_sam(browser: Any, state: DogfoodState) -> None:
    """Persona 5: Sam — ADHD Meds, Mental Health & Tax Season (EN, Mobile 390x844)."""
    name = "5-Sam (EN Meds+Tax Mobile)"
    ctx, page, errs = open_context(browser, {"width": 390, "height": 844}, "en-US")
    try:
        resp = page.goto(f"{state.base_url}/?q=Adderall", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "Instant Adderall prohibition card",
            resp,
            expected_lang="en",
            required_substrings=["instant-answer", "Adderall"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/?q=Heisei+2", wait_until="domcontentloaded")
        assert_page_hygiene(
            state,
            page,
            name,
            "Instant Wareki conversion 'Heisei 2' -> 1990",
            resp,
            expected_lang="en",
            required_substrings=["instant-answer", "1990"],
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/tools/medicine-checker?q=Concerta", wait_until="domcontentloaded"
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Medicine checker Concerta",
            resp,
            expected_lang="en",
            required_substrings=["Concerta"],
            console_errors=errs,
        )

        resp1 = page.goto(f"{state.base_url}/calendar?q=kakutei", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "Calendar ?q=kakutei", resp1, expected_lang="en", console_errors=errs
        )
        c1 = page.locator(".deadline-card, .calendar-card, article").count()
        resp2 = page.goto(
            f"{state.base_url}/calendar?q={urllib.parse.quote('確定')}",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state, page, name, "Calendar ?q=確定", resp2, expected_lang="en", console_errors=errs
        )
        c2 = page.locator(".deadline-card, .calendar-card, article").count()
        state.record(
            name,
            "Calendar romaji vs kanji parity",
            c1 == c2 and c1 > 0,
            f"kakutei_items={c1}, 確定_items={c2}",
            url=page.url,
        )

        # Rotating stories (completing 10 sequential stories for Sam)
        run_rotated_story_specs(
            state,
            page,
            name,
            "en",
            errs,
            [
                ("Story: Instant 188 consumer hotline card", "/?q=188", ["instant-answer", "188"], []),
                ("Story: Wareki form helper (1990)", "/tools/form-helper?western_year=1990", ["Heisei"], []),
                ("Story: ADHD controlled meds full guide", "/guides/medications-prescriptions-adhd-controlled-drugs-kanto", ["Official sources"], []),
                ("Story: Kakutei Shinkoku tax guide", "/guides/taxes-kakutei-shinkoku-banking-kanto", ["Official sources"], []),
                ("Story: Tax & money journey", "/journeys/tax-and-money", ["journey-step-card"], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_jordan(browser: Any, state: DogfoodState) -> None:
    """Persona 6: Jordan — Leaving Japan & Landlord Deposit Fight (EN, Desktop 1440x900)."""
    name = "6-Jordan (EN Exit Desktop)"
    ctx, page, errs = open_context(browser, {"width": 1440, "height": 900}, "en-US")
    try:
        resp = page.goto(
            f"{state.base_url}/?q={urllib.parse.quote('landlord keeping deposit')}",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Search 'landlord keeping deposit'",
            resp,
            expected_lang="en",
            required_substrings=["rental-contracts-tenant-rights-disputes-kanto"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/tools/moveout-cost", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "Move-out cost estimator load", resp, expected_lang="en", console_errors=errs
        )
        page.locator('input[name="years_lived"]').fill("4")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('form[action^="/tools/moveout-cost"] button[type="submit"]').first.click()
        assert_page_hygiene(
            state,
            page,
            name,
            "Move-out depreciation calculation (4 yrs)",
            nav.value,
            expected_lang="en",
            console_errors=errs,
        )

        resp = page.goto(
            f"{state.base_url}/journeys/changing-jobs-or-leaving", wait_until="domcontentloaded"
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Journey /journeys/changing-jobs-or-leaving",
            resp,
            expected_lang="en",
            required_substrings=["journey-step-card"],
            console_errors=errs,
        )

        resp = page.goto(f"{state.base_url}/guides", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "/guides default compact", resp, expected_lang="en", console_errors=errs
        )
        compact_h = page.evaluate("() => document.documentElement.scrollHeight")
        state.metrics.setdefault("guides_desktop_scroll_height_px", compact_h)
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('a.guides-view-option[href="/guides?view=cards"]').click()
        cards_h = page.evaluate("() => document.documentElement.scrollHeight")
        state.metrics["guides_desktop_cards_scroll_height_px"] = cards_h
        assert_page_hygiene(
            state,
            page,
            name,
            "/guides?view=cards toggle",
            nav.value,
            expected_lang="en",
            required_substrings=['class="guide-card"'],
            console_errors=errs,
        )
        if compact_h and cards_h:
            pct = round((1.0 - (compact_h / cards_h)) * 100.0, 1)
            state.metrics["guides_desktop_height_reduction_pct"] = pct
            state.record(
                name,
                "Measured /guides compaction savings (Compact vs Cards)",
                compact_h < cards_h * 0.55,
                f"compact={compact_h}px vs cards={cards_h}px ({pct}% shorter)",
                url=page.url,
            )

        st, hdrs, body = http_fetch(f"{state.base_url}/calendar.ics")
        ics_ok = (
            st == 200
            and b"BEGIN:VCALENDAR" in body
            and "text/calendar" in hdrs.get("content-type", "")
        )
        state.record(
            name,
            "Calendar .ics download",
            ics_ok,
            f"HTTP {st}, content-type={hdrs.get('content-type', '')}, bytes={len(body)}",
            url=f"{state.base_url}/calendar.ics",
        )

        # Rotating stories (completing 10 sequential stories for Jordan)
        run_rotated_story_specs(
            state,
            page,
            name,
            "en",
            errs,
            [
                ("Story: Scam-check rental move-out", "/scam-check", ["scam"], []),
                ("Story: Moving-out leaving Japan packet", "/packets/moving-out-leaving-japan", ["転出届"], []),
                ("Story: Pension lump-sum vs totalization guide", "/guides/pension-lump-sum-withdrawal-vs-totalization-kanto", ["Official sources"], []),
                ("Story: Legal & exit topic hub", "/topics/legal-exit", ['class="guide-card"'], []),
            ],
        )
        st_pii, _, body_pii = http_fetch(f"{state.base_url}/guides?q=123456789012")
        state.record(
            name,
            "Story: /guides?q=123456789012 My Number 422 guard",
            st_pii == 422 and b"MY_NUMBER_PROHIBITED" in body_pii,
            f"HTTP {st_pii}",
            url=f"{state.base_url}/guides?q=123456789012",
        )
    finally:
        ctx.close()


def run_persona_dev_top_searches(browser: Any, state: DogfoodState) -> None:
    """Persona 7: Dev — Top-Searched 2025/2026 Foreigner Pain Points (EN, Desktop 1440x900).

    Covers top r/japanlife & ISA survey searches: job-loss grace period, bank account
    in first 6 months, guarantor/housing discrimination, driver's license conversion,
    and Myna health insurance card transition.
    """
    name = "7-Dev (EN Top-Search CUJs Desktop)"
    ctx, page, errs = open_context(browser, {"width": 1440, "height": 900}, "en-US")
    try:
        top_cuj_searches = [
            ("Job loss 3-month grace period", "quit job grace period immigration 14 days", "visa-renewal-change-status-switching-jobs-kanto"),
            ("Opening bank account first 6 months", "opening a bank account", "opening-bank-account-credit-cards-cashless-kanto"),
            ("Foreign driver license conversion", "foreign driver license conversion", "driving-license-conversion-car-ownership-kanto"),
            ("Myna health insurance card transition", "maina card health insurance", "maina-card-mynaportal-health-insurance-kanto"),
            ("Guarantor / foreigner renting", "guarantor key money renting", "real-estate-broker-fees-key-money-negotiation-kanto"),
        ]
        for label, q, expected_slug in top_cuj_searches:
            resp = page.goto(
                f"{state.base_url}/?q={urllib.parse.quote(q)}",
                wait_until="domcontentloaded",
            )
            assert_page_hygiene(
                state,
                page,
                name,
                f"Top search: {label}",
                resp,
                expected_lang="en",
                required_substrings=[expected_slug],
                console_errors=errs,
            )

        # Verify /packets/converting-drivers-license counter sheet opens cleanly
        resp = page.goto(
            f"{state.base_url}/packets/converting-drivers-license",
            wait_until="domcontentloaded",
        )
        assert_page_hygiene(
            state,
            page,
            name,
            "Driver's license conversion counter packet",
            resp,
            expected_lang="en",
            required_substrings=["外国免許切替"],
            console_errors=errs,
        )

        # Rotating stories (completing 10 sequential top-searched stories for Dev)
        run_rotated_story_specs(
            state,
            page,
            name,
            "en",
            errs,
            [
                ("Story: Top search black company / unpaid overtime", "/?q=unpaid+overtime+labor+law", ["labor-law-employment-contracts-disputes-kanto"], []),
                ("Story: Top search bicycle blue-ticket fines", "/?q=bicycle+fines+insurance", ["bicycles-registration-insurance-traffic-fines-kanto"], []),
                ("Story: Tax residency status checker", "/tools/tax-residency", ["tax-residency"], []),
                ("Story: Loan finder & lender verification", "/tools/loan-finder", ["loan"], []),
            ],
        )
    finally:
        ctx.close()


def run_persona_claude_chatgpt(browser: Any, state: DogfoodState) -> None:
    """Persona 8: Modern AI Assistant (Claude Code / ChatGPT) + Top-Search Gap Probes."""
    name = "8-Claude/ChatGPT (AI Agent + Gap Probes)"

    # A. Agent Discovery
    for path, must_contain in [
        ("/robots.txt", "Sitemap:"),
        ("/llms.txt", "/api/v1/agent/fact"),
        ("/sitemap.xml", "<urlset"),
    ]:
        st, hdrs, body = http_fetch(f"{state.base_url}{path}")
        text = body.decode("utf-8", errors="replace")
        ok = st == 200 and must_contain in text
        extra = f"bytes={len(body)}"
        if path == "/sitemap.xml":
            url_count = text.count("<url>")
            state.metrics["sitemap_urls"] = url_count
            ok = ok and url_count >= 140
            extra = f"urls={url_count}, bytes={len(body)}"
        state.record(
            name, f"Agent discovery {path}", ok, f"HTTP {st}, {extra}", url=f"{state.base_url}{path}"
        )

    # B. Covered real-world Claude Code / ChatGPT prompts via /api/v1/agent/fact
    covered_prompts = [
        ("Osaka first 14 days move-in", "Osaka moving first 14 days", ["osaka", "kansai", "ward", "14"]),
        ("Bringing Adderall or Vyvanse", "Adderall Vyvanse Japan", ["adderall", "prohibited", "stimulant", "vyvanse"]),
        ("8M salary take-home + Furusato", "8 million yen take home tax Furusato", ["tax", "furusato", "salary", "income"]),
        ("Landlord wallpaper deposit 4 years", "landlord wallpaper deposit 4 years", ["deposit", "rental", "tenant", "wallpaper"]),
        ("Contractor 6M split contract license", "contractor split 5 million license", ["5 million", "license", "construction", "contract"]),
        ("Baby birth 30 day visa Setagaya", "newborn baby 30 day visa Setagaya", ["baby", "30", "visa", "birth"]),
    ]

    first_handoff_url: str | None = None
    token_samples: list[int] = []
    for label, q, kws in covered_prompts:
        url = f"{state.base_url}/api/v1/agent/fact?q={urllib.parse.quote(q)}&format=md"
        st, hdrs, body = http_fetch(url)
        md = body.decode("utf-8", errors="replace")
        tokens_est = int(hdrs.get("x-japanhandbook-tokens-est", "0") or "0")
        if tokens_est:
            token_samples.append(tokens_est)
        has_primary = bool(re.search(r"https://[a-z0-9.-]+\.(?:go|lg|or|ac)\.jp", md))
        md_low = md.lower()
        hits = sum(1 for k in kws if k.lower() in md_low)
        etag = hdrs.get("etag", "")
        st304 = 0
        if etag:
            st304, _, body304 = http_fetch(url, headers={"If-None-Match": etag})
            etag_ok = st304 == 304 and len(body304) == 0
        else:
            etag_ok = False

        if first_handoff_url is None:
            m = re.search(r"(/guides/[a-z0-9-]+)", md)
            if m:
                first_handoff_url = m.group(1)

        ok = (
            st == 200
            and "text/markdown" in hdrs.get("content-type", "")
            and tokens_est <= 700
            and has_primary
            and hits >= 1
            and etag_ok
        )
        state.record(
            name,
            f"Agent fact: {label}",
            ok,
            f"HTTP {st}, tokens~{tokens_est}, primary_cite={has_primary}, kw_hits={hits}/{len(kws)}, 304={st304}",
            url=url,
        )

    if token_samples:
        state.metrics["agent_fact_avg_tokens"] = round(sum(token_samples) / len(token_samples), 1)
        state.metrics["agent_fact_max_tokens"] = max(token_samples)

    # C. Content-Negotiated Markdown (Accept: text/markdown) + Vary: Accept
    for path in [
        "/guides/moving-living-kansai-osaka-kyoto-kobe",
        "/areas/osaka-shi",
        "/packets/moving-in-ward-office",
    ]:
        url = f"{state.base_url}{path}"
        st, hdrs, body = http_fetch(url, headers={"Accept": "text/markdown"})
        ct = hdrs.get("content-type", "")
        vary = hdrs.get("vary", "")
        ok = st == 200 and "text/markdown" in ct and "Accept" in vary and len(body) > 200
        state.record(
            name,
            f"Accept: text/markdown on {path}",
            ok,
            f"HTTP {st}, ct={ct}, vary={vary}, bytes={len(body)}",
            url=url,
        )

    # D. My Number PII Guard via AI Agent API
    pii_url = f"{state.base_url}/api/v1/agent/fact?q=my+number+1234-5678-9012&format=md"
    st_pii, _, body_pii = http_fetch(pii_url)
    state.record(
        name,
        "AI Agent My Number PII prohibition (422)",
        st_pii == 422 and b"MY_NUMBER_PROHIBITED" in body_pii,
        f"HTTP {st_pii}",
        url=pii_url,
    )

    # E. Top-Searched 2025/2026 Foreigner & AI-User Gap Probes
    # Checks what modern Claude Code / ChatGPT users ask AND whether the TOP-1 match
    # truly answers the specific discriminating details (not just a tangentially related guide).
    gap_probes = [
        (
            "digital-nomad-visa",
            "content: Japan Digital Nomad Visa rules, 6-month limit, and switching to a work visa",
            "nationwide / immigration",
            "Can I renew Japan's Digital Nomad Visa, switch to a work visa inside Japan, or get a Zairyu Card & NHI?",
            "digital nomad visa renew switch work visa",
            ["digital nomad", "6 months", "renew"],
        ),
        (
            "business-manager-visa-30m-overhaul",
            "content: Business Manager Visa 2025/2026 ¥30M capital and local hiring requirement overhaul",
            "nationwide / immigration",
            "What changed with Japan's Business Manager Visa capital threshold (30 million yen) and full-time employee rules?",
            "business manager visa 30 million capital overhaul",
            ["30 million", "capital", "employee"],
        ),
        (
            "pr-revocation-tax-nhi-nonpayment",
            "content: Permanent Residency revocation and visa renewal scrutiny for unpaid tax or NHI",
            "nationwide / immigration & tax",
            "Can unpaid resident tax (juminzei), National Health Insurance, or late pension payments cause PR revocation or visa denial?",
            "permanent residency revocation unpaid tax juminzei NHI",
            ["revocation", "unpaid", "juminzei"],
        ),
        (
            "black-company-pawahara-roki",
            "content: Black companies, unpaid overtime (zangyo), power harassment (pawahara), and Labor Standards Office",
            "nationwide / work",
            "My employer in Japan is not paying overtime (zangyo) or is harassing me (pawahara) — how do I report to the Labor Standards Office?",
            "black company unpaid overtime pawahara labor standards office",
            ["overtime", "harassment", "labor standards"],
        ),
        (
            "etax-mac-mynaportal-ic-reader",
            "content: Filing e-Tax on macOS using MynaPortal smartphone NFC vs IC card reader",
            "nationwide / tax",
            "How do I set up e-Tax on a Mac with MynaPortal and smartphone NFC or an IC card reader?",
            "e-Tax MynaPortal Mac IC card reader",
            ["mac", "nfc", "ic card"],
        ),
        (
            "us-japan-pension-totalization",
            "content: Social Security / Pension Totalization Agreements (US, EU, UK) and Certificate of Coverage",
            "nationwide / finance & pension",
            "How does the US-Japan Social Security pension totalization agreement work to avoid double pension contributions?",
            "US Japan pension totalization agreement certificate of coverage",
            ["totalization", "certificate", "pension"],
        ),
        (
            "kyoto-bicycle-impound",
            "content: Kansai / Kyoto bicycle parking impound zones and recovery fees",
            "kansai / kyoto",
            "My bicycle was impounded in Kyoto — where do I find the storage yard and how much is the recovery fee?",
            "Kyoto bicycle parking impound fee",
            ["kyoto", "impound", "bicycle"],
        ),
        (
            "foreign-license-gaiten-osaka",
            "content: Foreign driver's license conversion (gaiten kirikae) stricter rules & Osaka Kadoma/Komyoike centers",
            "kansai / driving",
            "How do I convert my foreign driver's license (gaiten kirikae) in Osaka and what changed in the written test?",
            "foreign driver license conversion gaiten Osaka",
            ["kadoma", "osaka", "gaiten"],
        ),
        (
            "pet-dog-import-rabies-quarantine",
            "content: Bringing a dog/cat from abroad — 180-day rabies titer test & Narita/Kansai Animal Quarantine",
            "nationwide / pets",
            "How do I bring my dog from the US to Japan without 180-day airport quarantine?",
            "bringing dog US quarantine rabies 180 days",
            ["rabies", "quarantine", "180"],
        ),
        (
            "neighbor-noise-110-vs-9110",
            "content: Neighbor noise complaints in Japan — landlord mediation vs #9110 police consultation vs 110",
            "nationwide / housing",
            "My neighbor in Japan is making loud noise at 2am — should I call the management company, #9110, or 110?",
            "neighbor noise complaint police 110 9110",
            ["noise", "9110", "landlord"],
        ),
    ]

    for slug, issue_title, region, question, q, kws in gap_probes:
        url = f"{state.base_url}/api/v1/agent/fact?q={urllib.parse.quote(q)}&format=json"
        st, hdrs, body = http_fetch(url)
        tokens_est = int(hdrs.get("x-japanhandbook-tokens-est", "0") or "0")
        raw_text = body.decode("utf-8", errors="replace")
        try:
            data = json.loads(raw_text)
        except Exception:
            data = {}
        top_title = ""
        top_url = ""
        top_blob = ""
        kind = str(data.get("kind") or "")
        if kind == "guides":
            results = data.get("results") or []
            if isinstance(results, list) and results:
                r0 = results[0]
                top_title = str(r0.get("title") or "")
                top_url = str(r0.get("markdown_url") or r0.get("slug") or "")
                top_blob = json.dumps(r0, ensure_ascii=False).lower()
                # Also inspect full guide markdown for deeper topic check if top-1 exists
                if top_url.startswith("/api/v1/guides/"):
                    st_g, _, body_g = http_fetch(f"{state.base_url}{top_url}")
                    if st_g == 200:
                        top_blob += "\n" + body_g.decode("utf-8", errors="replace").lower()
        else:
            top_title = str(data.get("title") or "")
            top_url = str(data.get("canonical_md") or data.get("canonical_url") or "")
            top_blob = raw_text.lower()

        hits = sum(1 for k in kws if k.lower() in top_blob)
        has_primary = bool(re.search(r"https://[a-z0-9.-]+\.(?:go|lg|or|ac)\.jp", top_blob))
        if hits == len(kws) and has_primary:
            verdict = "covered"
        elif hits >= 2 and has_primary:
            verdict = "partial"
        else:
            verdict = "gap"
        state.gap_probes.append(
            GapProbeResult(
                topic_slug=slug,
                issue_title=issue_title,
                region=region,
                question=question,
                query=q,
                status=st,
                tokens_est=tokens_est,
                top_title=top_title,
                top_url=top_url,
                has_primary_citation=has_primary,
                matched_keywords=hits,
                expected_keywords=len(kws),
                verdict=verdict,
            )
        )

    # F. Human Handoff Click in Playwright (User clicks citation link Claude/ChatGPT returned)
    handoff_path = first_handoff_url or "/guides/moving-living-kansai-osaka-kyoto-kobe"
    for label, vp in [
        ("Mobile 390x844", {"width": 390, "height": 844}),
        ("Desktop 1440x900", {"width": 1440, "height": 900}),
    ]:
        ctx, page, errs = open_context(browser, vp, "en-US")
        try:
            resp = page.goto(f"{state.base_url}{handoff_path}", wait_until="domcontentloaded")
            assert_page_hygiene(
                state,
                page,
                name,
                f"Human handoff click {handoff_path} ({label})",
                resp,
                expected_lang="en",
                required_substrings=["Official sources"],
                console_errors=errs,
            )
        finally:
            ctx.close()


def test_gap_request_submission_in_playwright(
    browser: Any, state: DogfoodState, gaps: list[GapProbeResult]
) -> None:
    """Test the live site's /requests ('Ask us') queue end-to-end in Playwright using a real gap."""
    if not gaps:
        return
    gap = gaps[0]
    name = "8-Claude/ChatGPT (Gap -> /requests E2E)"
    ctx, page, errs = open_context(browser, {"width": 1440, "height": 900}, "en-US")
    try:
        resp = page.goto(f"{state.base_url}/requests", wait_until="domcontentloaded")
        assert_page_hygiene(
            state, page, name, "Open /requests Ask-us queue", resp, expected_lang="en", console_errors=errs
        )

        safe_title = scrub_pii(gap.issue_title.removeprefix("content:").strip())[:180]
        safe_q = scrub_pii(
            f"Dogfood content gap: {gap.question} "
            f"(Searched '{gap.query}' — current top match: '{gap.top_title or 'none'}', "
            f"keyword coverage {gap.matched_keywords}/{gap.expected_keywords}.)"
        )
        page.locator('form[action="/requests"] input[name="title"]').fill(safe_title)
        page.locator('form[action="/requests"] textarea[name="question"]').fill(safe_q)
        city_input = page.locator('form[action="/requests"] input[name="city"]')
        if city_input.count() > 0:
            city_input.fill("Tokyo")
        with page.expect_navigation(wait_until="domcontentloaded") as nav:
            page.locator('form[action="/requests"] button[type="submit"]').click()

        ok = assert_page_hygiene(
            state,
            page,
            name,
            f"Submit gap to /requests ({gap.topic_slug})",
            nav.value,
            expected_lang="en",
            required_substrings=[safe_title],
            console_errors=errs,
        )
        gap.filed_request = ok
    finally:
        ctx.close()


def _load_worker_env_file() -> dict[str, str]:
    """Read key=value pairs from ~/.config/japanhandbook/worker.env into memory (never logged)."""
    env_path = Path.home() / ".config" / "japanhandbook" / "worker.env"
    vals: dict[str, str] = {}
    if not env_path.is_file():
        return vals
    for raw in env_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        vals[k.strip()] = v.strip().strip('"').strip("'")
    return vals


def _resolve_gh_api_token(repo: str) -> str:
    """Resolve a short-lived GitHub App token (preferred) or GITHUB_TOKEN without logging secrets."""
    file_env = _load_worker_env_file()
    static_tok = os.environ.get("GITHUB_TOKEN") or file_env.get("GITHUB_TOKEN", "")
    app_id = os.environ.get("GITHUB_APP_ID") or file_env.get("GITHUB_APP_ID", "")
    inst_id = os.environ.get("GITHUB_APP_INSTALLATION_ID") or file_env.get(
        "GITHUB_APP_INSTALLATION_ID", ""
    )
    pem_raw = os.environ.get("GITHUB_APP_PRIVATE_KEY_PATH") or file_env.get(
        "GITHUB_APP_PRIVATE_KEY_PATH",
        str(Path.home() / ".config" / "japanhandbook" / "app.pem"),
    )
    pem_path = Path(pem_raw).expanduser()
    if app_id and pem_path.is_file():
        sys.path.insert(0, str(ROOT / "scripts"))
        import question_pr_worker  # noqa: PLC0415

        return question_pr_worker.resolve_github_token(
            github_repo=repo,
            static_token=static_tok,
            app_id=app_id,
            pem_path=pem_path,
            installation_id=inst_id,
        )
    return static_tok


def _github_api_json(
    url: str,
    token: str,
    method: str = "GET",
    body: dict[str, Any] | None = None,
) -> Any:
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token}",
        "User-Agent": "japanhandbook-dogfood/1.0",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    with urllib.request.urlopen(req, timeout=15.0) as resp:
        return json.loads(resp.read().decode("utf-8"))


def file_github_gap_issues(
    state: DogfoodState,
    gaps: list[GapProbeResult],
    repo: str,
    max_issues: int,
) -> None:
    """File deduplicated, zero-PII PR-ready GitHub Issues for detected content gaps."""
    name = "8-Claude/ChatGPT (Gap -> GitHub Issue)"
    if not gaps:
        state.record(name, "GitHub gap filing", True, "No gaps to file")
        return

    use_gh_cli = shutil.which("gh") is not None
    api_token = ""
    if not use_gh_cli:
        try:
            api_token = _resolve_gh_api_token(repo)
        except Exception as exc:
            state.record(name, "Resolve GitHub App / token auth", False, f"auth failed: {exc}")
            return
        if not api_token:
            state.record(
                name,
                "Resolve GitHub auth",
                False,
                "Neither 'gh' CLI nor GitHub App/GITHUB_TOKEN is configured",
            )
            return

    def redact_err(exc: Exception) -> str:
        msg = str(exc)
        if api_token:
            msg = msg.replace(api_token, "[REDACTED-TOKEN]")
        return msg

    try:
        if use_gh_cli:
            existing_proc = subprocess.run(
                [
                    "gh",
                    "issue",
                    "list",
                    "--repo",
                    repo,
                    "--state",
                    "open",
                    "--limit",
                    "100",
                    "--json",
                    "number,title,url",
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            existing = json.loads(existing_proc.stdout or "[]")
            existing_titles = {
                str(item.get("title", "")).strip().lower(): str(item.get("url", ""))
                for item in existing
            }
        else:
            raw_items = _github_api_json(
                f"https://api.github.com/repos/{repo}/issues?state=open&per_page=100",
                api_token,
            )
            existing_titles = {
                str(item.get("title", "")).strip().lower(): str(item.get("html_url", ""))
                for item in (raw_items or [])
                if "pull_request" not in item
            }
    except Exception as exc:
        state.record(name, "List existing GitHub issues for dedup", False, f"list failed: {redact_err(exc)}")
        return

    filed = 0
    for gap in gaps:
        if filed >= max_issues:
            break
        clean_title = scrub_pii(gap.issue_title)
        if clean_title.lower() in existing_titles:
            gap.filed_issue_url = existing_titles[clean_title.lower()]
            state.record(
                name,
                f"Dedup existing issue ({gap.topic_slug})",
                True,
                f"Already open: {gap.filed_issue_url}",
                url=gap.filed_issue_url,
            )
            continue

        body = scrub_pii(
            "\n".join(
                [
                    "## Gap found by Playwright & AI-Agent Dogfood Suite",
                    f"- **Anonymized resident question:** {gap.question}",
                    f"- **Region / topic:** {gap.region}",
                    f"- **Search query tested:** `{gap.query}`",
                    f"- **Current JapanHandbook response:** top match `{gap.top_title or 'none'}` (`{gap.top_url or 'n/a'}`), keyword coverage `{gap.matched_keywords}/{gap.expected_keywords}`",
                    "- **Next step for PR:** Research official `.go.jp` / `.lg.jp` primary sources, add or update the guide (plus `ja` and `zh-Hans` parity), pass `./scripts/dev.sh gate` + `scripts/check_live_links.py`, and reference `Closes #<this-issue>`.",
                ]
            )
        )
        try:
            if use_gh_cli:
                create_proc = subprocess.run(
                    [
                        "gh",
                        "issue",
                        "create",
                        "--repo",
                        repo,
                        "--title",
                        clean_title,
                        "--body",
                        body,
                    ],
                    capture_output=True,
                    text=True,
                    check=True,
                )
                issue_url = create_proc.stdout.strip().splitlines()[-1].strip()
            else:
                created = _github_api_json(
                    f"https://api.github.com/repos/{repo}/issues",
                    api_token,
                    method="POST",
                    body={"title": clean_title, "body": body},
                )
                issue_url = str(created.get("html_url", ""))
            gap.filed_issue_url = issue_url
            filed += 1
            state.record(
                name,
                f"Filed GitHub issue ({gap.topic_slug})",
                True,
                issue_url,
                url=issue_url,
            )
        except Exception as exc:
            state.record(
                name,
                f"File GitHub issue ({gap.topic_slug})",
                False,
                f"create failed: {redact_err(exc)}",
            )


def write_reports(state: DogfoodState) -> tuple[Path, Path]:
    state.report_dir.mkdir(parents=True, exist_ok=True)
    passed = sum(1 for c in state.checks if c.passed)
    failed = sum(1 for c in state.checks if not c.passed)

    md_lines = [
        "# JapanHandbook Playwright & AI-Agent Dogfood Scorecard",
        "",
        f"- **Target:** `{state.base_url}`",
        f"- **Checks Passed:** **{passed} / {len(state.checks)}** (`{failed}` failed)",
    ]
    if state.metrics:
        md_lines.append("- **Measured UX & Agent Metrics:**")
        for k, v in state.metrics.items():
            md_lines.append(f"  - `{k}`: `{v}`")
    md_lines.extend(
        ["", "## Persona Checks", "", "| Status | Persona | Step | Details |", "|---|---|---|---|"]
    )
    for c in state.checks:
        icon = "PASS" if c.passed else "FAIL"
        detail = c.detail.replace("|", "\\|")
        if c.screenshot:
            detail += f" (screenshot: `{c.screenshot}`)"
        md_lines.append(f"| {icon} | {c.persona} | {c.step} | {detail} |")

    if state.gap_probes:
        md_lines.extend(
            [
                "",
                "## Top-Searched Foreigner & AI-User Content-Gap Matrix",
                "",
                "| Verdict | Topic | Question | Tokens | Top Match | Hits | Filed |",
                "|---|---|---|---|---|---|---|",
            ]
        )
        for gp in state.gap_probes:
            q_esc = gp.question.replace("|", "\\|")
            t_esc = (gp.top_title or "—").replace("|", "\\|")
            filed_bits = []
            if gp.filed_request:
                filed_bits.append("/requests")
            if gp.filed_issue_url:
                filed_bits.append(gp.filed_issue_url)
            filed_col = ", ".join(filed_bits) or "—"
            md_lines.append(
                f"| **{gp.verdict.upper()}** | `{gp.topic_slug}` | {q_esc} | ~{gp.tokens_est} | {t_esc} | {gp.matched_keywords}/{gp.expected_keywords} | {filed_col} |"
            )

    md_path = state.report_dir / "report.md"
    json_path = state.report_dir / "report.json"
    md_path.write_text("\n".join(md_lines) + "\n", encoding="utf-8")
    json_path.write_text(
        json.dumps(
            {
                "base_url": state.base_url,
                "passed": passed,
                "failed": failed,
                "metrics": state.metrics,
                "checks": [c.__dict__ for c in state.checks],
                "gap_probes": [g.__dict__ for g in state.gap_probes],
            },
            indent=2,
            ensure_ascii=False,
        )
        + "\n",
        encoding="utf-8",
    )
    return md_path, json_path


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Run JapanHandbook Playwright + AI Agent persona dogfood tests."
    )
    parser.add_argument(
        "--url", help="Target base URL (if omitted, auto-starts local release server)."
    )
    parser.add_argument(
        "--persona",
        help="Substring filter to run only matching persona(s), e.g. 'claude', 'dev', or 'mei'.",
    )
    parser.add_argument(
        "--report-dir",
        default=str(DEFAULT_REPORT_DIR),
        help="Directory for Markdown/JSON reports & failure screenshots.",
    )
    parser.add_argument(
        "--file-requests",
        action="store_true",
        help="Submit the top detected gap to /requests via Playwright (auto-enabled on local ephemeral server).",
    )
    parser.add_argument(
        "--file-github-issues",
        action="store_true",
        help="File deduplicated zero-PII GitHub issues via 'gh' for detected content gaps.",
    )
    parser.add_argument(
        "--max-issues",
        type=int,
        default=2,
        help="Maximum new GitHub issues to file per run when --file-github-issues is set (default: 2).",
    )
    parser.add_argument(
        "--repo",
        default=DEFAULT_GH_REPO,
        help=f"GitHub repo for --file-github-issues (default: {DEFAULT_GH_REPO}).",
    )
    parser.add_argument(
        "--rotate-offset",
        type=int,
        default=0,
        help="Starting rotation offset for each persona's 10-story sequence (default: 0).",
    )
    parser.add_argument(
        "--rotations",
        type=int,
        default=1,
        help="Number of sequential rotated passes across all personas (default: 1; e.g. 3 tests 3 rotations).",
    )
    args = parser.parse_args()

    try:
        from playwright.sync_api import sync_playwright
    except ImportError:
        print(
            "ERROR: Python 'playwright' is not installed in this interpreter.\n"
            "Use './scripts/dev.sh dogfood' or install into an external venv outside the repo.",
            file=sys.stderr,
        )
        return 2

    personas = [
        ("alex", run_persona_alex),
        ("mei", run_persona_mei),
        ("yuki", run_persona_yuki),
        ("priya", run_persona_priya),
        ("sam", run_persona_sam),
        ("jordan", run_persona_jordan),
        ("dev", run_persona_dev_top_searches),
        ("claude", run_persona_claude_chatgpt),
    ]
    if args.persona:
        needle = args.persona.lower()
        personas = [(k, fn) for k, fn in personas if needle in k]
        if not personas:
            print(f"No persona matched '{args.persona}'.", file=sys.stderr)
            return 2

    report_dir = Path(args.report_dir)
    report_dir.mkdir(parents=True, exist_ok=True)
    chromium_bin = find_cached_chromium()

    def execute(base_url: str, is_local: bool) -> int:
        state = DogfoodState(
            base_url=base_url.rstrip("/"), report_dir=report_dir, is_local=is_local
        )
        print(f"=== JapanHandbook Dogfood Suite -> {state.base_url} ===")
        with tempfile.TemporaryDirectory(prefix="japanhandbook_pw_xdg_") as xdg_tmp:
            with sync_playwright() as p:
                launch_args = ["--no-sandbox", "--disable-crash-reporter"]
                if is_loopback_url(state.base_url):
                    launch_args.append("--no-proxy-server")
                pw_env = os.environ.copy()
                pw_env["XDG_CONFIG_HOME"] = str(Path(xdg_tmp) / "config")
                pw_env["XDG_CACHE_HOME"] = str(Path(xdg_tmp) / "cache")
                launch_kwargs: dict[str, Any] = {
                    "headless": True,
                    "args": launch_args,
                    "env": pw_env,
                }
                if chromium_bin:
                    launch_kwargs["executable_path"] = chromium_bin
                browser = p.chromium.launch(**launch_kwargs)
                try:
                    total_rotations = max(1, args.rotations)
                    for rot_idx in range(total_rotations):
                        state.rotate_offset = args.rotate_offset + rot_idx * 2
                        if total_rotations > 1:
                            print(
                                f"\n=== Rotation Pass {rot_idx + 1}/{total_rotations} (offset={state.rotate_offset}) ==="
                            )
                        for key, fn in personas:
                            # Skip duplicating gap probes on subsequent rotations of claude
                            if rot_idx > 0 and key == "claude":
                                continue
                            print(f"\n--- Running persona: {key} (rot={rot_idx + 1}) ---")
                            try:
                                fn(browser, state)
                            except Exception as exc:
                                state.record(
                                    key,
                                    "Persona execution error",
                                    False,
                                    f"{type(exc).__name__}: {exc}",
                                )

                    gaps = [g for g in state.gap_probes if g.verdict == "gap"]
                    if gaps and (is_local or args.file_requests):
                        print("\n--- Testing Gap -> /requests Playwright Submission ---")
                        try:
                            test_gap_request_submission_in_playwright(browser, state, gaps)
                        except Exception as exc:
                            state.record(
                                "gap-requests",
                                "Playwright /requests submission",
                                False,
                                f"{type(exc).__name__}: {exc}",
                            )
                finally:
                    browser.close()

        gaps = [g for g in state.gap_probes if g.verdict == "gap"]
        if args.file_github_issues:
            print("\n--- Filing Deduplicated Zero-PII GitHub Issues ---")
            file_github_gap_issues(state, gaps, args.repo, args.max_issues)

        md_path, json_path = write_reports(state)
        passed = sum(1 for c in state.checks if c.passed)
        failed = sum(1 for c in state.checks if not c.passed)
        print(f"\n=== Dogfood Summary: {passed}/{len(state.checks)} passed, {failed} failed ===")
        if state.gap_probes:
            cov = sum(1 for g in state.gap_probes if g.verdict == "covered")
            part = sum(1 for g in state.gap_probes if g.verdict == "partial")
            gap_n = sum(1 for g in state.gap_probes if g.verdict == "gap")
            print(f"=== Top-Search & AI Gap Probes: {cov} covered, {part} partial, {gap_n} gaps ===")
        print(f"Reports: {md_path} | {json_path}")
        return 0 if failed == 0 else 1

    if args.url:
        return execute(args.url, is_local=False)
    with LocalServer() as srv:
        return execute(srv.base_url, is_local=True)


if __name__ == "__main__":
    raise SystemExit(main())
