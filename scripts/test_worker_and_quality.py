#!/usr/bin/env python3
"""Unit tests for check_zh_quality.py and question_pr_worker.py."""

from __future__ import annotations

import datetime as dt
import io
import json
import sys
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS_DIR))

import check_zh_quality  # noqa: E402
import question_pr_worker  # noqa: E402


class FakeHttpResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False


class ZhQualityCompoundTests(unittest.TestCase):
    def test_valid_zai_and_dui_compounds_pass(self) -> None:
        samples = [
            "须在在留卡到期前3个月起提交申请，并在在留卡背面盖章确认。",
            "未提前应对对方拒收或逾期未领的情况，应同时核对对象信息与对策。",
            "在在日留学生与在线办理、在校或在职人员中均适用该规定。",
        ]
        for text in samples:
            errors: list[str] = []
            check_zh_quality.check_text("sample.json", "body", text, errors)
            self.assertEqual(errors, [], f"Unexpected errors for {text!r}: {errors}")

    def test_genuine_duplicated_particles_still_rejected(self) -> None:
        bad_samples = [
            "在在东京办理手续时需注意。",
            "我在在日本工作多年。",
            "我的的签证快到期了。",
            "对对日本法律条文需要确认。",
        ]
        for text in bad_samples:
            errors: list[str] = []
            check_zh_quality.check_text("sample.json", "body", text, errors)
            self.assertTrue(
                any("duplicated Chinese particle" in e for e in errors),
                f"Expected duplicated particle error for {text!r}, got {errors}",
            )


