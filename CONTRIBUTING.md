# Contributing to `mizan`

Source-cited rule corrections, new public-filing adapters, and footnote edge cases are the highest-value contributions you can make.

## Hard Rules for PRs

1. **Cite official sources:** Any change to a standard rule file must cite the official methodology edition and section/page locator—never copy verbatim standard prose.
2. **Public data only:** Never add Yahoo Finance, FMP, or licensed data scrapers.
3. **Pass the full verification suite:**
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cd adapters && uv run ruff check . && uv run pyright && uv run pytest
   ```
4. **Never claim religious authority:** Keep disclaimers clear—outputs are mechanical rule evaluations, never fatwas or financial advice.
