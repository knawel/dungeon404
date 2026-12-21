use dungeon404_domain::*;
use dungeon404_narrative::*;
use serde_json::{Value, json};

fn request(world: &World, id: &str, purpose: NarrativePurpose) -> NarrativeRequest {
    NarrativeRequest {
        request_id: RequestId::parse(id).expect("id"),
        role: purpose.role(),
        context: build_context(world, &purpose),
        purpose,
        base_revision: world.revision(),
        prompt_version: PROMPT_VERSION.into(),
        schema_version: SCHEMA_VERSION,
        repair: Vec::new(),
    }
}

fn proposal(req: &NarrativeRequest, presentation: &str, intents: Value) -> NarrativeProposal {
    let raw = json!({
        "schema_version": 1,
        "request_id": req.request_id.as_str(),
        "base_revision": req.base_revision.get(),
        "presentation": presentation,
        "intents": intents,
    });
    parse_proposal(&raw.to_string()).expect("well-formed")
}

/// The authored campaign: the clerk knows her own secret, nobody else does.
fn authored_world() -> World {
    World::new_campaign(5).expect("floor")
}

fn cast(world: &World, key: &str) -> CharacterId {
    world.character_by_key(key).expect("cast member").id
}

fn secret(world: &World) -> FactId {
    world
        .facts()
        .find(|f| f.key.as_deref() == Some("prisk_quota"))
        .expect("secret")
        .id
}

fn talk(world: &World, id: &str, speaker: CharacterId) -> NarrativeRequest {
    request(world, id, NarrativePurpose::Dialogue { speaker })
}

fn lines(speaker: CharacterId) -> Value {
    let c = speaker.to_string();
    json!([
        {"type":"dialogue","speaker":c,"line":"Take a number."},
        {"type":"adjust_relationship","from":c,"to":"player","delta":1}
    ])
}

fn rejected(r: Result<ValidatedProposal, ValidationError>) -> Vec<String> {
    match r {
        Err(ValidationError::Rejected(issues)) => issues,
        other => panic!("expected rejection, got {other:?}"),
    }
}

#[test]
fn valid_dialogue_dry_runs_without_mutation() {
    let world = authored_world();
    let clerk = cast(&world, "clerk");
    let before = world.state_hash().ok();
    let req = talk(&world, "talk", clerk);
    let p = proposal(&req, "\u{1b}[31mShe\u{1b}[0m smiles.", lines(clerk));
    let v = validate(p, &req, &world).expect("valid");
    assert_eq!(world.state_hash().ok(), before);
    assert_eq!(v.batch().presentation, "She smiles.", "sanitized");
    assert_eq!(v.batch().commands.len(), 2);
}

#[test]
fn stale_and_mismatched_proposals_are_refused() {
    let mut world = authored_world();
    let clerk = cast(&world, "clerk");
    let req = talk(&world, "talk", clerk);
    let p = proposal(&req, "x", lines(clerk));
    world
        .execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
    assert!(matches!(
        validate(p, &req, &world),
        Err(ValidationError::Stale { .. })
    ));

    let req = talk(&world, "talk", clerk);
    let mut p = proposal(&req, "x", lines(clerk));
    p.request_id = "someone-else".into();
    p.base_revision = 99;
    assert_eq!(rejected(validate(p, &req, &world)).len(), 2);
}

#[test]
fn retired_intents_fail_the_strict_parser() {
    let world = authored_world();
    let req = talk(&world, "talk", cast(&world, "clerk"));
    for intent in [
        json!({"type":"prepare_floor","theme":"x"}),
        json!({"type":"open_thread","ref":null,"stakes":"x"}),
        json!({"type":"add_secret","ref":null,"subject":null,"statement":"x","known_by":[]}),
    ] {
        let raw = json!({"schema_version":1,"request_id":"talk",
            "base_revision":req.base_revision.get(),"presentation":"x","intents":[intent]});
        assert!(parse_proposal(&raw.to_string()).is_err());
    }
}

#[test]
fn dialogue_is_restricted_to_the_speaker() {
    let world = authored_world();
    let clerk = cast(&world, "clerk");
    let req = talk(&world, "talk", clerk);
    let c = clerk.to_string();

    let v = validate(proposal(&req, "", lines(clerk)), &req, &world).expect("valid dialogue");
    assert!(v.batch().presentation.is_empty());

    // Cannot speak for the player or another character.
    let guard = cast(&world, "guard").to_string();
    let puppet = json!([
        {"type":"dialogue","speaker":guard,"line":"Halt."},
        {"type":"adjust_relationship","from":"player","to":c,"delta":3}
    ]);
    let issues = rejected(validate(proposal(&req, "x", puppet), &req, &world));
    assert!(issues.iter().any(|i| i.contains("dialogue speaker")));
    assert!(issues.iter().any(|i| i.contains("relationship source")));

    // A dialogue must contain a line.
    let silent = json!([{"type":"adjust_relationship","from":c,"to":"player","delta":1}]);
    let issues = rejected(validate(proposal(&req, "x", silent), &req, &world));
    assert!(issues.iter().any(|i| i.contains("no line")));
}

