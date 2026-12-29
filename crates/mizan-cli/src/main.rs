#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod mcp;
mod render;

use chrono::NaiveDate;
use clap::{Parser, Subcommand, ValueEnum};
use mizan_core::error::MizanError;
use mizan_core::eval::{
    evaluate_matrix, evaluate_standard, load_overlay_yaml, load_standard_yaml, validate_manifest,
};
use mizan_core::expr::{blake3_hex, canonical_json_blake3};
use mizan_core::hujja_compat::import_hujja_v2_yaml;
use mizan_core::purify::compute_purification;
use mizan_core::types::{
    DivergenceRow, EvalOptions, FilingSnapshot, LeasePolicy, LotPurificationInput, OverlayManifest,
    PurificationMethod, PurificationReport, StandardManifest, StandardVerdict,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum CliError {
    #[error("failed to read '{path}': {source}")]
    ReadFile { path: String, source: io::Error },
    #[error("core engine error: {0}")]
    Core(#[from] MizanError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub(crate) enum LeasePolicyArg {
    #[default]
    Inclusive,
    Exclusive,
}

impl From<LeasePolicyArg> for LeasePolicy {
    fn from(value: LeasePolicyArg) -> Self {
        match value {
            LeasePolicyArg::Inclusive => Self::Inclusive,
            LeasePolicyArg::Exclusive => Self::Exclusive,
        }
    }
}

impl LeasePolicyArg {
    pub(crate) fn parse_str(raw: &str) -> Result<Self, CliError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "inclusive" => Ok(Self::Inclusive),
            "exclusive" => Ok(Self::Exclusive),
            other => Err(CliError::InvalidInput(format!(
                "unsupported lease policy '{other}' (expected inclusive or exclusive)"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub(crate) enum PurificationMethodArg {
    #[value(name = "dividend-ratio", alias = "dividend_ratio")]
    DividendRatio,
    #[value(name = "holding-based", alias = "holding_based")]
    HoldingBased,
    #[default]
    Both,
}

impl From<PurificationMethodArg> for PurificationMethod {
    fn from(value: PurificationMethodArg) -> Self {
        match value {
            PurificationMethodArg::DividendRatio => Self::DividendRatio,
            PurificationMethodArg::HoldingBased => Self::HoldingBased,
            PurificationMethodArg::Both => Self::Both,
        }
    }
}

impl PurificationMethodArg {
    pub(crate) fn parse_str(raw: &str) -> Result<Self, CliError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "dividend-ratio" | "dividend_ratio" => Ok(Self::DividendRatio),
            "holding-based" | "holding_based" => Ok(Self::HoldingBased),
            "both" => Ok(Self::Both),
            other => Err(CliError::InvalidInput(format!(
                "unsupported purification method '{other}' (expected dividend-ratio, holding-based, or both)"
            ))),
        }
    }
}

/// Auditable, public-data-only Shariah equity screening engine, Divergence Matrix, and per-lot purification CLI.
#[derive(Debug, Parser)]
#[command(name = "mizan", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Screen a single filing snapshot across all configured standards and overlays.
    Screen {
        /// Path to a FilingSnapshot JSON file.
        #[arg(long)]
        snapshot: PathBuf,
        /// Directory containing standard YAML manifests.
        #[arg(long = "rules-dir", default_value = "rules")]
        rules_dir: PathBuf,
        /// Optional directory containing ethical/custom overlay YAML manifests.
        #[arg(long = "overlays-dir")]
        overlays_dir: Option<PathBuf>,
        /// IFRS 16 / ASC 842 lease liability policy.
        #[arg(long = "lease-policy", value_enum, default_value_t = LeasePolicyArg::Inclusive)]
        lease_policy: LeasePolicyArg,
        /// Output machine-readable JSON instead of Markdown.
        #[arg(long)]
        json: bool,
    },
    /// Build a cross-standard Divergence Matrix across one or more filing snapshots.
    Matrix {
        /// Path to a JSON file containing an array of FilingSnapshot objects or a single FilingSnapshot.
        #[arg(long)]
        snapshots: PathBuf,
        /// Directory containing standard YAML manifests.
        #[arg(long = "rules-dir", default_value = "rules")]
        rules_dir: PathBuf,
        /// Optional directory containing ethical/custom overlay YAML manifests.
        #[arg(long = "overlays-dir")]
        overlays_dir: Option<PathBuf>,
        /// IFRS 16 / ASC 842 lease liability policy.
        #[arg(long = "lease-policy", value_enum, default_value_t = LeasePolicyArg::Inclusive)]
        lease_policy: LeasePolicyArg,
        /// Output machine-readable JSON instead of Markdown.
        #[arg(long)]
        json: bool,
    },
    /// Explain every ratio rule, provenance locator, doubtful flag, and BLAKE3 digest for one ticker.
    Explain {
        /// Path to a JSON file containing FilingSnapshot objects (array or single object).
        #[arg(long)]
        snapshots: PathBuf,
        /// Ticker symbol to explain (case-insensitive).
        #[arg(long)]
        ticker: String,
        /// Directory containing standard YAML manifests.
        #[arg(long = "rules-dir", default_value = "rules")]
        rules_dir: PathBuf,
        /// Optional directory containing ethical/custom overlay YAML manifests.
        #[arg(long = "overlays-dir")]
        overlays_dir: Option<PathBuf>,
        /// IFRS 16 / ASC 842 lease liability policy.
        #[arg(long = "lease-policy", value_enum, default_value_t = LeasePolicyArg::Inclusive)]
        lease_policy: LeasePolicyArg,
        /// Output machine-readable JSON instead of Markdown.
        #[arg(long)]
        json: bool,
    },
    /// Compute per-lot Dividend-Ratio and AAOIFI SS 21 Holding-Based purification (supports direct lotkit JSON).
    Purify {
        /// Path to precomputed verdicts JSON (ticker->StandardVerdict map or DivergenceRow JSON).
        #[arg(long)]
        verdicts: Option<PathBuf>,
        /// Path to FilingSnapshot JSON (alternative to --verdicts; evaluated with --rules-dir).
        #[arg(long)]
        snapshots: Option<PathBuf>,
        /// Directory containing standard YAML manifests (used with --snapshots).
        #[arg(long = "rules-dir", default_value = "rules")]
        rules_dir: PathBuf,
        /// Optional standard ID to select when multiple standards are loaded (defaults to AAOIFI if present).
        #[arg(long)]
        standard: Option<String>,
        /// IFRS 16 / ASC 842 lease liability policy (used when evaluating --snapshots).
        #[arg(long = "lease-policy", value_enum, default_value_t = LeasePolicyArg::Inclusive)]
        lease_policy: LeasePolicyArg,
        /// Path to LotPurificationInput[] JSON or `lotkit status --json` PortfolioState JSON (omit or '-' for stdin).
        #[arg(long)]
        lots: Option<PathBuf>,
        /// Financial year (e.g. FY2025-26 or 2025) when converting lotkit PortfolioState JSON.
        #[arg(long)]
        fy: Option<String>,
        /// Optional JSON map of `{ticker: total_dividend_base}` for lotkit dividend pro-rata allocation.
        #[arg(long)]
        dividends: Option<PathBuf>,
        /// Optional JSON map of `{filing_currency: base_per_filing_unit}` FX rates (default 1.0).
        #[arg(long)]
        fx: Option<PathBuf>,
        /// Purification calculation method.
        #[arg(long, value_enum, default_value_t = PurificationMethodArg::Both)]
        method: PurificationMethodArg,
        /// Base reporting currency code (e.g. AUD, USD).
        #[arg(long = "base-currency", default_value = "AUD")]
        base_currency: String,
        /// Output machine-readable JSON instead of Markdown.
        #[arg(long)]
        json: bool,
    },
    /// Parse and validate every standard YAML manifest in a directory, outputting BLAKE3 digests as JSON.
    VerifyRules {
        /// Directory containing standard YAML manifests.
        #[arg(long = "rules-dir", default_value = "rules")]
        rules_dir: PathBuf,
    },
    /// Import a `halhoulmhamed-droid/hujja` schema v2.0.0 YAML file into a normalized StandardManifest.
    ImportHujja {
        /// Path to the hujja v2 YAML rule file.
        #[arg(long)]
        file: PathBuf,
        /// Output normalized StandardManifest JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run the read-only JSON-RPC 2.0 line-delimited stdio MCP server.
    Mcp,
}

#[derive(Debug, Serialize)]
pub(crate) struct VerifiedRuleEntry {
    pub file: String,
    pub id: String,
    pub name: String,
    pub provider: String,
    pub version: String,
    pub ratio_rule_count: usize,
    pub exclusion_count: usize,
    pub file_blake3: String,
    pub canonical_blake3: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct VerifyRulesReport {
    pub status: &'static str,
    pub rules_dir: String,
    pub count: usize,
    pub rules: Vec<VerifiedRuleEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct LotkitParcel {
    parcel_id: String,
    symbol: String,
    acquired_date: NaiveDate,
    remaining_units: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
struct LotkitRealisedEvent {
    parcel_id: String,
    symbol: String,
    kind: String,
    acquired_date: NaiveDate,
    disposal_date: NaiveDate,
    units: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
struct LotkitPortfolioState {
    #[serde(default)]
    base_currency: Option<String>,
    open_parcels: Vec<LotkitParcel>,
    #[serde(default)]
    realised_events: Vec<LotkitRealisedEvent>,
    #[serde(default)]
    fy_summaries: BTreeMap<String, Value>,
}

fn read_text_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|source| CliError::ReadFile {
        path: path.display().to_string(),
        source,
    })
}

fn sorted_yaml_files(dir: &Path) -> Result<Vec<PathBuf>, CliError> {
    let entries = fs::read_dir(dir).map_err(|source| CliError::ReadFile {
        path: dir.display().to_string(),
        source,
    })?;
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
            && (ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) fn load_standards_dir(dir: &Path) -> Result<Vec<StandardManifest>, CliError> {
    let files = sorted_yaml_files(dir)?;
    if files.is_empty() {
        return Err(CliError::InvalidInput(format!(
            "no .yaml/.yml standard manifests found in '{}'",
            dir.display()
        )));
    }
    let mut manifests = Vec::with_capacity(files.len());
    for file in files {
        let raw = read_text_file(&file)?;
        let manifest = load_standard_yaml(&raw)?;
        manifests.push(manifest);
    }
    Ok(manifests)
}

pub(crate) fn load_overlays_dir(dir: Option<&Path>) -> Result<Vec<OverlayManifest>, CliError> {
    let Some(dir) = dir else {
        return Ok(Vec::new());
    };
    let files = sorted_yaml_files(dir)?;
    let mut overlays = Vec::with_capacity(files.len());
    for file in files {
        let raw = read_text_file(&file)?;
        let overlay = load_overlay_yaml(&raw)?;
        overlays.push(overlay);
    }
    Ok(overlays)
}

pub(crate) fn parse_snapshots_value(value: Value) -> Result<Vec<FilingSnapshot>, CliError> {
    match value {
        Value::Array(_) => Ok(serde_json::from_value(value)?),
        Value::Object(_) => Ok(vec![serde_json::from_value(value)?]),
        _ => Err(CliError::InvalidInput(
            "snapshots JSON must be an array of FilingSnapshot or a single FilingSnapshot object"
                .to_owned(),
        )),
    }
}

pub(crate) fn load_snapshots_file(path: &Path) -> Result<Vec<FilingSnapshot>, CliError> {
    let raw = read_text_file(path)?;
    let value: Value = serde_json::from_str(&raw)?;
    parse_snapshots_value(value)
}

pub(crate) fn load_single_snapshot_file(path: &Path) -> Result<FilingSnapshot, CliError> {
    let mut snaps = load_snapshots_file(path)?;
    match snaps.len() {
        1 => snaps
            .pop()
            .ok_or_else(|| CliError::InvalidInput("empty snapshot input".to_owned())),
        0 => Err(CliError::InvalidInput(
            "snapshot file contains zero snapshots".to_owned(),
        )),
        n => Err(CliError::InvalidInput(format!(
            "expected a single FilingSnapshot for `screen`, found {n} (use `matrix` for multiple snapshots)"
        ))),
    }
}

pub(crate) fn select_standard<'a>(
    standards: &'a [StandardManifest],
    requested_id: Option<&str>,
) -> Result<&'a StandardManifest, CliError> {
    if let Some(req) = requested_id {
        let trimmed = req.trim();
        return standards
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(trimmed))
            .ok_or_else(|| {
                CliError::InvalidInput(format!(
                    "standard '{trimmed}' not found in loaded rules directory"
                ))
            });
    }
    if let Some(aaoifi) = standards
        .iter()
        .find(|s| s.id.to_ascii_uppercase().contains("AAOIFI"))
    {
        return Ok(aaoifi);
    }
    standards
        .first()
        .ok_or_else(|| CliError::InvalidInput("no standard manifests loaded".to_owned()))
}

fn select_verdict_from_row(
    row: &DivergenceRow,
    requested_standard: Option<&str>,
) -> Result<StandardVerdict, CliError> {
    if let Some(req) = requested_standard {
        let trimmed = req.trim();
        return row
            .standards
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(trimmed))
            .map(|(_, v)| v.clone())
            .ok_or_else(|| {
                CliError::InvalidInput(format!(
                    "standard '{trimmed}' not found in verdicts for '{}'",
                    row.ticker
                ))
            });
    }
    if let Some((_, v)) = row
        .standards
        .iter()
        .find(|(id, _)| id.to_ascii_uppercase().contains("AAOIFI"))
    {
        return Ok(v.clone());
    }
    row.standards.values().next().cloned().ok_or_else(|| {
        CliError::InvalidInput(format!(
            "no standard verdicts present for ticker '{}'",
            row.ticker
        ))
    })
}

pub(crate) fn parse_verdicts_value(
    value: Value,
    requested_standard: Option<&str>,
) -> Result<BTreeMap<String, StandardVerdict>, CliError> {
    if let Ok(map) = serde_json::from_value::<BTreeMap<String, StandardVerdict>>(value.clone())
        && !map.is_empty()
    {
        return Ok(map);
    }
    if let Ok(rows) = serde_json::from_value::<Vec<DivergenceRow>>(value.clone()) {
        let mut out = BTreeMap::new();
        for row in &rows {
            let verdict = select_verdict_from_row(row, requested_standard)?;
            out.insert(row.ticker.trim().to_ascii_uppercase(), verdict);
        }
        return Ok(out);
    }
    if let Ok(row) = serde_json::from_value::<DivergenceRow>(value) {
        let mut out = BTreeMap::new();
        let verdict = select_verdict_from_row(&row, requested_standard)?;
        out.insert(row.ticker.trim().to_ascii_uppercase(), verdict);
        return Ok(out);
    }
    Err(CliError::InvalidInput(
        "verdicts JSON must be a `{ticker: StandardVerdict}` map, a DivergenceRow, or a DivergenceRow array"
            .to_owned(),
    ))
}

pub(crate) fn parse_decimal_map_value(value: Value) -> Result<BTreeMap<String, Decimal>, CliError> {
    let Value::Object(obj) = value else {
        return Err(CliError::InvalidInput(
            "expected a JSON object mapping keys to decimal amounts".to_owned(),
        ));
    };
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        let dec = match v {
            Value::String(s) => Decimal::from_str(s.trim()).map_err(|e| {
                CliError::InvalidInput(format!("invalid decimal for key '{k}': {e}"))
            })?,
            Value::Number(n) => Decimal::from_str(&n.to_string()).map_err(|e| {
                CliError::InvalidInput(format!("invalid decimal for key '{k}': {e}"))
            })?,
            _ => {
                return Err(CliError::InvalidInput(format!(
                    "value for key '{k}' must be a decimal string or number"
                )));
            }
        };
        out.insert(k.trim().to_ascii_uppercase(), dec);
    }
    Ok(out)
}

fn parse_fy_bounds(fy: &str) -> Result<(NaiveDate, NaiveDate), CliError> {
    let trimmed = fy.trim().to_ascii_uppercase();
    let body = trimmed.strip_prefix("FY").unwrap_or(&trimmed);

    if let Some((start_str, end_str)) = body.split_once('-') {
        let start_year: i32 = start_str.parse().map_err(|_| {
            CliError::InvalidInput(format!(
                "invalid financial year '{fy}' (expected e.g. FY2025-26 or 2025)"
            ))
        })?;
        let end_year: i32 = if end_str.len() == 2 {
            let suffix: i32 = end_str.parse().map_err(|_| {
                CliError::InvalidInput(format!(
                    "invalid financial year '{fy}' (expected e.g. FY2025-26)"
                ))
            })?;
            let expected_end = start_year + 1;
            if expected_end.rem_euclid(100) != suffix {
                return Err(CliError::InvalidInput(format!(
                    "non-consecutive financial year '{fy}'"
                )));
            }
            expected_end
        } else {
            let parsed_end: i32 = end_str.parse().map_err(|_| {
                CliError::InvalidInput(format!(
                    "invalid financial year '{fy}' (expected e.g. FY2025-26)"
                ))
            })?;
            if parsed_end != start_year + 1 {
                return Err(CliError::InvalidInput(format!(
                    "non-consecutive financial year '{fy}'"
                )));
            }
            parsed_end
        };
        let start = NaiveDate::from_ymd_opt(start_year, 7, 1)
            .ok_or_else(|| CliError::InvalidInput(format!("invalid FY start year in '{fy}'")))?;
        let end = NaiveDate::from_ymd_opt(end_year, 6, 30)
            .ok_or_else(|| CliError::InvalidInput(format!("invalid FY end year in '{fy}'")))?;
        return Ok((start, end));
    }

    let year: i32 = body.parse().map_err(|_| {
        CliError::InvalidInput(format!(
            "invalid financial year '{fy}' (expected e.g. FY2025-26 or FY2025)"
        ))
    })?;
    let start = NaiveDate::from_ymd_opt(year, 1, 1)
        .ok_or_else(|| CliError::InvalidInput(format!("invalid year in '{fy}'")))?;
    let end = NaiveDate::from_ymd_opt(year, 12, 31)
        .ok_or_else(|| CliError::InvalidInput(format!("invalid year in '{fy}'")))?;
    Ok((start, end))
}

fn convert_lotkit_portfolio(
    state: LotkitPortfolioState,
    fy_opt: Option<&str>,
    dividends_by_ticker: &BTreeMap<String, Decimal>,
    currency_by_ticker: &BTreeMap<String, String>,
    fx_by_currency: &BTreeMap<String, Decimal>,
    base_currency: &str,
) -> Result<Vec<LotPurificationInput>, CliError> {
    let fy_label = match fy_opt {
        Some(s) if !s.trim().is_empty() => s.trim().to_owned(),
        _ => state
            .fy_summaries
            .keys()
            .next_back()
            .cloned()
            .ok_or_else(|| {
                CliError::InvalidInput(
                    "converting lotkit PortfolioState requires --fy (e.g. --fy FY2025-26)"
                        .to_owned(),
                )
            })?,
    };

    let (fy_start, fy_end) = parse_fy_bounds(&fy_label)?;
    let days_in_fy_i64 = (fy_end - fy_start).num_days() + 1;
    let days_in_fy = u32::try_from(days_in_fy_i64)
        .map_err(|_| CliError::InvalidInput(format!("invalid FY length for '{fy_label}'")))?;

    let mut lots = Vec::new();

    for parcel in &state.open_parcels {
        if parcel.remaining_units <= Decimal::ZERO || parcel.acquired_date > fy_end {
            continue;
        }
        let start = parcel.acquired_date.max(fy_start);
        let held_i64 = (fy_end - start).num_days() + 1;
        let holding_days_in_fy = u32::try_from(held_i64).unwrap_or(0);
        if holding_days_in_fy == 0 {
            continue;
        }
        let ticker_upper = parcel.symbol.trim().to_ascii_uppercase();
        let filing_to_base_fx = resolve_lot_fx(
            &ticker_upper,
            currency_by_ticker,
            fx_by_currency,
            base_currency,
        );
        lots.push(LotPurificationInput {
            lot_id: parcel.parcel_id.clone(),
            ticker: parcel.symbol.trim().to_owned(),
            fiscal_year: fy_label.clone(),
            acquired_date: parcel.acquired_date,
            shares_held_on_ex_div: parcel.remaining_units,
            holding_days_in_fy,
            days_in_fy,
            dividend_received_base: Decimal::ZERO,
            filing_to_base_fx,
        });
    }

    for ev in &state.realised_events {
        if !ev.kind.eq_ignore_ascii_case("disposal")
            || ev.units <= Decimal::ZERO
            || ev.disposal_date < fy_start
            || ev.acquired_date > fy_end
        {
            continue;
        }
        let start = ev.acquired_date.max(fy_start);
        let end = ev.disposal_date.min(fy_end);
        if end < start {
            continue;
        }
        let held_i64 = (end - start).num_days() + 1;
        let holding_days_in_fy = u32::try_from(held_i64).unwrap_or(0);
        if holding_days_in_fy == 0 {
            continue;
        }
        let ticker_upper = ev.symbol.trim().to_ascii_uppercase();
        let filing_to_base_fx = resolve_lot_fx(
            &ticker_upper,
            currency_by_ticker,
            fx_by_currency,
            base_currency,
        );
        lots.push(LotPurificationInput {
            lot_id: format!("{}#disposed-{}", ev.parcel_id, ev.disposal_date),
            ticker: ev.symbol.trim().to_owned(),
            fiscal_year: fy_label.clone(),
            acquired_date: ev.acquired_date,
            shares_held_on_ex_div: ev.units,
            holding_days_in_fy,
            days_in_fy,
            dividend_received_base: Decimal::ZERO,
            filing_to_base_fx,
        });
    }

    if !dividends_by_ticker.is_empty() {
        let mut indices_by_ticker: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (idx, lot) in lots.iter().enumerate() {
            indices_by_ticker
                .entry(lot.ticker.trim().to_ascii_uppercase())
                .or_default()
                .push(idx);
        }

        for (ticker, idxs) in indices_by_ticker {
            let Some(&total_div) = dividends_by_ticker.get(&ticker) else {
                continue;
            };
            if total_div <= Decimal::ZERO || idxs.is_empty() {
                continue;
            }
            let total_shares: Decimal = idxs
                .iter()
                .map(|&i| lots[i].shares_held_on_ex_div)
                .fold(Decimal::ZERO, |acc, v| acc + v);
            if total_shares <= Decimal::ZERO {
                continue;
            }

            let last_pos = idxs.len() - 1;
            let mut allocated = Decimal::ZERO;
            for (pos, &idx) in idxs.iter().enumerate() {
                let share = if pos == last_pos {
                    (total_div - allocated).max(Decimal::ZERO)
                } else {
                    let raw =
                        (total_div * lots[idx].shares_held_on_ex_div / total_shares).round_dp(6);
                    allocated += raw;
                    raw
                };
                lots[idx].dividend_received_base = share;
            }
        }
    }

    let _ = state.base_currency;
    Ok(lots)
}

fn resolve_lot_fx(
    ticker_upper: &str,
    currency_by_ticker: &BTreeMap<String, String>,
    fx_by_currency: &BTreeMap<String, Decimal>,
    base_currency: &str,
) -> Decimal {
    let Some(filing_ccy) = currency_by_ticker.get(ticker_upper) else {
        return Decimal::ONE;
    };
    if filing_ccy.eq_ignore_ascii_case(base_currency) {
        return Decimal::ONE;
    }
    fx_by_currency
        .get(&filing_ccy.to_ascii_uppercase())
        .copied()
        .unwrap_or(Decimal::ONE)
}

pub(crate) fn parse_lots_value(
    value: Value,
    fy_opt: Option<&str>,
    dividends_by_ticker: &BTreeMap<String, Decimal>,
    currency_by_ticker: &BTreeMap<String, String>,
    fx_by_currency: &BTreeMap<String, Decimal>,
    base_currency: &str,
) -> Result<Vec<LotPurificationInput>, CliError> {
    if let Ok(lots) = serde_json::from_value::<Vec<LotPurificationInput>>(value.clone()) {
        return Ok(lots);
    }
    if let Ok(single) = serde_json::from_value::<LotPurificationInput>(value.clone()) {
        return Ok(vec![single]);
    }
    if let Ok(portfolio) = serde_json::from_value::<LotkitPortfolioState>(value) {
        return convert_lotkit_portfolio(
            portfolio,
            fy_opt,
            dividends_by_ticker,
            currency_by_ticker,
            fx_by_currency,
            base_currency,
        );
    }
    Err(CliError::InvalidInput(
        "lots JSON must be a LotPurificationInput array or `lotkit status --json` PortfolioState object"
            .to_owned(),
    ))
}

fn read_lots_source(path_opt: Option<&Path>) -> Result<String, CliError> {
    match path_opt {
        Some(path) if path != Path::new("-") => read_text_file(path),
        _ => {
            if io::stdin().is_terminal() {
                return Err(CliError::InvalidInput(
                    "missing --lots <path> (or pipe LotPurificationInput[] / `lotkit status --json` via stdin)"
                        .to_owned(),
                ));
            }
            let mut buf = String::new();
            io::stdin().read_to_string(&mut buf)?;
            if buf.trim().is_empty() {
                return Err(CliError::InvalidInput(
                    "stdin was empty; pass --lots <path> or pipe JSON into stdin".to_owned(),
                ));
            }
            Ok(buf)
        }
    }
}

pub(crate) fn run_verify_rules(rules_dir: &Path) -> Result<VerifyRulesReport, CliError> {
    let files = sorted_yaml_files(rules_dir)?;
    if files.is_empty() {
        return Err(CliError::InvalidInput(format!(
            "no .yaml/.yml standard manifests found in '{}'",
            rules_dir.display()
        )));
    }
    let mut entries = Vec::with_capacity(files.len());
    for file in files {
        let raw = read_text_file(&file)?;
        let file_blake3 = blake3_hex(raw.as_bytes());
        let manifest = load_standard_yaml(&raw)?;
        validate_manifest(&manifest)?;
        let canonical_blake3 = canonical_json_blake3(&manifest)?;
        let file_name = file
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| file.display().to_string());
        entries.push(VerifiedRuleEntry {
            file: file_name,
            id: manifest.id,
            name: manifest.name,
            provider: manifest.provider,
            version: manifest.version,
            ratio_rule_count: manifest.ratio_rules.len(),
            exclusion_count: manifest.business_exclusions.len(),
            file_blake3,
            canonical_blake3,
        });
    }
    Ok(VerifyRulesReport {
        status: "ok",
        rules_dir: rules_dir.display().to_string(),
        count: entries.len(),
        rules: entries,
    })
}

pub(crate) fn evaluate_snapshots_matrix(
    snapshots: &[FilingSnapshot],
    rules_dir: &Path,
    overlays_dir: Option<&Path>,
    lease_policy: LeasePolicy,
) -> Result<Vec<DivergenceRow>, CliError> {
    let standards = load_standards_dir(rules_dir)?;
    let overlays = load_overlays_dir(overlays_dir)?;
    let opts = EvalOptions {
        lease_policy,
        history: None,
    };
    let mut rows = Vec::with_capacity(snapshots.len());
    for snap in snapshots {
        rows.push(evaluate_matrix(&standards, &overlays, snap, &opts)?);
    }
    Ok(rows)
}

pub(crate) fn explain_ticker_in_snapshots(
    snapshots: &[FilingSnapshot],
    ticker: &str,
    rules_dir: &Path,
    overlays_dir: Option<&Path>,
    lease_policy: LeasePolicy,
) -> Result<DivergenceRow, CliError> {
    let target = ticker.trim();
    let snap = snapshots
        .iter()
        .find(|s| s.ticker.trim().eq_ignore_ascii_case(target))
        .ok_or_else(|| {
            CliError::InvalidInput(format!("ticker '{target}' not found in snapshots"))
        })?;
    let standards = load_standards_dir(rules_dir)?;
    let overlays = load_overlays_dir(overlays_dir)?;
    let opts = EvalOptions {
        lease_policy,
        history: None,
    };
    Ok(evaluate_matrix(&standards, &overlays, snap, &opts)?)
}

#[derive(Debug)]
pub(crate) struct PurifyInputs {
    pub verdicts_by_ticker: BTreeMap<String, StandardVerdict>,
    pub currency_by_ticker: BTreeMap<String, String>,
}

pub(crate) fn build_verdicts_from_snapshots(
    snapshots: &[FilingSnapshot],
    rules_dir: &Path,
    standard_id: Option<&str>,
    lease_policy: LeasePolicy,
) -> Result<PurifyInputs, CliError> {
    let standards = load_standards_dir(rules_dir)?;
    let manifest = select_standard(&standards, standard_id)?;
    let opts = EvalOptions {
        lease_policy,
        history: None,
    };
    let mut verdicts_by_ticker = BTreeMap::new();
    let mut currency_by_ticker = BTreeMap::new();
    for snap in snapshots {
        let verdict = evaluate_standard(manifest, snap, &opts)?;
        let key = snap.ticker.trim().to_ascii_uppercase();
        verdicts_by_ticker.insert(key.clone(), verdict);
        currency_by_ticker.insert(key, snap.currency.trim().to_ascii_uppercase());
    }
    Ok(PurifyInputs {
        verdicts_by_ticker,
        currency_by_ticker,
    })
}

pub(crate) fn execute_purify(
    lots: &[LotPurificationInput],
    verdicts_by_ticker: &BTreeMap<String, StandardVerdict>,
    method: PurificationMethod,
    base_currency: &str,
) -> Result<PurificationReport, CliError> {
    Ok(compute_purification(
        lots,
        verdicts_by_ticker,
        method,
        base_currency,
    )?)
}

fn run_cli(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Commands::Screen {
            snapshot,
            rules_dir,
            overlays_dir,
            lease_policy,
            json,
        } => {
            let snap = load_single_snapshot_file(&snapshot)?;
            let rows = evaluate_snapshots_matrix(
                &[snap],
                &rules_dir,
                overlays_dir.as_deref(),
                lease_policy.into(),
            )?;
            let row = rows
                .into_iter()
                .next()
                .ok_or_else(|| CliError::InvalidInput("empty evaluation result".to_owned()))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&row)?);
            } else {
                print!("{}", render::render_matrix_markdown(&[row]));
            }
            Ok(())
        }
        Commands::Matrix {
            snapshots,
            rules_dir,
            overlays_dir,
            lease_policy,
            json,
        } => {
            let snaps = load_snapshots_file(&snapshots)?;
            let rows = evaluate_snapshots_matrix(
                &snaps,
                &rules_dir,
                overlays_dir.as_deref(),
                lease_policy.into(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                print!("{}", render::render_matrix_markdown(&rows));
            }
            Ok(())
        }
        Commands::Explain {
            snapshots,
            ticker,
            rules_dir,
            overlays_dir,
            lease_policy,
            json,
        } => {
            let snaps = load_snapshots_file(&snapshots)?;
            let row = explain_ticker_in_snapshots(
                &snaps,
                &ticker,
                &rules_dir,
                overlays_dir.as_deref(),
                lease_policy.into(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&row)?);
            } else {
                print!("{}", render::render_explain_markdown(&row));
            }
            Ok(())
        }
        Commands::Purify {
            verdicts,
            snapshots,
            rules_dir,
            standard,
            lease_policy,
            lots,
            fy,
            dividends,
            fx,
            method,
            base_currency,
            json,
        } => {
            let inputs = match (verdicts, snapshots) {
                (Some(v_path), _) => {
                    let raw = read_text_file(&v_path)?;
                    let val: Value = serde_json::from_str(&raw)?;
                    let verdicts_by_ticker = parse_verdicts_value(val, standard.as_deref())?;
                    PurifyInputs {
                        verdicts_by_ticker,
                        currency_by_ticker: BTreeMap::new(),
                    }
                }
                (None, Some(s_path)) => {
                    let snaps = load_snapshots_file(&s_path)?;
                    build_verdicts_from_snapshots(
                        &snaps,
                        &rules_dir,
                        standard.as_deref(),
                        lease_policy.into(),
                    )?
                }
                (None, None) => {
                    return Err(CliError::InvalidInput(
                        "provide either --verdicts <json> or --snapshots <json> --rules-dir <dir>"
                            .to_owned(),
                    ));
                }
            };

            let dividends_map = match dividends {
                Some(p) => {
                    let raw = read_text_file(&p)?;
                    let val: Value = serde_json::from_str(&raw)?;
                    parse_decimal_map_value(val)?
                }
                None => BTreeMap::new(),
            };
            let fx_map = match fx {
                Some(p) => {
                    let raw = read_text_file(&p)?;
                    let val: Value = serde_json::from_str(&raw)?;
                    parse_decimal_map_value(val)?
                }
                None => BTreeMap::new(),
            };

            let lots_raw = read_lots_source(lots.as_deref())?;
            let lots_val: Value = serde_json::from_str(&lots_raw)?;
            let parsed_lots = parse_lots_value(
                lots_val,
                fy.as_deref(),
                &dividends_map,
                &inputs.currency_by_ticker,
                &fx_map,
                &base_currency,
            )?;

            let report = execute_purify(
                &parsed_lots,
                &inputs.verdicts_by_ticker,
                method.into(),
                &base_currency,
            )?;

            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", render::render_purification_markdown(&report));
            }
            Ok(())
        }
        Commands::VerifyRules { rules_dir } => {
            let report = run_verify_rules(&rules_dir)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(())
        }
        Commands::ImportHujja { file, json } => {
            let raw = read_text_file(&file)?;
            let manifest = import_hujja_v2_yaml(&raw)?;
            validate_manifest(&manifest)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&manifest)?);
            } else {
                let digest = canonical_json_blake3(&manifest)?;
                println!(
                    "Imported hujja v2 standard '{}' ({} v{}) — {} ratio rules, {} exclusions [BLAKE3: {}]",
                    manifest.id,
                    manifest.name,
                    manifest.version,
                    manifest.ratio_rules.len(),
                    manifest.business_exclusions.len(),
                    digest
                );
            }
            Ok(())
        }
        Commands::Mcp => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            mcp::run_stdio_server(stdin.lock(), stdout.lock())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run_cli(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_fy_bounds_handles_au_and_calendar_years() {
        let (s, e) = parse_fy_bounds("FY2025-26").expect("au fy");
        assert_eq!(s, NaiveDate::from_ymd_opt(2025, 7, 1).expect("date"));
        assert_eq!(e, NaiveDate::from_ymd_opt(2026, 6, 30).expect("date"));
        assert_eq!((e - s).num_days() + 1, 365);

        let (ls, le) = parse_fy_bounds("FY2023-24").expect("leap au fy");
        assert_eq!((le - ls).num_days() + 1, 366);

        let (cs, ce) = parse_fy_bounds("2025").expect("cal year");
        assert_eq!(cs, NaiveDate::from_ymd_opt(2025, 1, 1).expect("date"));
        assert_eq!(ce, NaiveDate::from_ymd_opt(2025, 12, 31).expect("date"));
    }

    #[test]
    fn converts_lotkit_portfolio_state_and_prorates_dividends() {
        let portfolio = json!({
            "base_currency": "AUD",
            "open_parcels": [
                {
                    "parcel_id": "P-01",
                    "symbol": "AAPL",
                    "platform": "Stake",
                    "acquired_date": "2024-01-15",
                    "original_units": "100",
                    "remaining_units": "75",
                    "cost_base_base": "15000.00",
                    "cumulative_amit_adj_base": "0",
                    "cumulative_roc_base": "0",
                    "source_event_id": "E1"
                },
                {
                    "parcel_id": "P-02",
                    "symbol": "AAPL",
                    "platform": "Stake",
                    "acquired_date": "2026-01-01",
                    "original_units": "25",
                    "remaining_units": "25",
                    "cost_base_base": "6000.00",
                    "cumulative_amit_adj_base": "0",
                    "cumulative_roc_base": "0",
                    "source_event_id": "E2"
                }
            ],
            "closed_parcels": [],
            "realised_events": [],
            "fy_summaries": {},
            "drp_residual_cash_base": {}
        });

        let mut divs = BTreeMap::new();
        divs.insert("AAPL".to_owned(), Decimal::from_str("200.00").expect("dec"));

        let mut ccy = BTreeMap::new();
        ccy.insert("AAPL".to_owned(), "USD".to_owned());

        let mut fx = BTreeMap::new();
        fx.insert("USD".to_owned(), Decimal::from_str("1.54").expect("dec"));

        let lots = parse_lots_value(portfolio, Some("FY2025-26"), &divs, &ccy, &fx, "AUD")
            .expect("converted lots");

        assert_eq!(lots.len(), 2);
        assert_eq!(lots[0].lot_id, "P-01");
        assert_eq!(lots[0].holding_days_in_fy, 365);
        assert_eq!(lots[0].days_in_fy, 365);
        assert_eq!(
            lots[0].dividend_received_base,
            Decimal::from_str("150.000000").expect("dec")
        );
        assert_eq!(
            lots[0].filing_to_base_fx,
            Decimal::from_str("1.54").expect("dec")
        );

        assert_eq!(lots[1].lot_id, "P-02");
        assert_eq!(lots[1].holding_days_in_fy, 181);
        assert_eq!(
            lots[1].dividend_received_base,
            Decimal::from_str("50.000000").expect("dec")
        );
    }
}
