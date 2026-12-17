//! Strict wire format of a narrative proposal (schema version 1).
//!
//! Unknown fields and unknown intent types are rejected. References use the
//! textual forms `player`, `c<N>` (character), `k<N>` (fact) and `@name`
//! (temporary reference defined earlier in the same proposal).

use dungeon404_domain::{RewardTier, Tier};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_RAW_BYTES: usize = 32 * 1024;
/// Floor packages are the largest proposals (cast, secrets, clue, quest).
pub const MAX_INTENTS: usize = 24;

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

// Short-lived parse DTO: keeping variants inline keeps the internally tagged
// wire shape flat; the size difference costs nothing measurable here.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", deny_unknown_fields)]
pub enum ProposedIntent {
    /// Floor preparation only, and first: names the floor's theme.
    PrepareFloor {
        theme: String,
    },
    /// Floor preparation only: turn a spare office into this affordance.
    RequestAffordance {
        affordance: String,
    },
    /// Floor preparation only: a readable note pointing to a secret.
    PlaceClue {
        secret: String,
        location: String,
        text: String,
    },
    IntroduceCharacter {
        #[serde(rename = "ref")]
        reference: String,
        archetype: String,
        tier: Tier,
        name: String,
        species: String,
        appearance: String,
        voice: String,
        traits: Vec<String>,
        public_motive: String,
        private_motive: String,
        /// Required for major characters.
        short_goal: Option<String>,
        long_goal: Option<String>,
        faction: Option<String>,
        location: String,
    },
    AddSecret {
        #[serde(rename = "ref")]
        reference: Option<String>,
        subject: Option<String>,
        statement: String,
        known_by: Vec<String>,
    },
    RevealFact {
        fact: String,
    },
    AddBelief {
        holder: String,
        statement: String,
    },
    AdjustRelationship {
        from: String,
        to: String,
        delta: i8,
    },
    OpenThread {
        #[serde(rename = "ref")]
        reference: Option<String>,
        stakes: String,
    },
    Dialogue {
        speaker: String,
        line: String,
    },
    /// Retrieve quest: the engine places a new `item` in `location`.
    OfferQuest {
        #[serde(rename = "ref")]
        reference: Option<String>,
        giver: String,
        primitive: QuestPrimitiveKind,
        item: String,
        location: String,
        reward_tier: RewardTier,
    },
}

/// Quest primitives accepted on the wire. Only `retrieve` in M1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestPrimitiveKind {
    Retrieve,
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
        let unknown = base.replace("[]", r#"[{"type":"grant_item","item":"sword"}]"#);
        assert!(matches!(
            parse_proposal(&unknown),
            Err(ParseError::Malformed(_))
        ));
        let extra_in_intent = base.replace(
            "[]",
            r#"[{"type":"dialogue","speaker":"c2","line":"hi","damage":5}]"#,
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
