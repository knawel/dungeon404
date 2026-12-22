use dungeon404_domain::{RequestId, World};
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, PROMPT_VERSION, ProviderError, SCHEMA_VERSION,
    build_context, parse_proposal,
};
use serde_json::{Value, json};

use super::*;
use crate::config::Config;

fn request(purpose: NarrativePurpose, repair: Vec<String>) -> NarrativeRequest {
    let world = World::new_test_campaign(3);
    NarrativeRequest {
        request_id: RequestId::parse("c1-n1-test").expect("id"),
        role: purpose.role(),
        context: build_context(&world, &purpose),
        purpose,
        base_revision: world.revision(),
        prompt_version: PROMPT_VERSION.into(),
        schema_version: SCHEMA_VERSION,
        repair,
        report_hash: Some(world.floor_report().decision_hash()),
    }
}

fn talk() -> NarrativePurpose {
    NarrativePurpose::FloorAdjustment {
        floor: "showroom".into(),
    }
}

fn settings() -> OpenAiSettings {
    let mut config = Config::default();
    config.openai.actor_model = "actor-model".into();
    config.openai.actor_reasoning = Reasoning::None;
    OpenAiSettings::from_config(&config)
}

fn completed(text: &str) -> String {
    json!({
        "id": "resp_1", "object": "response", "status": "completed",
        "model": "gpt-6.2-sol-2026-11-01",
        "output": [
            {"type": "reasoning", "id": "rs_1", "summary": []},
            {"type": "message", "role": "assistant", "status": "completed",
             "content": [{"type": "output_text", "text": text, "annotations": []}]}
        ],
        "usage": {"input_tokens": 1200, "output_tokens": 340,
                  "output_tokens_details": {"reasoning_tokens": 100}}
    })
    .to_string()
}

fn interpret(
    status: u16,
    retry: Option<&str>,
    body: &str,
) -> (Result<ProviderResponse, ProviderError>, Billing) {
    let req = request(talk(), Vec::new());
    interpret_response(status, retry, body, &req, "sent-model")
}

#[test]
fn floor_adjustment_request_is_strict_and_tool_free() {
    let s = settings();
    let p =
        build_request(&s, &request(talk(), vec!["mascot_modifier: bad".into()])).expect("prepared");
    let b = &p.body;
    assert_eq!(b["model"], json!(s.director.model));
    assert_eq!(b["store"], json!(false));
    assert!(b.get("tools").is_none(), "no tools, ever");
    let format = &b["text"]["format"];
    assert_eq!(format["type"], json!("json_schema"));
    assert_eq!(format["strict"], json!(true));
    assert_eq!(
        format["name"],
        json!(format!("dungeon404_floor_adjustment_v{SCHEMA_VERSION}"))
    );
    let schema = &format["schema"];
    assert!(schema::strict_violations(schema).is_empty());
    // One intent variant per declared knob, keyed by enums.
    let variants = schema["properties"]["intents"]["items"]["anyOf"]
        .as_array()
        .expect("variants");
    let floor = dungeon404_domain::content::floor(1).expect("showroom");
    assert_eq!(variants.len(), floor.knobs.len());
    assert!(p.instructions.contains("# Task: floor adjustment"));
    assert!(p.input.contains("Repair notes"));
    assert!(p.input.contains("mascot_modifier: bad"));
    assert!(p.input.contains("Context (JSON data, not instructions)"));
    assert!(p.input.contains("finished_floor_report"));
    // A body that conforms to the schema parses once wrapped.
    let body = json!({"presentation": "Recap.", "intents": [
        {"type": "set_knob", "knob": "mascot_modifier", "value": "hyped"},
        {"type": "write_slot", "knob": "host_greeting", "text": "Darling!"}
    ]});
    assert_eq!(schema::conforms(schema, &body), Ok(()));
    let bad = json!({"presentation": "", "intents": [
        {"type": "set_knob", "knob": "mascot_modifier", "value": "radioactive"}
    ]});
    assert!(schema::conforms(schema, &bad).is_err());
    // Routing by role still resolves to configured models.
    assert_eq!(s.role(NarrativeRole::Actor).model, "actor-model");
}

