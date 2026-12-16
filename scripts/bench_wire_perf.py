#!/usr/bin/env python3
"""Wire-bytes & latency hillclimb benchmark for JapanHandbook.

Starts the compiled release server on an ephemeral localhost port (or targets --url)
and measures exact bytes over the wire (with Accept-Encoding: gzip), raw decoded bytes,
Content-Encoding, Cache-Control, ETag 304 behavior, and median/p95 keep-alive latency.
"""

from __future__ import annotations

import argparse
import gzip
import http.client
import json
import os
import socket
import statistics
import subprocess
import tempfile
import time
import urllib.parse
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent

ROUTES = [
    ("Home (/)", "/"),
    ("Guides index (/guides)", "/guides"),
    ("Kansai guide (/guides/moving-living-kansai-osaka-kyoto-kobe)", "/guides/moving-living-kansai-osaka-kyoto-kobe"),
    ("Area compare (Osaka/Kyoto/Kobe)", "/areas/compare?areas=osaka-shi,kyoto-shi,kobe-shi"),
    ("Take-home calc (¥8M Osaka)", "/tools/take-home?annual_gross_yen=8000000&prefecture=osaka"),
    ("AI Agent fact (/api/v1/agent/fact)", "/api/v1/agent/fact?q=Osaka+moving+first+14+days&format=md"),
    ("Tokens CSS (/tokens.css)", "/tokens.css"),
    ("Handbook CSS (/handbook.css)", "/handbook.css"),
    ("Sitemap XML (/sitemap.xml)", "/sitemap.xml"),
    ("Agent index (/llms.txt)", "/llms.txt"),
]


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def fetch_raw(host: str, port: int, path: str, headers: dict[str, str]) -> tuple[int, dict[str, str], bytes, float]:
    t0 = time.perf_counter()
    conn = http.client.HTTPConnection(host, port, timeout=10)
    try:
        conn.request("GET", path, headers=headers)
        resp = conn.getresponse()
        body = resp.read()
        dt_ms = (time.perf_counter() - t0) * 1000.0
        hdrs = {k.lower(): v for k, v in resp.getheaders()}
        return resp.status, hdrs, body, dt_ms
    finally:
        conn.close()


def bench_target(host: str, port: int, iters: int) -> dict[str, Any]:
    results: list[dict[str, Any]] = []
    total_wire = 0
    total_raw = 0
    cold_first_load_wire = 0
    cold_first_load_raw = 0

    for label, path in ROUTES:
        st, hdrs, wire_body, _ = fetch_raw(host, port, path, {"Accept-Encoding": "gzip"})
        enc = hdrs.get("content-encoding", "identity")
        if enc == "gzip":
            decoded = gzip.decompress(wire_body)
        else:
            decoded = wire_body

        # Keep-alive latency loop
        times_ms: list[float] = []
        conn = http.client.HTTPConnection(host, port, timeout=10)
        try:
            for _ in range(iters):
                t0 = time.perf_counter()
                conn.request("GET", path, headers={"Accept-Encoding": "gzip", "Connection": "keep-alive"})
                r = conn.getresponse()
                _ = r.read()
                times_ms.append((time.perf_counter() - t0) * 1000.0)
        finally:
            conn.close()

        etag = hdrs.get("etag", "")
        st304 = 0
        if etag:
            st304, _, body304, _ = fetch_raw(
                host, port, path, {"Accept-Encoding": "gzip", "If-None-Match": etag}
            )
            if len(body304) != 0:
                st304 = -1

        p50 = round(statistics.median(times_ms), 2)
        p95 = round(sorted(times_ms)[max(0, int(len(times_ms) * 0.95) - 1)], 2)
        wire_len = len(wire_body)
        raw_len = len(decoded)
        total_wire += wire_len
        total_raw += raw_len
        if path in ("/", "/tokens.css", "/handbook.css"):
            cold_first_load_wire += wire_len
            cold_first_load_raw += raw_len

        results.append(
            {
                "label": label,
                "path": path,
                "status": st,
                "encoding": enc,
                "wire_bytes": wire_len,
                "raw_bytes": raw_len,
                "savings_pct": round((1.0 - wire_len / raw_len) * 100.0, 1) if raw_len else 0.0,
                "p50_ms": p50,
                "p95_ms": p95,
                "etag_304": st304,
                "cache_control": hdrs.get("cache-control", ""),
                "vary": hdrs.get("vary", ""),
            }
        )

    return {
        "total_wire_bytes": total_wire,
        "total_raw_bytes": total_raw,
        "cold_first_load_wire_bytes": cold_first_load_wire,
        "cold_first_load_raw_bytes": cold_first_load_raw,
        "routes": results,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Benchmark JapanHandbook bytes over wire & latency.")
    parser.add_argument("--iters", type=int, default=15, help="Keep-alive iterations per route")
    parser.add_argument("--label", default="run", help="Label for this hillclimb round")
    parser.add_argument("--save", help="Optional JSON file path to save benchmark snapshot")
    args = parser.parse_args()

    target_dir = Path(os.environ.get("CARGO_TARGET_DIR") or (ROOT / "target"))
    bin_path = target_dir / "release" / "japanhandbook-server"
    subprocess.run(
        ["cargo", "build", "--release", "--locked", "--offline", "--bin", "japanhandbook-server"],
        cwd=ROOT,
        stdout=subprocess.DEVNULL,
        check=True,
    )

    port = pick_free_port()
    with tempfile.TemporaryDirectory(prefix="japanhandbook_bench_") as tmpdir:
        env = os.environ.copy()
        env["HOST"] = "127.0.0.1"
        env["PORT"] = str(port)
        env["DATA_DIR"] = tmpdir
        env["CONTENT_DIR"] = str(ROOT)
        env["RATE_LIMIT_MAX_REQUESTS"] = "5000"
        env["LOG_LEVEL"] = "error"
        proc = subprocess.Popen(
            [str(bin_path)],
            cwd=ROOT,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            deadline = time.time() + 10.0
            while time.time() < deadline:
                try:
                    st, _, _, _ = fetch_raw("127.0.0.1", port, "/health", {})
                    if st == 200:
                        break
                except Exception:
                    time.sleep(0.1)
            report = bench_target("127.0.0.1", port, args.iters)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()

    report["label"] = args.label
    print(f"\n=== JapanHandbook Wire & Latency Benchmark [{args.label}] ===")
    print(
        f"Cold 1st-load (/ + tokens.css + handbook.css): "
        f"{report['cold_first_load_wire_bytes']:,} B wire "
        f"({report['cold_first_load_raw_bytes']:,} B raw)"
    )
    print(
        f"All 10 routes sum: {report['total_wire_bytes']:,} B wire "
        f"({report['total_raw_bytes']:,} B raw)"
    )
    print(f"\n{'Route':<46} {'Enc':<9} {'Wire B':>9} {'Raw B':>9} {'p50 ms':>7} {'304':>4}")
    print("-" * 92)
    for r in report["routes"]:
        print(
            f"{r['label'][:45]:<46} {r['encoding']:<9} {r['wire_bytes']:>9,} {r['raw_bytes']:>9,} {r['p50_ms']:>7.2f} {r['etag_304']:>4}"
        )

    if args.save:
        Path(args.save).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
