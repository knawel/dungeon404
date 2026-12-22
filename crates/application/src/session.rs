//! The game session coordinator.

use dungeon404_domain::content::{FallbackAdjustment, KnobSet};
use dungeon404_domain::{
    AdjustmentSource, Command, Committed, DomainError, DomainEvent, FloorEntry, PlayerCommand,
    RequestId, World, WorldRevision,
};
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, PROMPT_VERSION, ProviderError, ProviderResponse,
    SCHEMA_VERSION, ValidationError, build_context, parse_proposal, validate,
};

use crate::error::AppError;
use crate::journal::{
    AcceptedProposal, CampaignId, CampaignRecord, Commit, JournalEntry, RequestRecord,
    RequestStatus, Snapshot, Upgrade, Version,
};
use crate::ports::{JournalStore, NarrativeProvider};
use crate::replay::{self, ReplayReport};
use crate::upgrade::{self, UpgradeStep};

/// The store keeps a snapshot at every N-th revision as a checkpoint (the
/// last few of them), besides genesis and the head. Opening a save restores
/// a checkpoint and re-executes what follows, so recent entries are always
/// verified.
pub const SNAPSHOT_INTERVAL: u64 = 20;
/// Longest stored rejection summary.
const MAX_DETAIL: usize = 300;

/// How hard one beat tries before giving up. Transient provider errors are
/// retried by whoever calls the provider; this covers the narrative side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeatPolicy {
    /// New requests carrying the rejection reasons after an invalid proposal.
    pub repairs: u8,
    /// New requests at the current revision after a stale response.
    pub regenerations: u8,
}

impl BeatPolicy {
    /// One attempt, no repair, no regeneration.
    pub const SINGLE: Self = Self {
        repairs: 0,
        regenerations: 0,
    };
}

impl Default for BeatPolicy {
    fn default() -> Self {
        Self {
            repairs: 1,
            regenerations: 1,
        }
    }
}

/// One narrative beat in flight: the current request and what is left of
/// its policy. Drive it with [`GameSession::advance_beat`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beat {
    purpose: NarrativePurpose,
    request: NarrativeRequest,
    repairs_left: u8,
    regenerations_left: u8,
}

impl Beat {
    pub fn purpose(&self) -> &NarrativePurpose {
        &self.purpose
    }

