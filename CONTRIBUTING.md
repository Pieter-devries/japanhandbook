# Contributing to JapanHandbook

Thank you for helping make everyday life in Japan clearer and safer for foreign residents!

## Dual License Terms (Code vs. Civic Content)

JapanHandbook uses a dual open-source license so both the Pure-Rust platform and the civic knowledge base stay permanently open and reusable:

| Contribution Area | Paths | License |
| :--- | :--- | :--- |
| **Software & Infrastructure** | `src/`, `tests/`, `web/`, `scripts/`, `ops/`, `k8s/`, `Cargo.toml`, `Dockerfile` | **Apache License 2.0** ([`LICENSE`](./LICENSE)) |
| **Civic Content & Translations** | `guides/`, `areas/`, `packets/`, `data_sources/`, `translations/` | **CC BY-SA 4.0** ([`LICENSE-CONTENT`](./LICENSE-CONTENT)) |

By submitting a Pull Request on GitHub, opening an issue with suggested content, or submitting an edit proposal through the JapanHandbook web interface (`/contribute`), you confirm that you have the right to contribute the material and agree to license:

- **Code, CSS, tests, scripts, and deployment files** under the **Apache License, Version 2.0** (including its explicit patent license grant).
- **Guides, ward hubs, counter packets, civic datasets, and translations** under **Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)**.

## Non-Negotiable Engineering & Editorial Standards

1. **100% Pure Rust & Zero Browser JavaScript**: Never introduce `.js`, `.mjs`, `.cjs`, `.ts`, `.tsx`, `.jsx`, `.html`, `package.json`, or Node/npm tooling anywhere in the repository. All UI is server-rendered in Rust (`src/web_ui*.rs`) under `Content-Security-Policy: script-src 'none'`, styled with pure CSS (`web/tokens.css`, `web/handbook.css`).
2. **Primary Citations Only (Zero Hallucination)**: Every factual rule, statutory deadline, tax threshold, or ward procedure in `guides/`, `areas/`, `packets/`, and `data_sources/` must cite live-verified official `.go.jp`, `.lg.jp`, municipal, or primary statutory/lender URLs. Never invent URLs, APRs, or deadlines.
3. **Zero PII & Strict My Number Prohibition**: Never submit or commit personal names, emails, phone numbers, home addresses, vendor names, secrets, or 12-digit Japanese My Numbers (`個人番号`).
4. **Tests & Quality Gates**: Before opening a Pull Request, run the full local gate:

```bash
./scripts/dev.sh gate
```

When editing or adding content files (`guides/`, `areas/`, `packets/`, `data_sources/`), also run live citation verification:

```bash
python3 scripts/check_live_links.py <changed-files>
```

5. **PR Governance**: Every Pull Request must reference a GitHub Issue (`Closes #N` / `Fixes #N` / `Refs #N`), update `docs/DESIGN.md` (or a spec under `docs/designs/`) when changing architecture or features, and add a concise note under `## [Unreleased]` in `CHANGELOG.md`.

## Disclaimer

JapanHandbook provides general civic information compiled from official Japanese public sources and does not provide legal, tax, immigration, financial, or medical advice.
