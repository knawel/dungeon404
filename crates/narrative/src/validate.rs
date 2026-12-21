//! Schema-to-domain translation and semantic validation.
//!
//! The purpose-independent checks live here: duplicate before stale,
//! envelope match, text sanitisation and an authoritative dry run against
//! the world. M3 adds the floor adjustment's own rules.

use dungeon404_domain::{Command, DomainError, NarrativeBatch, RequestId, World, WorldRevision};
use thiserror::Error;

use crate::SCHEMA_VERSION;
use crate::proposal::NarrativeProposal;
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
/// world at its base revision. Only this crate can construct one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProposal {
    batch: NarrativeBatch,
}

impl ValidatedProposal {
    pub fn batch(&self) -> &NarrativeBatch {
        &self.batch
    }

    pub fn request_id(&self) -> &RequestId {
        &self.batch.request_id
    }

    pub fn base_revision(&self) -> WorldRevision {
        self.batch.base_revision
    }

    pub fn into_command(self) -> Command {
        Command::Narrative(self.batch)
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
    if world.revision() != request.base_revision {
        return Err(ValidationError::Stale {
            base: request.base_revision,
            current: world.revision(),
        });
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
    let presentation = sanitize(&proposal.presentation, true);
    // Each purpose translates its intents here (none until M3).
    let commands = proposal
        .intents
        .into_iter()
        .map(|intent| match intent {})
        .collect();
    if !issues.is_empty() {
        return Err(ValidationError::Rejected(issues));
    }

    let batch = NarrativeBatch {
        request_id: request.request_id.clone(),
        base_revision: request.base_revision,
        presentation,
        commands,
    };
    // Authoritative dry run on a scratch copy: the engine has the final word.
    match world.clone().execute(&Command::Narrative(batch.clone())) {
        Ok(_) => {}
        Err(DomainError::StaleRevision { base, current }) => {
            return Err(ValidationError::Stale { base, current });
        }
        Err(DomainError::DuplicateRequest(id)) => return Err(ValidationError::Duplicate(id)),
        Err(e) => return Err(ValidationError::Rejected(vec![e.to_string()])),
    }
    Ok(ValidatedProposal { batch })
}
