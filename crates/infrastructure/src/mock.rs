//! Development providers. Neither generates live story: the mock returns
//! fixed, clearly labelled proposals; the scripted provider replays a queue.

use std::cell::RefCell;
use std::collections::VecDeque;

use dungeon404_application::NarrativeProvider;
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse, Usage,
};

pub const MOCK_MODEL: &str = "mock-v1";

/// Deterministic stand-in for the director/actor roles. Its output must pass
/// the same parser and validator as a real model's. No purpose is supported
/// until M3, so it currently refuses every request.
#[derive(Debug, Default, Clone, Copy)]
pub struct MockProvider;

impl NarrativeProvider for MockProvider {
    fn name(&self) -> &str {
        "mock (development only; no live story generation)"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        // M3 adds a deterministic floor adjustment here.
        match request.purpose {
            NarrativePurpose::FloorAdjustment => Err(ProviderError::InvalidRequest(format!(
                "{} is not supported in this milestone",
                request.purpose.label()
            ))),
        }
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
