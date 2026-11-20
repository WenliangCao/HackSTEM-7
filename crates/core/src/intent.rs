use thiserror::Error;

use crate::model::{ParsedIntent, Site};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IntentError {
    #[error("invalid intent JSON: {0}")]
    InvalidJson(String),
    #[error("unknown site id: {0}")]
    UnknownSite(String),
    #[error("missing required field: {0}")]
    MissingField(&'static str),
}

/// Parse and strictly validate an LLM JSON intent payload against known sites.
pub fn parse_and_validate_intent(
    _raw_json: &str,
    _known_sites: &[Site],
) -> Result<ParsedIntent, IntentError> {
    todo!("implemented by Agent D")
}
