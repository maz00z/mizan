---
name: mizan
description: Auditable, public-data-only rules-as-code Shariah equity screening engine, cross-standard Divergence Matrix, per-lot purification calculator (with native lotkit integration), and read-only stdio MCP server. Use whenever evaluating equities against Shariah standards (AAOIFI SS 21, S&P, DJIM, FTSE, MSCI), comparing standard divergences, auditing IFRS-16 lease or cash/Treasury footnotes, or computing per-lot dividend vs AAOIFI holding-based purification.
---

# mizan — Auditable Shariah Screening & Per-Lot Purification Engine

Never compute Shariah financial ratios, cross-standard verdicts, IFRS-16 lease sensitivity, or per-lot income purification in LLM prose or floating-point scripts. Delegate all screening and purification math to `mizan` (exact `rust_decimal::Decimal` base-10 arithmetic, BLAKE3-anchored rule manifests and filing snapshots) via CLI or its read-only stdio MCP server.

## Epistemic & Legal Discipline (Mandatory)

1. **Not a Fatwa / Not Investment Advice:** Always state clearly that `mizan` produces deterministic quantitative screening and purification calculations from public filings—it is **not a fatwa**, not a Shariah supervisory board endorsement, and not licensed financial or tax advice.
2. **Respect `DOUBTFUL` Verdicts:** Never coerce a `DOUBTFUL` verdict into `COMPLIANT`. When `mizan` flags `DOUBTFUL` (missing disclosure, unverified interest-bearing cash/Treasury split, ambiguous revenue breakdown, or unverified lease footnote), surface the exact `doubtful_reasons` and recommend inspecting the primary filing footnotes or consulting a qualified scholar.
3. **Never Fabricate Missing Filing Facts:** If a `FilingSnapshot` omits a required balance-sheet or income-statement field, or leaves an `unverified_flags` marker, do not invent numbers or scrape restricted/proprietary feeds (zero proprietary vendor scraping). Source facts strictly from primary public filings (SEC EDGAR XBRL, ASX/SEDAR+ announcements, annual report footnotes).
4. **Separate Non-DGR Purification from Tax Deductions:** Shariah income purification is a religious cleansing obligation—distinct from tax-deductible DGR charitable donations. Always surface the `non_dgr_obligation_note` alongside totals.

## Core Workflows

### 1. Verify Rule Manifests First

Anchor rule integrity and BLAKE3 digests before reporting any screening results:

```bash
mizan verify-rules --rules-dir rules
```

### 2. Run the Cross-Standard Divergence Matrix

Evaluate one or more filing snapshots across every standard YAML simultaneously (`AAOIFI SS 21`, `S&P`, `DJIM`, `FTSE`, `MSCI`) plus optional ethical overlays:

```bash
mizan matrix \
  --snapshots examples/edgar_5_snapshots.json \
  --rules-dir rules \
  --overlays-dir overlays \
  --lease-policy inclusive
```

Compare **IFRS 16 / ASC 842 operating lease sensitivity** explicitly by running both `--lease-policy inclusive` and `--lease-policy exclusive` whenever a company's debt ratio sits near 30%–33% (e.g., cloud, retail, airline, or semiconductor fabrication leases).

### 3. Audit Footnote Provenance & Explain Divergence

When standards disagree (`standards_agree: false`) or return `DOUBTFUL`, run `explain` to inspect every ratio numerator/denominator, observed value vs. threshold, official edition/locator provenance, `unverified_flags`, and BLAKE3 hashes:

```bash
mizan explain \
  --snapshots examples/edgar_5_snapshots.json \
  --ticker AAPL \
  --rules-dir rules \
  --lease-policy inclusive
```

Key footnote checks when auditing `explain` output:
- **IFRS 16 / ASC 842 Leases:** Check whether operating lease liabilities are included in interest-bearing debt under `--lease-policy inclusive` vs. `exclusive`.
- **Cash, Short-Term Investments & Treasuries:** Confirm whether interest-bearing deposits, money-market funds, and U.S. Treasuries are separated from non-interest-bearing operating cash in the cash & marketable securities footnote.
- **Interest Income Double-Counting Guard:** Verify `interest_excluded_from_activity_revenue: true` so interest income is not double-counted inside `non_permissible_activity_revenue`.

### 4. Pipe `lotkit` Parcels Directly into Per-Lot Purification

`mizan purify` natively consumes `lotkit status --json` (`PortfolioState`) via `--lots` (or stdin when `--lots -` or omitted on piped stdin), converting open and FY-held parcels into exact per-lot **Dividend-Ratio** and **AAOIFI SS 21 Holding-Based** purification amounts:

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

You can also pass explicit `Vec<LotPurificationInput>` JSON (`--lots lots.json`) or precomputed `StandardVerdict` JSON (`--verdicts verdicts.json`).

### 5. Import `hujja` v2 YAML Standards

Convert `halhoulmhamed-droid/hujja` v2 YAML screening specifications into normalized `mizan` `StandardManifest` JSON:

```bash
mizan import-hujja --file path/to/hujja_standard.yaml --json
```

## Read-Only MCP Server Configuration

Run `mizan mcp` as a local, dependency-free, line-delimited JSON-RPC 2.0 stdio MCP server (`protocolVersion: "2024-11-05"`, zero write tools):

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

### Exposed Read-Only MCP Tools

| Tool | Purpose | Key Inputs |
| --- | --- | --- |
| `mizan_screen_snapshot` | Screen one `FilingSnapshot` (inline object or path) against one or all standard YAMLs | `snapshot` or `snapshot_path`, `rules_dir`, optional `overlays_dir`, `standard_id`, `lease_policy` |
| `mizan_compare_standards` | Build a full Divergence Matrix across multiple snapshots and standards | `snapshots` or `snapshots_path`, `rules_dir`, optional `overlays_dir`, `lease_policy` |
| `mizan_explain_divergence` | Return detailed rule-by-rule breakdown, provenance locators, and Markdown explanation for a ticker | `snapshots` or `snapshots_path`, `ticker`, `rules_dir`, optional `overlays_dir`, `lease_policy` |
| `mizan_compute_purification` | Compute per-lot Dividend-Ratio and AAOIFI SS 21 Holding-Based purification from `LotPurificationInput[]` or `lotkit` `PortfolioState` | `lots` or `lots_path`, (`verdicts`/`verdicts_path` or `snapshots`/`snapshots_path` + `rules_dir`), optional `standard_id`, `fy`, `dividends`, `method`, `base_currency` |
