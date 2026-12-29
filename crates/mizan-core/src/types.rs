use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Compliant,
    NonCompliant,
    Doubtful,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LeasePolicy {
    #[default]
    Inclusive,
    Exclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentaryResolution {
    Explicit,
    PartiallySupported,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReviewStatus {
    Unreviewed,
    ExpertReviewed {
        reviewer: String,
        date: NaiveDate,
        scope: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceEvidence {
    pub id: String,
    pub edition: String,
    pub locator: String,
    #[serde(default)]
    pub url: Option<String>,
    pub resolution: DocumentaryResolution,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Expr {
    Input {
        key: String,
    },
    Const {
        value: Decimal,
    },
    Add {
        terms: Vec<Expr>,
    },
    Sub {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Mul {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Div {
        numerator: Box<Expr>,
        denominator: Box<Expr>,
    },
    ClampMin {
        expr: Box<Expr>,
        min: Decimal,
    },
    /// Selects `inclusive` when `LeasePolicy::Inclusive`, else `exclusive`.
    LeaseBranch {
        inclusive: Box<Expr>,
        exclusive: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparator {
    Lt,
    Lte,
    Gt,
    Gte,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HysteresisPolicy {
    pub exit_band_pp: Decimal,
    pub exit_consecutive_periods: u32,
    pub reentry_consecutive_periods: u32,
    pub allow_immediate_reentry: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatioRule {
    pub id: String,
    pub name: String,
    pub numerator: Expr,
    pub denominator: Expr,
    pub comparator: Comparator,
    pub threshold: Decimal,
    #[serde(default)]
    pub hysteresis: Option<HysteresisPolicy>,
    pub provenance_ref: String,
    #[serde(default)]
    pub doubt_if_unverified_flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessExclusionRule {
    pub id: String,
    pub category: String,
    #[serde(default)]
    pub blocked_industries: Vec<String>,
    #[serde(default)]
    pub blocked_keywords: Vec<String>,
    pub provenance_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandardManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub provider: String,
    pub version: String,
    pub review: ReviewStatus,
    pub source_evidence: Vec<SourceEvidence>,
    #[serde(default)]
    pub business_exclusions: Vec<BusinessExclusionRule>,
    pub ratio_rules: Vec<RatioRule>,
    pub purification_numerator: Expr,
    pub purification_denominator: Expr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub blocked_industries: Vec<String>,
    #[serde(default)]
    pub blocked_keywords: Vec<String>,
    #[serde(default)]
    pub blocked_gics_groups: Vec<String>,
    #[serde(default)]
    pub ratio_rules: Vec<RatioRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilingSnapshot {
    pub ticker: String,
    pub company_name: String,
    pub exchange: String,
    pub currency: String,
    pub fiscal_period: String,
    pub filing_date: NaiveDate,
    pub source: String,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub industry: String,
    #[serde(default)]
    pub gics_group: Option<String>,
    #[serde(default)]
    pub business_summary: String,
    pub facts: BTreeMap<String, Decimal>,
    #[serde(default)]
    pub unverified_flags: Vec<String>,
    #[serde(default)]
    pub provenance_notes: BTreeMap<String, String>,
    /// Optional explicit invariant assertion: confirms interest income is NOT duplicated inside non_permissible_activity_revenue.
    #[serde(default = "default_true")]
    pub interest_excluded_from_activity_revenue: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionHistory {
    pub prior_verdict: Verdict,
    pub consecutive_fail_periods: u32,
    pub consecutive_pass_periods: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalOptions {
    pub lease_policy: LeasePolicy,
    #[serde(default)]
    pub history: Option<TransitionHistory>,
}

impl Default for EvalOptions {
    fn default() -> Self {
        Self {
            lease_policy: LeasePolicy::Inclusive,
            history: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEvaluation {
    pub rule_id: String,
    pub name: String,
    pub verdict: Verdict,
    pub observed_value: Option<Decimal>,
    pub threshold: Decimal,
    pub provenance_ref: String,
    pub provenance_locator: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandardVerdict {
    pub standard_id: String,
    pub standard_name: String,
    pub standard_version: String,
    pub verdict: Verdict,
    pub ratio_results: Vec<RuleEvaluation>,
    pub business_exclusion_hits: Vec<String>,
    pub doubtful_reasons: Vec<String>,
    pub purification_ratio: Option<Decimal>,
    pub non_compliant_income_per_share: Option<Decimal>,
    pub manifest_blake3: String,
    pub snapshot_blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayVerdict {
    pub overlay_id: String,
    pub overlay_name: String,
    pub passed: bool,
    pub hits: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DivergenceRow {
    pub ticker: String,
    pub company_name: String,
    pub exchange: String,
    pub fiscal_period: String,
    pub lease_policy: LeasePolicy,
    pub standards: BTreeMap<String, StandardVerdict>,
    pub overlays: Vec<OverlayVerdict>,
    pub standards_agree: bool,
    pub divergence_summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PurificationMethod {
    DividendRatio,
    HoldingBased,
    #[default]
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotPurificationInput {
    pub lot_id: String,
    pub ticker: String,
    pub fiscal_year: String,
    pub acquired_date: NaiveDate,
    pub shares_held_on_ex_div: Decimal,
    pub holding_days_in_fy: u32,
    pub days_in_fy: u32,
    pub dividend_received_base: Decimal,
    /// Base currency per 1 filing-currency unit (e.g. 1.50 AUD per 1 USD).
    #[serde(default = "default_one")]
    pub filing_to_base_fx: Decimal,
}

fn default_one() -> Decimal {
    Decimal::ONE
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotPurificationOutput {
    pub lot_id: String,
    pub ticker: String,
    pub fiscal_year: String,
    pub dividend_method_purification_base: Decimal,
    pub holding_method_purification_base: Decimal,
    pub purification_ratio: Decimal,
    pub non_compliant_income_per_share_base: Decimal,
    pub non_dgr_obligation_note: String,
    pub snapshot_blake3: String,
    pub manifest_blake3: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurificationReport {
    pub base_currency: String,
    pub method: PurificationMethod,
    pub total_dividend_method_base: Decimal,
    pub total_holding_method_base: Decimal,
    pub lots: Vec<LotPurificationOutput>,
}
