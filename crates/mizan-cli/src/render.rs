use mizan_core::types::{
    DivergenceRow, LeasePolicy, PurificationMethod, PurificationReport, RuleEvaluation,
    StandardVerdict, Verdict,
};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

const DISCLAIMER_FOOTER: &str = "_Disclaimer: `mizan` is deterministic, public-data-only screening software for audit and research. Output is **not a fatwa** and **not financial, legal, or tax advice**. Consult a qualified Shariah scholar and licensed advisor before acting._";

fn verdict_label(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Compliant => "COMPLIANT",
        Verdict::NonCompliant => "NON-COMPLIANT",
        Verdict::Doubtful => "DOUBTFUL",
    }
}

fn lease_policy_label(policy: LeasePolicy) -> &'static str {
    match policy {
        LeasePolicy::Inclusive => "inclusive",
        LeasePolicy::Exclusive => "exclusive",
    }
}

fn purification_method_label(method: PurificationMethod) -> &'static str {
    match method {
        PurificationMethod::DividendRatio => "dividend-ratio",
        PurificationMethod::HoldingBased => "holding-based (AAOIFI SS 21)",
        PurificationMethod::Both => "both (dividend-ratio & AAOIFI SS 21 holding-based)",
    }
}

fn format_pct(ratio: Decimal) -> String {
    let pct = (ratio * Decimal::from(100)).round_dp(2);
    format!("{pct:.2}%")
}

fn format_money(amount: Decimal) -> String {
    format!("{:.2}", amount.round_dp(2))
}

fn format_per_share(amount: Decimal) -> String {
    format!("{:.4}", amount.round_dp(4))
}

