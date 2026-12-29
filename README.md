# mizan

**Auditable, public-data-only rules-as-code Shariah equity screening engine, Divergence Matrix, and per-lot purification CLI in Rust (+ read-only MCP).**

[![CI](https://github.com/maz00z/mizan/actions/workflows/ci.yml/badge.svg)](https://github.com/maz00z/mizan/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/maz00z/mizan?label=release)](https://github.com/maz00z/mizan/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

> **Not a Fatwa · Not Financial Advice · Public-Data-Only.** `mizan` mechanically applies versioned quantitative rules to user-supplied public filings (SEC EDGAR XBRL, ASX/public disclosures) with zero proprietary vendor scraping (no Yahoo Finance, no FMP). Always consult a qualified Shariah scholar and licensed advisor before acting.

> **Live Matrix, REST API & Remote MCP:** Browse the 32-company SEC EDGAR Divergence Matrix at **[mizan.mazen.au](https://mizan.mazen.au)** · Remote read-only MCP endpoint: **`https://mizan.mazen.au/mcp`** (`POST` JSON-RPC 2.0) · OpenAPI 3.1 schema: **[`https://mizan.mazen.au/openapi.json`](https://mizan.mazen.au/openapi.json)**.

### Instant Proof (Live SEC EDGAR 5-Ticker Divergence Matrix)

```bash
mizan matrix --snapshots examples/edgar_5_snapshots.json --rules-dir rules
```

| Ticker | Company | Period | `AAOIFI_SS21_59` | `DJIM_SPDJI_2026_02` | Agreement / Divergence |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `AAPL` | Apple Inc. | FY2026 | `COMPLIANT` (debt 2.70%) | `COMPLIANT` (leverage 2.70%) | **AGREE** — compliant |
| `GOOGL` | Alphabet Inc. | FY2025 | **`DOUBTFUL`** (cash/mcap 5.51%) | `COMPLIANT` (leverage 2.80%) | **DIVERGE** — unverified `treasury_cash_footnote` |
| `MSFT` | Microsoft Corp. | FY2026 | `COMPLIANT` (debt 1.98%) | `COMPLIANT` (leverage 1.98%) | **AGREE** — compliant |
| `JNJ` | Johnson & Johnson | FY2025 | **`DOUBTFUL`** (cash/mcap 5.29%) | `COMPLIANT` (leverage 12.98%) | **DIVERGE** — unverified `treasury_cash_footnote` |
| `TSLA` | Tesla, Inc. | FY2025 | **`DOUBTFUL`** (cash/mcap 5.18%) | `COMPLIANT` (leverage 1.71%) | **DIVERGE** — unverified `treasury_cash_footnote` |

---

## 60-Second Quickstart (No Rust Toolchain Needed)

Download a prebuilt single binary for **Linux (`x86_64`)**, **macOS (`arm64`)**, or **Windows (`x86_64`)** from [GitHub Releases](https://github.com/maz00z/mizan/releases/latest) (verified against `SHA256SUMS.txt`), or build from source with `cargo build --release`.

```bash
# 1. Verify all YAML rule manifests and print BLAKE3 provenance digests
mizan verify-rules --rules-dir rules

# 2. Inspect exact ratios, PDF locators, and why GOOGL is flagged DOUBTFUL
mizan explain --snapshots examples/edgar_5_snapshots.json --ticker GOOGL --rules-dir rules

# 3. Compare IFRS-16 lease-inclusive vs. lease-exclusive debt ratios + ethical overlays
mizan matrix --snapshots examples/edgar_5_snapshots.json --rules-dir rules --overlays-dir overlays --lease-policy exclusive
```

---

## Why `mizan` vs. Black-Box Screeners?

| Capability | Commercial Apps (`$100–$200/yr`) | `mizan` (`$0`, Apache-2.0) |
| :--- | :---: | :---: |
| One verdict per standard (**Divergence Matrix**, never merged) | Single black-box badge | **Yes** (`AAOIFI SS 21/59`, `DJIM Feb 2026`, extensible YAML) |
| Explicit `DOUBTFUL` epistemic state on unverified cash/Treasury footnotes | Silently guessed | **Yes** (`treasury_cash_footnote` + interest double-count guard) |
| IFRS-16 / ASC 842 lease toggle (`--lease-policy inclusive\|exclusive`) | Hidden | **Yes** (exact `rust_decimal` AST supporting `sub`/`clamp_min`) |
| Composable user overlays (ASX LIC exclusion, custom ethics) kept separate from standards | Mixed or absent | **Yes** (`overlays/` evaluated in separate `overlay_verdicts` block) |
| Per-lot Dividend-Ratio + AAOIFI SS 21 Holding-Based purification | Rough estimate | **Yes** — pipes directly off [`lotkit`](https://github.com/maz00z/lotkit) JSON parcels |

---

## Composing `lotkit` + `mizan` for Per-Lot Purification

AAOIFI SS 21 holding-based purification requires exact share-day weights across DRPs, splits, and partial sales. `mizan purify` reads [`lotkit`](https://github.com/maz00z/lotkit) `PortfolioState` JSON directly over stdin:

```bash
lotkit status --events portfolio.jsonl --json | \
  mizan purify \
    --snapshots examples/edgar_5_snapshots.json \
    --rules-dir rules \
    --fy FY2025-26 \
    --dividends dividends_fy26.json \
    --method both \
    --base-currency AUD
```

---

<details>
<summary><strong>More CLI Commands (Single Snapshot, hujja v2 Import, Python EDGAR/ASX Adapters)</strong></summary>

```bash
# Screen a single snapshot as JSON
mizan screen --snapshot examples/edgar_5_snapshots.json --rules-dir rules --json

# Import a halhoulmhamed-droid/hujja v2.0.0 YAML standard into mizan format
mizan import-hujja --file standard_hujja_v2.yaml --json

# Refresh live SEC EDGAR XBRL snapshots (public-domain data.sec.gov + BYOD market caps)
cd adapters && uv run python -m mizan_adapters.edgar_xbrl --byod ../examples/byod_market_caps.json --out ../examples/edgar_5_snapshots.json
```

</details>

<details>
<summary><strong>Read-Only Stdio MCP Server & Agent Skill</strong></summary>

`mizan mcp` exposes a read-only, line-delimited JSON-RPC 2.0 stdio MCP server (`protocolVersion: "2024-11-05"`):

```json
{
  "mcpServers": {
    "mizan": {
      "command": "mizan",
      "args": ["mcp"]
    }
  }
}
```

Tools exposed (read-only): `mizan_screen_snapshot`, `mizan_compare_standards`, `mizan_explain_divergence`, `mizan_compute_purification`. Bundled agent skill: [`skills/mizan/SKILL.md`](skills/mizan/SKILL.md).

</details>

## Verification & Attribution

- **Exact Base-10 Arithmetic & Invariants:** `rust_decimal::Decimal` everywhere, `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]`, `cargo clippy --workspace --all-targets -- -D warnings`, `proptest` invariants in [`crates/mizan-core/tests/invariants.rs`](crates/mizan-core/tests/invariants.rs), and `pyright` strict + `ruff` + `pytest` on [`adapters/`](adapters/).
- **Attribution:** `mizan` acknowledges [`halhoulmhamed-droid/hujja`](https://github.com/halhoulmhamed-droid/hujja) (Apache-2.0) for pioneering structured documentary provenance concepts in open-source Islamic finance screening, and ships first-class `hujja` v2 YAML import interoperability (`mizan import-hujja`).

## License

[Apache License, Version 2.0](LICENSE) · See [CHANGELOG.md](CHANGELOG.md) and [CONTRIBUTING.md](CONTRIBUTING.md).
