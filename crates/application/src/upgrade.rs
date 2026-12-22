//! Save upgrades (ADR 0009).
//!
//! A journal can only be re-executed by the rules that wrote it. When the
//! rules or the content change, the saved *state* is carried over instead:
//! a chain of [`UpgradeStep`]s edits its JSON, the result is checked
//! against the current content, and it becomes the campaign's new replay
//! base. Entries up to that revision stay in the database but are never
//! executed again.

use dungeon404_domain::{RULESET_VERSION, StateHash, World, WorldRevision, content};
use serde_json::{Value, json};
use thiserror::Error;

use crate::journal::{Snapshot, Upgrade, Version};

/// One supported version change. Add a step to [`STEPS`] in the same commit
/// as a change of `RULESET_VERSION` or `CONTENT_VERSION`.
#[derive(Debug, Clone, Copy)]
pub struct UpgradeStep {
    pub from: (u32, &'static str),
    pub to: (u32, &'static str),
    /// Edit the state. The version fields are updated afterwards. Also run
    /// on the saved start of the floor.
    pub apply: fn(&mut Value) -> Result<(), String>,
}

/// Every supported step. Support starts with the first M5 version (ruleset
/// 9, `campaign-m4.6`).
pub const STEPS: &[UpgradeStep] = &[
    // Floor 3 and investigate quests. Everything saved is still valid; a
    // finished campaign is now only between floors.
    UpgradeStep {
        from: (9, "campaign-m4.6"),
        to: (10, "campaign-m5.1"),
        apply: reopen_campaign,
    },
    // Floor 4.
    UpgradeStep {
        from: (10, "campaign-m5.1"),
        to: (10, "campaign-m5.2"),
        apply: reopen_campaign,
    },
    // The finale and floor restarts. A finished campaign stays finished and
    // gets its ending. The floor in progress has no recorded start, so it
    // cannot be started again; the next one can.
    UpgradeStep {
        from: (10, "campaign-m5.2"),
        to: (11, "campaign-m5.3"),
        apply: |_| Ok(()),
    },
    // Quest items change hands in dialogue only, gifts never hide a choice,
    // and new Fixers have more hit points (a saved one keeps theirs).
    UpgradeStep {
        from: (11, "campaign-m5.3"),
        to: (12, "campaign-m5.4"),
        apply: |_| Ok(()),
    },
    // A model-written greeting is now a remark before the authored one. The
    // old kind stood in for it and could be longer, so it is dropped.
    UpgradeStep {
        from: (12, "campaign-m5.4"),
        to: (13, "campaign-m5.5"),
        apply: drop_greetings,
    },
];

/// `f` on the state and on the floor start saved inside it, which is a
/// whole state too.
fn on_each_state(
    state: &mut Value,
    f: impl Fn(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    f(state)?;
    match state.get_mut("checkpoint") {
        Some(start @ Value::Object(_)) => f(start),
        _ => Ok(()),
    }
}

/// A floor was added after the last one: a campaign that had ended there
/// waits at its exit instead.
fn reopen_campaign(state: &mut Value) -> Result<(), String> {
    match state.get_mut("campaign_completed") {
        Some(done @ Value::Bool(_)) => {
            *done = json!(false);
            Ok(())
        }
        _ => Err("campaign_completed is missing".into()),
    }
}

/// Every text slot up to campaign-m5.4 (`broker_greeting` is a variant).
const OLD_GREETINGS: [&str; 7] = [
    "clerk_greeting",
    "competitor_greeting",
    "host_greeting",
    "postmaster_greeting",
    "registrar_greeting",
    "steward_greeting",
    "technician_greeting",
];

fn drop_greetings(state: &mut Value) -> Result<(), String> {
    let knobs = state
        .get_mut("knobs")
        .and_then(Value::as_object_mut)
        .ok_or("knobs are missing")?;
    knobs.retain(|key, _| !OLD_GREETINGS.contains(&key.as_str()));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UpgradeError {
    #[error("this build has no upgrade from {from} to {to}")]
    NoPath { from: Version, to: Version },
    #[error("its last saved state is {snapshot}, but its journal goes on to {head}")]
    Incomplete {
        snapshot: WorldRevision,
        head: WorldRevision,
    },
    #[error("its saved state is damaged (hash mismatch)")]
    Damaged,
    #[error("the upgrade to {to} failed: {reason}")]
    Step { to: Version, reason: String },
    #[error("the upgraded state does not fit the current content: {0}")]
    Invalid(String),
}

/// The versions this build plays.
pub fn current() -> Version {
    Version {
        ruleset: RULESET_VERSION,
        content: content::CONTENT_VERSION.to_owned(),
    }
}

fn version((ruleset, content): (u32, &str)) -> Version {
    Version {
        ruleset,
        content: content.to_owned(),
    }
}

/// Carry `snapshot`, the state at `head` written by version `from`, over to
/// the current version. Pure: nothing is stored.
pub fn upgrade(
    steps: &[UpgradeStep],
    from: &Version,
    snapshot: &Snapshot,
    head: WorldRevision,
) -> Result<(World, Upgrade), UpgradeError> {
    let to = current();
    if snapshot.revision != head {
        return Err(UpgradeError::Incomplete {
            snapshot: snapshot.revision,
            head,
        });
    }
    // The hash covers the stored bytes, so no old type is needed to check it.
    if StateHash::of_bytes(snapshot.state_json.as_bytes()) != snapshot.state_hash {
        return Err(UpgradeError::Damaged);
    }
    let mut state: Value = serde_json::from_str(&snapshot.state_json)
        .map_err(|e| UpgradeError::Invalid(e.to_string()))?;
    let mut at = from.clone();
    // Each step is used at most once, so a cycle cannot hang the game.
    for _ in 0..steps.len() {
        if at == to {
            break;
        }
        let Some(step) = steps.iter().find(|s| version(s.from) == at) else {
            break;
        };
        at = version(step.to);
        on_each_state(&mut state, step.apply).map_err(|reason| UpgradeError::Step {
            to: at.clone(),
            reason,
        })?;
    }
    if at != to {
        return Err(UpgradeError::NoPath {
            from: from.clone(),
            to,
        });
    }
    on_each_state(&mut state, |s| {
        s["ruleset_version"] = json!(to.ruleset);
        s["content_version"] = json!(to.content);
        Ok(())
    })
    .map_err(UpgradeError::Invalid)?;
    let world: World =
        serde_json::from_value(state).map_err(|e| UpgradeError::Invalid(e.to_string()))?;
    if world.revision() != head {
        return Err(UpgradeError::Invalid("the revision changed".into()));
    }
    world
        .check_content()
        .map_err(|issues| UpgradeError::Invalid(issues.join("; ")))?;
    let state = Snapshot::of(&world).map_err(|e| UpgradeError::Invalid(e.to_string()))?;
    Ok((
        world,
        Upgrade {
            from: from.clone(),
            to,
            state,
        },
    ))
}
