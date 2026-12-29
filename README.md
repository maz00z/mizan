# mizan

> **Important Notice — Not a Fatwa · Not Financial Advice · Public-Data-Only**
>
> `mizan` is an open-source, deterministic, rules-as-code quantitative Shariah equity screening and income purification engine. Its outputs are **not a fatwa**, do not represent endorsement by any Shariah supervisory board, and are **not financial, investment, legal, or tax advice**. All screening operates solely on user-supplied public filing data (e.g., SEC EDGAR XBRL, ASX/SEDAR+ public disclosures)—with **zero** proprietary vendor scraping (no Yahoo Finance, no FMP). Always consult a qualified Shariah scholar and licensed professional advisor before acting.

## Why `mizan`?

Commercial Shariah screening apps act as opaque black boxes: one app marks a stock *Halal*, another marks it *Haram*, neither shows which footnote drove the result, and almost none tie purification back to your actual tax parcels and holding periods.

`mizan` replaces black-box verdicts with auditable, deterministic rules-as-code in Rust:

1. **Cross-Standard Divergence Matrix** — Evaluates every filing snapshot simultaneously across multiple Shariah standards (`AAOIFI SS 21`, `S&P Shariah`, `DJIM`, `FTSE Shariah`, `MSCI Islamic`) plus composable ethical overlays, highlighting exactly *where* and *why* methodologies agree or diverge (e.g., 30% vs. 33% debt caps, market-cap vs. total-assets denominators, and IFRS 16 / ASC 842 lease inclusion vs. exclusion).
2. **Footnote Provenance & Epistemic `DOUBTFUL` Discipline** — Every ratio rule links to an official standard edition and section locator (encoding numeric thresholds and citations without copying verbatim standard prose) and anchors both the rule manifest and filing snapshot with `BLAKE3` digests. Unverified disclosures (such as opaque cash/Treasury interest splits or ambiguous revenue lines) explicitly emit `DOUBTFUL` instead of silently passing.
3. **Exact Base-10 Per-Lot Purification + Native `lotkit` Integration** — Computes both **Dividend-Ratio** purification and **AAOIFI SS 21 Holding-Based** purification per tax lot using `rust_decimal::Decimal` (never `f64`), surfaces separate **Non-DGR obligation notes**, and reads [`lotkit`](https://github.com/maz00z/lotkit) `PortfolioState` JSON directly over stdin (`lotkit status --json | mizan purify`).
4. **Read-Only Local MCP Server** — Ships a zero-dependency, read-only JSON-RPC 2.0 stdio MCP server (`mizan mcp`) so AI agents can audit Divergence Matrices and purification schedules without touching mental math or mutating external state.

## Quickstart

### Build from Source

```bash
cargo build --release
```

### 1. Verify Rule Manifests & Print BLAKE3 Digests

```bash
cargo run -- verify-rules --rules-dir rules
```

### 2. Run the Divergence Matrix Across Standards

```bash
# Default IFRS-16 lease-inclusive policy
cargo run -- matrix \
  --snapshots examples/edgar_5_snapshots.json \
  --rules-dir rules

# Compare against lease-exclusive policy and ethical overlays
cargo run -- matrix \
  --snapshots examples/edgar_5_snapshots.json \
  --rules-dir rules \
  --overlays-dir overlays \
  --lease-policy exclusive
```

### 3. Explain Per-Rule Ratios, Footnote Provenance & Divergence

```bash
cargo run -- explain \
  --snapshots examples/edgar_5_snapshots.json \
  --ticker AAPL \
  --rules-dir rules
```

### 4. Screen a Single Snapshot (Markdown or JSON)

```bash
cargo run -- screen \
  --snapshot examples/edgar_5_snapshots.json \
  --rules-dir rules \
  --json
```

### 5. Per-Lot Purification Piped Directly from `lotkit`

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

Or pass explicit `LotPurificationInput` JSON (`--lots lots.json`) or pre-evaluated `StandardVerdict` JSON (`--verdicts verdicts.json`).

### 6. Import `hujja` v2 YAML Standards

```bash
cargo run -- import-hujja --file standard_hujja_v2.yaml --json
```

## Read-Only MCP Server (Antigravity, Claude Desktop, Cursor, Codex)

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

Exposed read-only tools:
- `mizan_screen_snapshot` — screen a single `FilingSnapshot` across configured standards and overlays.
- `mizan_compare_standards` — evaluate a batch of snapshots into a full cross-standard Divergence Matrix.
- `mizan_explain_divergence` — return per-rule observed ratios, thresholds, provenance locators, doubtful reasons, and BLAKE3 hashes for a ticker.
- `mizan_compute_purification` — compute per-lot Dividend-Ratio and AAOIFI SS 21 Holding-Based purification from explicit lots or `lotkit` `PortfolioState` JSON.

An agent skill is bundled at [`skills/mizan/SKILL.md`](skills/mizan/SKILL.md).

## Engineering Guarantees

- **Exact Base-10 Arithmetic:** All ratios, thresholds, hysteresis bands, FX conversions, and purification amounts use `rust_decimal::Decimal` — never `f64`.
- **Panic-Free Production Builds:** Every crate enforces `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]` and builds cleanly under `cargo clippy --workspace --all-targets -- -D warnings`.
- **Cryptographic Provenance:** Every evaluation anchors rule manifests and filing snapshots with `BLAKE3` digests.
- **100% Local & Offline Core:** The Rust engine and CLI make zero network requests and emit zero telemetry.

## Attribution & Interoperability

`mizan` acknowledges [`halhoulmhamed-droid/hujja`](https://github.com/halhoulmhamed-droid/hujja) (Apache-2.0) for pioneering structured documentary provenance concepts in open-source Islamic finance screening, and provides first-class `hujja` v2 YAML import interoperability via `mizan import-hujja`.

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
