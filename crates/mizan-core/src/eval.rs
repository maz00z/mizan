use crate::error::MizanError;
use crate::expr::{canonical_json_blake3, eval_expr};
use crate::types::{
    Comparator, DivergenceRow, EvalOptions, Expr, FilingSnapshot, HysteresisPolicy, LeasePolicy,
    OverlayManifest, OverlayVerdict, RatioRule, RuleEvaluation, SourceEvidence, StandardManifest,
    StandardVerdict, TransitionHistory, Verdict,
};
use regex::Regex;
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};

pub fn load_standard_yaml(yaml: &str) -> Result<StandardManifest, MizanError> {
    let manifest: StandardManifest =
        serde_yaml_ng::from_str(yaml).map_err(|e| MizanError::ManifestParse(e.to_string()))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn validate_manifest(m: &StandardManifest) -> Result<(), MizanError> {
    if m.id.trim().is_empty() {
        return Err(MizanError::InvalidManifest {
            rule_id: "<manifest>".to_owned(),
            reason: "standard id must not be empty".to_owned(),
        });
    }
    if m.ratio_rules.is_empty() {
        return Err(MizanError::InvalidManifest {
            rule_id: m.id.clone(),
            reason: "ratio_rules must not be empty".to_owned(),
        });
    }

    let mut evidence_ids = BTreeSet::new();
    for ev in &m.source_evidence {
        if ev.id.trim().is_empty() {
            return Err(MizanError::InvalidManifest {
                rule_id: m.id.clone(),
                reason: "source_evidence.id must not be empty".to_owned(),
            });
        }
        evidence_ids.insert(ev.id.as_str());
    }

    for excl in &m.business_exclusions {
        if !evidence_ids.contains(excl.provenance_ref.as_str()) {
            return Err(MizanError::InvalidManifest {
                rule_id: excl.id.clone(),
                reason: format!("unresolved provenance_ref '{}'", excl.provenance_ref),
            });
        }
    }

    let mut seen_rule_ids = BTreeSet::new();
    for rule in &m.ratio_rules {
        if rule.id.trim().is_empty() {
            return Err(MizanError::InvalidManifest {
                rule_id: m.id.clone(),
                reason: "ratio rule id must not be empty".to_owned(),
            });
        }
        if !seen_rule_ids.insert(rule.id.as_str()) {
            return Err(MizanError::InvalidManifest {
                rule_id: rule.id.clone(),
                reason: "duplicate ratio rule id".to_owned(),
            });
        }
        if !evidence_ids.contains(rule.provenance_ref.as_str()) {
            return Err(MizanError::InvalidManifest {
                rule_id: rule.id.clone(),
                reason: format!("unresolved provenance_ref '{}'", rule.provenance_ref),
            });
        }
        validate_ratio_rule_params(rule)?;
    }

    Ok(())
}

pub fn load_overlay_yaml(yaml: &str) -> Result<OverlayManifest, MizanError> {
    let overlay: OverlayManifest =
        serde_yaml_ng::from_str(yaml).map_err(|e| MizanError::ManifestParse(e.to_string()))?;
    if overlay.id.trim().is_empty() {
        return Err(MizanError::InvalidManifest {
            rule_id: "<overlay>".to_owned(),
            reason: "overlay id must not be empty".to_owned(),
        });
    }
    for rule in &overlay.ratio_rules {
        validate_ratio_rule_params(rule)?;
    }
    Ok(overlay)
}

pub fn evaluate_standard(
    manifest: &StandardManifest,
    snapshot: &FilingSnapshot,
    opts: &EvalOptions,
) -> Result<StandardVerdict, MizanError> {
    validate_manifest(manifest)?;

    let evidence_map: BTreeMap<&str, &SourceEvidence> = manifest
        .source_evidence
        .iter()
        .map(|ev| (ev.id.as_str(), ev))
        .collect();

    let text_haystack = build_text_haystack(snapshot);
    let mut business_exclusion_hits = Vec::new();
    for excl in &manifest.business_exclusions {
        for ind in &excl.blocked_industries {
            if matches_term(&snapshot.industry, ind)? {
                business_exclusion_hits.push(format!(
                    "{}: matched industry '{}' ({})",
                    excl.id, ind, excl.category
                ));
            }
        }
        for kw in &excl.blocked_keywords {
            if matches_keyword_word_boundary(&text_haystack, kw)? {
                business_exclusion_hits.push(format!(
                    "{}: matched keyword '{}' ({})",
                    excl.id, kw, excl.category
                ));
            }
        }
    }

    let mut ratio_results = Vec::with_capacity(manifest.ratio_rules.len());
    let mut doubtful_reasons = Vec::new();
    let mut matched_income_rule = false;

    for rule in &manifest.ratio_rules {
        let is_income_rule = is_non_permissible_income_rule(rule);
        if is_income_rule {
            matched_income_rule = true;
        }
        let eval = evaluate_ratio_rule(
            rule,
            snapshot,
            opts,
            &evidence_map,
            is_income_rule && !snapshot.interest_excluded_from_activity_revenue,
        )?;
        if eval.verdict == Verdict::Doubtful {
            doubtful_reasons.push(format!("{}: {}", eval.rule_id, eval.reason));
        }
        ratio_results.push(eval);
    }

    if !snapshot.interest_excluded_from_activity_revenue && !matched_income_rule {
        doubtful_reasons.push(
            "interest_double_count_guard: interest_excluded_from_activity_revenue is false (hujja §4.1)"
                .to_owned(),
        );
    }

    let verdict = if !business_exclusion_hits.is_empty()
        || ratio_results
            .iter()
            .any(|r| r.verdict == Verdict::NonCompliant)
    {
        Verdict::NonCompliant
    } else if !doubtful_reasons.is_empty()
        || ratio_results.iter().any(|r| r.verdict == Verdict::Doubtful)
    {
        Verdict::Doubtful
    } else {
        Verdict::Compliant
    };

    let p_num = eval_expr(
        &manifest.purification_numerator,
        &snapshot.facts,
        opts.lease_policy,
        "purification_numerator",
    )?;
    let p_den = eval_expr(
        &manifest.purification_denominator,
        &snapshot.facts,
        opts.lease_policy,
        "purification_denominator",
    )?;

    let purification_ratio = match (p_num, p_den) {
        (Some(n), Some(d)) if d > Decimal::ZERO => {
            let ratio = n
                .checked_div(d)
                .ok_or_else(|| MizanError::InvalidManifest {
                    rule_id: manifest.id.clone(),
                    reason: "decimal overflow computing purification_ratio".to_owned(),
                })?;
            Some(ratio.max(Decimal::ZERO))
        }
        _ => None,
    };

    let non_compliant_income_per_share =
        match (p_num, snapshot.facts.get("diluted_shares").copied()) {
            (Some(n), Some(shares)) if shares > Decimal::ZERO => {
                let per_share =
                    n.checked_div(shares)
                        .ok_or_else(|| MizanError::InvalidManifest {
                            rule_id: manifest.id.clone(),
                            reason: "decimal overflow computing non_compliant_income_per_share"
                                .to_owned(),
                        })?;
                Some(per_share.max(Decimal::ZERO))
            }
            _ => None,
        };

    let manifest_blake3 = canonical_json_blake3(manifest)?;
    let snapshot_blake3 = canonical_json_blake3(snapshot)?;

    Ok(StandardVerdict {
        standard_id: manifest.id.clone(),
        standard_name: manifest.name.clone(),
        standard_version: manifest.version.clone(),
        verdict,
        ratio_results,
        business_exclusion_hits,
        doubtful_reasons,
        purification_ratio,
        non_compliant_income_per_share,
        manifest_blake3,
        snapshot_blake3,
    })
}

pub fn evaluate_overlay(
    overlay: &OverlayManifest,
    snapshot: &FilingSnapshot,
    lease_policy: LeasePolicy,
) -> Result<OverlayVerdict, MizanError> {
    let text_haystack = build_text_haystack(snapshot);
    let mut hits = Vec::new();

    for ind in &overlay.blocked_industries {
        if matches_term(&snapshot.industry, ind)? {
            hits.push(format!("industry: matched '{}'", ind));
        }
    }

    for kw in &overlay.blocked_keywords {
        if matches_keyword_word_boundary(&text_haystack, kw)? {
            hits.push(format!("keyword: matched '{}'", kw));
        }
    }

    if let Some(gics) = &snapshot.gics_group {
        for blocked_gics in &overlay.blocked_gics_groups {
            if matches_term(gics, blocked_gics)? {
                hits.push(format!("gics_group: matched '{}'", blocked_gics));
            }
        }
    }

    for rule in &overlay.ratio_rules {
        validate_ratio_rule_params(rule)?;
        let num = eval_expr(
            &rule.numerator,
            &snapshot.facts,
            lease_policy,
            &format!("{}.numerator", rule.id),
        )?;
        let den = eval_expr(
            &rule.denominator,
            &snapshot.facts,
            lease_policy,
            &format!("{}.denominator", rule.id),
        )?;
        if let (Some(n), Some(d)) = (num, den)
            && d > Decimal::ZERO
        {
            let observed = n
                .checked_div(d)
                .ok_or_else(|| MizanError::InvalidManifest {
                    rule_id: rule.id.clone(),
                    reason: "decimal overflow computing overlay ratio".to_owned(),
                })?;
            if !compare_threshold(observed, rule.comparator, rule.threshold) {
                hits.push(format!(
                    "ratio '{}': observed {} failed {} {}",
                    rule.id,
                    observed,
                    comparator_symbol(rule.comparator),
                    rule.threshold
                ));
            }
        }
    }

    Ok(OverlayVerdict {
        overlay_id: overlay.id.clone(),
        overlay_name: overlay.name.clone(),
        passed: hits.is_empty(),
        hits,
    })
}

pub fn evaluate_matrix(
    standards: &[StandardManifest],
    overlays: &[OverlayManifest],
    snapshot: &FilingSnapshot,
    opts: &EvalOptions,
) -> Result<DivergenceRow, MizanError> {
    let mut standard_verdicts = BTreeMap::new();
    for std_manifest in standards {
        let verdict = evaluate_standard(std_manifest, snapshot, opts)?;
        standard_verdicts.insert(std_manifest.id.clone(), verdict);
    }

    let mut overlay_verdicts = Vec::with_capacity(overlays.len());
    for overlay in overlays {
        overlay_verdicts.push(evaluate_overlay(overlay, snapshot, opts.lease_policy)?);
    }

    let mut iter = standard_verdicts.values().map(|v| v.verdict);
    let first_verdict = iter.next();
    let standards_agree = match first_verdict {
        Some(first) => iter.all(|v| v == first),
        None => true,
    };

    let divergence_summary = match first_verdict {
        None => "No standards evaluated".to_owned(),
        Some(first) if standards_agree => format!(
            "All {} standard(s) agree: {}",
            standard_verdicts.len(),
            verdict_label(first)
        ),
        Some(_) => {
            let parts: Vec<String> = standard_verdicts
                .iter()
                .map(|(id, v)| format!("{id}={}", verdict_label(v.verdict)))
                .collect();
            format!("Divergence: {}", parts.join(", "))
        }
    };

    Ok(DivergenceRow {
        ticker: snapshot.ticker.clone(),
        company_name: snapshot.company_name.clone(),
        exchange: snapshot.exchange.clone(),
        fiscal_period: snapshot.fiscal_period.clone(),
        lease_policy: opts.lease_policy,
        standards: standard_verdicts,
        overlays: overlay_verdicts,
        standards_agree,
        divergence_summary,
    })
}

fn validate_ratio_rule_params(rule: &RatioRule) -> Result<(), MizanError> {
    if rule.threshold < Decimal::ZERO {
        return Err(MizanError::InvalidManifest {
            rule_id: rule.id.clone(),
            reason: format!("threshold {} must be non-negative", rule.threshold),
        });
    }
    if let Some(hyst) = &rule.hysteresis {
        if hyst.exit_band_pp < Decimal::ZERO {
            return Err(MizanError::InvalidManifest {
                rule_id: rule.id.clone(),
                reason: "hysteresis.exit_band_pp must be non-negative".to_owned(),
            });
        }
        if hyst.exit_consecutive_periods == 0 {
            return Err(MizanError::InvalidManifest {
                rule_id: rule.id.clone(),
                reason: "hysteresis.exit_consecutive_periods must be >= 1".to_owned(),
            });
        }
        if !hyst.allow_immediate_reentry && hyst.reentry_consecutive_periods == 0 {
            return Err(MizanError::InvalidManifest {
                rule_id: rule.id.clone(),
                reason: "hysteresis.reentry_consecutive_periods must be >= 1 when immediate re-entry is disabled".to_owned(),
            });
        }
    }
    Ok(())
}

fn evaluate_ratio_rule(
    rule: &RatioRule,
    snapshot: &FilingSnapshot,
    opts: &EvalOptions,
    evidence_map: &BTreeMap<&str, &SourceEvidence>,
    double_count_guard_triggered: bool,
) -> Result<RuleEvaluation, MizanError> {
    let provenance_locator = evidence_map
        .get(rule.provenance_ref.as_str())
        .map(|ev| format!("{} ({})", ev.edition, ev.locator));

    let num_opt = eval_expr(
        &rule.numerator,
        &snapshot.facts,
        opts.lease_policy,
        &format!("{}.numerator", rule.id),
    )?;
    let den_opt = eval_expr(
        &rule.denominator,
        &snapshot.facts,
        opts.lease_policy,
        &format!("{}.denominator", rule.id),
    )?;

    let observed_value = match (num_opt, den_opt) {
        (Some(n), Some(d)) if d > Decimal::ZERO => {
            Some(
                n.checked_div(d)
                    .ok_or_else(|| MizanError::InvalidManifest {
                        rule_id: rule.id.clone(),
                        reason: "decimal overflow computing ratio".to_owned(),
                    })?,
            )
        }
        _ => None,
    };

    let matched_unverified: Vec<&str> = rule
        .doubt_if_unverified_flags
        .iter()
        .filter(|flag| {
            snapshot
                .unverified_flags
                .iter()
                .any(|sf| sf.eq_ignore_ascii_case(flag))
        })
        .map(String::as_str)
        .collect();

    if double_count_guard_triggered || !matched_unverified.is_empty() {
        let mut reasons = Vec::new();
        if double_count_guard_triggered {
            reasons.push(
                "interest double-counting guard (hujja §4.1): interest_excluded_from_activity_revenue is false"
                    .to_owned(),
            );
        }
        if !matched_unverified.is_empty() {
            reasons.push(format!(
                "footnote audit required for unverified flag(s): {}",
                matched_unverified.join(", ")
            ));
        }
        return Ok(RuleEvaluation {
            rule_id: rule.id.clone(),
            name: rule.name.clone(),
            verdict: Verdict::Doubtful,
            observed_value,
            threshold: rule.threshold,
            provenance_ref: rule.provenance_ref.clone(),
            provenance_locator,
            reason: reasons.join("; "),
        });
    }

    let Some(observed) = observed_value else {
        let reason = match (num_opt, den_opt) {
            (None, None) => "missing required numerator and denominator facts".to_owned(),
            (None, _) => "missing required numerator fact(s)".to_owned(),
            (_, None) => "missing required denominator fact(s)".to_owned(),
            (_, Some(d)) if d <= Decimal::ZERO => {
                format!("denominator is non-positive ({d})")
            }
            _ => "ratio could not be computed".to_owned(),
        };
        return Ok(RuleEvaluation {
            rule_id: rule.id.clone(),
            name: rule.name.clone(),
            verdict: Verdict::Doubtful,
            observed_value: None,
            threshold: rule.threshold,
            provenance_ref: rule.provenance_ref.clone(),
            provenance_locator,
            reason,
        });
    };

    let (verdict, reason) = match (&rule.hysteresis, &opts.history) {
        (Some(hyst), Some(hist)) => apply_hysteresis(rule, observed, hyst, hist)?,
        _ => {
            if compare_threshold(observed, rule.comparator, rule.threshold) {
                (
                    Verdict::Compliant,
                    format!(
                        "observed {} satisfies {} {}",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                )
            } else {
                (
                    Verdict::NonCompliant,
                    format!(
                        "observed {} violates {} {}",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                )
            }
        }
    };

    Ok(RuleEvaluation {
        rule_id: rule.id.clone(),
        name: rule.name.clone(),
        verdict,
        observed_value: Some(observed),
        threshold: rule.threshold,
        provenance_ref: rule.provenance_ref.clone(),
        provenance_locator,
        reason,
    })
}

fn apply_hysteresis(
    rule: &RatioRule,
    observed: Decimal,
    hyst: &HysteresisPolicy,
    hist: &TransitionHistory,
) -> Result<(Verdict, String), MizanError> {
    let passes = compare_threshold(observed, rule.comparator, rule.threshold);

    match hist.prior_verdict {
        Verdict::Compliant => {
            if passes {
                return Ok((
                    Verdict::Compliant,
                    format!(
                        "observed {} remains compliant ({} {})",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                ));
            }
            let in_exit_band = match rule.comparator {
                Comparator::Lt | Comparator::Lte => {
                    let upper = rule
                        .threshold
                        .checked_add(hyst.exit_band_pp)
                        .ok_or_else(|| MizanError::InvalidManifest {
                            rule_id: rule.id.clone(),
                            reason: "decimal overflow computing hysteresis upper band".to_owned(),
                        })?;
                    observed <= upper
                }
                Comparator::Gt | Comparator::Gte => {
                    let lower = rule
                        .threshold
                        .checked_sub(hyst.exit_band_pp)
                        .ok_or_else(|| MizanError::InvalidManifest {
                            rule_id: rule.id.clone(),
                            reason: "decimal overflow computing hysteresis lower band".to_owned(),
                        })?;
                    observed >= lower
                }
            };

            if !in_exit_band {
                return Ok((
                    Verdict::NonCompliant,
                    format!(
                        "observed {} exceeded exit band (threshold {} ± {}) — immediate exit",
                        observed, rule.threshold, hyst.exit_band_pp
                    ),
                ));
            }

            let next_fails = hist.consecutive_fail_periods.saturating_add(1);
            if next_fails < hyst.exit_consecutive_periods {
                Ok((
                    Verdict::Compliant,
                    format!(
                        "observed {} within hysteresis exit band ({}/{} consecutive fail periods)",
                        observed, next_fails, hyst.exit_consecutive_periods
                    ),
                ))
            } else {
                Ok((
                    Verdict::NonCompliant,
                    format!(
                        "observed {} breached hysteresis exit band for {}/{} consecutive periods",
                        observed, next_fails, hyst.exit_consecutive_periods
                    ),
                ))
            }
        }
        Verdict::NonCompliant => {
            if !passes {
                return Ok((
                    Verdict::NonCompliant,
                    format!(
                        "observed {} remains non-compliant ({} {})",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                ));
            }
            if hyst.allow_immediate_reentry {
                return Ok((
                    Verdict::Compliant,
                    format!(
                        "observed {} satisfied threshold with immediate re-entry",
                        observed
                    ),
                ));
            }
            let next_passes = hist.consecutive_pass_periods.saturating_add(1);
            if next_passes >= hyst.reentry_consecutive_periods {
                Ok((
                    Verdict::Compliant,
                    format!(
                        "observed {} completed {}/{} consecutive passing periods for re-entry",
                        observed, next_passes, hyst.reentry_consecutive_periods
                    ),
                ))
            } else {
                Ok((
                    Verdict::NonCompliant,
                    format!(
                        "observed {} passes threshold but awaits re-entry ({}/{} consecutive passing periods)",
                        observed, next_passes, hyst.reentry_consecutive_periods
                    ),
                ))
            }
        }
        Verdict::Doubtful => {
            if passes {
                Ok((
                    Verdict::Compliant,
                    format!(
                        "observed {} satisfies {} {}",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                ))
            } else {
                Ok((
                    Verdict::NonCompliant,
                    format!(
                        "observed {} violates {} {}",
                        observed,
                        comparator_symbol(rule.comparator),
                        rule.threshold
                    ),
                ))
            }
        }
    }
}

fn compare_threshold(observed: Decimal, comparator: Comparator, threshold: Decimal) -> bool {
    match comparator {
        Comparator::Lt => observed < threshold,
        Comparator::Lte => observed <= threshold,
        Comparator::Gt => observed > threshold,
        Comparator::Gte => observed >= threshold,
    }
}

fn comparator_symbol(comparator: Comparator) -> &'static str {
    match comparator {
        Comparator::Lt => "<",
        Comparator::Lte => "<=",
        Comparator::Gt => ">",
        Comparator::Gte => ">=",
    }
}

fn verdict_label(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Compliant => "compliant",
        Verdict::NonCompliant => "non_compliant",
        Verdict::Doubtful => "doubtful",
    }
}

fn build_text_haystack(snapshot: &FilingSnapshot) -> String {
    format!(
        "{}\n{}\n{}",
        snapshot.company_name, snapshot.industry, snapshot.business_summary
    )
}

fn matches_term(field: &str, blocked: &str) -> Result<bool, MizanError> {
    let f = field.trim();
    let b = blocked.trim();
    if f.is_empty() || b.is_empty() {
        return Ok(false);
    }
    if f.eq_ignore_ascii_case(b) {
        return Ok(true);
    }
    matches_keyword_word_boundary(f, b)
}

fn matches_keyword_word_boundary(haystack: &str, keyword: &str) -> Result<bool, MizanError> {
    let kw = keyword.trim();
    if kw.is_empty() || haystack.trim().is_empty() {
        return Ok(false);
    }
    let starts_word = kw
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_');
    let ends_word = kw
        .chars()
        .last()
        .is_some_and(|c| c.is_alphanumeric() || c == '_');
    let prefix = if starts_word { r"\b" } else { r"(?:^|\W)" };
    let suffix = if ends_word { r"\b" } else { r"(?:$|\W)" };
    let pattern = format!(r"(?i){}{}{}", prefix, regex::escape(kw), suffix);
    let re = Regex::new(&pattern).map_err(|e| MizanError::InvalidPattern {
        pattern,
        reason: e.to_string(),
    })?;
    Ok(re.is_match(haystack))
}

fn is_non_permissible_income_rule(rule: &RatioRule) -> bool {
    let id_lc = rule.id.to_ascii_lowercase();
    let name_lc = rule.name.to_ascii_lowercase();
    let markers = [
        "non_permissible",
        "non-permissible",
        "nonpermissible",
        "impermissible",
        "impure",
        "non_compliant_income",
        "non-compliant income",
        "haram_income",
        "haram income",
        "income_screen",
    ];
    if markers
        .iter()
        .any(|m| id_lc.contains(m) || name_lc.contains(m))
    {
        return true;
    }

    let mut keys = Vec::new();
    collect_input_keys(&rule.numerator, &mut keys);
    let has_interest = keys
        .iter()
        .any(|k| k.to_ascii_lowercase().contains("interest"));
    let has_activity = keys.iter().any(|k| {
        let kl = k.to_ascii_lowercase();
        kl.contains("non_permissible") || kl.contains("impure") || kl.contains("activity_revenue")
    });
    has_interest && has_activity
}

fn collect_input_keys<'a>(expr: &'a Expr, out: &mut Vec<&'a str>) {
    match expr {
        Expr::Input { key } => out.push(key.as_str()),
        Expr::Const { .. } => {}
        Expr::Add { terms } => {
            for t in terms {
                collect_input_keys(t, out);
            }
        }
        Expr::Sub { left, right } | Expr::Mul { left, right } => {
            collect_input_keys(left, out);
            collect_input_keys(right, out);
        }
        Expr::Div {
            numerator,
            denominator,
        } => {
            collect_input_keys(numerator, out);
            collect_input_keys(denominator, out);
        }
        Expr::ClampMin { expr, .. } => collect_input_keys(expr, out),
        Expr::LeaseBranch {
            inclusive,
            exclusive,
        } => {
            collect_input_keys(inclusive, out);
            collect_input_keys(exclusive, out);
        }
    }
}
