//! Strict JSON schemas for model output, one per purpose (ADR 0002 §4).
//!
//! The model writes only the proposal *body*: `presentation` (omitted for
//! floor preparation, which is hidden from the player) and `intents`. The
//! provider adapter wraps the body in the envelope (`schema_version`,
//! `request_id`, `base_revision`) of the request it sent, and
//! [`crate::parse_proposal`] then parses the result as usual, so serde and
//! the validator stay the authority; the schema only steers generation.
//!
//! Strict-mode rules: every object lists all its properties as required and
//! sets `additionalProperties: false`; optional fields are nullable
//! (`["string", "null"]`); intents are an `anyOf` keyed by a single-value
//! `type` enum. Length and count limits are enforced in Rust, not here.

use serde_json::{Value, json};

use crate::purpose::NarrativePurpose;

/// Intent types the schema offers for `purpose`. A subset of what the
/// validator permits: dialogue does not offer quests in schema v1 because
/// the actor's context carries no item catalogue.
pub fn intent_types(purpose: &NarrativePurpose) -> &'static [&'static str] {
    match purpose {
        NarrativePurpose::FloorPreparation => &[
            "prepare_floor",
            "request_affordance",
            "introduce_character",
            "add_secret",
            "place_clue",
            "open_thread",
            "add_belief",
            "adjust_relationship",
            "offer_quest",
        ],
        NarrativePurpose::Opening => &[
            "introduce_character",
            "dialogue",
            "add_secret",
            "add_belief",
            "adjust_relationship",
            "open_thread",
        ],
        NarrativePurpose::Dialogue { .. } => &[
            "dialogue",
            "add_belief",
            "adjust_relationship",
            "reveal_fact",
        ],
        NarrativePurpose::CampaignPreparation
        | NarrativePurpose::CharacterPromotion { .. }
        | NarrativePurpose::NpcIntentBatch => &[],
    }
}

/// Schema name sent with the request (`[A-Za-z0-9_-]`, at most 64 chars).
pub fn schema_name(purpose: &NarrativePurpose) -> String {
    format!("dungeon404_{}_v{}", purpose.label(), crate::SCHEMA_VERSION)
}

/// The strict body schema for `purpose`, or `None` if the purpose is not
/// supported in this milestone.
pub fn body_schema(purpose: &NarrativePurpose) -> Option<Value> {
    if !purpose.is_supported() {
        return None;
    }
    let intents: Vec<Value> = intent_types(purpose)
        .iter()
        .map(|t| intent_schema(t))
        .collect();
    let intents = json!({"type": "array", "items": {"anyOf": intents}});
    Some(if *purpose == NarrativePurpose::FloorPreparation {
        object(&[("intents", intents)])
    } else {
        object(&[
            (
                "presentation",
                described(
                    string(),
                    "Player-facing narration, shown only after the engine accepts the proposal.",
                ),
            ),
            ("intents", intents),
        ])
    })
}

fn intent_schema(kind: &str) -> Value {
    let ty = ("type", json!({"type": "string", "enum": [kind]}));
    let fields: Vec<(&str, Value)> = match kind {
        "prepare_floor" => vec![("theme", string())],
        "request_affordance" => vec![("affordance", string())],
        "place_clue" => vec![
            ("secret", string()),
            ("location", string()),
            ("text", string()),
        ],
        "introduce_character" => vec![
            ("ref", string()),
            ("archetype", string()),
            ("tier", enumeration(&["major", "minor"])),
            ("name", string()),
            ("species", string()),
            ("appearance", string()),
            ("voice", string()),
            ("traits", json!({"type": "array", "items": string()})),
            ("public_motive", string()),
            ("private_motive", string()),
            ("short_goal", nullable_string()),
            ("long_goal", nullable_string()),
            ("faction", nullable_string()),
            ("location", string()),
        ],
        "add_secret" => vec![
            ("ref", nullable_string()),
            ("subject", nullable_string()),
            ("statement", string()),
            ("known_by", json!({"type": "array", "items": string()})),
        ],
        "reveal_fact" => vec![("fact", string())],
        "add_belief" => vec![("holder", string()), ("statement", string())],
        "adjust_relationship" => vec![
            ("from", string()),
            ("to", string()),
            ("delta", json!({"type": "integer"})),
        ],
        "open_thread" => vec![("ref", nullable_string()), ("stakes", string())],
        "dialogue" => vec![("speaker", string()), ("line", string())],
        "offer_quest" => vec![
            ("ref", nullable_string()),
            ("giver", string()),
            ("primitive", enumeration(&["retrieve"])),
            ("item", string()),
            ("location", string()),
            ("reward_tier", enumeration(&["minor", "standard", "major"])),
        ],
        other => unreachable!("no schema for intent type {other}"),
    };
    object(&std::iter::once(ty).chain(fields).collect::<Vec<_>>())
}

