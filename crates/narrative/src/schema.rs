//! Strict JSON schemas for model output, one per purpose (ADR 0002 §4).
//!
//! The model writes only the proposal *body*: `presentation` and `intents`. The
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

use dungeon404_domain::content::{self, FloorContent, KnobDef};

use crate::purpose::NarrativePurpose;

/// Schema name sent with the request (`[A-Za-z0-9_-]`, at most 64 chars).
pub fn schema_name(purpose: &NarrativePurpose) -> String {
    format!("dungeon404_{}_v{}", purpose.label(), crate::SCHEMA_VERSION)
}

/// The strict body schema for `purpose`, or `None` if it cannot be built
/// (an unknown floor).
pub fn body_schema(purpose: &NarrativePurpose) -> Option<Value> {
    match purpose {
        NarrativePurpose::FloorAdjustment { floor } => {
            let fc = content::catalog().floors.iter().find(|f| &f.key == floor)?;
            floor_adjustment(fc)
        }
    }
}

/// Generated from the floor's knob declaration: one intent variant per
/// knob, with the knob key and its options as enums, so a conforming
/// response can only name declared knobs and values. Text lengths are
/// stated in descriptions and enforced in Rust.
pub fn floor_adjustment(floor: &FloorContent) -> Option<Value> {
    let variants: Vec<Value> = floor
        .knobs
        .iter()
        .map(|k| match k {
            KnobDef::TextSlot { key, max_chars, .. } => object(&[
                ("type", enumeration(&["write_slot"])),
                ("knob", enumeration(&[key.as_str()])),
                (
                    "text",
                    described(
                        string(),
                        &format!(
                            "A remark in the speaker's voice, said just before the authored line, at \
                             most {max_chars} characters."
                        ),
                    ),
                ),
            ]),
            other => {
                let options: Vec<&str> = other
                    .options()
                    .unwrap_or_default()
                    .iter()
                    .map(String::as_str)
                    .collect();
                object(&[
                    ("type", enumeration(&["set_knob"])),
                    ("knob", enumeration(&[other.key()])),
                    ("value", enumeration(&options)),
                ])
            }
        })
        .collect();
    if variants.is_empty() {
        return None;
    }
    Some(object(&[
        (
            "presentation",
            described(
                string(),
                &format!(
                    "Recap of the floor just finished, shown to the player before the next one: \
                     at most {} characters.",
                    dungeon404_domain::world::limits::MAX_RECAP
                ),
            ),
        ),
        (
            "intents",
            described(
                json!({"type": "array", "items": {"anyOf": variants}}),
                "At most one intent per knob. Knobs left out keep their baseline value.",
            ),
        ),
    ]))
}

/// A strict object: every field required, nothing else allowed.
pub fn object(fields: &[(&str, Value)]) -> Value {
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

pub fn string() -> Value {
    json!({"type": "string"})
}

pub fn nullable_string() -> Value {
    json!({"type": ["string", "null"]})
}

pub fn enumeration(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

pub fn described(mut schema: Value, text: &str) -> Value {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_floor_adjustment_schema_is_strict_and_keyed_by_knobs() {
        for f in &content::catalog().floors {
            let purpose = NarrativePurpose::FloorAdjustment {
                floor: f.key.clone(),
            };
            let schema = body_schema(&purpose).expect("schema");
            assert_eq!(
                strict_violations(&schema),
                Vec::<String>::new(),
                "{}",
                f.key
            );
            let variants = schema["properties"]["intents"]["items"]["anyOf"]
                .as_array()
                .expect("variants");
            assert_eq!(variants.len(), f.knobs.len());
            let name = schema_name(&purpose);
            assert!(
                name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            );
        }
        let unknown = NarrativePurpose::FloorAdjustment {
            floor: "penthouse".into(),
        };
        assert!(body_schema(&unknown).is_none());
    }
}