class QuestionPrWorkerTests(unittest.TestCase):
    def test_should_skip_processed_retry_and_backoff(self) -> None:
        now = dt.datetime(2026, 12, 16, 10, 0, tzinfo=dt.timezone.utc)
        self.assertFalse(question_pr_worker.should_skip_processed(None, now))
        self.assertFalse(question_pr_worker.should_skip_processed("corrupt", now))
        self.assertTrue(
            question_pr_worker.should_skip_processed({"status": "pr_opened"}, now)
        )
        self.assertTrue(
            question_pr_worker.should_skip_processed({"status": "already_covered"}, now)
        )

        # Within backoff window -> skip unless retry_failed=True
        future_fail = {
            "status": "draft_failed",
            "attempts": 1,
            "next_retry_at": "2026-12-16T12:00:00+00:00",
        }
        self.assertTrue(question_pr_worker.should_skip_processed(future_fail, now, False))
        self.assertFalse(question_pr_worker.should_skip_processed(future_fail, now, True))

        # Backoff elapsed -> retry
        past_fail = {
            "status": "draft_failed",
            "attempts": 2,
            "next_retry_at": "2026-12-16T09:00:00+00:00",
        }
        self.assertFalse(question_pr_worker.should_skip_processed(past_fail, now, False))

        # Max retries reached -> skip unless retry_failed=True
        exhausted = {
            "status": "draft_failed",
            "attempts": question_pr_worker.MAX_DRAFT_RETRIES,
            "next_retry_at": "2026-12-16T01:00:00+00:00",
        }
        self.assertTrue(question_pr_worker.should_skip_processed(exhausted, now, False))
        self.assertFalse(question_pr_worker.should_skip_processed(exhausted, now, True))

    def test_is_request_already_processed_deduplicates_via_origin_request_id(self) -> None:
        now = dt.datetime(2026, 12, 16, 10, 0, tzinfo=dt.timezone.utc)
        processed = {
            "a7754c66-eb2e-43c3-adcc-f4681e5b4c9b": {"status": "pr_opened", "pr_url": "https://example/pr/9"}
        }
        gh_item = {
            "id": "gh-issue-9",
            "origin_request_id": "a7754c66-eb2e-43c3-adcc-f4681e5b4c9b",
        }
        self.assertTrue(
            question_pr_worker.is_request_already_processed(gh_item, processed, now, False)
        )
        other_item = {"id": "gh-issue-10", "origin_request_id": "11111111-1111-1111-1111-111111111111"}
        self.assertFalse(
            question_pr_worker.is_request_already_processed(other_item, processed, now, False)
        )

    def test_extract_request_id_from_issue_body(self) -> None:
        body = (
            "## Resident Question\n\n"
            "- **Request ID:** `a7754c66-eb2e-43c3-adcc-f4681e5b4c9b`\n"
            "- **Area:** kanto\n"
        )
        self.assertEqual(
            question_pr_worker.extract_request_id_from_issue_body(body),
            "a7754c66-eb2e-43c3-adcc-f4681e5b4c9b",
        )
        self.assertIsNone(
            question_pr_worker.extract_request_id_from_issue_body("No request ID here")
        )

    def test_sanitize_slug_respects_region_and_no_double_card(self) -> None:
        self.assertEqual(
            question_pr_worker.sanitize_slug("foreign-license-osaka", "kansai"),
            "foreign-license-osaka",
        )
        self.assertEqual(
            question_pr_worker.sanitize_slug("foreign-license", "kansai"),
            "foreign-license-kansai",
        )
        self.assertEqual(
            question_pr_worker.sanitize_slug("mynumber-card-renewal", "kanto"),
            "maina-card-renewal-kanto",
        )

    def test_build_push_command_explicit_lease_ref(self) -> None:
        self.assertEqual(
            question_pr_worker.build_push_command("https://github.com/o/r.git", "content/issue-3", "abc123"),
            [
                "git",
                "push",
                "--force-with-lease=refs/heads/content/issue-3:abc123",
                "https://github.com/o/r.git",
                "HEAD:refs/heads/content/issue-3",
            ],
        )
        self.assertEqual(
            question_pr_worker.build_push_command("https://github.com/o/r.git", "content/issue-3", ""),
            [
                "git",
                "push",
                "--force-with-lease=refs/heads/content/issue-3:",
                "https://github.com/o/r.git",
                "HEAD:refs/heads/content/issue-3",
            ],
        )

    def test_is_hard_dead_link_rejects_404_410_and_nxdomain_but_tolerates_waf(self) -> None:
        self.assertTrue(question_pr_worker.is_hard_dead_link(404, "HTTP 404"))
        self.assertTrue(question_pr_worker.is_hard_dead_link(410, "HTTP 410"))
        self.assertTrue(
            question_pr_worker.is_hard_dead_link(None, "Blocked URL: [Errno -2] Name or service not known")
        )
        self.assertTrue(
            question_pr_worker.is_hard_dead_link(None, "<urlopen error [Errno -2] Name or service not known>")
        )
        self.assertFalse(question_pr_worker.is_hard_dead_link(403, "HTTP 403"))
        self.assertFalse(question_pr_worker.is_hard_dead_link(503, "HTTP 503"))
        self.assertFalse(question_pr_worker.is_hard_dead_link(None, "<urlopen error timed out>"))

    def test_github_open_pr_exists_ignores_closed_unmerged_prs(self) -> None:
        closed_unmerged = json.dumps(
            [{"state": "closed", "merged_at": None, "html_url": "https://example/pr/1"}]
        ).encode("utf-8")
        with mock.patch("urllib.request.urlopen", return_value=FakeHttpResponse(closed_unmerged)):
            self.assertIsNone(
                question_pr_worker.github_open_pr_exists("owner/repo", "tok", "content/issue-3")
            )

        open_pr = json.dumps(
            [{"state": "open", "merged_at": None, "html_url": "https://example/pr/2"}]
        ).encode("utf-8")
        with mock.patch("urllib.request.urlopen", return_value=FakeHttpResponse(open_pr)):
            self.assertEqual(
                question_pr_worker.github_open_pr_exists("owner/repo", "tok", "content/issue-3"),
                "https://example/pr/2",
            )

    def test_github_list_open_issues_paginates_and_rejects_untrusted_tracking_author(self) -> None:
        page1 = [
            {
                "number": i,
                "title": f"Item {i}",
                "body": "",
                "author_association": "OWNER",
                "user": {"login": "owner", "type": "User"},
            }
            for i in range(1, 101)
        ]
        page2 = [
            {
                "number": 101,
                "title": "Spoofed tracking issue",
                "body": "- **Request ID:** `a7754c66-eb2e-43c3-adcc-f4681e5b4c9b`",
                "author_association": "NONE",
                "user": {"login": "random", "type": "User"},
            },
            {
                "number": 102,
                "title": "[Resident Question]: Real",
                "body": "- **Request ID:** `a7754c66-eb2e-43c3-adcc-f4681e5b4c9b`",
                "author_association": "NONE",
                "user": {"login": "japanhandbook-bot[bot]", "type": "Bot"},
            },
        ]
        responses = [
            FakeHttpResponse(json.dumps(page1).encode("utf-8")),
            FakeHttpResponse(json.dumps(page2).encode("utf-8")),
        ]
        with mock.patch("urllib.request.urlopen", side_effect=responses):
            found = question_pr_worker.github_find_existing_tracking_issue(
                "owner/repo", "tok", "a7754c66-eb2e-43c3-adcc-f4681e5b4c9b"
            )
        self.assertEqual(found, 102)

    def test_expand_user_path_resolves_tilde(self) -> None:
        with mock.patch.dict("os.environ", {"HOME": "/tmp/test-home"}):
            self.assertEqual(
                question_pr_worker.expand_user_path("~/Projects/japanhandbook"),
                Path("/tmp/test-home/Projects/japanhandbook"),
            )
            self.assertEqual(
                str(question_pr_worker.expand_user_path("~/.local/bin/agy")),
                "/tmp/test-home/.local/bin/agy",
            )

    def test_zh_quality_rejects_unnecessary_english_or_romaji_parentheticals(self) -> None:
        for bad in (
            "个人番号卡（Maina Card）与医保卡绑定指南",
            "个人编号卡（My Number Card）续期",
            "双人房贷（Pair Loan）与连带债务",
            "邮储银行（Yucho）可直接办理开户",
            "日本司法支援中心「法テラス」（Houterasu）咨询",
        ):
            errs: list[str] = []
            check_zh_quality.check_text("test.json", "title", bad, errs)
            self.assertTrue(
                any("unnecessary English/romaji parenthetical" in e for e in errs),
                f"Expected failure for {bad!r}, got {errs}",
            )

        for ok in (
            "日本外务省（MOFA）：免签国家与地区名单",
            "关东海牙认证（Apostille）与官方翻译",
            "太阳能发电额定功率（kW）与蓄电池容量（kWh）",
            "处方药品（Concerta）每日最大剂量限制",
            "国税厅（No. 1219）：住宅贷款税收抵免制度",
        ):
            errs = []
            check_zh_quality.check_text("test.json", "title", ok, errs)
            self.assertEqual(errs, [], f"Expected {ok!r} to pass cleanly, got {errs}")


