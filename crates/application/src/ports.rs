//! Ports implemented by infrastructure.

use dungeon404_domain::WorldRevision;
use dungeon404_narrative::{NarrativeRequest, ProviderError, ProviderResponse};
use thiserror::Error;

use crate::journal::{
    CampaignId, CampaignRecord, Commit, JournalEntry, RequestRecord, Snapshot, Upgrade,
};

/// Narrative provider port.
///
/// M0 keeps this synchronous: the only implementation is an in-process mock.
/// The coordinator already separates request construction
/// ([`GameSession::begin_narrative`](crate::GameSession::begin_narrative))
/// from commit ([`GameSession::complete_narrative`](crate::GameSession::complete_narrative)),
/// so an asynchronous adapter (M1) can run inference on a worker without
/// holding any transaction or borrowing the session.
pub trait NarrativeProvider {
    /// Human-readable provider name for the UI and audit log.
    fn name(&self) -> &str;
    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StoreError {
    /// Optimistic revision check failed: someone else committed first.
    #[error("revision conflict: expected head {expected}, found {found}")]
    Conflict {
        expected: WorldRevision,
        found: WorldRevision,
    },
    #[error("narrative request already accepted")]
    DuplicateRequest,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("corrupt record: {0}")]
    Corrupt(String),
    #[error("backend: {0}")]
    Backend(String),
}

/// Durable journal. Implementations must make [`JournalStore::append`]
/// atomic: entry, accepted proposal, request status and snapshot are written
/// together or not at all, and only if `entry.revision` is exactly one past
/// the stored head.
pub trait JournalStore {
    fn create_campaign(
        &mut self,
        seed: u64,
        ruleset_version: u32,
        content_version: &str,
        genesis: &Snapshot,
    ) -> Result<CampaignRecord, StoreError>;
    fn campaign(&self, id: CampaignId) -> Result<CampaignRecord, StoreError>;
    fn latest_campaign(&self) -> Result<Option<CampaignRecord>, StoreError>;
    fn append(&mut self, campaign: CampaignId, commit: &Commit) -> Result<(), StoreError>;
    /// Entries with revision strictly greater than `after`, in order.
    fn entries_after(
        &self,
        campaign: CampaignId,
        after: WorldRevision,
    ) -> Result<Vec<JournalEntry>, StoreError>;
    /// The state at the head (older for saves of builds before M5).
    fn latest_snapshot(&self, campaign: CampaignId) -> Result<Option<Snapshot>, StoreError>;
    /// The latest snapshot before the head, to verify the entries after it.
    fn latest_checkpoint(&self, campaign: CampaignId) -> Result<Option<Snapshot>, StoreError>;
    /// Revision of the last journal entry (genesis if there is none).
    fn head_revision(&self, campaign: CampaignId) -> Result<WorldRevision, StoreError>;
    /// The most recent upgrade of this campaign, if it was ever upgraded.
    fn latest_upgrade(&self, campaign: CampaignId) -> Result<Option<Upgrade>, StoreError>;
    /// Back up the save, then record `upgrade` as the campaign's new replay
    /// base and drop the snapshots of the old version, atomically. Fails
    /// with a conflict if the head is not the upgraded revision.
    fn record_upgrade(&mut self, campaign: CampaignId, upgrade: &Upgrade)
    -> Result<(), StoreError>;
    /// Insert or update a request audit row.
    fn record_request(
        &mut self,
        campaign: CampaignId,
        record: &RequestRecord,
    ) -> Result<(), StoreError>;
    fn request_count(&self, campaign: CampaignId) -> Result<u64, StoreError>;
    fn request(
        &self,
        campaign: CampaignId,
        id: &dungeon404_domain::RequestId,
    ) -> Result<Option<RequestRecord>, StoreError>;
}
