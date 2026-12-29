use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MizanError {
    #[error("rule manifest parse error: {0}")]
    ManifestParse(String),
    #[error("invalid rule manifest '{rule_id}': {reason}")]
    InvalidManifest { rule_id: String, reason: String },
    #[error("division by zero while evaluating expression '{expr_name}'")]
    DivisionByZero { expr_name: String },
    #[error("invalid regex pattern '{pattern}': {reason}")]
    InvalidPattern { pattern: String, reason: String },
    #[error("invalid purification input for lot '{lot_id}': {reason}")]
    InvalidPurificationInput { lot_id: String, reason: String },
    #[error("hujja compatibility import error: {0}")]
    HujjaCompat(String),
}
