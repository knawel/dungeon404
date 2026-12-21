//! Development providers. Neither generates live story: the mock returns
//! fixed, clearly labelled proposals; the scripted provider replays a queue.

use std::cell::RefCell;
use std::collections::VecDeque;

use dungeon404_application::NarrativeProvider;
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse, Usage,
};
use serde_json::{Value, json};

pub const MOCK_MODEL: &str = "mock-v1";

/// Deterministic stand-in for the director/actor roles. Its output passes
/// the same parser and validator as a real model would.
#[derive(Debug, Default, Clone, Copy)]
pub struct MockProvider;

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
            NarrativePurpose::Dialogue { speaker } => dialogue(&request, speaker),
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
    seen: RefCell<Vec<NarrativeRequest>>,
}

impl ScriptedProvider {
    pub fn new(items: impl IntoIterator<Item = Result<String, ProviderError>>) -> Self {
        Self {
            queue: RefCell::new(items.into_iter().collect()),
            seen: RefCell::new(Vec::new()),
        }
    }

    pub fn push(&self, item: Result<String, ProviderError>) {
        self.queue.borrow_mut().push_back(item);
    }

    pub fn remaining(&self) -> usize {
        self.queue.borrow().len()
    }

    /// Every request received so far, oldest first.
    pub fn requests(&self) -> Vec<NarrativeRequest> {
        self.seen.borrow().clone()
    }
}

impl NarrativeProvider for ScriptedProvider {
    fn name(&self) -> &str {
        "scripted"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        self.seen.borrow_mut().push(request.clone());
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
