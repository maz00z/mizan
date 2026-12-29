use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::error::MizanError;
use crate::types::{
    BusinessExclusionRule, Comparator, DocumentaryResolution, Expr, HysteresisPolicy, RatioRule,
    ReviewStatus, SourceEvidence, StandardManifest,
};

#[derive(Debug, Deserialize)]
struct HujjaRuleFileV2 {
    schema_version: String,
    rule_file: HujjaRuleFileMeta,
    standard: HujjaStandardMeta,
    methodology: HujjaMethodology,
    review: HujjaReview,
    source_evidence: Vec<HujjaSourceEvidence>,
    #[serde(default)]
    provenance: Vec<HujjaProvenance>,
    operands: Vec<HujjaOperand>,
    #[serde(default)]
    business_activity_screen: Option<HujjaBusinessActivityScreen>,
    ratio_screens: Vec<HujjaRatioScreen>,
    #[serde(default)]
    purification_methods: Vec<HujjaPurificationMethod>,
}

#[derive(Debug, Deserialize)]
struct HujjaRuleFileMeta {
    #[allow(dead_code)]
    id: String,
    version: String,
}

#[derive(Debug, Deserialize)]
struct HujjaStandardMeta {
    id: String,
    name: String,
    provider: String,
}

#[derive(Debug, Deserialize)]
struct HujjaMethodology {
    rule_basis_edition: String,
    editions: Vec<HujjaEdition>,
}

