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

/// Name pools per cast slot; the request ID picks one name from each.
const NAMES: &[(&str, [&str; 3])] = &[
    (
        "clerk",
        ["Wendel Ashgrove", "Odessa Quill", "Barnaby Fenwright"],
    ),
    ("technician", ["Rook Malley", "Ines Garrow", "Tobiah Penn"]),
    ("competitor", ["Sana Holt", "Dex Morrow", "Yara Linde"]),
    ("guard", ["Ox Bellamy", "Greta Stone", "Hollis Vey"]),
    ("broker", ["Lio Strand", "Marisol Crane", "Percival Dunne"]),
];

fn pick(req: &NarrativeRequest, slot: &str) -> &'static str {
    let n = usize::try_from(StateHash::of_bytes(req.request_id.as_str().as_bytes()).get() % 3)
        .unwrap_or(0);
    NAMES
        .iter()
        .find(|(s, _)| *s == slot)
        .and_then(|(_, names)| names.get(n))
        .copied()
        .unwrap_or("Nameless Temp")
}

fn person(
    reference: &str,
    archetype: &str,
    tier: &str,
    name: &str,
    location: &str,
    look: &str,
    motive: (&str, &str),
) -> Value {
    let goals = (tier == "major").then_some((
        "Clear today's intake queue without a single unfiled arrival.",
        "Learn who countersigned the acquisition order, and whether it was forged.",
    ));
    json!({
        "type": "introduce_character", "ref": reference, "archetype": archetype,
        "tier": tier, "name": name, "species": "human", "appearance": look,
        "voice": "clipped, apologetic, fond of form numbers",
        "traits": ["meticulous", "tired", "quietly curious"],
        "public_motive": motive.0, "private_motive": motive.1,
        "short_goal": goals.map(|g| g.0), "long_goal": goals.map(|g| g.1),
        "faction": null, "location": location
    })
}

/// A fixed floor package. The clue goes into a requested vault when one is
/// still available, otherwise into the archive.
fn floor_package(req: &NarrativeRequest) -> String {
    let requestable = req
        .context
        .floor_brief
        .as_ref()
        .map_or(&[][..], |b| b.requestable_affordances.as_slice());
    let vault = requestable.iter().any(|a| a == "vault");
    let hideout = if vault { "vault" } else { "archive" };
    let boss = pick(req, "clerk");
    let first = boss.split(' ').next().unwrap_or(boss);
    let mut intents = vec![json!({"type": "prepare_floor", "theme": "[mock] Intake never closes"})];
    if vault {
        intents.push(json!({"type": "request_affordance", "affordance": "vault"}));
    }
    intents.extend([
        person("@clerk", "clerk", "major", boss, "lobby",
            "Ink-stained cuffs and a lanyard of expired visitor badges.",
            ("Process every arrival before the shift bell.",
             "Find out who countersigned the acquisition order.")),
        person("@tech", "technician", "minor", pick(req, "technician"), "office",
            "Overalls with more pockets than tools.",
            ("Keep the lights on.", "Sell spare parts to contestants.")),
        person("@rival", "competitor", "minor", pick(req, "competitor"), "archive",
            "A borrowed suit and an unborrowed grin.",
            ("Finish the floor first.", "Sabotage anyone faster.")),
        person("@guard", "guard", "minor", pick(req, "guard"), hideout,
            "A helmet two sizes too large.",
            ("Guard the door.", "Find out what is behind it.")),
        person("@broker", "broker", "minor", pick(req, "broker"), "office",
            "A sponsor pin on every lapel.",
            ("Sign promising contestants.", "Cover a debt to the broadcast.")),
        json!({
            "type": "add_secret", "ref": "@stamp", "subject": "@clerk",
            "statement": format!("{first} stamped the acquisition order without reading it."),
            "known_by": ["@clerk"]
        }),
        json!({
            "type": "place_clue", "secret": "@stamp", "location": hideout,
            "text": format!("Carbon copy, acquisition order: APPROVED, initialled by {first}, unread.")
        }),
        json!({
            "type": "open_thread", "ref": "@who",
            "stakes": "Someone countersigned humanity's acquisition. The signature may be forged."
        }),
        json!({"type": "adjust_relationship", "from": "@guard", "to": "@clerk", "delta": 2}),
        json!({
            "type": "offer_quest", "ref": "@report", "giver": "@clerk",
            "primitive": "retrieve", "item": "sealed_report", "location": "archive",
            "reward_tier": "standard"
        }),
    ]);
    envelope(req, "", Value::Array(intents))
}

fn opening(req: &NarrativeRequest) -> String {
    let major = req
        .context
        .characters
        .iter()
        .find(|c| c.tier == dungeon404_domain::Tier::Major && c.alive);
    let intents = match major {
        Some(m) => json!([{
            "type": "dialogue", "speaker": m.id,
            "line": "Next. Form 404-B, in triplicate. Yes, all of you is one form. \
                     And someone fetch me the sealed report from the archive."
        }]),
        None => json!([]),
    };
    envelope(
        req,
        "[mock] Fluorescent tubes hum awake. A banner reads WELCOME, ASSET. \
         Behind a dented desk, an intake clerk looks up as if you are late.",
        intents,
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
            NarrativePurpose::FloorPreparation => floor_package(&request),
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
