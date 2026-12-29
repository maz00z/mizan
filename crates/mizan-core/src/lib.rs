#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod error;
pub mod eval;
pub mod expr;
pub mod hujja_compat;
pub mod purify;
pub mod types;

pub use error::MizanError;
pub use eval::{
    evaluate_matrix, evaluate_overlay, evaluate_standard, load_overlay_yaml, load_standard_yaml,
    validate_manifest,
};
pub use expr::{blake3_hex, canonical_json_blake3, eval_expr};
pub use hujja_compat::import_hujja_v2_yaml;
pub use purify::{NON_DGR_OBLIGATION_NOTE, compute_purification};
pub use types::*;
