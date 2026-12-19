#!/usr/bin/env python3
"""Binary size, dependency count, duplicate-crate, and unsafe-allowlist guard for JapanHandbook.

Keeps JapanHandbook slim, fast, and auditable across every commit and PR:
1. Release binary size caps (japanhandbook-server & japanhandbook CLI).
2. Direct [dependencies] cap and total Cargo.lock package cap.
3. Zero duplicate crate versions (`cargo tree --duplicates`).
4. Strict `unsafe` FFI allowlist (only `src/crypto.rs` and `src/main.rs`).
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Tight binary size budgets; bump explicitly in a PR only with justification.
MAX_SERVER_BYTES = int(6.0 * 1024 * 1024)  # 6.0 MiB (currently ~5.0 MiB incl. 1.4 MiB embedded JSON)
MAX_CLI_BYTES = int(5.0 * 1024 * 1024)     # 5.0 MiB (currently ~4.0 MiB incl. 1.4 MiB embedded JSON)
MAX_DIRECT_DEPS = 6                        # Currently 5
MAX_LOCKED_PACKAGES = 60                   # Currently 50
ALLOWED_UNSAFE_FILES = {"src/crypto.rs", "src/main.rs"}

UNSAFE_BLOCK_RE = re.compile(r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b)")


def count_direct_deps(cargo_toml: Path) -> int:
    in_deps = False
    count = 0
    for raw in cargo_toml.read_text(encoding="utf-8").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("["):
            in_deps = line == "[dependencies]"
            continue
        if in_deps and "=" in line:
            count += 1
    return count


def count_locked_packages(cargo_lock: Path) -> int:
    return sum(
        1
        for line in cargo_lock.read_text(encoding="utf-8").splitlines()
        if line.strip() == "[[package]]"
    )


def check_unsafe_allowlist(root: Path) -> list[str]:
    violations: list[str] = []
    for rs in sorted((root / "src").rglob("*.rs")):
        rel = str(rs.relative_to(root))
        if rel in ALLOWED_UNSAFE_FILES:
            continue
        text = rs.read_text(encoding="utf-8")
        for idx, line in enumerate(text.splitlines(), start=1):
            code = line.split("//", 1)[0]
            if UNSAFE_BLOCK_RE.search(code):
                violations.append(f"{rel}:{idx}: unexpected `unsafe` outside FFI allowlist")
    return violations


def check_cargo_duplicates(root: Path) -> list[str]:
    offline = os.environ.get(
        "JAPANHANDBOOK_CARGO_OFFLINE",
        os.environ.get("JAPANPASS_CARGO_OFFLINE", "--offline"),
    )
    cmd = ["cargo", "tree", "--manifest-path", str(root / "Cargo.toml")]
    if offline:
        cmd.append(offline)
    cmd.append("--duplicates")
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        return [f"cargo tree --duplicates failed: {proc.stderr.strip()}"]
    lines = [ln for ln in proc.stdout.splitlines() if ln.strip()]
    if lines:
        return [f"Duplicate crates found in Cargo.lock:\n" + "\n".join(lines[:20])]
    return []


def fmt_mib(n: int) -> str:
    return f"{n / (1024 * 1024):.2f} MiB"


def main() -> int:
    errors: list[str] = []
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or (ROOT / "target"))
    server_bin = target_dir / "release" / "japanhandbook-server"
    cli_bin = target_dir / "release" / "japanhandbook"

    if not server_bin.is_file() or not cli_bin.is_file():
        errors.append(
            f"Release binaries missing under {target_dir / 'release'} "
            "(run `cargo build --release --locked --bins` first)"
        )
        server_size = 0
        cli_size = 0
    else:
        server_size = server_bin.stat().st_size
        cli_size = cli_bin.stat().st_size
        if server_size > MAX_SERVER_BYTES:
            errors.append(
                f"japanhandbook-server size {fmt_mib(server_size)} exceeds budget {fmt_mib(MAX_SERVER_BYTES)}"
            )
        if cli_size > MAX_CLI_BYTES:
            errors.append(
                f"japanhandbook CLI size {fmt_mib(cli_size)} exceeds budget {fmt_mib(MAX_CLI_BYTES)}"
            )

    direct_deps = count_direct_deps(ROOT / "Cargo.toml")
    if direct_deps > MAX_DIRECT_DEPS:
        errors.append(f"Direct dependencies ({direct_deps}) exceed cap ({MAX_DIRECT_DEPS})")

    locked_pkgs = count_locked_packages(ROOT / "Cargo.lock")
    if locked_pkgs > MAX_LOCKED_PACKAGES:
        errors.append(f"Cargo.lock packages ({locked_pkgs}) exceed cap ({MAX_LOCKED_PACKAGES})")

    errors.extend(check_unsafe_allowlist(ROOT))
    errors.extend(check_cargo_duplicates(ROOT))

    if errors:
        for e in errors:
            print(f"[BINARY HEALTH FAIL] {e}", file=sys.stderr)
        return 1

    print(
        f"OK  Binary health passed: server={fmt_mib(server_size)} (cap {fmt_mib(MAX_SERVER_BYTES)}), "
        f"cli={fmt_mib(cli_size)} (cap {fmt_mib(MAX_CLI_BYTES)}), "
        f"deps={direct_deps}/{MAX_DIRECT_DEPS}, locked_pkgs={locked_pkgs}/{MAX_LOCKED_PACKAGES}, "
        f"duplicates=0, unsafe=FFI-only."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
