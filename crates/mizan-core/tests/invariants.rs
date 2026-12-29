use chrono::NaiveDate;
use mizan_core::{
    BusinessExclusionRule, Comparator, DocumentaryResolution, EvalOptions, Expr, FilingSnapshot,
    HysteresisPolicy, LeasePolicy, LotPurificationInput, MizanError, NON_DGR_OBLIGATION_NOTE,
    OverlayManifest, PurificationMethod, RatioRule, ReviewStatus, SourceEvidence, StandardManifest,
    TransitionHistory, Verdict, blake3_hex, canonical_json_blake3, compute_purification, eval_expr,
    evaluate_matrix, evaluate_overlay, evaluate_standard, load_overlay_yaml, load_standard_yaml,
    validate_manifest,
};
use proptest::prelude::*;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::BTreeMap;

fn base_evidence() -> Vec<SourceEvidence> {
    vec![
        SourceEvidence {
            id: "aaoifi_21_debt".into(),
            edition: "AAOIFI Shariah Standard No. 21".into(),
            locator: "§3/4/2".into(),
            url: None,
            resolution: DocumentaryResolution::Explicit,
        },
        SourceEvidence {
            id: "aaoifi_21_deposits".into(),
            edition: "AAOIFI Shariah Standard No. 21".into(),
            locator: "§3/4/3".into(),
            url: None,
            resolution: DocumentaryResolution::Explicit,
        },
        SourceEvidence {
            id: "aaoifi_21_income".into(),
            edition: "AAOIFI Shariah Standard No. 21".into(),
            locator: "§3/4/4".into(),
            url: None,
            resolution: DocumentaryResolution::Explicit,
        },
        SourceEvidence {
            id: "aaoifi_21_activity".into(),
            edition: "AAOIFI Shariah Standard No. 21".into(),
            locator: "§3/4/1".into(),
            url: None,
            resolution: DocumentaryResolution::Explicit,
        },
        SourceEvidence {
            id: "djim_2026_debt".into(),
            edition: "S&P DJI DJIM Methodology (Feb 2026)".into(),
            locator: "Financial Ratios".into(),
            url: None,
            resolution: DocumentaryResolution::Explicit,
        },
    ]
}

fn aaoifi_manifest() -> StandardManifest {
    StandardManifest {
        schema_version: "1.0".into(),
        id: "aaoifi_21".into(),
        name: "AAOIFI Shariah Standard No. 21".into(),
        provider: "AAOIFI".into(),
        version: "2017".into(),
        review: ReviewStatus::Unreviewed,
        source_evidence: base_evidence(),
        business_exclusions: vec![BusinessExclusionRule {
            id: "conventional_banking".into(),
            category: "Conventional Finance".into(),
            blocked_industries: vec!["Banks - Regional".into(), "Banks - Diversified".into()],
            blocked_keywords: vec!["bank".into(), "commercial bank".into(), "gambling".into()],
            provenance_ref: "aaoifi_21_activity".into(),
        }],
        ratio_rules: vec![
            RatioRule {
                id: "interest_bearing_debt".into(),
                name: "Interest-Bearing Debt / Market Cap".into(),
                numerator: Expr::LeaseBranch {
                    inclusive: Box::new(Expr::Add {
                        terms: vec![
                            Expr::Input {
                                key: "debt_ex_leases".into(),
                            },
                            Expr::Input {
                                key: "lease_liabilities".into(),
                            },
                        ],
                    }),
                    exclusive: Box::new(Expr::Input {
                        key: "debt_ex_leases".into(),
                    }),
                },
                denominator: Expr::Input {
                    key: "market_cap".into(),
                },
                comparator: Comparator::Lt,
                threshold: dec!(0.30),
                hysteresis: None,
                provenance_ref: "aaoifi_21_debt".into(),
                doubt_if_unverified_flags: vec![],
            },
            RatioRule {
                id: "interest_bearing_deposits".into(),
                name: "Interest-Bearing Deposits & Securities / Market Cap".into(),
                numerator: Expr::Input {
                    key: "cash_and_interest_securities".into(),
                },
                denominator: Expr::Input {
                    key: "market_cap".into(),
                },
                comparator: Comparator::Lt,
                threshold: dec!(0.30),
                hysteresis: None,
                provenance_ref: "aaoifi_21_deposits".into(),
                doubt_if_unverified_flags: vec!["treasury_cash_footnote".into()],
            },
            RatioRule {
                id: "non_permissible_income".into(),
                name: "Non-Permissible Income / Total Revenue".into(),
                numerator: Expr::Add {
                    terms: vec![
                        Expr::Input {
                            key: "interest_income".into(),
                        },
                        Expr::Input {
                            key: "non_permissible_activity_revenue".into(),
                        },
                    ],
                },
                denominator: Expr::Input {
                    key: "total_revenue".into(),
                },
                comparator: Comparator::Lt,
                threshold: dec!(0.05),
                hysteresis: None,
                provenance_ref: "aaoifi_21_income".into(),
                doubt_if_unverified_flags: vec![],
            },
        ],
        purification_numerator: Expr::Add {
            terms: vec![
                Expr::Input {
                    key: "interest_income".into(),
                },
                Expr::Input {
                    key: "non_permissible_activity_revenue".into(),
                },
            ],
        },
        purification_denominator: Expr::Input {
            key: "total_revenue".into(),
        },
    }
}

