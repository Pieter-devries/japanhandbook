#!/usr/bin/env python3
"""Non-decreasing Rust test & assertion metric guard for JapanHandbook.

Counts `#[test]` functions, `assert*!` macros, and verified content files (`guides/`,
`areas/`, `packets/`), and fails if counts drop relative to a saved baseline or HEAD.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEST_ATTR_RE = re.compile(r"#\[\s*(?:tokio::)?test\b")
ASSERT_RE = re.compile(r"\bassert(?:_eq|_ne)?!\s*\(")


def scan_rust_tree(root: Path) -> dict[str, int]:
    test_count = 0
    assertion_count = 0
    test_files = 0
    for folder in (root / "src", root / "tests"):
        if not folder.is_dir():
            continue
        for rs in sorted(folder.rglob("*.rs")):
            text = rs.read_text(encoding="utf-8")
            t = len(TEST_ATTR_RE.findall(text))
            a = len(ASSERT_RE.findall(text))
            if t > 0:
                test_files += 1
            test_count += t
            assertion_count += a

    guides = len(list((root / "guides").rglob("*.json"))) if (root / "guides").is_dir() else 0
    areas = len(list((root / "areas").glob("*.json"))) if (root / "areas").is_dir() else 0
    packets = len(list((root / "packets").glob("*.json"))) if (root / "packets").is_dir() else 0
    return {
        "test_files": test_files,
        "rust_tests": test_count,
        "assertions": assertion_count,
        "guides": guides,
        "areas": areas,
        "packets": packets,
    }


def scan_git_head(root: Path) -> dict[str, int] | None:
    proc = subprocess.run(
        ["git", "-C", str(root), "ls-tree", "-r", "--name-only", "HEAD"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    test_count = 0
    assertion_count = 0
    guides = 0
    areas = 0
    packets = 0
    for rel in proc.stdout.splitlines():
        if rel.startswith("guides/") and rel.endswith(".json"):
            guides += 1
        elif rel.startswith("areas/") and rel.endswith(".json"):
            areas += 1
        elif rel.startswith("packets/") and rel.endswith(".json"):
            packets += 1
        elif (rel.startswith("src/") or rel.startswith("tests/")) and rel.endswith(".rs"):
            show = subprocess.run(
                ["git", "-C", str(root), "show", f"HEAD:{rel}"],
                capture_output=True,
                text=True,
                check=False,
            )
            if show.returncode == 0:
                test_count += len(TEST_ATTR_RE.findall(show.stdout))
                assertion_count += len(ASSERT_RE.findall(show.stdout))
    return {
        "rust_tests": test_count,
        "assertions": assertion_count,
        "guides": guides,
        "areas": areas,
        "packets": packets,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="JapanHandbook non-decreasing test & content guard")
    parser.add_argument("--save-baseline", type=Path, default=None)
    parser.add_argument("--baseline-file", type=Path, default=None)
    args = parser.parse_args()

    cur = scan_rust_tree(ROOT)
    if args.save_baseline:
        args.save_baseline.write_text(json.dumps(cur, indent=2) + "\n", encoding="utf-8")
        print(f"Saved baseline metrics to {args.save_baseline}: {cur}")
        return 0

    baseline: dict[str, int] | None = None
    source = "HEAD"
    if args.baseline_file and args.baseline_file.is_file():
        baseline = json.loads(args.baseline_file.read_text(encoding="utf-8"))
        source = str(args.baseline_file)
    else:
        baseline = scan_git_head(ROOT)

    print(
        f"OK  Metrics: rust_tests={cur['rust_tests']}, assertions={cur['assertions']}, "
        f"guides={cur['guides']}, areas={cur['areas']}, packets={cur['packets']}"
    )

    if baseline:
        regressions = []
        for key in ("rust_tests", "assertions", "guides", "areas", "packets"):
            if cur[key] < baseline.get(key, 0):
                regressions.append(f"{key} dropped ({baseline[key]} -> {cur[key]})")
        if regressions:
            print(
                f"[TEST METRICS FAIL vs {source}] " + "; ".join(regressions),
                file=sys.stderr,
            )
            return 1

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
