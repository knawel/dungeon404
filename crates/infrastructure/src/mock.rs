//! Development providers. Neither generates live story: the mock returns
//! fixed, clearly labelled proposals; the scripted provider replays a queue.

use std::cell::RefCell;
use std::collections::VecDeque;

use dungeon404_application::NarrativeProvider;
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse, Usage,
};
use serde_json::{Value, json};

pub const MOCK_MODEL: &str = "mock-v3";

/// Deterministic stand-in for the model. Its output must pass the same
/// parser and validator as a real model's, and everything it writes is
/// labelled `[mock]` so it can never pass for generated story.
#[derive(Debug, Default, Clone, Copy)]
pub struct MockProvider;

impl NarrativeProvider for MockProvider {
    fn name(&self) -> &str {
        "mock (development only; no live story generation)"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        let body = match request.purpose {
            NarrativePurpose::FloorAdjustment { .. } => mock_adjustment(&request.context.0),
        };
        let output = json!({
            "schema_version": dungeon404_narrative::SCHEMA_VERSION,
            "request_id": request.request_id.as_str(),
            "base_revision": request.base_revision.get(),
            "presentation": body["presentation"],
            "intents": body["intents"],
        });
        Ok(ProviderResponse {
            output: output.to_string(),
            model: MOCK_MODEL.to_owned(),
            usage: Usage::default(),
        })
    }
}

/// Keep every baseline value (stated explicitly, to exercise the whole
/// path), fill each text slot with a `[mock]` remark, and recap
/// the report's counts.
fn mock_adjustment(context: &Value) -> Value {
    let mut intents = Vec::new();
    let knobs = context["next_floor"]["knobs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for k in &knobs {
        let key = k["key"].as_str().unwrap_or_default();
        if k["kind"] == "text_slot" {
            let max = k["max_chars"].as_u64().unwrap_or(0);
            let who = k["speaker"]["name"].as_str().unwrap_or("Someone");
            let line = format!("[mock] {who} has read your file.");
            let text: String = line
                .chars()
                .take(usize::try_from(max).unwrap_or(0))
                .collect();
            intents.push(json!({"type": "write_slot", "knob": key, "text": text.trim_end()}));
        } else if let Some(value) = k["baseline"].as_str() {
            intents.push(json!({"type": "set_knob", "knob": key, "value": value}));
        }
    }
    let r = &context["finished_floor_report"];
    let quests = r["quests"].as_array().map_or(0, Vec::len);
    let done = r["quests"].as_array().map_or(0, |q| {
        q.iter().filter(|q| q["status"] == "completed").count()
    });
    let talked = r["characters"]
        .as_array()
        .map_or(0, |c| c.iter().filter(|c| c["talked"] == true).count());
    json!({
        "presentation": format!(
            "[mock recap] Floor {} done: {done} of {quests} tasks completed, {talked} people talked to.",
            r["index"].as_u64().unwrap_or(0) + 1
        ),
        "intents": intents,
    })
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