fn djim_2026_manifest() -> StandardManifest {
    StandardManifest {
        schema_version: "1.0".into(),
        id: "djim_2026".into(),
        name: "Dow Jones Islamic Market (Feb 2026)".into(),
        provider: "S&P DJI".into(),
        version: "2026-02".into(),
        review: ReviewStatus::Unreviewed,
        source_evidence: base_evidence(),
        business_exclusions: vec![BusinessExclusionRule {
            id: "conventional_banking".into(),
            category: "Conventional Finance".into(),
            blocked_industries: vec!["Banks - Diversified".into()],
            blocked_keywords: vec!["bank".into(), "commercial bank".into()],
            provenance_ref: "aaoifi_21_activity".into(),
        }],
        ratio_rules: vec![
            RatioRule {
                id: "total_debt_ratio".into(),
                name: "Total Debt / Trailing 24M Avg Market Cap".into(),
                numerator: Expr::LeaseBranch {
                    inclusive: Box::new(Expr::Add {
                        terms: vec![
                            Expr::Input {
                                key: "debt_ex_leases".into(),
                            },
                            Expr::Input {
                                key: "lease_liabilities".into(),
                            },
                        ],
                    }),
                    exclusive: Box::new(Expr::Input {
                        key: "debt_ex_leases".into(),
                    }),
                },
                denominator: Expr::Input {
                    key: "market_cap".into(),
                },
                comparator: Comparator::Lt,
                threshold: dec!(0.33),
                hysteresis: Some(HysteresisPolicy {
                    exit_band_pp: dec!(0.02),
                    exit_consecutive_periods: 3,
                    reentry_consecutive_periods: 3,
                    allow_immediate_reentry: false,
                }),
                provenance_ref: "djim_2026_debt".into(),
                doubt_if_unverified_flags: vec![],
            },
            RatioRule {
                id: "non_permissible_income".into(),
                name: "Non-Permissible Income / Total Revenue".into(),
                numerator: Expr::Add {
                    terms: vec![
                        Expr::Input {
                            key: "interest_income".into(),
                        },
                        Expr::Input {
                            key: "non_permissible_activity_revenue".into(),
                        },
                    ],
                },
                denominator: Expr::Input {
                    key: "total_revenue".into(),
                },
                comparator: Comparator::Lt,
                threshold: dec!(0.05),
                hysteresis: None,
                provenance_ref: "aaoifi_21_income".into(),
                doubt_if_unverified_flags: vec![],
            },
        ],
        purification_numerator: Expr::Add {
            terms: vec![
                Expr::Input {
                    key: "interest_income".into(),
                },
                Expr::Input {
                    key: "non_permissible_activity_revenue".into(),
                },
            ],
        },
        purification_denominator: Expr::Input {
            key: "total_revenue".into(),
        },
    }
}

