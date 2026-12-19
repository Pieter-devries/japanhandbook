#!/usr/bin/env python3
"""Live HTTP link checker for JapanHandbook JSON content files (zero dependencies).

Fails (exit code 1) only on genuine dead links (HTTP 404/410) or invalid URLs.
Temporary maintenance (503) or gov WAF bot-blocks (403) are printed as warnings.
"""

from __future__ import annotations

import concurrent.futures
import ipaddress
import json
import re
import socket
import ssl
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)
MAX_LINK_RESPONSE_BYTES = 64 * 1024
MAX_REDIRECTS = 5


def validate_public_https_url(url: str) -> None:
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme.lower() != "https":
        raise ValueError(f"Only https:// citation URLs are permitted: {url}")
    if parsed.username or parsed.password or not parsed.hostname:
        raise ValueError(f"Malformed or credential-bearing URL: {url}")
    host = parsed.hostname.rstrip(".")
    port = parsed.port or 443
    try:
        ip_obj = ipaddress.ip_address(host)
        if not ip_obj.is_global:
            raise ValueError(f"Blocked non-public IP literal in URL: {url}")
        return
    except ValueError as err:
        if "Blocked non-public" in str(err):
            raise
    infos = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
    if not infos:
        raise ValueError(f"Could not resolve host for URL: {url}")
    for _, _, _, _, sockaddr in infos:
        addr = sockaddr[0].split("%", 1)[0]
        ip_obj = ipaddress.ip_address(addr)
        if not ip_obj.is_global:
            raise ValueError(f"Blocked non-public resolved IP ({addr}) for {url}")


class SafeRedirectHandler(urllib.request.HTTPRedirectHandler):
    max_redirections = MAX_REDIRECTS

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        resolved = urllib.parse.urljoin(req.full_url, newurl)
        validate_public_https_url(resolved)
        return super().redirect_request(req, fp, code, msg, headers, resolved)


PROSE_URL_RE = re.compile(r"""https?://[^\s<>"'()\]】）」`。、]+""", re.IGNORECASE)


def extract_urls(obj: object, out: set[str]) -> None:
    if isinstance(obj, dict):
        for k, v in obj.items():
            if k in ("url", "source_url") and isinstance(v, str) and v.startswith("http"):
                out.add(v.strip())
            else:
                extract_urls(v, out)
    elif isinstance(obj, list):
        for item in obj:
            extract_urls(item, out)
    elif isinstance(obj, str):
        for m in PROSE_URL_RE.findall(obj):
            cleaned = m.rstrip(".,;:!?)。、")
            if cleaned:
                out.add(cleaned)


def probe_url(url: str, timeout: float = 12.0) -> tuple[str, int | None, str]:
    try:
        validate_public_https_url(url)
    except Exception as e:
        return url, None, f"Blocked URL: {e}"

    ctx = ssl.create_default_context()
    opener = urllib.request.build_opener(
        SafeRedirectHandler(),
        urllib.request.HTTPSHandler(context=ctx),
    )
    req = urllib.request.Request(
        url,
        headers={
            "User-Agent": USER_AGENT,
            "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            "Accept-Language": "ja,en-US;q=0.9,en;q=0.8",
        },
        method="GET",
    )
    try:
        with opener.open(req, timeout=timeout) as resp:
            _ = resp.read(MAX_LINK_RESPONSE_BYTES)
            return url, resp.status, "OK"
    except urllib.error.HTTPError as e:
        return url, e.code, f"HTTP {e.code}"
    except Exception as e:
        return url, None, str(e)


def main(argv: list[str]) -> int:
    if not argv:
        print("Usage: check_live_links.py <file1.json> [file2.json ...]", file=sys.stderr)
        return 2

    file_urls: dict[str, set[str]] = {}
    all_urls: set[str] = set()
    for arg in argv:
        p = Path(arg)
        if not p.is_file():
            continue
        data = json.loads(p.read_text(encoding="utf-8"))
        urls: set[str] = set()
        extract_urls(data, urls)
        file_urls[arg] = urls
        all_urls.update(urls)

    if not all_urls:
        print("No URLs found to check.")
        return 0

    dead: list[tuple[str, str]] = []
    warnings: list[tuple[str, str]] = []
    ok_count = 0

    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        for url, status, detail in pool.map(probe_url, sorted(all_urls)):
            if status is not None and 200 <= status < 400:
                ok_count += 1
            elif status in (404, 410):
                dead.append((url, detail))
            else:
                warnings.append((url, detail))

    print(
        f"Checked {len(all_urls)} unique URLs across {len(file_urls)} file(s): "
        f"{ok_count} OK, {len(warnings)} warning(s), {len(dead)} dead (404/410)."
    )
    for url, detail in warnings:
        print(f"  [WARN] {detail}: {url}")
    for url, detail in dead:
        print(f"  [DEAD] {detail}: {url}", file=sys.stderr)

    return 1 if dead else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
