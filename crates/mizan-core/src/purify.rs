use crate::error::MizanError;
use crate::types::{
    LotPurificationInput, LotPurificationOutput, PurificationMethod, PurificationReport,
    StandardVerdict,
};
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::BTreeMap;

/// ATO non-deductibility notice: mandatory Shariah purification is not a voluntary DGR gift.
pub const NON_DGR_OBLIGATION_NOTE: &str = "Shariah purification obligation — NOT a tax-deductible DGR donation (track separately from ATO charitable deductions).";

const PURIFICATION_SCALE_DP: u32 = 4;

pub fn compute_purification(
    lots: &[LotPurificationInput],
    verdicts_by_ticker: &BTreeMap<String, StandardVerdict>,
    method: PurificationMethod,
    base_currency: &str,
) -> Result<PurificationReport, MizanError> {
    let verdicts_ci: BTreeMap<String, &StandardVerdict> = verdicts_by_ticker
        .iter()
        .map(|(ticker, verdict)| (ticker.trim().to_ascii_uppercase(), verdict))
        .collect();

    let mut outputs = Vec::with_capacity(lots.len());
    let mut total_dividend_method_base = Decimal::ZERO;
    let mut total_holding_method_base = Decimal::ZERO;

    for lot in lots {
        validate_lot(lot)?;

        let key = lot.ticker.trim().to_ascii_uppercase();
        let verdict =
            verdicts_ci
                .get(&key)
                .copied()
                .ok_or_else(|| MizanError::InvalidPurificationInput {
                    lot_id: lot.lot_id.clone(),
                    reason: format!("no standard verdict found for ticker '{}'", lot.ticker),
                })?;

        let purification_ratio = match verdict.purification_ratio {
            Some(r) => r.max(Decimal::ZERO),
            None if matches!(
                method,
                PurificationMethod::DividendRatio | PurificationMethod::Both
            ) =>
            {
                return Err(MizanError::InvalidPurificationInput {
                    lot_id: lot.lot_id.clone(),
                    reason: format!("verdict for '{}' is missing purification_ratio", lot.ticker),
                });
            }
            None => Decimal::ZERO,
        };

        let non_compliant_income_per_share = match verdict.non_compliant_income_per_share {
            Some(ncis) => ncis.max(Decimal::ZERO),
            None if matches!(
                method,
                PurificationMethod::HoldingBased | PurificationMethod::Both
            ) =>
            {
                return Err(MizanError::InvalidPurificationInput {
                    lot_id: lot.lot_id.clone(),
                    reason: format!(
                        "verdict for '{}' is missing non_compliant_income_per_share",
                        lot.ticker
                    ),
                });
            }
            None => Decimal::ZERO,
        };

        let non_compliant_income_per_share_base = non_compliant_income_per_share
            .checked_mul(lot.filing_to_base_fx)
            .ok_or_else(|| overflow_lot(&lot.lot_id))?;

        let dividend_method_purification_base = if matches!(
            method,
            PurificationMethod::DividendRatio | PurificationMethod::Both
        ) {
            lot.dividend_received_base
                .checked_mul(purification_ratio)
                .ok_or_else(|| overflow_lot(&lot.lot_id))?
                .round_dp_with_strategy(
                    PURIFICATION_SCALE_DP,
                    RoundingStrategy::MidpointNearestEven,
                )
        } else {
            Decimal::ZERO
        };

        let holding_method_purification_base = if matches!(
            method,
            PurificationMethod::HoldingBased | PurificationMethod::Both
        ) {
            let time_fraction = Decimal::from(lot.holding_days_in_fy)
                .checked_div(Decimal::from(lot.days_in_fy))
                .ok_or_else(|| overflow_lot(&lot.lot_id))?;
            lot.shares_held_on_ex_div
                .checked_mul(time_fraction)
                .and_then(|v| v.checked_mul(non_compliant_income_per_share_base))
                .ok_or_else(|| overflow_lot(&lot.lot_id))?
                .round_dp_with_strategy(
                    PURIFICATION_SCALE_DP,
                    RoundingStrategy::MidpointNearestEven,
                )
        } else {
            Decimal::ZERO
        };

        total_dividend_method_base = total_dividend_method_base
            .checked_add(dividend_method_purification_base)
            .ok_or_else(|| overflow_lot(&lot.lot_id))?;
        total_holding_method_base = total_holding_method_base
            .checked_add(holding_method_purification_base)
            .ok_or_else(|| overflow_lot(&lot.lot_id))?;

        outputs.push(LotPurificationOutput {
            lot_id: lot.lot_id.clone(),
            ticker: lot.ticker.clone(),
            fiscal_year: lot.fiscal_year.clone(),
            dividend_method_purification_base,
            holding_method_purification_base,
            purification_ratio,
            non_compliant_income_per_share_base,
            non_dgr_obligation_note: NON_DGR_OBLIGATION_NOTE.to_owned(),
            snapshot_blake3: verdict.snapshot_blake3.clone(),
            manifest_blake3: verdict.manifest_blake3.clone(),
        });
    }

    Ok(PurificationReport {
        base_currency: base_currency.to_owned(),
        method,
        total_dividend_method_base,
        total_holding_method_base,
        lots: outputs,
    })
}

fn validate_lot(lot: &LotPurificationInput) -> Result<(), MizanError> {
    if lot.days_in_fy == 0 {
        return Err(MizanError::InvalidPurificationInput {
            lot_id: lot.lot_id.clone(),
            reason: "days_in_fy must be greater than 0".to_owned(),
        });
    }
    if lot.holding_days_in_fy > lot.days_in_fy {
        return Err(MizanError::InvalidPurificationInput {
            lot_id: lot.lot_id.clone(),
            reason: format!(
                "holding_days_in_fy ({}) cannot exceed days_in_fy ({})",
                lot.holding_days_in_fy, lot.days_in_fy
            ),
        });
    }
    if lot.shares_held_on_ex_div < Decimal::ZERO {
        return Err(MizanError::InvalidPurificationInput {
            lot_id: lot.lot_id.clone(),
            reason: "shares_held_on_ex_div must be non-negative".to_owned(),
        });
    }
    if lot.dividend_received_base < Decimal::ZERO {
        return Err(MizanError::InvalidPurificationInput {
            lot_id: lot.lot_id.clone(),
            reason: "dividend_received_base must be non-negative".to_owned(),
        });
    }
    if lot.filing_to_base_fx <= Decimal::ZERO {
        return Err(MizanError::InvalidPurificationInput {
            lot_id: lot.lot_id.clone(),
            reason: "filing_to_base_fx must be greater than 0".to_owned(),
        });
    }
    Ok(())
}

fn overflow_lot(lot_id: &str) -> MizanError {
    MizanError::InvalidPurificationInput {
        lot_id: lot_id.to_owned(),
        reason: "decimal arithmetic overflow".to_owned(),
    }
}