import datetime as dt
import tempfile
from pathlib import Path as _DriftTestPath

_DRIFT_SCRIPTS_DIR = _DriftTestPath(__file__).resolve().parent
if str(_DRIFT_SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(_DRIFT_SCRIPTS_DIR))

import check_upstream_drift  # noqa: E402


class UpstreamDriftTests(unittest.TestCase):
    def test_html_utf8_and_cp932_decoding_and_nfkc(self) -> None:
        utf8_html = (
            "<html><head><script>var ignore='999%';</script></head><body>"
            "<p><span>17,920</span>円 令和８年 １０％</p>"
            "</body></html>"
        ).encode("utf-8")
        watch_utf8 = {
            "id": "test-utf8",
            "kind": "html_pattern",
            "title": "Test UTF-8",
            "authority": "JPS",
            "url": "https://www.nenkin.go.jp/example.html",
            "tools": ["take-home"],
            "param_refs": ["calculator_rules.json#take_home.years.2026.national_pension_monthly_yen"],
            "expected_substrings": ["17,920円", "令和8年", "10%"],
            "review_by": "2027-04-15",
        }
        res_utf8 = check_upstream_drift.evaluate_html_watch(
            watch_utf8, utf8_html, "text/html; charset=utf-8", dt.date(2026, 12, 17)
        )
        self.assertEqual(res_utf8["status"], "ok", res_utf8)

        sjis_html = (
            '<html><head><meta http-equiv="Content-Type" content="text/html; charset=Shift_JIS">'
            "</head><body><p>ふるさと納税 ２，０００円 20% ２割 ワンストップ特例</p></body></html>"
        ).encode("cp932")
        watch_sjis = {
            "id": "test-sjis",
            "kind": "html_pattern",
            "title": "Test SJIS",
            "authority": "MIC",
            "url": "https://www.soumu.go.jp/example.html",
            "tools": ["furusato"],
            "param_refs": ["calculator_rules.json#furusato.self_burden_yen"],
            "expected_substrings": ["2,000円", "20%", "2割", "ワンストップ"],
            "review_by": "2027-04-15",
        }
        res_sjis = check_upstream_drift.evaluate_html_watch(
            watch_sjis, sjis_html, None, dt.date(2026, 12, 17)
        )
        self.assertEqual(res_sjis["status"], "ok", res_sjis)

    def test_html_soft_404_missing_pattern_and_review_by(self) -> None:
        watch = {
            "id": "test-html-drift",
            "kind": "html_pattern",
            "title": "Test Drift",
            "authority": "JHF",
            "url": "https://www.jhf.go.jp/example.html",
            "tools": ["loan-finder"],
            "param_refs": ["loans_verified.json#schema_version"],
            "expected_substrings": ["フラット35", "グリーンリフォーム"],
            "review_by": "2026-12-31",
        }
        soft404_body = "<html><body><h1>お探しのページは見つかりませんでした。</h1></body></html>".encode(
            "utf-8"
        )
        res = check_upstream_drift.evaluate_html_watch(
            watch, soft404_body, "text/html", dt.date(2027, 1, 5)
        )
        self.assertEqual(res["status"], "drift")
        issue_types = {i["type"] for i in res["issues"]}
        self.assertEqual(issue_types, {"soft_404", "missing_pattern", "review_by_overdue"})

    def test_egov_revision_upcoming_enforcement_and_review_by(self) -> None:
        watch = {
            "id": "egov-test-act",
            "kind": "egov_law_revision",
            "title": "Test Tax Act",
            "law_id": "340AC0000000033",
            "authority": "e-Gov",
            "url": "https://laws.e-gov.go.jp/api/2/law_revisions/340AC0000000033",
            "tools": ["take-home"],
            "expected_current_revision_id": "340AC0000000033_20261201_508AC0000000012",
            "known_upcoming_revision_ids": ["340AC0000000033_20270101_508AC0000000012"],
            "review_by": "2026-12-31",
            "param_refs": ["calculator_rules.json#take_home.income_tax_brackets"],
        }
        clean_payload = {
            "revisions": [
                {
                    "law_revision_id": "340AC0000000033_20261201_508AC0000000012",
                    "current_revision_status": "CurrentEnforced",
                    "amendment_enforcement_date": "2026-12-01",
                    "amendment_law_title": "令和八年改正法",
                    "repeal_status": "None",
                },
                {
                    "law_revision_id": "340AC0000000033_20270101_508AC0000000012",
                    "current_revision_status": "UnEnforced",
                    "amendment_enforcement_date": "2027-01-01",
                    "amendment_law_title": "令和九年施行分",
                },
            ]
        }
        ok_res = check_upstream_drift.evaluate_egov_watch(
            watch, clean_payload, dt.date(2026, 12, 17)
        )
        self.assertEqual(ok_res["status"], "ok", ok_res)

        drifted_payload = {
            "revisions": [
                {
                    "law_revision_id": "340AC0000000033_20270101_509AC0000000001",
                    "current_revision_status": "CurrentEnforced",
                    "amendment_enforcement_date": "2027-01-01",
                    "amendment_law_title": "令和九年改正法",
                    "repeal_status": "None",
                },
                {
                    "law_revision_id": "340AC0000000033_20270101_508AC0000000012",
                    "current_revision_status": "UnEnforced",
                    "amendment_enforcement_date": "2027-01-01",
                    "amendment_law_title": "既知施行日到来",
                },
                {
                    "law_revision_id": "340AC0000000033_20270401_509AC0000000002",
                    "current_revision_status": "UnEnforced",
                    "amendment_enforcement_date": "2027-04-01",
                    "amendment_law_title": "新規公布改正",
                },
            ]
        }
        drift_res = check_upstream_drift.evaluate_egov_watch(
            watch, drifted_payload, dt.date(2027, 1, 2)
        )
        self.assertEqual(drift_res["status"], "drift")
        issue_types = {i["type"] for i in drift_res["issues"]}
        self.assertEqual(
            issue_types,
            {
                "current_revision_changed",
                "new_upcoming_amendment",
                "upcoming_revision_due",
                "review_by_overdue",
            },
        )

    def test_real_upstream_watches_offline_pass_and_invalid_ref_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            tmp = _DriftTestPath(tmpdir)
            json_out = tmp / "report.json"
            md_out = tmp / "report.md"
            rc = check_upstream_drift.main(
                [
                    "--offline",
                    "--today",
                    "2026-12-17",
                    "--json-out",
                    str(json_out),
                    "--markdown-out",
                    str(md_out),
                ]
            )
            self.assertEqual(rc, 0)
            report = json.loads(json_out.read_text(encoding="utf-8"))
            self.assertEqual(report["status"], "pass")
            self.assertEqual(report["offline_errors"], [])
            self.assertGreaterEqual(report["watches_checked"], 42)
            self.assertIn("Upstream Regulatory Drift Report", md_out.read_text(encoding="utf-8"))

            with self.assertRaises(ValueError):
                check_upstream_drift.resolve_param_ref(
                    check_upstream_drift.DATA_SOURCES_DIR,
                    "calculator_rules.json#take_home.nonexistent_field",
                )

            broken_cfg_dir = tmp / "broken"
            broken_cfg_dir.mkdir()
            (broken_cfg_dir / "calculator_rules.json").write_text(
                (check_upstream_drift.DATA_SOURCES_DIR / "calculator_rules.json").read_text(
                    encoding="utf-8"
                ),
                encoding="utf-8",
            )
            broken_watches = json.loads(
                check_upstream_drift.DEFAULT_CONFIG.read_text(encoding="utf-8")
            )
            broken_watches["watches"][2]["known_upcoming_revision_ids"].append(
                "332AC000000026_20270520_508AC0000000012"
            )
            broken_path = broken_cfg_dir / "upstream_watches.json"
            broken_path.write_text(json.dumps(broken_watches), encoding="utf-8")
            _, offline_errs = check_upstream_drift.validate_config_offline(
                broken_path, broken_cfg_dir
            )
            self.assertTrue(
                any("must start with '332AC0000000026_'" in err for err in offline_errs),
                f"Expected prefix mismatch error, got {offline_errs}",
            )

    def test_security_guards_charset_fallback_and_live_classification(self) -> None:
        from unittest import mock
        import urllib.error

        # Path traversal & bare-domain / userinfo / port rejection
        with self.assertRaises(ValueError):
            check_upstream_drift.resolve_param_ref(
                check_upstream_drift.DATA_SOURCES_DIR,
                "../Cargo.toml#package.name",
            )
        self.assertTrue(
            check_upstream_drift.is_authoritative_https_url("https://www.nta.go.jp/taxes/")
        )
        self.assertFalse(check_upstream_drift.is_authoritative_https_url("https://go.jp/taxes/"))
        self.assertFalse(
            check_upstream_drift.is_authoritative_https_url("https://user@www.nta.go.jp/taxes/")
        )
        self.assertFalse(
            check_upstream_drift.is_authoritative_https_url("https://www.nta.go.jp:8443/taxes/")
        )
        self.assertFalse(
            check_upstream_drift.is_authoritative_https_url("https://example.com/")
        )

        # Unknown charset does not raise LookupError and falls back safely
        body = "<html><meta charset='bogus-charset-xyz'><p>IMPORT CONFIRMATION 1 MONTH</p></html>".encode(
            "utf-8"
        )
        html_watch = {
            "id": "test-case-fold",
            "kind": "html_pattern",
            "title": "Case Fold + Fallback",
            "authority": "MHLW",
            "url": "https://www.mhlw.go.jp/example.html",
            "tools": ["medicine-checker"],
            "param_refs": ["medicine_import_rules.json#portals.mhlw_guide_url"],
            "expected_substrings": ["Import Confirmation", "1 month"],
            "review_by": "2027-06-30",
        }
        res_ok = check_upstream_drift.evaluate_html_watch(
            html_watch, body, "text/html; charset=bogus-charset-xyz", dt.date(2026, 12, 17)
        )
        self.assertEqual(res_ok["status"], "ok", res_ok)

        # SSRF / redirect / non-authoritative ValueError stays strict drift even without --strict-network
        with mock.patch.object(
            check_upstream_drift,
            "fetch_url_bytes",
            side_effect=ValueError("Blocked redirect to non-authoritative domain"),
        ):
            res_sec = check_upstream_drift.run_live_watch(
                html_watch, dt.date(2026, 12, 17), strict_network=False
            )
            self.assertEqual(res_sec["status"], "drift")
            self.assertEqual(res_sec["issues"][0]["type"], "security_or_redirect_error")

        # Transient HTTP 503 maps to network_warning by default and drift with --strict-network
        http_503 = urllib.error.HTTPError(
            html_watch["url"], 503, "Service Unavailable", None, None
        )
        with mock.patch.object(check_upstream_drift, "fetch_url_bytes", side_effect=http_503):
            res_warn = check_upstream_drift.run_live_watch(
                html_watch, dt.date(2026, 12, 17), strict_network=False
            )
            self.assertEqual(res_warn["status"], "network_warning")
            res_strict = check_upstream_drift.run_live_watch(
                html_watch, dt.date(2026, 12, 17), strict_network=True
            )
            self.assertEqual(res_strict["status"], "drift")


