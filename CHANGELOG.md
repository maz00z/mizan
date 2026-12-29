# Changelog

All notable changes to `mizan` are documented in this file.

## [0.1.0] - 2026-12-29

### Added
- `mizan-core`: deterministic `rust_decimal` rules-as-code expression AST (`add`, `sub`, `mul`, `div`, `clamp_min`, `lease_branch`), claim-level provenance, epistemic `DOUBTFUL` states, word-boundary business exclusions, DJIM Feb 2026 asymmetric hysteresis, Divergence Matrix evaluator, and per-lot Dividend-Ratio + AAOIFI SS 21 Holding-Based purification engine.
- Versioned YAML manifests: `rules/aaoifi_ss21_59.yaml`, `rules/djim_spdji_2026_02.yaml`, `overlays/asx_lic_exclusion.yaml`, and `overlays/custom_ethical_template.yaml`.
- First-class `halhoulmhamed-droid/hujja` v2.0.0 YAML importer (`mizan import-hujja`).
- `mizan-cli`: single-binary CLI (`verify-rules`, `screen`, `matrix`, `explain`, `purify` with native `lotkit` JSON stdin piping, `import-hujja`) and read-only stdio MCP server (`mizan mcp`).
- `adapters/`: strict Python (`uv`, `pyright` strict, Pydantic v2) public-domain SEC EDGAR XBRL normalizer + ASX PDF balance-sheet/IFRS-16 audit verifier with zero Yahoo Finance or FMP dependencies.
- Prebuilt 3-OS GitHub Releases (Linux `x86_64`, macOS `arm64`, Windows `x86_64`) with `SHA256SUMS.txt`.
