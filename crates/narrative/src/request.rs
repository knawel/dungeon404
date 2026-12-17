use dungeon404_domain::{RequestId, WorldRevision};
use serde::{Deserialize, Serialize};

use crate::context::ContextView;
use crate::purpose::{NarrativePurpose, NarrativeRole};

/// Immutable, bounded request built at a committed revision. Owned so it can
/// be sent to a provider without holding any lock or transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeRequest {
    pub request_id: RequestId,
    pub purpose: NarrativePurpose,
    pub role: NarrativeRole,
    pub base_revision: WorldRevision,
    pub prompt_version: String,
    pub schema_version: u32,
    pub context: ContextView,
    /// Repair attempt: why the previous proposal for this beat was rejected.
    /// Empty on a first attempt.
    #[serde(default)]
    pub repair: Vec<String>,
}

/// At most this many rejection reasons are fed back for a repair.
pub const MAX_REPAIR_ISSUES: usize = 8;
/// Each fed-back reason is cut to this many characters.
pub const MAX_REPAIR_ISSUE_CHARS: usize = 200;
