use std::error::Error;
use std::path::PathBuf;

use mizan_core::error::MizanError;
use mizan_core::hujja_compat::import_hujja_v2_yaml;
use mizan_core::types::{
    Comparator, DocumentaryResolution, Expr, OverlayManifest, ReviewStatus, StandardManifest,
};
use mizan_core::{load_overlay_yaml, load_standard_yaml, validate_manifest};
use rust_decimal_macros::dec;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn aaoifi_ss21_59_manifest_deserializes_cleanly() -> Result<(), Box<dyn Error>> {
    let yaml = std::fs::read_to_string(repo_root().join("rules/aaoifi_ss21_59.yaml"))?;
    let manifest: StandardManifest = load_standard_yaml(&yaml)?;

    assert_eq!(manifest.id, "AAOIFI_SS21_59");
    assert_eq!(manifest.review, ReviewStatus::Unreviewed);
    assert!(
        manifest
            .source_evidence
            .iter()
            .any(|se| se.url.as_deref() == Some("https://aaoifi.com/e-standards/?lang=en"))
    );
    assert_eq!(manifest.business_exclusions.len(), 8);
    assert_eq!(manifest.ratio_rules.len(), 3);

    let debt = &manifest.ratio_rules[0];
    assert_eq!(debt.id, "debt_ratio");
    assert_eq!(debt.comparator, Comparator::Lt);
    assert_eq!(debt.threshold, dec!(0.30));
    assert!(matches!(debt.numerator, Expr::LeaseBranch { .. }));
    assert_eq!(
        debt.denominator,
        Expr::Input {
            key: "market_cap".to_owned()
        }
    );

    let cash = &manifest.ratio_rules[1];
    assert_eq!(cash.id, "interest_bearing_cash_ratio");
    assert_eq!(cash.comparator, Comparator::Lt);
    assert_eq!(cash.threshold, dec!(0.30));
    assert_eq!(
        cash.doubt_if_unverified_flags,
        vec!["treasury_cash_footnote".to_owned()]
    );

    let income = &manifest.ratio_rules[2];
    assert_eq!(income.id, "non_permissible_income_ratio");
    assert_eq!(income.comparator, Comparator::Lt);
    assert_eq!(income.threshold, dec!(0.05));
    assert!(matches!(income.numerator, Expr::Add { ref terms } if terms.len() == 3));
    assert_eq!(
        manifest.purification_denominator,
        Expr::Input {
            key: "total_revenue".to_owned()
        }
    );
    assert_eq!(manifest.purification_numerator, income.numerator);

    Ok(())
}

#[test]
fn djim_spdji_2026_02_manifest_deserializes_cleanly() -> Result<(), Box<dyn Error>> {
    let yaml = std::fs::read_to_string(repo_root().join("rules/djim_spdji_2026_02.yaml"))?;
    let manifest: StandardManifest = load_standard_yaml(&yaml)?;

    assert_eq!(manifest.id, "DJIM_SPDJI_2026_02");
    assert_eq!(manifest.review, ReviewStatus::Unreviewed);
    assert!(manifest.source_evidence.iter().any(|se| {
        se.locator.contains("Appendix A")
            && se
                .url
                .as_deref()
                .is_some_and(|u| u.contains("spglobal.com"))
    }));
    assert_eq!(manifest.business_exclusions.len(), 7);
    assert_eq!(manifest.ratio_rules.len(), 2);

    let leverage = &manifest.ratio_rules[0];
    assert_eq!(leverage.id, "leverage_ratio");
    assert_eq!(leverage.comparator, Comparator::Lt);
    assert_eq!(leverage.threshold, dec!(0.33));
    assert_eq!(
        leverage.numerator,
        Expr::Input {
            key: "total_interest_bearing_debt".to_owned()
        }
    );
    assert_eq!(
        leverage.denominator,
        Expr::Input {
            key: "market_cap_24m_avg".to_owned()
        }
    );
    let hyst = leverage
        .hysteresis
        .as_ref()
        .ok_or("missing hysteresis on leverage_ratio")?;
    assert_eq!(hyst.exit_band_pp, dec!(0.02));
    assert_eq!(hyst.exit_consecutive_periods, 3);
    assert_eq!(hyst.reentry_consecutive_periods, 3);
    assert!(!hyst.allow_immediate_reentry);

    let rev = &manifest.ratio_rules[1];
    assert_eq!(rev.id, "non_permissible_revenue_ratio");
    assert_eq!(rev.comparator, Comparator::Lt);
    assert_eq!(rev.threshold, dec!(0.05));

    Ok(())
}