fn object(fields: &[(&str, Value)]) -> Value {
    let properties: serde_json::Map<String, Value> = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let required: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

fn string() -> Value {
    json!({"type": "string"})
}

fn nullable_string() -> Value {
    json!({"type": ["string", "null"]})
}

fn enumeration(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

fn described(mut schema: Value, text: &str) -> Value {
    schema["description"] = Value::String(text.to_owned());
    schema
}

/// Keywords this crate's schemas may use (a conservative strict subset).
const ALLOWED_KEYWORDS: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "anyOf",
    "enum",
    "description",
];

/// Strict-mode rule violations in `schema`; empty when it conforms.
pub fn strict_violations(schema: &Value) -> Vec<String> {
    let mut out = Vec::new();
    check_strict(schema, "$", &mut out);
    out
}

fn check_strict(schema: &Value, path: &str, out: &mut Vec<String>) {
    let Some(map) = schema.as_object() else {
        out.push(format!("{path}: schema is not an object"));
        return;
    };
    for key in map.keys() {
        if !ALLOWED_KEYWORDS.contains(&key.as_str()) {
            out.push(format!("{path}: keyword {key} outside the strict subset"));
        }
    }
    if map.get("type") == Some(&json!("object")) {
        let props = map.get("properties").and_then(Value::as_object);
        let required: Vec<&str> = map
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        match props {
            Some(props) => {
                let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
                let mut req = required.clone();
                keys.sort_unstable();
                req.sort_unstable();
                if keys != req {
                    out.push(format!("{path}: required must list every property"));
                }
                for (k, v) in props {
                    check_strict(v, &format!("{path}.{k}"), out);
                }
            }
            None => out.push(format!("{path}: object without properties")),
        }
        if map.get("additionalProperties") != Some(&Value::Bool(false)) {
            out.push(format!("{path}: additionalProperties must be false"));
        }
    }
    if let Some(items) = map.get("items") {
        check_strict(items, &format!("{path}[]"), out);
    }
    if let Some(any) = map.get("anyOf").and_then(Value::as_array) {
        for (i, s) in any.iter().enumerate() {
            check_strict(s, &format!("{path}|{i}"), out);
        }
    }
}

/// Check `value` against a schema in the subset above. For tests and for
/// diagnosing provider output; the parser and validator remain the
/// authority.
pub fn conforms(schema: &Value, value: &Value) -> Result<(), String> {
    conforms_at(schema, value, "$")
}

fn conforms_at(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(any) = schema.get("anyOf").and_then(Value::as_array) {
        return if any.iter().any(|s| conforms_at(s, value, path).is_ok()) {
            Ok(())
        } else {
            Err(format!("{path}: matches no variant"))
        };
    }
    let types: Vec<&str> = match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => return Err(format!("{path}: schema has no type")),
    };
    let ok_type = types.iter().any(|t| match *t {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => false,
    });
    if !ok_type {
        return Err(format!("{path}: expected {types:?}"));
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        return Err(format!("{path}: value not in enum"));
    }
    if let (Some(items), Some(values)) = (schema.get("items"), value.as_array()) {
        for (i, v) in values.iter().enumerate() {
            conforms_at(items, v, &format!("{path}[{i}]"))?;
        }
    }
    if let (Some(props), Some(obj)) = (
        schema.get("properties").and_then(Value::as_object),
        value.as_object(),
    ) {
        for key in obj.keys() {
            if !props.contains_key(key) {
                return Err(format!("{path}: unexpected property {key}"));
            }
        }
        for (key, sub) in props {
            match obj.get(key) {
                Some(v) => conforms_at(sub, v, &format!("{path}.{key}"))?,
                None => return Err(format!("{path}: missing property {key}")),
            }
        }
    }
    Ok(())
}