    /// The request to send to the provider now.
    pub fn request(&self) -> &NarrativeRequest {
        &self.request
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerOutcome {
    pub committed: Committed,
    /// Narrative beats this command makes eligible. The caller decides
    /// whether and when to run them; mechanics never wait for them.
    pub triggers: Vec<NarrativePurpose>,
}

/// Who set up the floor just entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adjuster {
    /// The model's adjustment for this request was accepted.
    Model { request: RequestId },
    /// The deterministic fallback rules, with the keys of those that fired
    /// and why the model's adjustment was not used (if one was asked for).
    Fallback {
        fired: Vec<String>,
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorTransition {
    pub committed: Committed,
    pub adjuster: Adjuster,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NarrativeOutcome {
    /// Committed atomically; render these events.
    Accepted(Committed),
    /// Invalid proposal; nothing changed.
    Rejected(Vec<String>),
    /// The world moved on before the response arrived; nothing changed.
    Stale,
    /// Already committed under this request ID; nothing changed.
    Duplicate,
    /// Provider failure; nothing changed.
    Failed(ProviderError),
    /// Purpose not implemented in this milestone.
    Unsupported(&'static str),
}

pub struct GameSession<S: JournalStore> {
    store: S,
    campaign: CampaignRecord,
    world: World,
}

impl<S: JournalStore> GameSession<S> {
    /// Start a new campaign from `seed` and persist its genesis snapshot.
    pub fn new_campaign(mut store: S, seed: u64) -> Result<Self, AppError> {
        let world = World::new_campaign(seed)?;
        let snapshot = Snapshot::of(&world)?;
        let campaign = store.create_campaign(
            seed,
            world.ruleset_version(),
            world.content_version(),
            &snapshot,
        )?;
        Ok(Self {
            store,
            campaign,
            world,
        })
    }

    /// Load a campaign: restore its latest checkpoint and re-execute later
    /// entries, verifying events and hashes. No provider is involved. A
    /// save of another version is refused; see [`Self::open_upgrading`].
    pub fn open(store: S, id: CampaignId) -> Result<Self, AppError> {
        let campaign = store.campaign(id)?;
        // Versions are checked against the base even when a snapshot exists.
        let base = replay::base(&campaign, store.latest_upgrade(id)?.as_ref())?;
        let mut world = match store.latest_checkpoint(id)? {
            Some(s) if s.revision > base.revision() => replay::restore(&s)?,
            _ => base,
        };
        let entries = store.entries_after(id, world.revision())?;
        replay::apply_entries(&mut world, &entries)?;
        Ok(Self {
            store,
            campaign,
            world,
        })
    }

    /// Open the most recent campaign, if any.
    pub fn open_latest(store: S) -> Result<Option<Self>, AppError> {
        match store.latest_campaign()? {
            Some(c) => Self::open(store, c.id).map(Some),
            None => Ok(None),
        }
    }

    /// Like [`Self::open`], but a save of an older supported version is
    /// backed up and upgraded first. Returns the upgrade, if one was made.
    pub fn open_upgrading(store: S, id: CampaignId) -> Result<(Self, Option<Upgrade>), AppError> {
        Self::open_upgrading_with(store, id, upgrade::STEPS)
    }

    /// [`Self::open_upgrading`] with explicit steps, for tests.
    #[doc(hidden)]
    pub fn open_upgrading_with(
        mut store: S,
        id: CampaignId,
        steps: &[UpgradeStep],
    ) -> Result<(Self, Option<Upgrade>), AppError> {
        let campaign = store.campaign(id)?;
        let from = match store.latest_upgrade(id)? {
            Some(u) => u.to,
            None => Version {
                ruleset: campaign.ruleset_version,
                content: campaign.content_version.clone(),
            },
        };
        if from == upgrade::current() {
            return Ok((Self::open(store, id)?, None));
        }
        let snapshot = store
            .latest_snapshot(id)?
            .ok_or_else(|| crate::ports::StoreError::NotFound(format!("snapshot of {id}")))?;
        let head = store.head_revision(id)?;
        let (world, made) = upgrade::upgrade(steps, &from, &snapshot, head)?;
        store.record_upgrade(id, &made)?;
        tracing::info!(campaign = %id, from = %made.from, to = %made.to, at = %head, "save upgraded");
        let session = Self {
            store,
            campaign,
            world,
        };
        Ok((session, Some(made)))
    }

    /// Revision replay starts from: genesis, or the last upgrade.
    fn base_revision(&self) -> Result<WorldRevision, AppError> {
        Ok(self
            .store
            .latest_upgrade(self.campaign.id)?
            .map_or(WorldRevision::GENESIS, |u| u.state.revision))
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn campaign(&self) -> &CampaignRecord {
        &self.campaign
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    /// Resolve a player command and commit its events atomically.
    pub fn execute_player(&mut self, command: PlayerCommand) -> Result<PlayerOutcome, AppError> {
        let committed = self.commit(Command::Player(command), None)?;
        // Dialogue is authored (ADR 0005), so no player command triggers a
        // model beat any more; the floor transition (M3) will.
        Ok(PlayerOutcome {
            committed,
            triggers: Vec::new(),
        })
    }

    /// Enter the next floor, built with `knobs` as decided by `source`.
    /// Valid only between floors; the knob values are journaled with the
    /// command, so replay rebuilds the floor without any adjuster.
    pub fn enter_floor(
        &mut self,
        knobs: KnobSet,
        source: AdjustmentSource,
    ) -> Result<Committed, AppError> {
        let floor = self
            .world
            .next_floor()
            .filter(|_| self.world.is_floor_completed())
            .ok_or(DomainError::NotBetweenFloors)?
            .key
            .clone();
        self.commit(
            Command::EnterFloor(FloorEntry {
                floor,
                knobs,
                source,
                recap: None,
            }),
            None,
        )
    }

    /// After a defeat, start the current floor again as it was entered.
    pub fn restart_floor(&mut self) -> Result<Committed, AppError> {
        self.commit(Command::RestartFloor, None)
    }

    /// Enter the next floor as the deterministic fallback adjuster sets it
    /// up from the report on the floor just finished. Returns the commit
    /// and the keys of the rules that fired.
    pub fn enter_floor_with_fallback(&mut self) -> Result<(Committed, Vec<String>), AppError> {
        let adjustment = self.fallback_adjustment()?;
        let committed = self.enter_floor(adjustment.knobs, AdjustmentSource::Fallback)?;
        Ok((committed, adjustment.fired))
    }

    /// The request purpose for adjusting the next floor, when there is one.
    pub fn floor_adjustment_purpose(&self) -> Option<NarrativePurpose> {
        self.world
            .next_floor()
            .map(|f| NarrativePurpose::FloorAdjustment {
                floor: f.key.clone(),
            })
    }

    /// The adjustment to fetch ahead of time: present once the exit is open
    /// (pass carried, no boss in the way) and there is a next floor. The
    /// request is built from the report as it stands; the answer is checked
    /// only when the player has left, against the final report's decision
    /// hash, so anything that changed what it was based on makes it stale.
    pub fn prefetch_purpose(&self) -> Option<NarrativePurpose> {
        if self.world.exit_open() {
            self.floor_adjustment_purpose()
        } else {
            None
        }
    }

    /// Finish a floor transition from a beat started early (see
    /// [`Self::prefetch_purpose`]) and the response it got, if any yet.
    /// A stale answer is asked again at the final report and an invalid one
    /// is repaired once, through `provider`; anything else that goes wrong
    /// ends in the fallback.
    pub fn adjust_next_floor_prefetched(
        &mut self,
        provider: &dyn NarrativeProvider,
        mut beat: Beat,
        response: Option<Result<ProviderResponse, ProviderError>>,
    ) -> Result<FloorTransition, AppError> {
        if !self.world.is_floor_completed() || self.world.is_campaign_completed() {
            return Err(DomainError::NotBetweenFloors.into());
        }
        let response = response.unwrap_or_else(|| send(provider, beat.request()));
        let outcome = match self.advance_beat(&mut beat, response)? {
            Some(outcome) => outcome,
            None => self.drive_beat(provider, &mut beat)?,
        };
        self.after_adjustment(outcome)
    }

    /// Enter the next floor as `provider` adjusts it (one repair attempt
    /// for an invalid proposal), or, if no adjustment is accepted, as the
    /// fallback rules set it up. Never blocks the game on the provider:
    /// every failure ends in the fallback, recorded as such.
    pub fn adjust_next_floor(
        &mut self,
        provider: &dyn NarrativeProvider,
    ) -> Result<FloorTransition, AppError> {
        if !self.world.is_floor_completed() || self.world.is_campaign_completed() {
            return Err(DomainError::NotBetweenFloors.into());
        }
        let purpose = self
            .floor_adjustment_purpose()
            .ok_or(DomainError::NotBetweenFloors)?;
        let outcome = self.run_beat(provider, purpose)?;
        self.after_adjustment(outcome)
    }

    /// Finish a floor transition after the adjustment beat ended with
    /// `outcome`: the model's floor if it was accepted, else the fallback.
    pub fn after_adjustment(
        &mut self,
        outcome: NarrativeOutcome,
    ) -> Result<FloorTransition, AppError> {
        let reason = match outcome {
            NarrativeOutcome::Accepted(committed) => {
                let request = match committed.events.iter().find_map(|e| match e {
                    DomainEvent::FloorEntered {
                        source: AdjustmentSource::Model { request },
                        ..
                    } => Some(request.clone()),
                    _ => None,
                }) {
                    Some(r) => r,
                    None => {
                        return Err(AppError::Serialization(
                            "accepted adjustment without a model floor entry".into(),
                        ));
                    }
                };
                return Ok(FloorTransition {
                    committed,
                    adjuster: Adjuster::Model { request },
                });
            }
            NarrativeOutcome::Rejected(issues) => {
                format!(
                    "the model's proposal was rejected ({} issue(s))",
                    issues.len()
                )
            }
            NarrativeOutcome::Stale => "the model's answer was out of date".to_owned(),
            NarrativeOutcome::Duplicate => "the adjustment was already handled".to_owned(),
            NarrativeOutcome::Failed(e) => format!("the provider failed ({e})"),
            NarrativeOutcome::Unsupported(p) => format!("{p} is not available"),
        };
        let (committed, fired) = self.enter_floor_with_fallback()?;
        tracing::info!(reason = %reason, rules = fired.len(), "floor set up by the fallback");
        Ok(FloorTransition {
            committed,
            adjuster: Adjuster::Fallback {
                fired,
                reason: Some(reason),
            },
        })
    }

    /// What the fallback adjuster would do now (pure; nothing is stored).
    pub fn fallback_adjustment(&self) -> Result<FallbackAdjustment, AppError> {
        let next = self
            .world
            .next_floor()
            .filter(|_| self.world.is_floor_completed())
            .ok_or(DomainError::NotBetweenFloors)?;
        Ok(next.fallback(&self.world.floor_report()))
    }

    /// Build an immutable request at the current revision and record it as
    /// pending. No transaction stays open afterwards.
    pub fn begin_narrative(
        &mut self,
        purpose: NarrativePurpose,
    ) -> Result<NarrativeRequest, AppError> {
        self.begin_request(purpose, Vec::new())
    }

    fn begin_request(
        &mut self,
        purpose: NarrativePurpose,
        repair: Vec<String>,
    ) -> Result<NarrativeRequest, AppError> {
        let seq = self
            .store
            .request_count(self.campaign.id)?
            .saturating_add(1);
        let id = format!("c{}-n{}-{}", self.campaign.id, seq, purpose.label());
        let request_id = RequestId::parse(&id)?;
        let report_hash = match purpose {
            NarrativePurpose::FloorAdjustment { .. } => {
                Some(self.world.floor_report().decision_hash())
            }
        };
        let request = NarrativeRequest {
            request_id: request_id.clone(),
            role: purpose.role(),
            report_hash,
            context: build_context(&self.world, &purpose),
            purpose,
            base_revision: self.world.revision(),
            prompt_version: PROMPT_VERSION.to_owned(),
            schema_version: SCHEMA_VERSION,
            repair,
        };
        self.store.record_request(
            self.campaign.id,
            &RequestRecord {
                request_id,
                base_revision: request.base_revision,
                purpose: request.purpose.label().to_owned(),
                status: RequestStatus::Pending,
                model: None,
                prompt_version: request.prompt_version.clone(),
                schema_version: request.schema_version,
                usage: None,
                detail: None,
            },
        )?;
        tracing::info!(
            request = %request.request_id,
            purpose = request.purpose.label(),
            base = %request.base_revision,
            repair = !request.repair.is_empty(),
            "narrative request pending"
        );
        Ok(request)
    }

    /// Parse, validate, recheck and commit a provider response. Any failure
    /// leaves canonical state unchanged and is recorded on the request row.
    pub fn complete_narrative(
        &mut self,
        request: &NarrativeRequest,
        response: Result<ProviderResponse, ProviderError>,
    ) -> Result<NarrativeOutcome, AppError> {
        // Idempotency: never touch the audit row of a committed request.
        if self.world.is_request_committed(&request.request_id) {
            return Ok(NarrativeOutcome::Duplicate);
        }
        let response = match response {
            Ok(r) => r,
            Err(e) => {
                self.finish_request(request, RequestStatus::Failed, None, Some(e.to_string()))?;
                return Ok(NarrativeOutcome::Failed(e));
            }
        };
        let proposal = match parse_proposal(&response.output) {
            Ok(p) => p,
            Err(e) => {
                self.finish_request(
                    request,
                    RequestStatus::Rejected,
                    Some(&response),
                    Some(e.to_string()),
                )?;
                return Ok(NarrativeOutcome::Rejected(vec![e.to_string()]));
            }
        };
        let validated = match validate(proposal, request, &self.world) {
            Ok(v) => v,
            Err(ValidationError::Stale { .. }) => {
                self.finish_request(request, RequestStatus::Stale, Some(&response), None)?;
                return Ok(NarrativeOutcome::Stale);
            }
            Err(ValidationError::Duplicate(_)) => return Ok(NarrativeOutcome::Duplicate),
            Err(ValidationError::UnsupportedPurpose(p)) => {
                self.finish_request(
                    request,
                    RequestStatus::Rejected,
                    Some(&response),
                    Some(format!("unsupported purpose {p}")),
                )?;
                return Ok(NarrativeOutcome::Unsupported(p));
            }
            Err(ValidationError::Rejected(issues)) => {
                self.finish_request(
                    request,
                    RequestStatus::Rejected,
                    Some(&response),
                    Some(issues.join("; ")),
                )?;
                return Ok(NarrativeOutcome::Rejected(issues));
            }
        };
        let accepted = AcceptedProposal {
            request_id: request.request_id.clone(),
            purpose: request.purpose.label().to_owned(),
            model: response.model.clone(),
            prompt_version: request.prompt_version.clone(),
            schema_version: request.schema_version,
            raw_output: response.output.clone(),
            usage: response.usage,
        };
        match self.commit(validated.into_command(), Some(accepted)) {
            Ok(committed) => {
                tracing::info!(
                    request = %request.request_id,
                    revision = %committed.revision,
                    "narrative proposal accepted"
                );
                Ok(NarrativeOutcome::Accepted(committed))
            }
            // Revision moved between validation and commit (another writer).
            Err(AppError::Rejected(dungeon404_domain::DomainError::StaleRevision { .. }))
            | Err(AppError::Store(crate::ports::StoreError::Conflict { .. })) => {
                self.finish_request(request, RequestStatus::Stale, Some(&response), None)?;
                Ok(NarrativeOutcome::Stale)
            }
            Err(AppError::Store(crate::ports::StoreError::DuplicateRequest)) => {
                Ok(NarrativeOutcome::Duplicate)
            }
            Err(e) => Err(e),
        }
    }

    /// Start a beat: record its first request as pending.
    pub fn start_beat(
        &mut self,
        purpose: NarrativePurpose,
        policy: BeatPolicy,
    ) -> Result<Beat, AppError> {
        let request = self.begin_narrative(purpose.clone())?;
        Ok(Beat {
            purpose,
            request,
            repairs_left: policy.repairs,
            regenerations_left: policy.regenerations,
        })
    }

    /// Feed the provider's response for `beat.request()`. Returns the final
    /// outcome, or `None` when the beat prepared a new request (a repair
    /// after a rejection, or a regeneration after a stale response) that
    /// the caller must send next.
    pub fn advance_beat(
        &mut self,
        beat: &mut Beat,
        response: Result<ProviderResponse, ProviderError>,
    ) -> Result<Option<NarrativeOutcome>, AppError> {
        let outcome = self.complete_narrative(&beat.request, response)?;
        match &outcome {
            NarrativeOutcome::Rejected(issues) if beat.repairs_left > 0 => {
                beat.repairs_left -= 1;
                let repair = repair_notes(issues);
                beat.request = self.begin_request(beat.purpose.clone(), repair)?;
                Ok(None)
            }
            NarrativeOutcome::Stale if beat.regenerations_left > 0 => {
                beat.regenerations_left -= 1;
                beat.request = self.begin_request(beat.purpose.clone(), Vec::new())?;
                Ok(None)
            }
            _ => Ok(Some(outcome)),
        }
    }

    /// Give up on a beat whose response will never be used (the player
    /// skipped it or quit). Recorded as failed; canon is unchanged.
    pub fn abandon_beat(&mut self, beat: &Beat, reason: &str) -> Result<(), AppError> {
        if self.world.is_request_committed(&beat.request.request_id) {
            return Ok(());
        }
        self.finish_request(
            &beat.request,
            RequestStatus::Failed,
            None,
            Some(format!("abandoned: {reason}")),
        )
    }

    /// Run one beat synchronously with the default policy and one retry
    /// for a transient provider failure per request.
    pub fn run_beat(
        &mut self,
        provider: &dyn NarrativeProvider,
        purpose: NarrativePurpose,
    ) -> Result<NarrativeOutcome, AppError> {
        self.run_beat_with(provider, purpose, BeatPolicy::default())
    }

    pub fn run_beat_with(
        &mut self,
        provider: &dyn NarrativeProvider,
        purpose: NarrativePurpose,
        policy: BeatPolicy,
    ) -> Result<NarrativeOutcome, AppError> {
        let mut beat = self.start_beat(purpose, policy)?;
        self.drive_beat(provider, &mut beat)
    }

    /// Send the beat's current request until the beat ends.
    fn drive_beat(
        &mut self,
        provider: &dyn NarrativeProvider,
        beat: &mut Beat,
    ) -> Result<NarrativeOutcome, AppError> {
        loop {
            let response = send(provider, beat.request());
            if let Some(outcome) = self.advance_beat(beat, response)? {
                return Ok(outcome);
            }
        }
    }

    /// Replay the journal from its base (genesis, or the last upgrade) and
    /// compare with the live state.
    pub fn verify_journal(&self) -> Result<ReplayReport, AppError> {
        let id = self.campaign.id;
        let base = replay::base(&self.campaign, self.store.latest_upgrade(id)?.as_ref())?;
        let entries = self.store.entries_after(id, base.revision())?;
        let (world, report) = replay::replay_from(base, &entries)?;
        if world != self.world {
            return Err(AppError::Replay(replay::ReplayError::EventsDiverged(
                report.final_revision,
            )));
        }
        Ok(report)
    }

    /// Recent committed events, oldest first, for rendering history. Never
    /// from before an upgrade (those may be in an older format) or before the
    /// last floor restart (what they refer to was undone).
    pub fn recent_events(&self, max_entries: u64) -> Result<Vec<DomainEvent>, AppError> {
        let after = WorldRevision::new(self.world.revision().get().saturating_sub(max_entries))
            .max(self.base_revision()?);
        let mut events: Vec<DomainEvent> = self
            .store
            .entries_after(self.campaign.id, after)?
            .into_iter()
            .flat_map(|e| e.events)
            .collect();
        if let Some(last) = events
            .iter()
            .rposition(|e| matches!(e, DomainEvent::FloorRestarted { .. }))
        {
            events.drain(..last);
        }
        Ok(events)
    }

    fn commit(
        &mut self,
        command: Command,
        accepted: Option<AcceptedProposal>,
    ) -> Result<Committed, AppError> {
        // Work on a copy: memory changes only after the store commit succeeds.
        let mut next = self.world.clone();
        let committed = next.execute(&command)?;
        // The latest state is always stored whole: an upgrade cannot
        // re-execute the last entries under rules that no longer exist.
        let snapshot = Snapshot::of(&next)?;
        let commit = Commit {
            entry: JournalEntry {
                revision: committed.revision,
                command,
                events: committed.events.clone(),
                state_hash: snapshot.state_hash,
            },
            accepted,
            snapshot: Some(snapshot),
        };
        self.store.append(self.campaign.id, &commit)?;
        self.world = next;
        Ok(committed)
    }

    fn finish_request(
        &mut self,
        request: &NarrativeRequest,
        status: RequestStatus,
        response: Option<&ProviderResponse>,
        detail: Option<String>,
    ) -> Result<(), AppError> {
        // Ids and statuses only: story text and provider output stay out of logs.
        tracing::info!(
            request = %request.request_id,
            purpose = request.purpose.label(),
            status = ?status,
            "narrative request finished"
        );
        let detail = detail.map(|d| {
            dungeon404_narrative::sanitize::sanitize(
                &d.chars().take(MAX_DETAIL).collect::<String>(),
                false,
            )
        });
        self.store.record_request(
            self.campaign.id,
            &RequestRecord {
                request_id: request.request_id.clone(),
                base_revision: request.base_revision,
                purpose: request.purpose.label().to_owned(),
                status,
                model: response.map(|r| r.model.clone()),
                prompt_version: request.prompt_version.clone(),
                schema_version: request.schema_version,
                usage: response.map(|r| r.usage),
                detail,
            },
        )?;
        Ok(())
    }
}

/// Bounded, terminal-safe rejection reasons for a repair request.
/// One request, retried once on a transient failure.
fn send(
    provider: &dyn NarrativeProvider,
    request: &NarrativeRequest,
) -> Result<ProviderResponse, ProviderError> {
    let response = provider.generate(request.clone());
    if matches!(&response, Err(e) if e.is_transient()) {
        return provider.generate(request.clone());
    }
    response
}

fn repair_notes(issues: &[String]) -> Vec<String> {
    issues
        .iter()
        .take(dungeon404_narrative::request::MAX_REPAIR_ISSUES)
        .map(|i| {
            let cut: String = i
                .chars()
                .take(dungeon404_narrative::request::MAX_REPAIR_ISSUE_CHARS)
                .collect();
            dungeon404_narrative::sanitize::sanitize(&cut, false)
        })
        .collect()
}