#[test]
fn overlays_deserialize_cleanly() -> Result<(), Box<dyn Error>> {
    let asx_yaml = std::fs::read_to_string(repo_root().join("overlays/asx_lic_exclusion.yaml"))?;
    let asx: OverlayManifest = load_overlay_yaml(&asx_yaml)?;
    assert_eq!(asx.id, "ASX_LIC_EXCLUSION");
    assert_eq!(
        asx.blocked_industries,
        vec!["asset-management", "closed-end-fund"]
    );
    assert_eq!(
        asx.blocked_keywords,
        vec!["listed investment company", "listed investment trust"]
    );
    assert_eq!(asx.blocked_gics_groups, vec!["Not Applic", "Class Pend"]);

    let custom_yaml =
        std::fs::read_to_string(repo_root().join("overlays/custom_ethical_template.yaml"))?;
    let custom: OverlayManifest = load_overlay_yaml(&custom_yaml)?;
    assert_eq!(custom.id, "CUSTOM_ETHICAL_TEMPLATE");
    assert!(!custom.blocked_industries.is_empty());
    assert!(!custom.blocked_keywords.is_empty());

    Ok(())
}

const HUJJA_V2_DJIM_SNIPPET: &str = r#"
schema_version: "2.0.0"

rule_file:
  id: djim_spdji
  version: "1.1.0"

standard:
  id: DJIM_SPDJI
  name: "Dow Jones Islamic Market Index"
  provider: "S&P Dow Jones Indices"
  family: "Dow Jones Islamic Market"
  series: "Broad Market"

methodology:
  rule_basis_edition: ed_2026_02
  editions:
    - id: ed_2026_02
      label: "2026-02"
      role: rule_basis
      title: "Dow Jones Islamic Market Indices Methodology"
      official_url:
        value: "https://www.spglobal.com/spdji/en/documents/methodologies/methodology-dj-islamic-market-indices.pdf"
        origin: inherited_from_tracked_rule_file
        edition_specificity: unresolved
        verification_status: unverified
        provenance_ref: pv_official_url_unverified

review:
  status: unreviewed
  reviewer: null
  scope: null
  date: null

source_evidence:
  - id: se_2026_appendix_a_ratio
    edition_ref: ed_2026_02
    locator: "Appendix A, PDF 33 / printed 32"
    scope: "Active accounting-based ratio screen, threshold, comparator, and transition band."
    verification_log_ref: "README.md#source-verification-log"
  - id: se_2026_appendix_a_sectors
    edition_ref: ed_2026_02
    locator: "Appendix A, PDF 32 / printed 31"
    scope: "Excluded business-activity categories and 5% revenue-tolerance level."
    verification_log_ref: "README.md#source-verification-log"
  - id: se_2026_appendix_e_change
    edition_ref: ed_2026_02
    locator: "Appendix E, PDF 40-41 / printed 39-40"
    scope: "Methodology-change record replacing immediate re-entry."
    verification_log_ref: "README.md#source-verification-log"

provenance:
  - id: pv_leverage_threshold
    evidence_basis: [visual_observation, native_text_extraction]
    documentary_resolution: explicit
    source_consistency: { state: not_assessed, scope: null, note: null }
    source_evidence_refs: [se_2026_appendix_a_ratio]
    open_decision_ref: null
  - id: pv_tolerance_threshold
    evidence_basis: [visual_observation, native_text_extraction]
    documentary_resolution: explicit
    source_consistency: { state: not_assessed, scope: null, note: null }
    source_evidence_refs: [se_2026_appendix_a_sectors]
    open_decision_ref: null
  - id: pv_sector_inherited
    evidence_basis: [interpretation]
    documentary_resolution: unresolved
    source_consistency: { state: not_assessed, scope: null, note: null }
    inherited_from_tracked_rule_file: true
    scope_limit: "Carried forward without a locator in this evidence set."
    open_decision_ref: null
  - id: pv_sector_categories_2026
    evidence_basis: [visual_observation, native_text_extraction]
    documentary_resolution: explicit
    source_consistency: { state: not_assessed, scope: null, note: null }
    source_evidence_refs: [se_2026_appendix_a_sectors]
    open_decision_ref: null

