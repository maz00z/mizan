use crate::error::MizanError;
use crate::types::{Expr, LeasePolicy};
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::BTreeMap;

pub fn eval_expr(
    expr: &Expr,
    facts: &BTreeMap<String, Decimal>,
    lease_policy: LeasePolicy,
    expr_name: &str,
) -> Result<Option<Decimal>, MizanError> {
    match expr {
        Expr::Input { key } => Ok(facts.get(key).copied()),
        Expr::Const { value } => Ok(Some(*value)),
        Expr::Add { terms } => {
            let mut acc = Decimal::ZERO;
            for term in terms {
                match eval_expr(term, facts, lease_policy, expr_name)? {
                    Some(val) => {
                        acc = acc
                            .checked_add(val)
                            .ok_or_else(|| overflow_err(expr_name))?;
                    }
                    None => return Ok(None),
                }
            }
            Ok(Some(acc))
        }
        Expr::Sub { left, right } => {
            let Some(l) = eval_expr(left, facts, lease_policy, expr_name)? else {
                return Ok(None);
            };
            let Some(r) = eval_expr(right, facts, lease_policy, expr_name)? else {
                return Ok(None);
            };
            l.checked_sub(r)
                .map(Some)
                .ok_or_else(|| overflow_err(expr_name))
        }
        Expr::Mul { left, right } => {
            let Some(l) = eval_expr(left, facts, lease_policy, expr_name)? else {
                return Ok(None);
            };
            let Some(r) = eval_expr(right, facts, lease_policy, expr_name)? else {
                return Ok(None);
            };
            l.checked_mul(r)
                .map(Some)
                .ok_or_else(|| overflow_err(expr_name))
        }
        Expr::Div {
            numerator,
            denominator,
        } => {
            let num = eval_expr(numerator, facts, lease_policy, expr_name)?;
            let den = eval_expr(denominator, facts, lease_policy, expr_name)?;
            match (num, den) {
                (_, Some(d)) if d.is_zero() => Err(MizanError::DivisionByZero {
                    expr_name: expr_name.to_owned(),
                }),
                (Some(n), Some(d)) => n
                    .checked_div(d)
                    .map(Some)
                    .ok_or_else(|| overflow_err(expr_name)),
                _ => Ok(None),
            }
        }
        Expr::ClampMin { expr, min } => {
            let Some(val) = eval_expr(expr, facts, lease_policy, expr_name)? else {
                return Ok(None);
            };
            Ok(Some(val.max(*min)))
        }
        Expr::LeaseBranch {
            inclusive,
            exclusive,
        } => match lease_policy {
            LeasePolicy::Inclusive => eval_expr(inclusive, facts, lease_policy, expr_name),
            LeasePolicy::Exclusive => eval_expr(exclusive, facts, lease_policy, expr_name),
        },
    }
}

pub fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn canonical_json_blake3<T: Serialize>(val: &T) -> Result<String, MizanError> {
    let canonical_value =
        serde_json::to_value(val).map_err(|e| MizanError::ManifestParse(e.to_string()))?;
    let bytes = serde_json::to_vec(&canonical_value)
        .map_err(|e| MizanError::ManifestParse(e.to_string()))?;
    Ok(blake3_hex(&bytes))
}

fn overflow_err(expr_name: &str) -> MizanError {
    MizanError::InvalidManifest {
        rule_id: expr_name.to_owned(),
        reason: "decimal arithmetic overflow".to_owned(),
    }
}