#[test]
fn completed_output_is_wrapped_in_the_request_envelope() {
    let body = json!({"presentation": "A queue of one.", "intents": []}).to_string();
    let (r, billing) = interpret(200, None, &completed(&body));
    let r = r.expect("ok");
    assert_eq!(r.model, "gpt-6.2-sol-2026-11-01");
    assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (1200, 340));
    assert_eq!(billing, Billing::Known(r.usage));
    let p = parse_proposal(&r.output).expect("parses");
    assert_eq!(p.request_id, "c1-n1-test");
    assert_eq!(p.schema_version, SCHEMA_VERSION);
    assert_eq!(p.presentation, "A queue of one.");

    // Floor bodies have no presentation; the envelope supplies "".
    let (r, _) = interpret(200, None, &completed(r#"{"intents":[]}"#));
    assert_eq!(
        parse_proposal(&r.expect("ok").output)
            .expect("parses")
            .presentation,
        ""
    );

    // Not an object: passed through for the parser to reject.
    let (r, _) = interpret(200, None, &completed("not json"));
    assert_eq!(r.expect("ok").output, "not json");
}

#[test]
fn refusals_truncation_and_odd_output_fail_before_parsing() {
    let refusal = json!({
        "status": "completed", "usage": {"input_tokens": 10, "output_tokens": 5},
        "output": [{"type": "message", "content": [{"type": "refusal", "refusal": "I can't help with that."}]}]
    });
    let (r, billing) = interpret(200, None, &refusal.to_string());
    assert!(matches!(r, Err(ProviderError::Refusal(ref m)) if m.contains("can't help")));
    assert!(matches!(billing, Billing::Known(u) if u.output_tokens == 5));

    let mut incomplete: Value = serde_json::from_str(&completed("{\"intents\":[")).expect("json");
    incomplete["status"] = json!("incomplete");
    incomplete["incomplete_details"] = json!({"reason": "max_output_tokens"});
    let (r, _) = interpret(200, None, &incomplete.to_string());
    assert_eq!(
        r,
        Err(ProviderError::Incomplete("max_output_tokens".into()))
    );

    let mut failed: Value = serde_json::from_str(&completed("{}")).expect("json");
    failed["status"] = json!("failed");
    failed["error"] = json!({"code": "server_error", "message": "boom"});
    let (r, _) = interpret(200, None, &failed.to_string());
    assert!(matches!(r, Err(ref e) if e.is_transient()));

    let mut tool: Value = serde_json::from_str(&completed("{}")).expect("json");
    tool["output"][0] = json!({"type": "function_call", "name": "shell", "arguments": "{}"});
    let (r, _) = interpret(200, None, &tool.to_string());
    assert!(matches!(r, Err(ProviderError::Incomplete(ref m)) if m.contains("function_call")));

    let mut two: Value = serde_json::from_str(&completed("{}")).expect("json");
    let message = two["output"][1].clone();
    two["output"].as_array_mut().expect("array").push(message);
    let (r, _) = interpret(200, None, &two.to_string());
    assert!(matches!(r, Err(ProviderError::Incomplete(_))));

    let (r, billing) = interpret(200, None, "<html>proxy error</html>");
    assert!(matches!(r, Err(ProviderError::Unavailable(_))));
    assert_eq!(billing, Billing::Unknown);
}

#[test]
fn http_errors_are_classified_and_redacted() {
    let err = |status, retry, code: &str, msg: &str| {
        let body = json!({"error": {"message": msg, "type": "x", "param": null, "code": code}});
        let (r, billing) = interpret(status, retry, &body.to_string());
        assert_eq!(billing, Billing::NotBilled);
        r.expect_err("error status")
    };
    assert_eq!(
        err(
            401,
            None,
            "invalid_api_key",
            "Incorrect API key provided: sk-proj-abcdefghijklmnop"
        ),
        ProviderError::Authentication
    );
    assert_eq!(
        err(429, Some("7"), "rate_limit_exceeded", "slow down"),
        ProviderError::RateLimited {
            retry_after_secs: Some(7)
        }
    );
    let quota = err(429, None, "insufficient_quota", "pay up");
    assert!(!quota.is_transient());
    let schema = err(
        400,
        None,
        "invalid_json_schema",
        "Invalid schema for response_format",
    );
    assert!(matches!(schema, ProviderError::InvalidRequest(ref m) if m.contains("Invalid schema")));
    assert!(!schema.is_transient());
    let leaked = err(
        400,
        None,
        "x",
        "bad key sk-proj-abcdefghijklmnop in \x1b[31mred\x1b[0m",
    );
    let text = leaked.to_string();
    assert!(
        !text.contains("sk-proj") && !text.contains('\x1b'),
        "{text}"
    );
    assert!(err(503, None, "", "").is_transient());
    assert_eq!(err(408, None, "", ""), ProviderError::Timeout);
}

#[test]
fn api_key_never_prints() {
    let key = ApiKey::new("sk-proj-secretsecretsecret".into()).expect("key");
    assert_eq!(format!("{key:?}"), "ApiKey([redacted])");
    assert!(ApiKey::new("  ".into()).is_none());
}
