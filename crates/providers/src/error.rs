use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("HTTP error status {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("failed to parse provider payload: {0}")]
    Parse(String),
    #[error("unsupported or offline provider: {0}")]
    Unavailable(String),
}
