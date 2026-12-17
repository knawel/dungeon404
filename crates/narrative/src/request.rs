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
}
