//! The game session coordinator.

use dungeon404_domain::{
    Command, Committed, DomainEvent, PlayerCommand, RequestId, World, WorldRevision,
};
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, PROMPT_VERSION, ProviderError, ProviderResponse,
    SCHEMA_VERSION, ValidationError, build_context, parse_proposal, validate,
};

use crate::error::AppError;
use crate::journal::{
    AcceptedProposal, CampaignId, CampaignRecord, Commit, JournalEntry, RequestRecord,
    RequestStatus, Snapshot,
};
use crate::ports::{JournalStore, NarrativeProvider};
use crate::replay::{self, ReplayReport};

/// A snapshot is written with every N-th revision (and at genesis).
pub const SNAPSHOT_INTERVAL: u64 = 20;
/// Longest stored rejection summary.
const MAX_DETAIL: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerOutcome {
    pub committed: Committed,
    /// Narrative beats this command makes eligible. The caller decides
    /// whether and when to run them; mechanics never wait for them.
    pub triggers: Vec<NarrativePurpose>,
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
        let snapshot = snapshot_of(&world)?;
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

    /// Load a campaign: restore its latest snapshot and re-execute later
    /// entries, verifying events and hashes. No provider is involved.
    pub fn open(store: S, id: CampaignId) -> Result<Self, AppError> {
        let campaign = store.campaign(id)?;
        let mut world = match store.latest_snapshot(id)? {
            Some(s) => replay::restore(&s)?,
            None => replay::genesis(&campaign)?,
        };
        // Versions are checked against genesis even when a snapshot exists.
        replay::genesis(&campaign)?;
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

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn campaign(&self) -> &CampaignRecord {
        &self.campaign
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    /// Whether the floor package still has to be prepared. Nothing else
    /// can happen on the floor until it is.
    pub fn needs_floor_preparation(&self) -> bool {
        !self.world.is_floor_prepared()
    }

    /// Whether the opening scene is still due: the floor is prepared and
    /// the package is the only accepted proposal so far. (M1 heuristic; a
    /// rejected opening is skipped once any later beat commits.)
    pub fn needs_opening(&self) -> bool {
        self.world.is_floor_prepared() && self.world.committed_request_count() == 1
    }

    /// Resolve a player command and commit its events atomically.
    pub fn execute_player(&mut self, command: PlayerCommand) -> Result<PlayerOutcome, AppError> {
        let committed = self.commit(Command::Player(command), None)?;
        let triggers = committed
            .events
            .iter()
            .filter_map(|e| match e {
                DomainEvent::ConversationStarted { with } => {
                    Some(NarrativePurpose::Dialogue { speaker: *with })
                }
                _ => None,
            })
            .collect();
        Ok(PlayerOutcome {
            committed,
            triggers,
        })
    }

    /// Build an immutable request at the current revision and record it as
    /// pending. No transaction stays open afterwards.
    pub fn begin_narrative(
        &mut self,
        purpose: NarrativePurpose,
    ) -> Result<NarrativeRequest, AppError> {
        let seq = self
            .store
            .request_count(self.campaign.id)?
            .saturating_add(1);
        let id = format!("c{}-n{}-{}", self.campaign.id, seq, purpose.label());
        let request_id = RequestId::parse(&id)?;
        let request = NarrativeRequest {
            request_id: request_id.clone(),
            role: purpose.role(),
            context: build_context(&self.world, &purpose),
            purpose,
            base_revision: self.world.revision(),
            prompt_version: PROMPT_VERSION.to_owned(),
            schema_version: SCHEMA_VERSION,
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
            Ok(committed) => Ok(NarrativeOutcome::Accepted(committed)),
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

    /// Convenience for synchronous providers: one beat with at most one
    /// retry for a transient failure and one regeneration if stale.
    pub fn run_beat(
        &mut self,
        provider: &dyn NarrativeProvider,
        purpose: NarrativePurpose,
    ) -> Result<NarrativeOutcome, AppError> {
        let mut regenerated = false;
        loop {
            let request = self.begin_narrative(purpose.clone())?;
            let mut response = provider.generate(request.clone());
            if matches!(&response, Err(e) if e.is_transient()) {
                response = provider.generate(request.clone());
            }
            let outcome = self.complete_narrative(&request, response)?;
            if outcome == NarrativeOutcome::Stale && !regenerated {
                regenerated = true;
                continue;
            }
            return Ok(outcome);
        }
    }

    /// Replay the whole journal from genesis and compare with the live state.
    pub fn verify_journal(&self) -> Result<ReplayReport, AppError> {
        let entries = self
            .store
            .entries_after(self.campaign.id, WorldRevision::GENESIS)?;
        let (world, report) = replay::replay(&self.campaign, &entries)?;
        if world != self.world {
            return Err(AppError::Replay(replay::ReplayError::EventsDiverged(
                report.final_revision,
            )));
        }
        Ok(report)
    }

    /// Recent committed events, oldest first, for rendering history.
    pub fn recent_events(&self, max_entries: u64) -> Result<Vec<DomainEvent>, AppError> {
        let after = WorldRevision::new(self.world.revision().get().saturating_sub(max_entries));
        Ok(self
            .store
            .entries_after(self.campaign.id, after)?
            .into_iter()
            .flat_map(|e| e.events)
            .collect())
    }

    fn commit(
        &mut self,
        command: Command,
        accepted: Option<AcceptedProposal>,
    ) -> Result<Committed, AppError> {
        // Work on a copy: memory changes only after the store commit succeeds.
        let mut next = self.world.clone();
        let committed = next.execute(&command)?;
        let state_hash = next
            .state_hash()
            .map_err(|e| AppError::Serialization(e.to_string()))?;
        let snapshot = if committed.revision.get() % SNAPSHOT_INTERVAL == 0 {
            Some(snapshot_of(&next)?)
        } else {
            None
        };
        let commit = Commit {
            entry: JournalEntry {
                revision: committed.revision,
                command,
                events: committed.events.clone(),
                state_hash,
            },
            accepted,
            snapshot,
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

fn snapshot_of(world: &World) -> Result<Snapshot, AppError> {
    Ok(Snapshot {
        revision: world.revision(),
        state_json: serde_json::to_string(world)
            .map_err(|e| AppError::Serialization(e.to_string()))?,
        state_hash: world
            .state_hash()
            .map_err(|e| AppError::Serialization(e.to_string()))?,
    })
}