class CssHygieneTests(unittest.TestCase):
    def test_unused_css_candidates_warn_only_by_default_and_fail_with_flag(self) -> None:
        import contextlib
        import tempfile
        import check_css_hygiene

        self.assertEqual(check_css_hygiene.main([]), 0)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "web").mkdir()
            (root / "src").mkdir()
            (root / "web" / "tokens.css").write_text(":root { --ink: #111; }\n", encoding="utf-8")
            (root / "web" / "handbook.css").write_text(
                ".used-card { color: var(--ink); }\n"
                ".verdict-custom { color: var(--ink); }\n"
                ".stale-dead-selector { color: var(--ink); }\n",
                encoding="utf-8",
            )
            (root / "src" / "web_ui.rs").write_text(
                'pub fn card() -> &\'static str { r#"<div class="used-card"></div>"# }\n',
                encoding="utf-8",
            )
            with mock.patch.object(check_css_hygiene, "ROOT", root):
                out_default = io.StringIO()
                with contextlib.redirect_stdout(out_default):
                    rc_default = check_css_hygiene.main([])
                self.assertEqual(rc_default, 0)
                self.assertIn("WARN candidate unused CSS classes", out_default.getvalue())
                self.assertIn("stale-dead-selector", out_default.getvalue())
                self.assertNotIn("verdict-custom", out_default.getvalue())

                out_strict = io.StringIO()
                with contextlib.redirect_stdout(out_strict):
                    rc_strict = check_css_hygiene.main(["--fail-on-unused"])
                self.assertEqual(rc_strict, 1)


if __name__ == "__main__":
    unittest.main()
