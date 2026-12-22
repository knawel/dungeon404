//! Deterministic replay of accepted journals. Never calls a provider:
//! narrative batches carry their accepted text and are re-executed as typed
//! commands.

use dungeon404_domain::{DomainError, StateHash, World, WorldRevision};
use thiserror::Error;

use crate::journal::{CampaignRecord, JournalEntry, Snapshot, Upgrade};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ReplayError {
    #[error(
        "campaign uses ruleset {found}/content {found_content}; this build has {expected}/{expected_content}"
    )]
    VersionMismatch {
        expected: u32,
        found: u32,
        expected_content: String,
        found_content: String,
    },
    #[error("genesis state differs from the recorded campaign")]
    GenesisMismatch,
    #[error("journal gap: expected {expected}, found {found}")]
    Gap {
        expected: WorldRevision,
        found: WorldRevision,
    },
    #[error("recorded command at {revision} was rejected on replay: {error}")]
    Rejected {
        revision: WorldRevision,
        error: DomainError,
    },
    #[error("events diverged at {0}")]
    EventsDiverged(WorldRevision),
    #[error("state hash diverged at {revision}: recorded {recorded}, replayed {replayed}")]
    HashMismatch {
        revision: WorldRevision,
        recorded: StateHash,
        replayed: StateHash,
    },
    #[error("snapshot: {0}")]
    Snapshot(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    pub entries: usize,
    pub final_revision: WorldRevision,
    pub final_hash: StateHash,
}

fn hash(world: &World) -> Result<StateHash, ReplayError> {
    world
        .state_hash()
        .map_err(|e| ReplayError::Snapshot(e.to_string()))
}

/// Recreate the genesis world of `campaign`, checking versions and hash.
pub fn genesis(campaign: &CampaignRecord) -> Result<World, ReplayError> {
    let world = World::new_campaign(campaign.seed)
        .map_err(|e| ReplayError::Snapshot(format!("genesis: {e}")))?;
    if world.ruleset_version() != campaign.ruleset_version
        || world.content_version() != campaign.content_version
    {
        return Err(ReplayError::VersionMismatch {
            expected: world.ruleset_version(),
            found: campaign.ruleset_version,
            expected_content: world.content_version().to_owned(),
            found_content: campaign.content_version.clone(),
        });
    }
    if hash(&world)? != campaign.genesis_hash {
        return Err(ReplayError::GenesisMismatch);
    }
    Ok(world)
}

/// The state replay starts from: the last upgrade's, or genesis.
pub fn base(campaign: &CampaignRecord, upgrade: Option<&Upgrade>) -> Result<World, ReplayError> {
    let Some(u) = upgrade else {
        return genesis(campaign);
    };
    let expected = crate::upgrade::current();
    if u.to != expected {
        return Err(ReplayError::VersionMismatch {
            expected: expected.ruleset,
            found: u.to.ruleset,
            expected_content: expected.content,
            found_content: u.to.content.clone(),
        });
    }
    restore(&u.state)
}

/// Restore a snapshot and verify its hash.
pub fn restore(snapshot: &Snapshot) -> Result<World, ReplayError> {
    let world: World = serde_json::from_str(&snapshot.state_json)
        .map_err(|e| ReplayError::Snapshot(e.to_string()))?;
    let actual = hash(&world)?;
    if world.revision() != snapshot.revision || actual != snapshot.state_hash {
        return Err(ReplayError::HashMismatch {
            revision: snapshot.revision,
            recorded: snapshot.state_hash,
            replayed: actual,
        });
    }
    Ok(world)
}

/// Re-execute `entries` on `world`, verifying each against the record.
pub fn apply_entries(world: &mut World, entries: &[JournalEntry]) -> Result<(), ReplayError> {
    for entry in entries {
        let expected = world
            .revision()
            .next()
            .map_err(|e| ReplayError::Snapshot(e.to_string()))?;
        if entry.revision != expected {
            return Err(ReplayError::Gap {
                expected,
                found: entry.revision,
            });
        }
        let committed = world
            .execute(&entry.command)
            .map_err(|error| ReplayError::Rejected {
                revision: entry.revision,
                error,
            })?;
        if committed.events != entry.events {
            return Err(ReplayError::EventsDiverged(entry.revision));
        }
        let replayed = hash(world)?;
        if replayed != entry.state_hash {
            return Err(ReplayError::HashMismatch {
                revision: entry.revision,
                recorded: entry.state_hash,
                replayed,
            });
        }
    }
    Ok(())
}

/// Full replay from genesis.
pub fn replay(
    campaign: &CampaignRecord,
    entries: &[JournalEntry],
) -> Result<(World, ReplayReport), ReplayError> {
    replay_from(genesis(campaign)?, entries)
}

/// Replay from a verified [`base`].
pub fn replay_from(
    mut world: World,
    entries: &[JournalEntry],
) -> Result<(World, ReplayReport), ReplayError> {
    apply_entries(&mut world, entries)?;
    let report = ReplayReport {
        entries: entries.len(),
        final_revision: world.revision(),
        final_hash: hash(&world)?,
    };
    Ok((world, report))
}
