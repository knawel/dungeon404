//! Strict wire format of a narrative proposal (schema version 2).
//!
//! Unknown fields and unknown intent types are rejected.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_RAW_BYTES: usize = 32 * 1024;
/// A floor declares at most this many knobs worth of intents.
pub const MAX_INTENTS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NarrativeProposal {
    pub schema_version: u32,
    pub request_id: String,
    pub base_revision: u64,
    /// Player-facing narration shown only after commit.
    pub presentation: String,
    pub intents: Vec<ProposedIntent>,
}

/// Typed intents of a floor adjustment. `presentation` carries the recap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProposedIntent {
    /// Pick one of a knob's declared options.
    SetKnob { knob: String, value: String },
    /// Rewrite a text slot's line.
    WriteSlot { knob: String, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("response is empty")]
    Empty,
    #[error("response exceeds {MAX_RAW_BYTES} bytes")]
    TooLarge,
    #[error("malformed proposal: {0}")]
    Malformed(String),
    #[error("too many intents ({0} > {MAX_INTENTS})")]
    TooManyIntents(usize),
}

/// Parse raw provider output. Does not check semantics.
pub fn parse_proposal(raw: &str) -> Result<NarrativeProposal, ParseError> {
    if raw.trim().is_empty() {
        return Err(ParseError::Empty);
    }
    if raw.len() > MAX_RAW_BYTES {
        return Err(ParseError::TooLarge);
    }
    let proposal: NarrativeProposal = serde_json::from_str(raw).map_err(|e| {
        // Error text can quote input; keep it short and terminal-safe.
        let msg: String = e.to_string().chars().take(160).collect();
        ParseError::Malformed(crate::sanitize::sanitize(&msg, false))
    })?;
    if proposal.intents.len() > MAX_INTENTS {
        return Err(ParseError::TooManyIntents(proposal.intents.len()));
    }
    Ok(proposal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_fields_and_intents() {
        let base = r#"{"schema_version":1,"request_id":"r1","base_revision":0,"presentation":"x","intents":[]}"#;
        assert!(parse_proposal(base).is_ok());
        let extra = base.replace("\"intents\"", "\"hp\":99,\"intents\"");
        assert!(matches!(
            parse_proposal(&extra),
            Err(ParseError::Malformed(_))
        ));
        let ok = base.replace("[]", r#"[{"type":"set_knob","knob":"k","value":"v"}]"#);
        assert!(parse_proposal(&ok).is_ok());
        let unknown = base.replace("[]", r#"[{"type":"grant_item","item":"sword"}]"#);
        assert!(matches!(
            parse_proposal(&unknown),
            Err(ParseError::Malformed(_))
        ));
        let extra_in_intent = base.replace(
            "[]",
            r#"[{"type":"write_slot","knob":"k","text":"hi","damage":5}]"#,
        );
        assert!(matches!(
            parse_proposal(&extra_in_intent),
            Err(ParseError::Malformed(_))
        ));
        assert_eq!(parse_proposal("  "), Err(ParseError::Empty));
        assert!(matches!(
            parse_proposal("{not json"),
            Err(ParseError::Malformed(_))
        ));
    }
}
