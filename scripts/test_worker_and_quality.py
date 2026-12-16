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


if __name__ == "__main__":
    unittest.main()
