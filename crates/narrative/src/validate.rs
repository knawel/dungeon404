//! Schema-to-domain translation and semantic validation.
//!
//! Generic checks first: the purpose is supported, the request is not a
//! duplicate (checked before staleness, so a redelivered response never
//! looks merely late), the world has not moved on, and the envelope echoes
//! the request. Then the floor adjustment's own rules:
//! - every intent names a declared knob of the right kind, at most once;
//! - option values are in the knob's domain;
//! - text is sanitised (terminal escapes and control characters stripped)
//!   and must fit its slot;
//! - nothing contradicts committed events (a dead character cannot be
//!   present);
//! - the recap is bounded;
//! - and an authoritative dry run of the resulting `EnterFloor` command
//!   against a copy of the world (reward budget, solvable placement).
//!
//! Knobs the model leaves out keep the offline baseline (the fallback
//! rules' choice), so the model adjusts the rules' answer rather than
//! starting from the defaults.

use std::collections::BTreeSet;

use dungeon404_domain::content::KnobDef;
use dungeon404_domain::world::limits;
use dungeon404_domain::{
    AdjustmentSource, Command, DomainError, FloorEntry, RequestId, World, WorldRevision,
};
use thiserror::Error;

use crate::SCHEMA_VERSION;
use crate::proposal::{NarrativeProposal, ProposedIntent};
use crate::purpose::NarrativePurpose;
use crate::request::NarrativeRequest;
use crate::sanitize::sanitize;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    /// The world moved on; discard or regenerate.
    #[error("stale proposal: based on {base}, world is at {current}")]
    Stale {
        base: WorldRevision,
        current: WorldRevision,
    },
    /// The proposal was already committed (idempotent retry).
    #[error("request {0} already committed")]
    Duplicate(RequestId),
    #[error("purpose {0} is not supported in this milestone")]
    UnsupportedPurpose(&'static str),
    #[error("proposal rejected: {}", .0.join("; "))]
    Rejected(Vec<String>),
}

/// A proposal that passed every check and dry-ran successfully against the
/// world. Only this crate can construct one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProposal {
    request_id: RequestId,
    command: Command,
}

impl ValidatedProposal {
    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    /// The command to commit.
    pub fn command(&self) -> &Command {
        &self.command
    }

    pub fn into_command(self) -> Command {
        self.command
    }
}

/// Validate `proposal` for `request` against the current `world`.
pub fn validate(
    proposal: NarrativeProposal,
    request: &NarrativeRequest,
    world: &World,
) -> Result<ValidatedProposal, ValidationError> {
    if !request.purpose.is_supported() {
        return Err(ValidationError::UnsupportedPurpose(request.purpose.label()));
    }
    // Duplicate first: a redelivered response must not look merely stale.
    if world.is_request_committed(&request.request_id) {
        return Err(ValidationError::Duplicate(request.request_id.clone()));
    }
    let stale = || ValidationError::Stale {
        base: request.base_revision,
        current: world.revision(),
    };
    match &request.report_hash {
        // A floor adjustment answers a report, not a revision: it stays
        // good while the report is the same.
        Some(hash) => {
            if *hash != world.floor_report().decision_hash() {
                return Err(stale());
            }
        }
        None => {
            if world.revision() != request.base_revision {
                return Err(stale());
            }
        }
    }

    let mut issues = Vec::new();
    if proposal.schema_version != SCHEMA_VERSION {
        issues.push(format!("schema_version {}", proposal.schema_version));
    }
    if proposal.request_id != request.request_id.as_str() {
        issues.push("request_id does not match the request".to_owned());
    }
    if proposal.base_revision != request.base_revision.get() {
        issues.push("base_revision does not match the request".to_owned());
    }
    let command = match &request.purpose {
        NarrativePurpose::FloorAdjustment { floor } => {
            floor_adjustment(proposal, request, world, floor, &mut issues)
        }
    };
    if !issues.is_empty() {
        return Err(ValidationError::Rejected(issues));
    }
    let Some(command) = command else {
        return Err(ValidationError::Rejected(vec!["no command".into()]));
    };

    // Authoritative dry run on a scratch copy: the engine has the final word.
    match world.clone().execute(&command) {
        Ok(_) => {}
        Err(DomainError::DuplicateRequest(id)) => return Err(ValidationError::Duplicate(id)),
        Err(e) => return Err(ValidationError::Rejected(vec![e.to_string()])),
    }
    Ok(ValidatedProposal {
        request_id: request.request_id.clone(),
        command,
    })
}

/// Translate a floor adjustment into an `EnterFloor` command, collecting
/// every issue rather than stopping at the first.
fn floor_adjustment(
    proposal: NarrativeProposal,
    request: &NarrativeRequest,
    world: &World,
    floor: &str,
    issues: &mut Vec<String>,
) -> Option<Command> {
    let Some(next) = world.next_floor().filter(|f| f.key == floor) else {
        issues.push(format!("{floor} is not the next floor"));
        return None;
    };
    let mut knobs = next.fallback(&world.floor_report()).knobs;
    let mut seen = BTreeSet::new();
    for intent in proposal.intents {
        let (key, value, is_text) = match intent {
            ProposedIntent::SetKnob { knob, value } => (knob, value, false),
            ProposedIntent::WriteSlot { knob, text } => {
                // Strip terminal escapes and control characters; collapse
                // to one line.
                (knob, sanitize(&text, false), true)
            }
        };
        let Some(def) = next.knob(&key) else {
            issues.push(format!("unknown knob {key}"));
            continue;
        };
        if !seen.insert(key.clone()) {
            issues.push(format!("{key} set twice"));
            continue;
        }
        let slot = matches!(def, KnobDef::TextSlot { .. });
        if slot != is_text {
            issues.push(format!(
                "{key}: use {} for a {} knob",
                if slot { "write_slot" } else { "set_knob" },
                def.kind()
            ));
            continue;
        }
        if is_text && value.is_empty() {
            issues.push(format!("{key}: empty text"));
            continue;
        }
        knobs.set(key, value);
    }
    if let Err(problems) = knobs.check(next) {
        issues.extend(problems);
    }
    issues.extend(next.contradictions(&knobs, world));

    let recap = sanitize(&proposal.presentation, false);
    if recap.chars().count() > limits::MAX_RECAP {
        issues.push(format!(
            "recap longer than {} characters",
            limits::MAX_RECAP
        ));
    }
    // Names of secrets the player has not learned must not surface in
    // generated text (the context leaves them out; this catches leaks of
    // the keys themselves).
    let hidden: Vec<String> = world
        .facts()
        .filter(|f| !world.player_knows(f.id))
        .filter_map(|f| f.key.clone())
        .collect();
    let texts = std::iter::once(recap.as_str()).chain(
        next.knobs
            .iter()
            .filter(|k| matches!(k, KnobDef::TextSlot { .. }))
            .filter_map(|k| knobs.explicit(k.key())),
    );
    for text in texts {
        if let Some(s) = hidden.iter().find(|s| text.contains(s.as_str())) {
            issues.push(format!("text names the hidden secret {s}"));
        }
    }
    Some(Command::EnterFloor(FloorEntry {
        floor: next.key.clone(),
        knobs,
        source: AdjustmentSource::Model {
            request: request.request_id.clone(),
        },
        recap: (!recap.is_empty()).then_some(recap),
    }))
}
