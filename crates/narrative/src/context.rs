//! Bounded context sent with a request.
//!
//! The v2.0 views (knowledge-filtered per speaker) went with model
//! dialogue in M2. M3 defines the floor report, the factual summary of a
//! finished floor that the floor adjustment is built from. The player-facing
//! UI never reads these views.

use dungeon404_domain::World;
use serde::{Deserialize, Serialize};

use crate::purpose::NarrativePurpose;

/// JSON context of one request, shaped by its purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContextView(pub serde_json::Value);

pub fn build_context(world: &World, purpose: &NarrativePurpose) -> ContextView {
    match purpose {
        // The floor report replaces this placeholder in M3.
        NarrativePurpose::FloorAdjustment => ContextView(serde_json::json!({
            "revision": world.revision().get(),
        })),
    }
}
