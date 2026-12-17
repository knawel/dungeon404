//! Narrative orchestration contracts.
//!
//! Model output is untrusted data. This crate parses it with a strict schema,
//! sanitizes text, checks purpose permissions, references and knowledge
//! boundaries, and translates it into a typed domain
//! [`NarrativeBatch`](dungeon404_domain::NarrativeBatch). It never mutates
//! world state; the application commits validated proposals.

pub mod context;
pub mod contracts;
pub mod proposal;
pub mod provider;
pub mod purpose;
pub mod request;
pub mod sanitize;
pub mod validate;

pub use context::{ContextView, build_context};
pub use proposal::{NarrativeProposal, ParseError, ProposedIntent, parse_proposal};
pub use provider::{ProviderError, ProviderResponse, Usage};
pub use purpose::{NarrativePurpose, NarrativeRole};
pub use request::NarrativeRequest;
pub use validate::{ValidatedProposal, ValidationError, validate};

/// Version of the narrative proposal JSON schema accepted by [`parse_proposal`].
pub const SCHEMA_VERSION: u32 = 1;

/// Version of the prompt set. M0 has no live prompts (mock provider only);
/// the first real prompts arrive with the OpenAI adapter in M1.
pub const PROMPT_VERSION: &str = "m0-none";
