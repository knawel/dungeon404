use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

/// Raw provider output plus metadata. `output` is untrusted until validated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderResponse {
    pub output: String,
    pub model: String,
    pub usage: Usage,
}

/// Provider failure classes. None of them may mutate state.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProviderError {
    #[error("provider timed out")]
    Timeout,
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    #[error("rate limited")]
    RateLimited { retry_after_secs: Option<u32> },
    #[error("model refused: {0}")]
    Refusal(String),
    #[error("incomplete response: {0}")]
    Incomplete(String),
    #[error("authentication failed")]
    Authentication,
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("local budget exhausted")]
    BudgetExceeded,
    #[error("request cancelled")]
    Cancelled,
}

impl ProviderError {
    /// Whether one bounded retry is reasonable.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Timeout | Self::Unavailable(_) | Self::RateLimited { .. }
        )
    }
}
