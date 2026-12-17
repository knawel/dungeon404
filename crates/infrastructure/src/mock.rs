//! Development providers. Neither generates live story: the mock returns
//! fixed, clearly labelled proposals; the scripted provider replays a queue.

use std::cell::RefCell;
use std::collections::VecDeque;

use dungeon404_application::NarrativeProvider;
use dungeon404_domain::StateHash;
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse, Usage,
};
use serde_json::{Value, json};

pub const MOCK_MODEL: &str = "mock-v1";

/// Deterministic stand-in for the director/actor roles. Its output passes
/// the same parser and validator as a real model would.
#[derive(Debug, Default, Clone, Copy)]
pub struct MockProvider;

const CLERK_NAMES: &[&str] = &["Wendel Ashgrove", "Odessa Quill", "Barnaby Fenwright"];

fn envelope(req: &NarrativeRequest, presentation: &str, intents: Value) -> String {
    json!({
        "schema_version": req.schema_version,
        "request_id": req.request_id.as_str(),
        "base_revision": req.base_revision.get(),
        "presentation": presentation,
        "intents": intents,
    })
    .to_string()
}

fn opening(req: &NarrativeRequest) -> String {
    let pick = usize::try_from(StateHash::of_bytes(req.request_id.as_str().as_bytes()).get() % 3)
        .unwrap_or(0);
    let name = CLERK_NAMES.get(pick).copied().unwrap_or("Wendel Ashgrove");
    let first = name.split(' ').next().unwrap_or(name);
    envelope(
        req,
        "[mock] Fluorescent tubes hum awake. A banner reads WELCOME, ASSET. \
         Behind a dented desk, an intake clerk looks up as if you are late.",
        json!([
            {
                "type": "introduce_character", "ref": "@clerk", "archetype": "clerk",
                "tier": "minor", "name": name, "species": "human",
                "appearance": "Ink-stained cuffs and a lanyard of expired visitor badges.",
                "voice": "clipped, apologetic, fond of form numbers",
                "traits": ["meticulous", "tired", "quietly curious"],
                "public_motive": "Process every arrival before the shift bell.",
                "private_motive": "Find out who countersigned the acquisition order.",
                "faction": "broadcast_office", "location": "lobby"
            },
            {
                "type": "add_secret", "ref": "@stamp", "subject": "@clerk",
                "statement": format!("{first} stamped the acquisition order without reading it."),
                "known_by": ["@clerk"]
            },
            {
                "type": "open_thread", "ref": "@who",
                "stakes": "Someone countersigned humanity's acquisition. The signature may be forged."
            },
            {
                "type": "dialogue", "speaker": "@clerk",
                "line": "Next. Form 404-B, in triplicate. Yes, all of you is one form."
            },
            {
                "type": "offer_quest", "ref": "@report", "giver": "@clerk",
                "primitive": "retrieve", "item": "sealed_report", "location": "archive",
                "reward_tier": "standard"
            }
        ]),
    )
}

fn dialogue(req: &NarrativeRequest, speaker: dungeon404_domain::CharacterId) -> String {
    let id = speaker.to_string();
    let interactions = req.context.speaker.as_ref().map_or(0, |s| s.interactions);
    let secret = req
        .context
        .facts
        .iter()
        .find(|f| f.hidden)
        .map(|f| f.id.clone());
    let intents = match (interactions, secret) {
        (0 | 1, _) => json!([
            {"type": "dialogue", "speaker": id,
             "line": "Welcome to Intake. Please hold your questions until they become relevant."},
            {"type": "adjust_relationship", "from": id, "to": "player", "delta": 1}
        ]),
        (2, _) => json!([
            {"type": "dialogue", "speaker": id,
             "line": "Your file says 'pending'. Everyone's file says 'pending'. It is load-bearing."},
            {"type": "add_belief", "holder": id,
             "statement": "The new arrival might actually read the forms."}
        ]),
        (_, Some(fact)) => json!([
            {"type": "dialogue", "speaker": id,
             "line": "Off the record? Fine. I stamp what I'm given. I was given a lot."},
            {"type": "reveal_fact", "fact": fact},
            {"type": "adjust_relationship", "from": id, "to": "player", "delta": 1}
        ]),
        (_, None) => json!([
            {"type": "dialogue", "speaker": id,
             "line": "I have said too much, which is any amount. Next!"}
        ]),
    };
    envelope(req, "", intents)
}

impl NarrativeProvider for MockProvider {
    fn name(&self) -> &str {
        "mock (development only; no live story generation)"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        let output = match request.purpose {
            NarrativePurpose::Opening => opening(&request),
            NarrativePurpose::Dialogue { speaker } => dialogue(&request, speaker),
            other => {
                return Err(ProviderError::InvalidRequest(format!(
                    "mock provider does not support {}",
                    other.label()
                )));
            }
        };
        Ok(ProviderResponse {
            output,
            model: MOCK_MODEL.to_owned(),
            usage: Usage::default(),
        })
    }
}

/// Returns queued outputs in order. `{request_id}` and `{base_revision}` in
/// queued text are replaced with the request's values.
#[derive(Debug, Default)]
pub struct ScriptedProvider {
    queue: RefCell<VecDeque<Result<String, ProviderError>>>,
}

impl ScriptedProvider {
    pub fn new(items: impl IntoIterator<Item = Result<String, ProviderError>>) -> Self {
        Self {
            queue: RefCell::new(items.into_iter().collect()),
        }
    }

    pub fn push(&self, item: Result<String, ProviderError>) {
        self.queue.borrow_mut().push_back(item);
    }

    pub fn remaining(&self) -> usize {
        self.queue.borrow().len()
    }
}

impl NarrativeProvider for ScriptedProvider {
    fn name(&self) -> &str {
        "scripted"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        let next = self
            .queue
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Err(ProviderError::Unavailable("script exhausted".into())));
        next.map(|text| ProviderResponse {
            output: text
                .replace("{request_id}", request.request_id.as_str())
                .replace("{base_revision}", &request.base_revision.get().to_string()),
            model: "scripted".to_owned(),
            usage: Usage::default(),
        })
    }
}