fn escape_cell(raw: &str) -> String {
    raw.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn short_hash(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

fn key_ratio_note(sv: &StandardVerdict) -> String {
    if !sv.business_exclusion_hits.is_empty() {
        let first = sv
            .business_exclusion_hits
            .first()
            .map(String::as_str)
            .unwrap_or("exclusion");
        return format!("excl: {first}");
    }

    let picked: Option<&RuleEvaluation> = match sv.verdict {
        Verdict::NonCompliant => sv
            .ratio_results
            .iter()
            .find(|r| r.verdict == Verdict::NonCompliant),
        Verdict::Doubtful => sv
            .ratio_results
            .iter()
            .find(|r| r.verdict == Verdict::Doubtful),
        Verdict::Compliant => sv.ratio_results.iter().find(|r| r.observed_value.is_some()),
    };

    if let Some(rule) = picked {
        if let Some(obs) = rule.observed_value {
            return format!("{} {}", rule.rule_id, format_pct(obs));
        }
        return format!("{} n/a", rule.rule_id);
    }

    if let Some(pr) = sv.purification_ratio {
        return format!("purif {}", format_pct(pr));
    }

    String::new()
}

fn format_standard_cell(sv: &StandardVerdict) -> String {
    let label = verdict_label(sv.verdict);
    let note = key_ratio_note(sv);
    if note.is_empty() {
        label.to_string()
    } else {
        format!("{label} ({note})")
    }
}

fn format_overlays_cell(row: &DivergenceRow) -> String {
    if row.overlays.is_empty() {
        return "-".to_string();
    }
    row.overlays
        .iter()
        .map(|ov| {
            if ov.passed {
                format!("{}: PASS", ov.overlay_id)
            } else if ov.hits.is_empty() {
                format!("{}: FAIL", ov.overlay_id)
            } else {
                format!("{}: FAIL ({})", ov.overlay_id, ov.hits.join("; "))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Renders a cross-standard Divergence Matrix as a GitHub-flavored Markdown table.
pub fn render_matrix_markdown(rows: &[DivergenceRow]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Mizan Shariah Screening Divergence Matrix\n");

    if rows.is_empty() {
        let _ = writeln!(out, "_No snapshots evaluated._\n");
        let _ = writeln!(out, "{DISCLAIMER_FOOTER}");
        return out;
    }

    let mut standard_ids: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        for std_id in row.standards.keys() {
            standard_ids.insert(std_id.clone());
        }
    }
    let ordered_standards: Vec<String> = standard_ids.into_iter().collect();

    if let Some(first) = rows.first() {
        let _ = writeln!(
            out,
            "- **Lease Policy (IFRS 16 / ASC 842):** `{}`",
            lease_policy_label(first.lease_policy)
        );
        let _ = writeln!(out, "- **Securities Evaluated:** {}\n", rows.len());
    }

    let _ = write!(out, "| Ticker | Company | Period");
    for std_id in &ordered_standards {
        let _ = write!(out, " | {}", escape_cell(std_id));
    }
    let _ = writeln!(out, " | Overlays | Agreement / Divergence |");

    let _ = write!(out, "| --- | --- | ---");
    for _ in &ordered_standards {
        let _ = write!(out, " | ---");
    }
    let _ = writeln!(out, " | --- | --- |");

    for row in rows {
        let _ = write!(
            out,
            "| {} | {} | {}",
            escape_cell(&row.ticker),
            escape_cell(&row.company_name),
            escape_cell(&row.fiscal_period)
        );
        for std_id in &ordered_standards {
            let cell = row
                .standards
                .get(std_id)
                .map(format_standard_cell)
                .unwrap_or_else(|| "-".to_string());
            let _ = write!(out, " | {}", escape_cell(&cell));
        }
        let overlays_cell = format_overlays_cell(row);
        let agreement_cell = if row.standards_agree {
            if row.divergence_summary.trim().is_empty() {
                "AGREE".to_string()
            } else {
                format!("AGREE — {}", row.divergence_summary)
            }
        } else if row.divergence_summary.trim().is_empty() {
            "DIVERGE".to_string()
        } else {
            format!("DIVERGE — {}", row.divergence_summary)
        };
        let _ = writeln!(
            out,
            " | {} | {} |",
            escape_cell(&overlays_cell),
            escape_cell(&agreement_cell)
        );
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "{DISCLAIMER_FOOTER}");
    out
}

/// Renders a full per-rule, per-standard audit explanation for a single security.
pub fn render_explain_markdown(row: &DivergenceRow) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Mizan Audit Explanation: {} ({})\n",
        row.ticker, row.company_name
    );
    let _ = writeln!(out, "- **Exchange:** {}", row.exchange);
    let _ = writeln!(out, "- **Fiscal Period:** {}", row.fiscal_period);
    let _ = writeln!(
        out,
        "- **Lease Policy:** `{}`",
        lease_policy_label(row.lease_policy)
    );
    let _ = writeln!(
        out,
        "- **Standards Agreement:** {}",
        if row.standards_agree {
            "AGREE"
        } else {
            "DIVERGE"
        }
    );
    if !row.divergence_summary.trim().is_empty() {
        let _ = writeln!(out, "- **Divergence Summary:** {}", row.divergence_summary);
    }
    let _ = writeln!(out);

    for sv in row.standards.values() {
        let _ = writeln!(
            out,
            "## {} (`{}` v{}) — {}\n",
            sv.standard_name,
            sv.standard_id,
            sv.standard_version,
            verdict_label(sv.verdict)
        );

        let purif_str = sv
            .purification_ratio
            .map(format_pct)
            .unwrap_or_else(|| "n/a".to_string());
        let nci_str = sv
            .non_compliant_income_per_share
            .map(format_per_share)
            .unwrap_or_else(|| "n/a".to_string());

        let _ = writeln!(out, "- **Purification Ratio:** {purif_str}");
        let _ = writeln!(out, "- **Non-Compliant Income / Share:** {nci_str}");
        let _ = writeln!(out, "- **Manifest BLAKE3:** `{}`", sv.manifest_blake3);
        let _ = writeln!(out, "- **Snapshot BLAKE3:** `{}`\n", sv.snapshot_blake3);

        if !sv.business_exclusion_hits.is_empty() {
            let _ = writeln!(out, "### Business Activity Exclusions\n");
            for hit in &sv.business_exclusion_hits {
                let _ = writeln!(out, "- {hit}");
            }
            let _ = writeln!(out);
        }

        if !sv.doubtful_reasons.is_empty() {
            let _ = writeln!(out, "### Doubtful / Unverified Disclosures\n");
            for reason in &sv.doubtful_reasons {
                let _ = writeln!(out, "- {reason}");
            }
            let _ = writeln!(out);
        }

        if !sv.ratio_results.is_empty() {
            let _ = writeln!(
                out,
                "| Rule ID | Name | Verdict | Observed | Threshold | Provenance Ref | Provenance Locator | Reason |"
            );
            let _ = writeln!(out, "| --- | --- | --- | ---: | ---: | --- | --- | --- |");
            for rule in &sv.ratio_results {
                let observed = rule
                    .observed_value
                    .map(format_pct)
                    .unwrap_or_else(|| "n/a".to_string());
                let threshold = format_pct(rule.threshold);
                let locator = rule.provenance_locator.as_deref().unwrap_or("-");
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {} |",
                    escape_cell(&rule.rule_id),
                    escape_cell(&rule.name),
                    verdict_label(rule.verdict),
                    observed,
                    threshold,
                    escape_cell(&rule.provenance_ref),
                    escape_cell(locator),
                    escape_cell(&rule.reason)
                );
            }
            let _ = writeln!(out);
        }
    }

    if !row.overlays.is_empty() {
        let _ = writeln!(out, "## Ethical & Custom Overlays\n");
        let _ = writeln!(out, "| Overlay ID | Name | Status | Hits |");
        let _ = writeln!(out, "| --- | --- | --- | --- |");
        for ov in &row.overlays {
            let status = if ov.passed { "PASS" } else { "FAIL" };
            let hits = if ov.hits.is_empty() {
                "-".to_string()
            } else {
                ov.hits.join("; ")
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                escape_cell(&ov.overlay_id),
                escape_cell(&ov.overlay_name),
                status,
                escape_cell(&hits)
            );
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "{DISCLAIMER_FOOTER}");
    out
}

/// Renders a per-lot Shariah income purification report with Dividend-Ratio vs AAOIFI SS 21 totals.
pub fn render_purification_markdown(report: &PurificationReport) -> String {
    let mut out = String::new();
    let ccy = &report.base_currency;

    let _ = writeln!(out, "# Mizan Per-Lot Shariah Purification Report\n");
    let _ = writeln!(out, "- **Base Currency:** `{ccy}`");
    let _ = writeln!(
        out,
        "- **Calculation Method:** {}",
        purification_method_label(report.method)
    );
    let _ = writeln!(
        out,
        "- **Total Dividend-Ratio Purification:** {} {}",
        format_money(report.total_dividend_method_base),
        ccy
    );
    let _ = writeln!(
        out,
        "- **Total AAOIFI SS 21 Holding-Based Purification:** {} {}\n",
        format_money(report.total_holding_method_base),
        ccy
    );

    if report.lots.is_empty() {
        let _ = writeln!(out, "_No lots evaluated._\n");
        let _ = writeln!(out, "{DISCLAIMER_FOOTER}");
        return out;
    }

    let _ = writeln!(
        out,
        "| Lot ID | Ticker | FY | Purif. Ratio | NC Income/Share ({ccy}) | Dividend-Ratio ({ccy}) | AAOIFI Holding-Based ({ccy}) | Snapshot BLAKE3 | Manifest BLAKE3 |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | --- | ---: | ---: | ---: | ---: | --- | --- |"
    );

    let mut non_dgr_notes: BTreeSet<&str> = BTreeSet::new();
    let mut hash_index: BTreeMap<(&str, &str), (&str, &str)> = BTreeMap::new();

    for lot in &report.lots {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | `{}` | `{}` |",
            escape_cell(&lot.lot_id),
            escape_cell(&lot.ticker),
            escape_cell(&lot.fiscal_year),
            format_pct(lot.purification_ratio),
            format_per_share(lot.non_compliant_income_per_share_base),
            format_money(lot.dividend_method_purification_base),
            format_money(lot.holding_method_purification_base),
            short_hash(&lot.snapshot_blake3),
            short_hash(&lot.manifest_blake3),
        );
        if !lot.non_dgr_obligation_note.trim().is_empty() {
            non_dgr_notes.insert(lot.non_dgr_obligation_note.trim());
        }
        hash_index.insert(
            (&lot.ticker, &lot.lot_id),
            (&lot.snapshot_blake3, &lot.manifest_blake3),
        );
    }

    let _ = writeln!(
        out,
        "| **TOTAL** | | | | | **{}** | **{}** | | |\n",
        format_money(report.total_dividend_method_base),
        format_money(report.total_holding_method_base),
    );

    let _ = writeln!(out, "## Non-DGR / Tax-Treatment Obligation Note\n");
    if non_dgr_notes.is_empty() {
        let _ = writeln!(
            out,
            "- Shariah income purification is a religious cleansing disposal of non-permissible income, separate from deductible DGR charitable donations. Do not claim purification disbursements as tax deductions without confirming treatment with a registered tax advisor."
        );
    } else {
        for note in non_dgr_notes {
            let _ = writeln!(out, "- {note}");
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Full BLAKE3 Provenance Digests\n");
    for ((ticker, lot_id), (snap_hash, man_hash)) in hash_index {
        let _ = writeln!(
            out,
            "- `{ticker}` / `{lot_id}` — snapshot: `{snap_hash}` | manifest: `{man_hash}`"
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "{DISCLAIMER_FOOTER}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mizan_core::types::{LotPurificationOutput, OverlayVerdict};
    use std::str::FromStr;

    fn dec(s: &str) -> Decimal {
        Decimal::from_str(s).expect("valid decimal")
    }

    fn sample_row() -> DivergenceRow {
        let mut standards = BTreeMap::new();
        standards.insert(
            "aaoifi_ss21".to_string(),
            StandardVerdict {
                standard_id: "aaoifi_ss21".to_string(),
                standard_name: "AAOIFI Shari'ah Standard No. 21".to_string(),
                standard_version: "2015".to_string(),
                verdict: Verdict::NonCompliant,
                ratio_results: vec![RuleEvaluation {
                    rule_id: "debt_ratio".to_string(),
                    name: "Interest-Bearing Debt / Market Cap".to_string(),
                    verdict: Verdict::NonCompliant,
                    observed_value: Some(dec("0.3420")),
                    threshold: dec("0.30"),
                    provenance_ref: "aaoifi_2015_s3_4_2".to_string(),
                    provenance_locator: Some("AAOIFI SS 21 §3/4/2".to_string()),
                    reason: "34.20% exceeds 30.00% threshold".to_string(),
                }],
                business_exclusion_hits: vec![],
                doubtful_reasons: vec![],
                purification_ratio: Some(dec("0.0125")),
                non_compliant_income_per_share: Some(dec("0.0850")),
                manifest_blake3: "aaaa1111bbbb2222cccc3333".to_string(),
                snapshot_blake3: "dddd4444eeee5555ffff6666".to_string(),
            },
        );
        standards.insert(
            "sp_shariah".to_string(),
            StandardVerdict {
                standard_id: "sp_shariah".to_string(),
                standard_name: "S&P Shariah Indices".to_string(),
                standard_version: "2024".to_string(),
                verdict: Verdict::Compliant,
                ratio_results: vec![RuleEvaluation {
                    rule_id: "debt_ratio".to_string(),
                    name: "Debt / 36m Avg Market Cap".to_string(),
                    verdict: Verdict::Compliant,
                    observed_value: Some(dec("0.2950")),
                    threshold: dec("0.33"),
                    provenance_ref: "sp_2024_debt".to_string(),
                    provenance_locator: Some("S&P Shariah Methodology p. 6".to_string()),
                    reason: "within threshold".to_string(),
                }],
                business_exclusion_hits: vec![],
                doubtful_reasons: vec![],
                purification_ratio: Some(dec("0.0125")),
                non_compliant_income_per_share: Some(dec("0.0850")),
                manifest_blake3: "1111aaaa2222bbbb3333cccc".to_string(),
                snapshot_blake3: "dddd4444eeee5555ffff6666".to_string(),
            },
        );

        DivergenceRow {
            ticker: "AAPL".to_string(),
            company_name: "Apple Inc.".to_string(),
            exchange: "NASDAQ".to_string(),
            fiscal_period: "FY2025".to_string(),
            lease_policy: LeasePolicy::Inclusive,
            standards,
            overlays: vec![OverlayVerdict {
                overlay_id: "bds_overlay".to_string(),
                overlay_name: "Ethical Overlay".to_string(),
                passed: true,
                hits: vec![],
            }],
            standards_agree: false,
            divergence_summary: "AAOIFI SS 21 fails debt ratio (30%) while S&P passes (33%)"
                .to_string(),
        }
    }

    #[test]
    fn render_matrix_contains_columns_and_disclaimer() {
        let md = render_matrix_markdown(&[sample_row()]);
        assert!(md.contains("| Ticker | Company | Period | aaoifi_ss21 | sp_shariah | Overlays | Agreement / Divergence |"));
        assert!(md.contains("NON-COMPLIANT (debt_ratio 34.20%)"));
        assert!(md.contains("COMPLIANT (debt_ratio 29.50%)"));
        assert!(md.contains("bds_overlay: PASS"));
        assert!(md.contains("DIVERGE"));
        assert!(md.contains("not a fatwa"));
    }

    #[test]
    fn render_explain_includes_provenance_and_blake3() {
        let md = render_explain_markdown(&sample_row());
        assert!(md.contains("AAOIFI SS 21 §3/4/2"));
        assert!(md.contains("aaaa1111bbbb2222cccc3333"));
        assert!(md.contains("dddd4444eeee5555ffff6666"));
        assert!(md.contains("34.20%"));
        assert!(md.contains("not a fatwa"));
    }

    #[test]
    fn render_purification_includes_both_methods_and_non_dgr_note() {
        let report = PurificationReport {
            base_currency: "AUD".to_string(),
            method: PurificationMethod::Both,
            total_dividend_method_base: dec("14.50"),
            total_holding_method_base: dec("42.75"),
            lots: vec![LotPurificationOutput {
                lot_id: "LOT-001".to_string(),
                ticker: "AAPL".to_string(),
                fiscal_year: "FY2025-26".to_string(),
                dividend_method_purification_base: dec("14.50"),
                holding_method_purification_base: dec("42.75"),
                purification_ratio: dec("0.0145"),
                non_compliant_income_per_share_base: dec("0.1275"),
                non_dgr_obligation_note:
                    "Non-DGR purification obligation: separate from ATO deductible charity."
                        .to_string(),
                snapshot_blake3: "snap1234567890abcdef".to_string(),
                manifest_blake3: "man1234567890abcdef".to_string(),
            }],
        };

        let md = render_purification_markdown(&report);
        assert!(md.contains("14.50"));
        assert!(md.contains("42.75"));
        assert!(md.contains("Non-DGR purification obligation"));
        assert!(md.contains("snap1234567890abcdef"));
        assert!(md.contains("man1234567890abcdef"));
        assert!(md.contains("not a fatwa"));
    }
}