#[test]
fn knowledge_boundaries_hold() {
    let mut world = authored_world();
    let clerk = cast(&world, "clerk");
    let guard = cast(&world, "guard");
    let secret = secret(&world);

    // Actor context is filtered by the speaker's knowledge.
    let guard_ctx = build_context(&world, &NarrativePurpose::Dialogue { speaker: guard });
    assert!(guard_ctx.facts.is_empty());
    let clerk_ctx = build_context(&world, &NarrativePurpose::Dialogue { speaker: clerk });
    assert_eq!(clerk_ctx.facts.len(), 1);
    assert!(clerk_ctx.facts[0].hidden);

    // The guard cannot reveal the clerk's secret.
    let req = talk(&world, "g1", guard);
    let leak = json!([
        {"type":"dialogue","speaker":guard.to_string(),"line":"I know things."},
        {"type":"reveal_fact","fact":secret.to_string()}
    ]);
    let issues = rejected(validate(proposal(&req, "x", leak), &req, &world));
    assert!(issues.iter().any(|i| i.contains("does not know")));

    // Quoting the secret without revealing it is a leak.
    let quote = json!([
        {"type":"dialogue","speaker":guard.to_string(),
         "line":"Rumour says Prisk has been marking living contestants as 'processed' to meet her quota; her audit ledger proves it!"}
    ]);
    let issues = rejected(validate(proposal(&req, "x", quote), &req, &world));
    assert!(issues.iter().any(|i| i.contains("leaks")));

    // The clerk may reveal it, and then may say it.
    let req = talk(&world, "c1", clerk);
    let confess = json!([
        {"type":"dialogue","speaker":clerk.to_string(),
         "line":"Fine. Prisk has been marking living contestants as 'processed' to meet her quota; her audit ledger proves it. I'm Prisk."},
        {"type":"reveal_fact","fact":secret.to_string()}
    ]);
    let v = validate(proposal(&req, "She sighs.", confess), &req, &world).expect("ok");
    world.execute(&v.into_command()).expect("commit");
    assert!(world.player_knows(secret));
}

#[test]
fn context_view_is_bounded_and_serializable() {
    let world = authored_world();
    let ctx = build_context(
        &world,
        &NarrativePurpose::Dialogue {
            speaker: cast(&world, "clerk"),
        },
    );
    assert!(ctx.characters.len() <= context::MAX_CONTEXT_CHARACTERS);
    assert_eq!(ctx.floor, "Department of Intake");
    let json = serde_json::to_string(&ctx).expect("serialize");
    assert!(json.len() < 16 * 1024, "context stays well within budget");
}

#[test]
fn quests_are_validated() {
    let world = authored_world();
    // The broker has no authored quest, so may offer one in dialogue.
    let broker = cast(&world, "broker");
    let b = broker.to_string();
    let offer = |giver: &str, item: &str, location: &str, tier: &str| {
        json!([{"type":"offer_quest","ref":"@q","giver":giver,"primitive":"retrieve",
                "item":item,"location":location,"reward_tier":tier},
               {"type":"dialogue","speaker":b,"line":"Fetch."}])
    };
    let req = talk(&world, "q1", broker);
    let v = validate(
        proposal(&req, "", offer(&b, "sealed_report", "archive", "standard")),
        &req,
        &world,
    )
    .expect("valid quest");
    assert!(matches!(
        v.batch().commands[0],
        NarrativeCommand::OfferQuest { .. }
    ));

    // Unknown primitive fails the strict schema.
    let raw = json!({"schema_version":1,"request_id":"q1","base_revision":req.base_revision.get(),
        "presentation":"x","intents":[{"type":"offer_quest","ref":null,"giver":b,
        "primitive":"assassinate","item":"sealed_report","location":"archive","reward_tier":"standard"}]});
    assert!(parse_proposal(&raw.to_string()).is_err());

    // Non-quest item, unknown location.
    let issues = rejected(validate(
        proposal(&req, "x", offer(&b, "checkpoint_pass", "archive", "minor")),
        &req,
        &world,
    ));
    assert!(issues.iter().any(|i| i.contains("not a quest item")));
    assert!(
        !rejected(validate(
            proposal(&req, "x", offer(&b, "sealed_report", "narnia", "minor")),
            &req,
            &world
        ))
        .is_empty()
    );

    // Only the speaker can offer work.
    let clerk = cast(&world, "clerk").to_string();
    let issues = rejected(validate(
        proposal(&req, "", offer(&clerk, "sealed_report", "archive", "minor")),
        &req,
        &world,
    ));
    assert!(issues.iter().any(|i| i.contains("quest giver")));
}