operands:
  - id: op_interest_bearing_debt
    label: "Interest-bearing debt"
    computation:
      input_refs: [in_total_interest_bearing_debt]
      combination: sum
    documentary_labels: null
    documentary_definitions: null
    documentary_basis_provenance_ref: pv_leverage_threshold
    equivalence_across_editions: null
  - id: op_avg_market_cap_24m
    label: "Trailing 24-month average market capitalization"
    computation:
      input_refs: [in_market_capitalization]
      combination: sum
      averaging_window:
        unit: months
        length: 24
        method: trailing_average
    documentary_labels: null
    documentary_definitions: null
    documentary_basis_provenance_ref: pv_leverage_threshold
    equivalence_across_editions: null
  - id: op_non_permissible_revenue
    label: "Non-permissible revenue including all interest income"
    computation:
      input_refs:
        - in_non_permissible_activity_revenue
        - in_interest_income_operating
        - in_interest_income_non_operating
      combination: sum
    documentary_labels: null
    documentary_definitions: null
    documentary_basis_provenance_ref: pv_tolerance_threshold
    equivalence_across_editions: null
  - id: op_total_business_revenue
    label: "Total business revenue including all interest income"
    computation:
      input_refs:
        - in_total_operating_revenue
        - in_interest_income_operating
        - in_interest_income_non_operating
      combination: sum
    documentary_labels: null
    documentary_definitions: null
    documentary_basis_provenance_ref: pv_tolerance_threshold
    equivalence_across_editions: null

business_activity_screen:
  excluded_activities:
    - id: act_alcohol
      label: "Alcohol"
      edition_ref: ed_2026_02
      provenance_ref: pv_sector_inherited
    - id: act_weapons_non_defense
      label: "Weapons and related systems"
      edition_ref: ed_2026_02
      provenance_ref: pv_sector_categories_2026
      subcategories:
        - id: sub_spyware
          label: "Spyware"
          provenance_ref: pv_sector_categories_2026
  tolerance_tests:
    - id: scr_djim_revenue_tolerance
      label: "Non-permissible revenue tolerance"
      numerator_ref: op_non_permissible_revenue
      denominator_ref: op_total_business_revenue
      comparator: "<"
      comparator_provenance_ref: pv_tolerance_threshold
      threshold: 0.05
      threshold_provenance_ref: pv_tolerance_threshold

ratio_screens:
  - id: scr_djim_leverage
    label: "Leverage Compliance"
    numerator_ref: op_interest_bearing_debt
    denominator_ref: op_avg_market_cap_24m
    comparator: "<"
    comparator_provenance_ref: pv_leverage_threshold
    threshold: 0.33
    threshold_provenance_ref: pv_leverage_threshold
    status_transitions:
      state_input_ref: in_prior_period_status
      from_compliant_to_non_compliant:
        tolerance_band:
          width: 0.02
          unit: same_as_threshold
          provenance_ref: pv_leverage_threshold
        within_band:
          status_retained: true
          trigger:
            counter_input_ref: in_consecutive_failing_periods
            required_consecutive_periods: 3
            period_ref: per_evaluation
          provenance_ref: pv_leverage_threshold
        beyond_band:
          immediate_transition:
            availability: present
            provenance_ref: pv_leverage_threshold
      from_non_compliant_to_compliant:
        requires:
          test: ordinary_threshold
          counter_input_ref: in_consecutive_passing_periods
          required_consecutive_periods: 3
          period_ref: per_evaluation
          provenance_ref: pv_leverage_threshold
        immediate_transition:
          availability: absent
          absence_basis: superseded
          superseded_by_change_ref: chg_immediate_reentry_replaced
          provenance_ref: pv_leverage_threshold

purification_methods: []
"#;

