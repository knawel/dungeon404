//! Bounded context sent with a request.
//!
//! The floor adjustment's context is built from facts only:
//! - the report on the floor just finished, with the secrets the player has
//!   not learned removed, so no prose can hint at them;
//! - the next floor's knob declaration, with what each option means;
//! - the offline baseline: the values the fallback rules would set, which
//!   the model may keep or change.
//!
//! The player-facing UI never reads these views.

use dungeon404_domain::World;
use dungeon404_domain::content::{self, FloorContent, KnobDef};
use dungeon404_domain::world::limits;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::purpose::NarrativePurpose;

/// JSON context of one request, shaped by its purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContextView(pub serde_json::Value);

pub fn build_context(world: &World, purpose: &NarrativePurpose) -> ContextView {
    match purpose {
        NarrativePurpose::FloorAdjustment { floor } => {
            ContextView(adjustment_context(world, floor))
        }
    }
}

fn adjustment_context(world: &World, floor: &str) -> Value {
    let Some(next) = content::catalog().floors.iter().find(|f| f.key == floor) else {
        return json!({ "error": "unknown floor" });
    };
    let full = world.floor_report();
    let baseline = next.fallback(&full);
    let mut report = full;
    report.secrets.retain(|s| s.player_knows);
    // Only what the stale check covers: an answer fetched when the exit
    // opened must not mention turns or HP that changed since.
    let report = report.decision_view();
    let knobs: Vec<Value> = next
        .knobs
        .iter()
        .map(|k| describe_knob(next, k, next.knob_value(&baseline.knobs, k.key())))
        .collect();
    let class = world.player().class.as_deref().and_then(content::class);
    let skill = class.and_then(|c| content::skill(&c.skill));
    json!({
        "player_class": class.map(|c| json!({
            "name": c.name,
            "pitch": c.pitch,
            "skill": skill.map(|s| format!("{}: {}", s.name, s.description)),
        })),
        "finished_floor_report": report,
        "next_floor": {
            "key": next.key,
            "name": next.def.name,
            "knobs": knobs,
            "reward_budget": {
                "cap": next.def.reward_budget,
                "fixed": next.fixed_rewards(),
            },
        },
        "baseline_rules_fired": baseline.fired,
        "recap_max_chars": limits::MAX_RECAP,
    })
}

fn character(key: &str) -> Value {
    let c = content::catalog();
    if let Some(d) = c.cast_def(key) {
        return json!({ "key": key, "name": d.identity.name, "voice": d.identity.voice });
    }
    match c.floors.iter().map(|f| &f.def.boss).find(|b| b.key == key) {
        Some(b) => json!({ "key": key, "name": b.name, "voice": b.voice }),
        None => json!({ "key": key }),
    }
}

fn describe_knob(floor: &FloorContent, k: &KnobDef, baseline: Option<&str>) -> Value {
    let mut v = json!({
        "key": k.key(),
        "kind": k.kind(),
        "baseline": baseline,
    });
    if let Some(options) = k.options() {
        v["options"] = json!(options);
    }
    if let Some(d) = k.default_value() {
        v["default"] = json!(d);
    }
    if let Some(points) = floor.reward_points(k.key()) {
        v["reward_points"] = json!(points);
    }
    match k {
        KnobDef::Disposition { character: c, .. } | KnobDef::Presence { character: c, .. } => {
            v["character"] = character(c);
        }
        KnobDef::SideQuest { quest, .. } => {
            if let Some(q) = floor.def.quests.iter().find(|q| &q.key == quest) {
                v["quest"] = json!({ "key": q.key, "item": q.item, "giver": character(&q.giver) });
            }
        }
        KnobDef::LineVariant { node, .. } => {
            if let Some((tree, n)) = floor.dialogue_node(node) {
                v["speaker"] = character(&tree.character);
                let mut lines = serde_json::Map::new();
                lines.insert("default".into(), json!(n.line));
                for (name, line) in &n.variants {
                    lines.insert(name.clone(), json!(line));
                }
                v["lines"] = Value::Object(lines);
            }
        }
        KnobDef::TextSlot {
            node, max_chars, ..
        } => {
            v["max_chars"] = json!(max_chars);
            if let Some((tree, n)) = floor.dialogue_node(node) {
                v["speaker"] = character(&tree.character);
                v["authored_line"] = json!(n.line);
            }
        }
        KnobDef::Item { options, .. } | KnobDef::SponsorOffer { options, .. } => {
            let names: Vec<Value> = options
                .iter()
                .map(|o| {
                    json!({
                        "key": o,
                        "name": content::item_template(o).map(|t| t.name.as_str()),
                        "effect": content::item_template(o).map(|t| t.kind),
                    })
                })
                .collect();
            v["items"] = json!(names);
        }
        KnobDef::LootBias { .. } => {
            let biases = floor.def.loot_box.iter().flat_map(|b| &b.biases);
            v["tables"] = json!(
                biases
                    .map(|b| json!({ "key": b.key, "description": b.description }))
                    .collect::<Vec<_>>()
            );
        }
        KnobDef::BossModifier { .. } => {
            let b = &floor.def.boss;
            v["boss"] = json!({ "key": b.key, "name": b.name });
            v["modifiers"] = json!(
                b.modifiers
                    .iter()
                    .map(|m| json!({ "key": m.key, "description": m.description }))
                    .collect::<Vec<_>>()
            );
        }
    }
    v
}