// ---- Strict output schemas (schema.rs) ----

fn supported_purposes(world: &World) -> Vec<NarrativePurpose> {
    vec![NarrativePurpose::Dialogue {
        speaker: cast(world, "clerk"),
    }]
}

/// The smallest instance of `schema`: first enum value, empty strings
/// replaced by "x", nulls for nullable fields, empty arrays.
fn sample(schema: &Value) -> Value {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return values[0].clone();
    }
    match &schema["type"] {
        Value::Array(_) => Value::Null,
        Value::String(t) => match t.as_str() {
            "string" => json!("x"),
            "integer" => json!(0),
            "array" => json!([]),
            "object" => Value::Object(
                schema["properties"]
                    .as_object()
                    .expect("properties")
                    .iter()
                    .map(|(k, v)| (k.clone(), sample(v)))
                    .collect(),
            ),
            other => panic!("unexpected type {other}"),
        },
        other => panic!("unexpected type {other}"),
    }
}

fn envelope(req: &NarrativeRequest, body: &Value) -> String {
    let mut obj = body.as_object().expect("object").clone();
    obj.entry("presentation").or_insert(json!(""));
    obj.insert("schema_version".into(), json!(SCHEMA_VERSION));
    obj.insert("request_id".into(), json!(req.request_id.as_str()));
    obj.insert("base_revision".into(), json!(req.base_revision.get()));
    Value::Object(obj).to_string()
}

#[test]
fn schemas_are_strict_and_pinned() {
    let world = authored_world();
    let update = std::env::var_os("DUNGEON404_UPDATE_FIXTURES").is_some();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    for purpose in supported_purposes(&world) {
        let schema = schema::body_schema(&purpose).expect("supported");
        assert_eq!(schema::strict_violations(&schema), Vec::<String>::new());
        let name = schema::schema_name(&purpose);
        assert!(name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        let path = dir.join(format!("schema_{}.json", purpose.label()));
        let text = serde_json::to_string_pretty(&schema).expect("json") + "\n";
        if update {
            std::fs::create_dir_all(&dir).expect("dir");
            std::fs::write(&path, &text).expect("write");
        }
        let pinned = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            text,
            pinned,
            "{} changed: bump SCHEMA_VERSION if the wire format changed, then \
             regenerate with DUNGEON404_UPDATE_FIXTURES=1",
            path.display()
        );
    }
}

#[test]
fn strict_checker_catches_loose_schemas() {
    let loose = json!({"type":"object","properties":{"a":{"type":"string","maxLength":3}},
                       "required":[]});
    let v = schema::strict_violations(&loose);
    assert_eq!(v.len(), 3, "{v:?}");
}

#[test]
fn every_schema_intent_parses_and_is_permitted() {
    let world = authored_world();
    for purpose in supported_purposes(&world) {
        let schema = schema::body_schema(&purpose).expect("supported");
        let variants = schema["properties"]["intents"]["items"]["anyOf"]
            .as_array()
            .expect("variants");
        assert_eq!(variants.len(), schema::intent_types(&purpose).len());
        let req = request(&world, "probe", purpose.clone());
        for variant in variants {
            let mut body = sample(&schema);
            body["intents"] = json!([sample(variant)]);
            schema::conforms(&schema, &body).expect("sample conforms");
            let parsed = parse_proposal(&envelope(&req, &body))
                .unwrap_or_else(|e| panic!("{}: {e}", variant["properties"]["type"]["enum"][0]));
            if let Err(ValidationError::Rejected(issues)) = validate(parsed, &req, &world) {
                assert!(
                    !issues.iter().any(|i| i.contains("not permitted")),
                    "{} not permitted for {}",
                    variant["properties"]["type"]["enum"][0],
                    purpose.label()
                );
            }
        }
    }
}

#[test]
fn fixture_bodies_conform_to_their_schemas() {
    let world = authored_world();
    let clerk = cast(&world, "clerk");
    let purpose = NarrativePurpose::Dialogue { speaker: clerk };
    let schema = schema::body_schema(&purpose).expect("dialogue");
    let body = json!({"presentation": "She smiles.", "intents": lines(clerk)});
    schema::conforms(&schema, &body).expect("dialogue");
    // Extra keys are refused by schema and parser alike.
    let mut extra = body.clone();
    extra["intents"][0]["damage"] = json!(5);
    assert!(schema::conforms(&schema, &extra).is_err());
}