fn make_snapshot(ticker: &str, company_name: &str, facts: &[(&str, Decimal)]) -> FilingSnapshot {
    let mut map = BTreeMap::new();
    for (k, v) in facts {
        map.insert((*k).to_owned(), *v);
    }
    FilingSnapshot {
        ticker: ticker.into(),
        company_name: company_name.into(),
        exchange: "ASX".into(),
        currency: "AUD".into(),
        fiscal_period: "FY2025".into(),
        filing_date: NaiveDate::from_ymd_opt(2025, 8, 20).unwrap(),
        source: "ASX Annual Report".into(),
        source_url: None,
        industry: "Real Estate".into(),
        gics_group: Some("Real Estate".into()),
        business_summary: "Commercial property ownership and leasing.".into(),
        facts: map,
        unverified_flags: vec![],
        provenance_notes: BTreeMap::new(),
        interest_excluded_from_activity_revenue: true,
    }
}

#[test]
fn bwp_diverges_between_aaoifi_30_and_djim_33() {
    let bwp = make_snapshot(
        "BWP",
        "BWP Trust",
        &[
            ("debt_ex_leases", dec!(319)),
            ("lease_liabilities", dec!(0)),
            ("market_cap", dec!(1000)),
            ("cash_and_interest_securities", dec!(20)),
            ("interest_income", dec!(2)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("total_revenue", dec!(200)),
            ("diluted_shares", dec!(100)),
        ],
    );

    let matrix = evaluate_matrix(
        &[aaoifi_manifest(), djim_2026_manifest()],
        &[],
        &bwp,
        &EvalOptions::default(),
    )
    .unwrap();

    assert_eq!(matrix.standards["aaoifi_21"].verdict, Verdict::NonCompliant);
    assert_eq!(matrix.standards["djim_2026"].verdict, Verdict::Compliant);
    assert!(!matrix.standards_agree);
    assert!(matrix.divergence_summary.contains("Divergence"));
}

#[test]
fn ilu_and_shl_ifrs16_lease_toggle_flips_verdict() {
    for (ticker, name) in [("ILU", "Iluka Resources"), ("SHL", "Sonic Healthcare")] {
        let snap = make_snapshot(
            ticker,
            name,
            &[
                ("debt_ex_leases", dec!(220)),
                ("lease_liabilities", dec!(140)),
                ("market_cap", dec!(1000)),
                ("cash_and_interest_securities", dec!(50)),
                ("interest_income", dec!(5)),
                ("non_permissible_activity_revenue", dec!(0)),
                ("total_revenue", dec!(500)),
                ("diluted_shares", dec!(200)),
            ],
        );

        let inclusive = evaluate_standard(
            &aaoifi_manifest(),
            &snap,
            &EvalOptions {
                lease_policy: LeasePolicy::Inclusive,
                history: None,
            },
        )
        .unwrap();
        assert_eq!(inclusive.verdict, Verdict::NonCompliant);
        assert_eq!(inclusive.ratio_results[0].observed_value, Some(dec!(0.36)));

        let exclusive = evaluate_standard(
            &aaoifi_manifest(),
            &snap,
            &EvalOptions {
                lease_policy: LeasePolicy::Exclusive,
                history: None,
            },
        )
        .unwrap();
        assert_eq!(exclusive.verdict, Verdict::Compliant);
        assert_eq!(exclusive.ratio_results[0].observed_value, Some(dec!(0.22)));
    }
}

#[test]
fn southbank_word_boundary_does_not_false_positive_while_commercial_bank_excludes() {
    let mut southbank = make_snapshot(
        "SBK",
        "Southbank Retail Group",
        &[
            ("debt_ex_leases", dec!(100)),
            ("lease_liabilities", dec!(20)),
            ("market_cap", dec!(1000)),
            ("cash_and_interest_securities", dec!(30)),
            ("interest_income", dec!(1)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("total_revenue", dec!(200)),
        ],
    );
    southbank.business_summary =
        "Operates waterfront retail precincts in Southbank, Melbourne.".into();

    let res_ok =
        evaluate_standard(&aaoifi_manifest(), &southbank, &EvalOptions::default()).unwrap();
    assert_eq!(res_ok.verdict, Verdict::Compliant);
    assert!(res_ok.business_exclusion_hits.is_empty());

    let mut bank = southbank.clone();
    bank.ticker = "CBA".into();
    bank.company_name = "Regional Financial Corp".into();
    bank.business_summary = "Provides commercial bank lending and retail deposit accounts.".into();

    let res_fail = evaluate_standard(&aaoifi_manifest(), &bank, &EvalOptions::default()).unwrap();
    assert_eq!(res_fail.verdict, Verdict::NonCompliant);
    assert!(!res_fail.business_exclusion_hits.is_empty());
}

#[test]
fn interest_double_count_guard_marks_doubtful() {
    let mut snap = make_snapshot(
        "TLS",
        "Telstra Group",
        &[
            ("debt_ex_leases", dec!(150)),
            ("lease_liabilities", dec!(50)),
            ("market_cap", dec!(1000)),
            ("cash_and_interest_securities", dec!(40)),
            ("interest_income", dec!(2)),
            ("non_permissible_activity_revenue", dec!(1)),
            ("total_revenue", dec!(500)),
        ],
    );
    snap.interest_excluded_from_activity_revenue = false;

    let res = evaluate_standard(&aaoifi_manifest(), &snap, &EvalOptions::default()).unwrap();
    assert_eq!(res.verdict, Verdict::Doubtful);
    let income_rule = res
        .ratio_results
        .iter()
        .find(|r| r.rule_id == "non_permissible_income")
        .unwrap();
    assert_eq!(income_rule.verdict, Verdict::Doubtful);
    assert_eq!(income_rule.observed_value, Some(dec!(0.006)));
    assert!(income_rule.reason.contains("hujja §4.1"));
}

#[test]
fn googl_treasury_cash_footnote_unverified_flag_marks_doubtful_while_reporting_observed() {
    let mut googl = make_snapshot(
        "GOOGL",
        "Alphabet Inc.",
        &[
            ("debt_ex_leases", dec!(15)),
            ("lease_liabilities", dec!(14)),
            ("market_cap", dec!(2000)),
            ("cash_and_interest_securities", dec!(110)),
            ("interest_income", dec!(4)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("total_revenue", dec!(350)),
        ],
    );
    googl.exchange = "NASDAQ".into();
    googl.currency = "USD".into();
    googl.unverified_flags = vec!["treasury_cash_footnote".into()];

    let res = evaluate_standard(&aaoifi_manifest(), &googl, &EvalOptions::default()).unwrap();
    assert_eq!(res.verdict, Verdict::Doubtful);
    let deposits_rule = res
        .ratio_results
        .iter()
        .find(|r| r.rule_id == "interest_bearing_deposits")
        .unwrap();
    assert_eq!(deposits_rule.verdict, Verdict::Doubtful);
    assert_eq!(deposits_rule.observed_value, Some(dec!(0.055)));
    assert!(deposits_rule.reason.contains("treasury_cash_footnote"));
}

#[test]
fn djim_feb_2026_asymmetric_hysteresis_exit_band_and_reentry() {
    let djim = djim_2026_manifest();

    let make_debt_snap = |debt: Decimal| {
        make_snapshot(
            "HYST",
            "Hysteresis Test Co",
            &[
                ("debt_ex_leases", debt),
                ("lease_liabilities", dec!(0)),
                ("market_cap", dec!(1000)),
                ("interest_income", dec!(1)),
                ("non_permissible_activity_revenue", dec!(0)),
                ("total_revenue", dec!(500)),
            ],
        )
    };

    // 34% is inside the 2pp exit band [33%, 35%]: holds Compliant for periods 1 & 2, exits on 3.
    let snap_34 = make_debt_snap(dec!(340));
    for (prior_fails, expected) in [
        (0, Verdict::Compliant),
        (1, Verdict::Compliant),
        (2, Verdict::NonCompliant),
    ] {
        let out = evaluate_standard(
            &djim,
            &snap_34,
            &EvalOptions {
                lease_policy: LeasePolicy::Inclusive,
                history: Some(TransitionHistory {
                    prior_verdict: Verdict::Compliant,
                    consecutive_fail_periods: prior_fails,
                    consecutive_pass_periods: 0,
                }),
            },
        )
        .unwrap();
        assert_eq!(out.verdict, expected);
    }

    // 35.1% exceeds the 35% exit band ceiling: immediate NonCompliant on period 1.
    let snap_351 = make_debt_snap(dec!(351));
    let out_immediate = evaluate_standard(
        &djim,
        &snap_351,
        &EvalOptions {
            lease_policy: LeasePolicy::Inclusive,
            history: Some(TransitionHistory {
                prior_verdict: Verdict::Compliant,
                consecutive_fail_periods: 0,
                consecutive_pass_periods: 0,
            }),
        },
    )
    .unwrap();
    assert_eq!(out_immediate.verdict, Verdict::NonCompliant);

    // Re-entry from NonCompliant at 28% (<33%): no immediate route, requires 3 consecutive passes.
    let snap_28 = make_debt_snap(dec!(280));
    for (prior_passes, expected) in [
        (0, Verdict::NonCompliant),
        (1, Verdict::NonCompliant),
        (2, Verdict::Compliant),
    ] {
        let out = evaluate_standard(
            &djim,
            &snap_28,
            &EvalOptions {
                lease_policy: LeasePolicy::Inclusive,
                history: Some(TransitionHistory {
                    prior_verdict: Verdict::NonCompliant,
                    consecutive_fail_periods: 3,
                    consecutive_pass_periods: prior_passes,
                }),
            },
        )
        .unwrap();
        assert_eq!(out.verdict, expected);
    }
}

#[test]
fn expr_missing_input_propagates_none_and_zero_div_errors() {
    let facts = BTreeMap::from([("a".to_owned(), dec!(10)), ("zero".to_owned(), dec!(0))]);

    let missing_add = Expr::Add {
        terms: vec![
            Expr::Input { key: "a".into() },
            Expr::Input {
                key: "missing".into(),
            },
        ],
    };
    assert_eq!(
        eval_expr(&missing_add, &facts, LeasePolicy::Inclusive, "missing_add").unwrap(),
        None
    );

    let div_zero = Expr::Div {
        numerator: Box::new(Expr::Input { key: "a".into() }),
        denominator: Box::new(Expr::Input { key: "zero".into() }),
    };
    assert!(matches!(
        eval_expr(&div_zero, &facts, LeasePolicy::Inclusive, "div_zero"),
        Err(MizanError::DivisionByZero { .. })
    ));

    let clamped = Expr::ClampMin {
        expr: Box::new(Expr::Sub {
            left: Box::new(Expr::Const { value: dec!(5) }),
            right: Box::new(Expr::Input { key: "a".into() }),
        }),
        min: dec!(0),
    };
    assert_eq!(
        eval_expr(&clamped, &facts, LeasePolicy::Inclusive, "clamped").unwrap(),
        Some(dec!(0))
    );
}

#[test]
fn manifest_yaml_validation_and_overlay_separation() {
    let mut bad = aaoifi_manifest();
    bad.ratio_rules[0].provenance_ref = "does_not_exist".into();
    assert!(matches!(
        validate_manifest(&bad),
        Err(MizanError::InvalidManifest { .. })
    ));

    let yaml = serde_yaml_ng::to_string(&aaoifi_manifest()).unwrap();
    let reloaded = load_standard_yaml(&yaml).unwrap();
    assert_eq!(
        canonical_json_blake3(&aaoifi_manifest()).unwrap(),
        canonical_json_blake3(&reloaded).unwrap()
    );
    assert_eq!(blake3_hex(b"").len(), 64);

    let overlay_yaml = r#"
id: ethical_fossil_free
name: Fossil Fuel Free Overlay
description: User-defined non-doctrinal screen
blocked_industries: ["Oil & Gas E&P"]
blocked_keywords: ["thermal coal"]
blocked_gics_groups: ["Energy"]
ratio_rules: []
"#;
    let overlay: OverlayManifest = load_overlay_yaml(overlay_yaml).unwrap();
    let mut snap = make_snapshot(
        "WDS",
        "Woodside Energy",
        &[
            ("debt_ex_leases", dec!(100)),
            ("lease_liabilities", dec!(10)),
            ("market_cap", dec!(1000)),
            ("cash_and_interest_securities", dec!(50)),
            ("interest_income", dec!(1)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("total_revenue", dec!(500)),
        ],
    );
    snap.gics_group = Some("Energy".into());

    let ov = evaluate_overlay(&overlay, &snap, LeasePolicy::Inclusive).unwrap();
    assert!(!ov.passed);
    assert!(!ov.hits.is_empty());

    let row = evaluate_matrix(
        &[aaoifi_manifest()],
        &[overlay],
        &snap,
        &EvalOptions::default(),
    )
    .unwrap();
    assert_eq!(row.standards["aaoifi_21"].verdict, Verdict::Compliant);
    assert!(!row.overlays[0].passed);
}

#[test]
fn purification_validation_case_insensitive_ticker_and_non_dgr_note() {
    let snap = make_snapshot(
        "GOOGL",
        "Alphabet Inc.",
        &[
            ("debt_ex_leases", dec!(15)),
            ("lease_liabilities", dec!(10)),
            ("market_cap", dec!(2000)),
            ("cash_and_interest_securities", dec!(80)),
            ("interest_income", dec!(10)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("total_revenue", dec!(500)),
            ("diluted_shares", dec!(200)),
        ],
    );
    let verdict = evaluate_standard(&aaoifi_manifest(), &snap, &EvalOptions::default()).unwrap();
    assert_eq!(verdict.purification_ratio, Some(dec!(0.02)));
    assert_eq!(verdict.non_compliant_income_per_share, Some(dec!(0.05)));

    let mut verdicts = BTreeMap::new();
    verdicts.insert("GOOGL".to_owned(), verdict.clone());

    let lots = vec![LotPurificationInput {
        lot_id: "lot-1".into(),
        ticker: "googl".into(),
        fiscal_year: "FY2025".into(),
        acquired_date: NaiveDate::from_ymd_opt(2024, 7, 1).unwrap(),
        shares_held_on_ex_div: dec!(100),
        holding_days_in_fy: 365,
        days_in_fy: 365,
        dividend_received_base: dec!(250),
        filing_to_base_fx: dec!(1.50),
    }];

    let report = compute_purification(&lots, &verdicts, PurificationMethod::Both, "AUD").unwrap();
    assert_eq!(report.total_dividend_method_base, dec!(5.0000));
    assert_eq!(report.total_holding_method_base, dec!(7.5000));
    assert_eq!(
        report.lots[0].non_dgr_obligation_note,
        NON_DGR_OBLIGATION_NOTE
    );
    assert_eq!(report.lots[0].snapshot_blake3, verdict.snapshot_blake3);
    assert_eq!(report.lots[0].manifest_blake3, verdict.manifest_blake3);

    let mut bad_lot = lots[0].clone();
    bad_lot.holding_days_in_fy = 366;
    assert!(matches!(
        compute_purification(&[bad_lot], &verdicts, PurificationMethod::Both, "AUD"),
        Err(MizanError::InvalidPurificationInput { .. })
    ));
}

#[test]
fn real_repo_manifests_load_validate_and_evaluate_end_to_end() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let aaoifi_yaml = std::fs::read_to_string(root.join("rules/aaoifi_ss21_59.yaml")).unwrap();
    let djim_yaml = std::fs::read_to_string(root.join("rules/djim_spdji_2026_02.yaml")).unwrap();
    let lic_yaml = std::fs::read_to_string(root.join("overlays/asx_lic_exclusion.yaml")).unwrap();

    let aaoifi = load_standard_yaml(&aaoifi_yaml).unwrap();
    let djim = load_standard_yaml(&djim_yaml).unwrap();
    let lic = load_overlay_yaml(&lic_yaml).unwrap();

    let bwp = make_snapshot(
        "BWP",
        "BWP Trust",
        &[
            ("total_interest_bearing_debt", dec!(319)),
            ("ifrs16_lease_liabilities", dec!(0)),
            ("market_cap", dec!(1000)),
            ("market_cap_24m_avg", dec!(1000)),
            ("cash_and_sti", dec!(25)),
            ("non_interest_cash", dec!(5)),
            ("non_permissible_activity_revenue", dec!(0)),
            ("interest_income_operating", dec!(0)),
            ("interest_income_non_operating", dec!(2)),
            ("total_revenue", dec!(200)),
            ("diluted_shares", dec!(100)),
        ],
    );

    let matrix = evaluate_matrix(&[aaoifi, djim], &[lic], &bwp, &EvalOptions::default()).unwrap();
    assert_eq!(
        matrix.standards["AAOIFI_SS21_59"].verdict,
        Verdict::NonCompliant
    );
    assert_eq!(
        matrix.standards["DJIM_SPDJI_2026_02"].verdict,
        Verdict::Compliant
    );
    assert!(!matrix.standards_agree);
    assert!(matrix.overlays[0].passed);
}

proptest! {
    #[test]
    fn prop_ratio_threshold_monotonicity(
        debt_a in 0i64..=1000,
        debt_b in 0i64..=1000,
    ) {
        let low = debt_a.min(debt_b);
        let high = debt_a.max(debt_b);
        let std = aaoifi_manifest();
        let make = |d: i64| make_snapshot(
            "MONO",
            "Monotonic Co",
            &[
                ("debt_ex_leases", Decimal::from(d)),
                ("lease_liabilities", dec!(0)),
                ("market_cap", dec!(1000)),
                ("cash_and_interest_securities", dec!(10)),
                ("interest_income", dec!(1)),
                ("non_permissible_activity_revenue", dec!(0)),
                ("total_revenue", dec!(500)),
            ],
        );

        let v_low = evaluate_standard(&std, &make(low), &EvalOptions::default()).unwrap().verdict;
        let v_high = evaluate_standard(&std, &make(high), &EvalOptions::default()).unwrap().verdict;

        if v_low == Verdict::NonCompliant {
            prop_assert_eq!(v_high, Verdict::NonCompliant);
        }
        if v_high == Verdict::Compliant {
            prop_assert_eq!(v_low, Verdict::Compliant);
        }
    }

    #[test]
    fn prop_hysteresis_bounds_never_bypass_outer_ceiling_or_immediate_reentry(
        debt_bps in 0u32..=6000,
        prior_fails in 0u32..=5,
        prior_passes in 0u32..=5,
    ) {
        let djim = djim_2026_manifest();
        let snap = make_snapshot(
            "HYST",
            "Hysteresis Co",
            &[
                ("debt_ex_leases", Decimal::new(i64::from(debt_bps), 4)),
                ("lease_liabilities", dec!(0)),
                ("market_cap", dec!(1)),
                ("interest_income", dec!(0)),
                ("non_permissible_activity_revenue", dec!(0)),
                ("total_revenue", dec!(100)),
            ],
        );

        let from_compliant = evaluate_standard(
            &djim,
            &snap,
            &EvalOptions {
                lease_policy: LeasePolicy::Inclusive,
                history: Some(TransitionHistory {
                    prior_verdict: Verdict::Compliant,
                    consecutive_fail_periods: prior_fails,
                    consecutive_pass_periods: 0,
                }),
            },
        )
        .unwrap();

        if debt_bps > 3500 {
            prop_assert_eq!(from_compliant.verdict, Verdict::NonCompliant);
        } else if debt_bps < 3300 {
            prop_assert_eq!(from_compliant.verdict, Verdict::Compliant);
        } else if prior_fails + 1 >= 3 {
            prop_assert_eq!(from_compliant.verdict, Verdict::NonCompliant);
        } else {
            prop_assert_eq!(from_compliant.verdict, Verdict::Compliant);
        }

        let from_non_compliant = evaluate_standard(
            &djim,
            &snap,
            &EvalOptions {
                lease_policy: LeasePolicy::Inclusive,
                history: Some(TransitionHistory {
                    prior_verdict: Verdict::NonCompliant,
                    consecutive_fail_periods: 3,
                    consecutive_pass_periods: prior_passes,
                }),
            },
        )
        .unwrap();

        if debt_bps >= 3300 {
            prop_assert_eq!(from_non_compliant.verdict, Verdict::NonCompliant);
        } else if prior_passes + 1 >= 3 {
            prop_assert_eq!(from_non_compliant.verdict, Verdict::Compliant);
        } else {
            prop_assert_eq!(from_non_compliant.verdict, Verdict::NonCompliant);
        }
    }

    #[test]
    fn prop_purification_sum_conservation_and_linearity(
        lot_specs in prop::collection::vec((1u32..=1000, 0u32..=365, 0u32..=10000), 1..=10),
        scale in 1u32..=5,
    ) {
        let snap = make_snapshot(
            "TEST",
            "Test Co",
            &[
                ("debt_ex_leases", dec!(100)),
                ("lease_liabilities", dec!(0)),
                ("market_cap", dec!(1000)),
                ("cash_and_interest_securities", dec!(10)),
                ("interest_income", dec!(10)),
                ("non_permissible_activity_revenue", dec!(0)),
                ("total_revenue", dec!(500)),
                ("diluted_shares", dec!(200)),
            ],
        );
        let verdict = evaluate_standard(&aaoifi_manifest(), &snap, &EvalOptions::default()).unwrap();
        let mut verdicts = BTreeMap::new();
        verdicts.insert("TEST".to_owned(), verdict);

        let lots: Vec<LotPurificationInput> = lot_specs
            .iter()
            .enumerate()
            .map(|(i, &(shares, days, div_cents))| LotPurificationInput {
                lot_id: format!("lot-{i}"),
                ticker: "TEST".into(),
                fiscal_year: "FY2025".into(),
                acquired_date: NaiveDate::from_ymd_opt(2024, 7, 1).unwrap(),
                shares_held_on_ex_div: Decimal::from(shares),
                holding_days_in_fy: days,
                days_in_fy: 365,
                dividend_received_base: Decimal::new(i64::from(div_cents), 2),
                filing_to_base_fx: dec!(1.00),
            })
            .collect();

        let report = compute_purification(&lots, &verdicts, PurificationMethod::Both, "AUD").unwrap();

        let sum_div: Decimal = report
            .lots
            .iter()
            .map(|l| l.dividend_method_purification_base)
            .sum();
        let sum_hold: Decimal = report
            .lots
            .iter()
            .map(|l| l.holding_method_purification_base)
            .sum();
        prop_assert_eq!(report.total_dividend_method_base, sum_div);
        prop_assert_eq!(report.total_holding_method_base, sum_hold);

        let scaled_lots: Vec<LotPurificationInput> = lots
            .iter()
            .map(|l| LotPurificationInput {
                dividend_received_base: l.dividend_received_base * Decimal::from(scale),
                shares_held_on_ex_div: l.shares_held_on_ex_div * Decimal::from(scale),
                ..l.clone()
            })
            .collect();
        let scaled_report =
            compute_purification(&scaled_lots, &verdicts, PurificationMethod::Both, "AUD").unwrap();

        // Dividend ratio 0.02 * 2dp dividend has <= 4dp, so dividend linearity is exact.
        prop_assert_eq!(
            scaled_report.total_dividend_method_base,
            report.total_dividend_method_base * Decimal::from(scale)
        );
        // Holding method rounds each lot to 4dp; total error across N lots is bounded by N * scale * 0.0001.
        let max_err = Decimal::new(i64::try_from(lots.len()).unwrap() * i64::from(scale), 4);
        let diff = (scaled_report.total_holding_method_base
            - report.total_holding_method_base * Decimal::from(scale))
        .abs();
        prop_assert!(diff <= max_err);
    }
}