#[derive(Debug, Deserialize)]
struct HujjaEdition {
    id: String,
    label: String,
    title: String,
    #[serde(default)]
    official_url: Option<HujjaOfficialUrl>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum HujjaOfficialUrl {
    Direct(String),
    Tracked { value: String },
}

impl HujjaOfficialUrl {
    fn as_str(&self) -> &str {
        match self {
            Self::Direct(s) | Self::Tracked { value: s } => s.as_str(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct HujjaReview {
    status: String,
    #[serde(default)]
    reviewer: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HujjaSourceEvidence {
    id: String,
    edition_ref: String,
    locator: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HujjaProvenance {
    id: String,
    documentary_resolution: String,
    #[serde(default)]
    source_evidence_refs: Vec<String>,
    #[serde(default)]
    scope_limit: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HujjaOperand {
    id: String,
    computation: HujjaComputation,
}

#[derive(Debug, Deserialize)]
struct HujjaComputation {
    input_refs: Vec<String>,
    combination: String,
    #[serde(default)]
    averaging_window: Option<HujjaAveragingWindow>,
}

#[derive(Debug, Deserialize)]
struct HujjaAveragingWindow {
    unit: String,
    length: u32,
    method: String,
}

#[derive(Debug, Deserialize)]
struct HujjaBusinessActivityScreen {
    #[serde(default)]
    excluded_activities: Vec<HujjaExcludedActivity>,
    #[serde(default)]
    tolerance_tests: Vec<HujjaRatioScreen>,
}

#[derive(Debug, Deserialize)]
struct HujjaExcludedActivity {
    id: String,
    label: String,
    provenance_ref: String,
    #[serde(default)]
    subcategories: Vec<HujjaSubcategory>,
}

#[derive(Debug, Deserialize)]
struct HujjaSubcategory {
    label: String,
}

#[derive(Debug, Deserialize)]
struct HujjaRatioScreen {
    id: String,
    label: String,
    numerator_ref: String,
    denominator_ref: String,
    comparator: String,
    #[serde(deserialize_with = "deserialize_decimal")]
    threshold: Decimal,
    #[serde(default)]
    threshold_provenance_ref: Option<String>,
    #[serde(default)]
    provenance_ref: Option<String>,
    #[serde(default)]
    status_transitions: Option<HujjaStatusTransitions>,
}

#[derive(Debug, Deserialize)]
struct HujjaStatusTransitions {
    from_compliant_to_non_compliant: HujjaC2N,
    from_non_compliant_to_compliant: HujjaN2C,
}

#[derive(Debug, Deserialize)]
struct HujjaC2N {
    tolerance_band: HujjaToleranceBand,
    within_band: HujjaWithinBand,
}

#[derive(Debug, Deserialize)]
struct HujjaToleranceBand {
    #[serde(deserialize_with = "deserialize_decimal")]
    width: Decimal,
}

#[derive(Debug, Deserialize)]
struct HujjaWithinBand {
    trigger: HujjaTransitionTrigger,
}

#[derive(Debug, Deserialize)]
struct HujjaTransitionTrigger {
    required_consecutive_periods: u32,
}

#[derive(Debug, Deserialize)]
struct HujjaN2C {
    requires: HujjaReentryRequires,
    immediate_transition: HujjaImmediateTransition,
}

#[derive(Debug, Deserialize)]
struct HujjaReentryRequires {
    required_consecutive_periods: u32,
}

#[derive(Debug, Deserialize)]
struct HujjaImmediateTransition {
    availability: String,
}

#[derive(Debug, Deserialize)]
struct HujjaPurificationMethod {
    #[serde(default)]
    operand_refs: Vec<String>,
}

fn deserialize_decimal<'de, D>(deserializer: D) -> Result<Decimal, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_yaml_ng::Value::deserialize(deserializer)?;
    match val {
        serde_yaml_ng::Value::String(s) => {
            Decimal::from_str(s.trim()).map_err(serde::de::Error::custom)
        }
        serde_yaml_ng::Value::Number(n) => {
            Decimal::from_str(&n.to_string()).map_err(serde::de::Error::custom)
        }
        _ => Err(serde::de::Error::custom(
            "expected decimal string or number",
        )),
    }
}

fn map_review(review: &HujjaReview) -> Result<ReviewStatus, MizanError> {
    match review.status.as_str() {
        "unreviewed" => Ok(ReviewStatus::Unreviewed),
        "expert_reviewed" => {
            let reviewer = review
                .reviewer
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    MizanError::HujjaCompat("expert_reviewed missing reviewer".to_owned())
                })?
                .to_owned();
            let scope = review
                .scope
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| MizanError::HujjaCompat("expert_reviewed missing scope".to_owned()))?
                .to_owned();
            let date_str = review.date.as_deref().ok_or_else(|| {
                MizanError::HujjaCompat("expert_reviewed missing date".to_owned())
            })?;
            let date = NaiveDate::parse_from_str(date_str, "%Y-%m-%d").map_err(|e| {
                MizanError::HujjaCompat(format!("invalid expert_reviewed date '{date_str}': {e}"))
            })?;
            Ok(ReviewStatus::ExpertReviewed {
                reviewer,
                date,
                scope,
            })
        }
        other => Err(MizanError::HujjaCompat(format!(
            "unsupported review status '{other}'"
        ))),
    }
}

fn map_input_key(input_ref: &str, window: Option<&HujjaAveragingWindow>) -> String {
    let base = input_ref.strip_prefix("in_").unwrap_or(input_ref);
    match window {
        Some(win) if win.method == "trailing_average" => {
            let normalized = if base == "market_capitalization" {
                "market_cap"
            } else {
                base
            };
            let unit = match win.unit.as_str() {
                "months" => "m",
                "days" => "d",
                "weeks" => "w",
                "years" => "y",
                other => other,
            };
            format!("{normalized}_{}{unit}_avg", win.length)
        }
        _ => base.to_owned(),
    }
}

fn operand_to_expr(op: &HujjaOperand) -> Result<Expr, MizanError> {
    if op.computation.combination != "sum" {
        return Err(MizanError::HujjaCompat(format!(
            "unsupported operand combination '{}' for '{}'",
            op.computation.combination, op.id
        )));
    }
    if op.computation.input_refs.is_empty() {
        return Err(MizanError::HujjaCompat(format!(
            "operand '{}' has empty input_refs",
            op.id
        )));
    }
    let window = op.computation.averaging_window.as_ref();
    let mut terms: Vec<Expr> = op
        .computation
        .input_refs
        .iter()
        .map(|input_ref| Expr::Input {
            key: map_input_key(input_ref, window),
        })
        .collect();
    if terms.len() == 1 {
        Ok(terms.remove(0))
    } else {
        Ok(Expr::Add { terms })
    }
}

fn map_comparator(raw: &str) -> Result<Comparator, MizanError> {
    match raw {
        "<" | "lt" => Ok(Comparator::Lt),
        "<=" | "lte" => Ok(Comparator::Lte),
        ">" | "gt" => Ok(Comparator::Gt),
        ">=" | "gte" => Ok(Comparator::Gte),
        other => Err(MizanError::HujjaCompat(format!(
            "unsupported comparator '{other}'"
        ))),
    }
}

fn resolve_evidence_resolution(
    se_id: &str,
    provenance: &[HujjaProvenance],
) -> DocumentaryResolution {
    let mut best: Option<DocumentaryResolution> = None;
    for pv in provenance {
        if !pv.source_evidence_refs.iter().any(|r| r == se_id) {
            continue;
        }
        match pv.documentary_resolution.as_str() {
            "explicit" => return DocumentaryResolution::Explicit,
            "partially_supported" => best = Some(DocumentaryResolution::PartiallySupported),
            "unresolved" | "not_found_after_targeted_review" if best.is_none() => {
                best = Some(DocumentaryResolution::Unresolved);
            }
            _ => {}
        }
    }
    best.unwrap_or(DocumentaryResolution::Explicit)
}

fn resolve_provenance_ref(
    pv_ref: &str,
    pv_map: &HashMap<&str, &HujjaProvenance>,
    se_ids: &mut HashSet<String>,
    source_evidence: &mut Vec<SourceEvidence>,
    default_edition: &str,
    default_url: Option<&str>,
) -> Result<String, MizanError> {
    if let Some(pv) = pv_map.get(pv_ref) {
        if let Some(se_ref) = pv.source_evidence_refs.first() {
            if !se_ids.contains(se_ref.as_str()) {
                return Err(MizanError::HujjaCompat(format!(
                    "provenance '{}' references unknown source_evidence '{}'",
                    pv.id, se_ref
                )));
            }
            return Ok(se_ref.clone());
        }
        if !se_ids.contains(pv.id.as_str()) {
            let resolution = match pv.documentary_resolution.as_str() {
                "explicit" => DocumentaryResolution::Explicit,
                "partially_supported" => DocumentaryResolution::PartiallySupported,
                _ => DocumentaryResolution::Unresolved,
            };
            let locator = pv
                .scope_limit
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Inherited claim without locator in declared evidence set")
                .to_owned();
            se_ids.insert(pv.id.clone());
            source_evidence.push(SourceEvidence {
                id: pv.id.clone(),
                edition: default_edition.to_owned(),
                locator,
                url: default_url.map(str::to_owned),
                resolution,
            });
        }
        return Ok(pv.id.clone());
    }
    if se_ids.contains(pv_ref) {
        return Ok(pv_ref.to_owned());
    }
    Err(MizanError::HujjaCompat(format!(
        "unresolved provenance_ref '{pv_ref}'"
    )))
}

struct ProvenanceCtx<'a> {
    pv_map: &'a HashMap<&'a str, &'a HujjaProvenance>,
    se_ids: &'a mut HashSet<String>,
    source_evidence: &'a mut Vec<SourceEvidence>,
    default_edition: &'a str,
    default_url: Option<&'a str>,
}

fn convert_ratio_screen(
    screen: &HujjaRatioScreen,
    operands: &HashMap<&str, &HujjaOperand>,
    pv_ctx: &mut ProvenanceCtx<'_>,
) -> Result<RatioRule, MizanError> {
    let num_op = operands.get(screen.numerator_ref.as_str()).ok_or_else(|| {
        MizanError::HujjaCompat(format!(
            "screen '{}' references unknown numerator operand '{}'",
            screen.id, screen.numerator_ref
        ))
    })?;
    let den_op = operands
        .get(screen.denominator_ref.as_str())
        .ok_or_else(|| {
            MizanError::HujjaCompat(format!(
                "screen '{}' references unknown denominator operand '{}'",
                screen.id, screen.denominator_ref
            ))
        })?;
    let raw_pv = screen
        .threshold_provenance_ref
        .as_deref()
        .or(screen.provenance_ref.as_deref())
        .ok_or_else(|| {
            MizanError::HujjaCompat(format!("screen '{}' missing provenance_ref", screen.id))
        })?;
    let hysteresis = screen
        .status_transitions
        .as_ref()
        .map(|st| HysteresisPolicy {
            exit_band_pp: st.from_compliant_to_non_compliant.tolerance_band.width,
            exit_consecutive_periods: st
                .from_compliant_to_non_compliant
                .within_band
                .trigger
                .required_consecutive_periods,
            reentry_consecutive_periods: st
                .from_non_compliant_to_compliant
                .requires
                .required_consecutive_periods,
            allow_immediate_reentry: st
                .from_non_compliant_to_compliant
                .immediate_transition
                .availability
                == "present",
        });

    Ok(RatioRule {
        id: screen.id.clone(),
        name: screen.label.clone(),
        numerator: operand_to_expr(num_op)?,
        denominator: operand_to_expr(den_op)?,
        comparator: map_comparator(&screen.comparator)?,
        threshold: screen.threshold,
        hysteresis,
        provenance_ref: resolve_provenance_ref(
            raw_pv,
            pv_ctx.pv_map,
            pv_ctx.se_ids,
            pv_ctx.source_evidence,
            pv_ctx.default_edition,
            pv_ctx.default_url,
        )?,
        doubt_if_unverified_flags: Vec::new(),
    })
}

/// Imports a `halhoulmhamed-droid/hujja` schema v2.0.0 YAML rule file into a `StandardManifest`.
pub fn import_hujja_v2_yaml(yaml: &str) -> Result<StandardManifest, MizanError> {
    let doc: HujjaRuleFileV2 =
        serde_yaml_ng::from_str(yaml).map_err(|e| MizanError::HujjaCompat(e.to_string()))?;

    if doc.schema_version != "2.0.0" {
        return Err(MizanError::HujjaCompat(format!(
            "unsupported hujja schema_version '{}', expected '2.0.0'",
            doc.schema_version
        )));
    }
    if doc.source_evidence.is_empty() {
        return Err(MizanError::HujjaCompat(
            "source_evidence must contain at least one entry".to_owned(),
        ));
    }

    let edition_map: HashMap<&str, &HujjaEdition> = doc
        .methodology
        .editions
        .iter()
        .map(|ed| (ed.id.as_str(), ed))
        .collect();

    let rule_basis_ed = edition_map.get(doc.methodology.rule_basis_edition.as_str());
    let version = rule_basis_ed
        .map(|ed| ed.label.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| doc.rule_file.version.clone());
    let default_edition = rule_basis_ed
        .map(|ed| format!("{} ({})", ed.title, ed.label))
        .unwrap_or_else(|| doc.standard.name.clone());
    let default_url = rule_basis_ed
        .and_then(|ed| ed.official_url.as_ref())
        .map(HujjaOfficialUrl::as_str);

    let review = map_review(&doc.review)?;

    let mut source_evidence = Vec::with_capacity(doc.source_evidence.len());
    let mut se_ids = HashSet::with_capacity(doc.source_evidence.len());
    for se in &doc.source_evidence {
        let edition = edition_map.get(se.edition_ref.as_str()).ok_or_else(|| {
            MizanError::HujjaCompat(format!(
                "source_evidence '{}' references unknown edition '{}'",
                se.id, se.edition_ref
            ))
        })?;
        se_ids.insert(se.id.clone());
        source_evidence.push(SourceEvidence {
            id: se.id.clone(),
            edition: format!("{} ({})", edition.title, edition.label),
            locator: se.locator.clone(),
            url: se
                .url
                .clone()
                .or_else(|| edition.official_url.as_ref().map(|u| u.as_str().to_owned())),
            resolution: resolve_evidence_resolution(&se.id, &doc.provenance),
        });
    }

    let pv_map: HashMap<&str, &HujjaProvenance> = doc
        .provenance
        .iter()
        .map(|pv| (pv.id.as_str(), pv))
        .collect();

    let operands: HashMap<&str, &HujjaOperand> =
        doc.operands.iter().map(|op| (op.id.as_str(), op)).collect();

    let mut pv_ctx = ProvenanceCtx {
        pv_map: &pv_map,
        se_ids: &mut se_ids,
        source_evidence: &mut source_evidence,
        default_edition: &default_edition,
        default_url,
    };

    let mut ratio_rules = Vec::with_capacity(doc.ratio_screens.len());
    for screen in &doc.ratio_screens {
        ratio_rules.push(convert_ratio_screen(screen, &operands, &mut pv_ctx)?);
    }

    let mut business_exclusions = Vec::new();
    let mut tolerance_rules = Vec::new();
    if let Some(bas) = &doc.business_activity_screen {
        for act in &bas.excluded_activities {
            let mut blocked_keywords = vec![act.label.to_lowercase()];
            for sub in &act.subcategories {
                let kw = sub.label.to_lowercase();
                if !blocked_keywords.contains(&kw) {
                    blocked_keywords.push(kw);
                }
            }
            business_exclusions.push(BusinessExclusionRule {
                id: act.id.clone(),
                category: act.label.clone(),
                blocked_industries: Vec::new(),
                blocked_keywords,
                provenance_ref: resolve_provenance_ref(
                    &act.provenance_ref,
                    pv_ctx.pv_map,
                    pv_ctx.se_ids,
                    pv_ctx.source_evidence,
                    pv_ctx.default_edition,
                    pv_ctx.default_url,
                )?,
            });
        }
        for tol in &bas.tolerance_tests {
            tolerance_rules.push(convert_ratio_screen(tol, &operands, &mut pv_ctx)?);
        }
    }

    let (purification_numerator, purification_denominator) = if let Some(method) = doc
        .purification_methods
        .iter()
        .find(|m| m.operand_refs.len() >= 2)
    {
        let num_op = operands
            .get(method.operand_refs[0].as_str())
            .ok_or_else(|| {
                MizanError::HujjaCompat(format!(
                    "purification_method references unknown operand '{}'",
                    method.operand_refs[0]
                ))
            })?;
        let den_op = operands
            .get(method.operand_refs[1].as_str())
            .ok_or_else(|| {
                MizanError::HujjaCompat(format!(
                    "purification_method references unknown operand '{}'",
                    method.operand_refs[1]
                ))
            })?;
        (operand_to_expr(num_op)?, operand_to_expr(den_op)?)
    } else if let Some(first_tol) = tolerance_rules.first() {
        (first_tol.numerator.clone(), first_tol.denominator.clone())
    } else {
        (
            Expr::Const {
                value: Decimal::ZERO,
            },
            Expr::Const {
                value: Decimal::ONE,
            },
        )
    };

    ratio_rules.extend(tolerance_rules);
    if ratio_rules.is_empty() {
        return Err(MizanError::HujjaCompat(
            "no ratio_screens or tolerance_tests found".to_owned(),
        ));
    }

    Ok(StandardManifest {
        schema_version: doc.schema_version,
        id: doc.standard.id,
        name: doc.standard.name,
        provider: doc.standard.provider,
        version,
        review,
        source_evidence,
        business_exclusions,
        ratio_rules,
        purification_numerator,
        purification_denominator,
    })
}