#[test]
fn import_hujja_v2_djim_preserves_provenance_thresholds_hysteresis_and_roundtrips()
-> Result<(), Box<dyn Error>> {
    let manifest = import_hujja_v2_yaml(HUJJA_V2_DJIM_SNIPPET)?;
    validate_manifest(&manifest)?;

    assert_eq!(manifest.schema_version, "2.0.0");
    assert_eq!(manifest.id, "DJIM_SPDJI");
    assert_eq!(manifest.provider, "S&P Dow Jones Indices");
    assert_eq!(manifest.version, "2026-02");
    assert_eq!(manifest.review, ReviewStatus::Unreviewed);

    assert_eq!(manifest.source_evidence.len(), 4);
    assert_eq!(
        manifest.source_evidence[0].locator,
        "Appendix A, PDF 33 / printed 32"
    );
    assert_eq!(
        manifest.source_evidence[0].resolution,
        DocumentaryResolution::Explicit
    );
    assert_eq!(
        manifest.source_evidence[0].url.as_deref(),
        Some(
            "https://www.spglobal.com/spdji/en/documents/methodologies/methodology-dj-islamic-market-indices.pdf"
        )
    );
    assert_eq!(
        manifest.source_evidence[1].locator,
        "Appendix A, PDF 32 / printed 31"
    );
    assert_eq!(
        manifest.source_evidence[2].locator,
        "Appendix E, PDF 40-41 / printed 39-40"
    );
    assert_eq!(manifest.source_evidence[3].id, "pv_sector_inherited");
    assert_eq!(
        manifest.source_evidence[3].resolution,
        DocumentaryResolution::Unresolved
    );

    assert_eq!(manifest.business_exclusions.len(), 2);
    assert_eq!(
        manifest.business_exclusions[1].blocked_keywords,
        vec![
            "weapons and related systems".to_owned(),
            "spyware".to_owned()
        ]
    );
    assert_eq!(
        manifest.business_exclusions[1].provenance_ref,
        "se_2026_appendix_a_sectors"
    );

    assert_eq!(manifest.ratio_rules.len(), 2);
    let leverage = &manifest.ratio_rules[0];
    assert_eq!(leverage.id, "scr_djim_leverage");
    assert_eq!(leverage.comparator, Comparator::Lt);
    assert_eq!(leverage.threshold, dec!(0.33));
    assert_eq!(
        leverage.denominator,
        Expr::Input {
            key: "market_cap_24m_avg".to_owned()
        }
    );
    assert_eq!(leverage.provenance_ref, "se_2026_appendix_a_ratio");

    let hyst = leverage
        .hysteresis
        .as_ref()
        .ok_or("expected hysteresis policy")?;
    assert_eq!(hyst.exit_band_pp, dec!(0.02));
    assert_eq!(hyst.exit_consecutive_periods, 3);
    assert_eq!(hyst.reentry_consecutive_periods, 3);
    assert!(!hyst.allow_immediate_reentry);

    let tolerance = &manifest.ratio_rules[1];
    assert_eq!(tolerance.id, "scr_djim_revenue_tolerance");
    assert_eq!(tolerance.threshold, dec!(0.05));
    assert_eq!(tolerance.provenance_ref, "se_2026_appendix_a_sectors");
    assert_eq!(manifest.purification_numerator, tolerance.numerator);
    assert_eq!(manifest.purification_denominator, tolerance.denominator);

    let serialized = serde_yaml_ng::to_string(&manifest)?;
    let round_tripped: StandardManifest = serde_yaml_ng::from_str(&serialized)?;
    assert_eq!(round_tripped, manifest);

    Ok(())
}

#[test]
fn import_hujja_v2_rejects_unsupported_schema_and_missing_operands() {
    let bad_version =
        HUJJA_V2_DJIM_SNIPPET.replace("schema_version: \"2.0.0\"", "schema_version: \"1.0.0\"");
    assert!(matches!(
        import_hujja_v2_yaml(&bad_version),
        Err(MizanError::HujjaCompat(_))
    ));

    let bad_operand = HUJJA_V2_DJIM_SNIPPET.replace(
        "numerator_ref: op_interest_bearing_debt",
        "numerator_ref: op_missing",
    );
    assert!(matches!(
        import_hujja_v2_yaml(&bad_operand),
        Err(MizanError::HujjaCompat(_))
    ));

    assert!(matches!(
        import_hujja_v2_yaml("not: [valid: yaml"),
        Err(MizanError::HujjaCompat(_))
    ));
}
