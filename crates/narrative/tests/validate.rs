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

fn npc(r: &str, archetype: &str, tier: &str, name: &str, location: &str) -> Value {
    let goal = (tier == "major").then_some("Keep the queue moving.");
    json!({"type":"introduce_character","ref":r,"archetype":archetype,"tier":tier,
           "name":name,"species":"human","appearance":"Pressed.","voice":"flat",
           "traits":["exact","weary"],"public_motive":"Work.","private_motive":"Rest.",
           "short_goal":goal,"long_goal":goal,"faction":null,"location":location})
}

fn package_intents() -> Value {
    json!([
        {"type":"prepare_floor","theme":"A waiting room that waits back"},
        {"type":"request_affordance","affordance":"vault"},
        npc("@boss", "clerk", "major", "Mira Okafor", "lobby"),
        npc("@t", "technician", "minor", "Pell Rusk", "office"),
        npc("@p", "competitor", "minor", "Juno Vane", "archive"),
        npc("@g", "guard", "minor", "Abel Croft", "vault"),
        npc("@b", "broker", "minor", "Tamsin Leigh", "office"),
        {"type":"add_secret","ref":"@ledger","subject":"@boss",
         "statement":"Mira keeps a second ledger of arrivals who never left.",
         "known_by":["@boss"]},
        {"type":"place_clue","secret":"@ledger","location":"vault",
         "text":"A page torn from a ledger: names, dates, and no departures."},
        {"type":"offer_quest","ref":null,"giver":"@boss","primitive":"retrieve",
         "item":"audit_ledger","location":"archive","reward_tier":"minor"}
    ])
}

/// A generated campaign whose floor package went through the validator.
fn prepared_world() -> World {
    let mut world = World::new_campaign(5).expect("floor");
    let req = request(&world, "prep", NarrativePurpose::FloorPreparation);
    let v = validate(proposal(&req, "", package_intents()), &req, &world).expect("valid package");
    world.execute(&v.into_command()).expect("commit package");
    world
}

fn clerk_intents() -> Value {
    json!([
        {"type":"introduce_character","ref":"@clerk","archetype":"clerk","tier":"minor",
         "name":"Wendel Ashgrove","species":"human","appearance":"Ink-stained cuffs.",
         "voice":"clipped","traits":["meticulous","tired"],
         "public_motive":"Process arrivals.","private_motive":"Find the signatory.",
         "faction":"broadcast_office","location":"lobby"},
        {"type":"add_secret","ref":"@s","subject":"@clerk",
         "statement":"Wendel stamped the acquisition order without reading it.",
         "known_by":["@clerk"]},
        {"type":"open_thread","ref":null,"stakes":"Who signed humanity away?"},
        {"type":"dialogue","speaker":"@clerk","line":"Next!"}
    ])
}

/// Commit the opening and return (world, clerk id, secret fact id).
fn opened_world() -> (World, CharacterId, FactId) {
    let mut world = prepared_world();
    let req = request(&world, "open", NarrativePurpose::Opening);
    let p = proposal(&req, "A queue of one.", clerk_intents());
    let v = validate(p, &req, &world).expect("valid opening");
    world.execute(&v.into_command()).expect("commit");
    let clerk = world
        .characters()
        .find(|c| c.identity.name == "Wendel Ashgrove")
        .expect("clerk")
        .id;
    let fact = world
        .facts()
        .find(|f| f.statement.starts_with("Wendel"))
        .expect("secret")
        .id;
    (world, clerk, fact)
}

fn rejected(r: Result<ValidatedProposal, ValidationError>) -> Vec<String> {
    match r {
        Err(ValidationError::Rejected(issues)) => issues,
        other => panic!("expected rejection, got {other:?}"),
    }
}

#[test]
fn valid_opening_dry_runs_without_mutation() {
    let world = prepared_world();
    let before = world.state_hash().ok();
    let req = request(&world, "open", NarrativePurpose::Opening);
    let p = proposal(&req, "\u{1b}[31mA queue\u{1b}[0m of one.", clerk_intents());
    let v = validate(p, &req, &world).expect("valid");
    assert_eq!(world.state_hash().ok(), before);
    assert_eq!(v.batch().presentation, "A queue of one.", "sanitized");
    assert_eq!(v.batch().commands.len(), 4);
}

#[test]
fn stale_and_mismatched_proposals_are_refused() {
    let mut world = prepared_world();
    let req = request(&world, "open", NarrativePurpose::Opening);
    let p = proposal(&req, "x", clerk_intents());
    world
        .execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
    assert!(matches!(
        validate(p, &req, &world),
        Err(ValidationError::Stale { .. })
    ));

    let req = request(&world, "open", NarrativePurpose::Opening);
    let mut p = proposal(&req, "x", json!([]));
    p.request_id = "someone-else".into();
    p.base_revision = 99;
    assert_eq!(rejected(validate(p, &req, &world)).len(), 2);
}

#[test]
fn reserved_purposes_are_not_supported_yet() {
    let world = prepared_world();
    let purpose = NarrativePurpose::CharacterPromotion {
        character: CharacterId::new(2),
    };
    let req = request(&world, "promo", purpose);
    let p = proposal(&req, "x", json!([]));
    assert_eq!(
        validate(p, &req, &world),
        Err(ValidationError::UnsupportedPurpose("promotion"))
    );
}

#[test]
fn engine_rules_reject_impossible_content() {
    let world = prepared_world();
    let req = request(&world, "open", NarrativePurpose::Opening);
    let mut intents = clerk_intents();
    intents[0]["archetype"] = json!("dragon");
    assert!(!rejected(validate(proposal(&req, "x", intents), &req, &world)).is_empty());

    let mut intents = clerk_intents();
    intents[0]["tier"] = json!("major");
    let issues = rejected(validate(proposal(&req, "x", intents), &req, &world));
    assert!(
        issues.iter().any(|i| i.contains("cannot be introduced")),
        "{issues:?}"
    );

    let mut intents = clerk_intents();
    intents[0]["location"] = json!("the moon");
    assert!(!rejected(validate(proposal(&req, "x", intents), &req, &world)).is_empty());
}

#[test]
fn dialogue_is_restricted_to_the_speaker() {
    let (world, clerk, _) = opened_world();
    let purpose = NarrativePurpose::Dialogue { speaker: clerk };
    let req = request(&world, "talk", purpose);
    let c = clerk.to_string();

    // Valid: speaker talks and warms up to the player.
    let ok = json!([
        {"type":"dialogue","speaker":c,"line":"Take a number."},
        {"type":"adjust_relationship","from":c,"to":"player","delta":1}
    ]);
    let v = validate(proposal(&req, "", ok), &req, &world).expect("valid dialogue");
    assert!(v.batch().presentation.is_empty());

    // Introducing characters is a director power.
    let intro = clerk_intents();
    let issues = rejected(validate(proposal(&req, "x", intro), &req, &world));
    assert!(issues.iter().any(|i| i.contains("not permitted")));

    // Cannot speak for the player or another character.
    let puppet = json!([
        {"type":"dialogue","speaker":"c1","line":"Beep."},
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
    let (mut world, clerk, secret) = opened_world();
    // A second character who does not know the clerk's secret.
    let req = request(&world, "guard", NarrativePurpose::Opening);
    let guard = json!([
        {"type":"introduce_character","ref":"@g","archetype":"guard","tier":"minor",
         "name":"Ilse Marrow","species":"human","appearance":"Polished boots.",
         "voice":"flat","traits":["dutiful","bored"],
         "public_motive":"Keep the line moving.","private_motive":"Earn a transfer.",
         "faction":"broadcast_office","location":"lobby"}
    ]);
    let v = validate(proposal(&req, "A guard arrives.", guard), &req, &world).expect("ok");
    world.execute(&v.into_command()).expect("commit");
    let guard = world
        .characters()
        .find(|c| c.identity.name == "Ilse Marrow")
        .expect("guard")
        .id;

    // Actor context is filtered by the speaker's knowledge.
    let guard_ctx = build_context(&world, &NarrativePurpose::Dialogue { speaker: guard });
    assert!(guard_ctx.facts.is_empty());
    let clerk_ctx = build_context(&world, &NarrativePurpose::Dialogue { speaker: clerk });
    assert_eq!(clerk_ctx.facts.len(), 1);
    assert!(clerk_ctx.facts[0].hidden);
    // The director sees every fact: the package's secret and the clerk's.
    let director_ctx = build_context(&world, &NarrativePurpose::Opening);
    assert_eq!(director_ctx.facts.len(), 2);

    // The guard cannot reveal the clerk's secret.
    let req = request(&world, "g1", NarrativePurpose::Dialogue { speaker: guard });
    let leak = json!([
        {"type":"dialogue","speaker":guard.to_string(),"line":"I know things."},
        {"type":"reveal_fact","fact":secret.to_string()}
    ]);
    let issues = rejected(validate(proposal(&req, "x", leak), &req, &world));
    assert!(issues.iter().any(|i| i.contains("does not know")));

    // Quoting the secret without revealing it is a leak.
    let quote = json!([
        {"type":"dialogue","speaker":guard.to_string(),
         "line":"Rumour says Wendel stamped the acquisition order without reading it!"}
    ]);
    let issues = rejected(validate(proposal(&req, "x", quote), &req, &world));
    assert!(issues.iter().any(|i| i.contains("leaks")));

    // The clerk may reveal it, and then may say it.
    let req = request(&world, "c1", NarrativePurpose::Dialogue { speaker: clerk });
    let confess = json!([
        {"type":"dialogue","speaker":clerk.to_string(),
         "line":"Fine. I stamped the acquisition order without reading it."},
        {"type":"reveal_fact","fact":secret.to_string()}
    ]);
    let v = validate(proposal(&req, "Wendel sighs.", confess), &req, &world).expect("ok");
    world.execute(&v.into_command()).expect("commit");
    assert!(world.player_knows(secret));
}

#[test]
fn new_secrets_cannot_be_shown_in_the_same_beat() {
    let world = prepared_world();
    let req = request(&world, "open", NarrativePurpose::Opening);
    let issues = rejected(validate(
        proposal(
            &req,
            "Secretly, Wendel stamped the acquisition order without reading it.",
            clerk_intents(),
        ),
        &req,
        &world,
    ));
    assert!(issues.iter().any(|i| i.contains("leaks")));
}

#[test]
fn context_view_is_bounded_and_serializable() {
    let (world, _, _) = opened_world();
    let ctx = build_context(&world, &NarrativePurpose::Opening);
    assert!(ctx.characters.len() <= context::MAX_CONTEXT_CHARACTERS);
    assert!(ctx.archetypes.contains(&"clerk".to_owned()));
    assert!(!ctx.archetypes.contains(&"maintenance_drone".to_owned()));
    let json = serde_json::to_string(&ctx).expect("serialize");
    assert!(json.len() < 16 * 1024, "context stays well within budget");
}

#[test]
fn quests_are_validated() {
    let (world, clerk, _) = opened_world();
    let c = clerk.to_string();
    let offer = |giver: &str, item: &str, location: &str, tier: &str| {
        json!([{"type":"offer_quest","ref":"@q","giver":giver,"primitive":"retrieve",
                "item":item,"location":location,"reward_tier":tier}])
    };
    // Director may offer on behalf of an existing character.
    let req = request(&world, "q1", NarrativePurpose::Opening);
    let v = validate(
        proposal(
            &req,
            "Work!",
            offer(&c, "sealed_report", "archive", "standard"),
        ),
        &req,
        &world,
    )
    .expect("valid quest");
    assert!(matches!(
        v.batch().commands[0],
        NarrativeCommand::OfferQuest { .. }
    ));

    // Unknown primitive or tier fails the strict schema.
    let raw = json!({"schema_version":1,"request_id":"q1","base_revision":req.base_revision.get(),
        "presentation":"x","intents":[{"type":"offer_quest","ref":null,"giver":c,
        "primitive":"assassinate","item":"sealed_report","location":"archive","reward_tier":"standard"}]});
    assert!(parse_proposal(&raw.to_string()).is_err());

    // Non-quest item, unknown location.
    let issues = rejected(validate(
        proposal(&req, "x", offer(&c, "checkpoint_pass", "archive", "minor")),
        &req,
        &world,
    ));
    assert!(issues.iter().any(|i| i.contains("not a quest item")));
    assert!(
        !rejected(validate(
            proposal(&req, "x", offer(&c, "sealed_report", "narnia", "minor")),
            &req,
            &world
        ))
        .is_empty()
    );

    // In a dialogue, only the speaker can offer work.
    let req = request(&world, "q2", NarrativePurpose::Dialogue { speaker: clerk });
    let mut intents = offer("c1", "sealed_report", "archive", "minor");
    intents
        .as_array_mut()
        .expect("array")
        .push(json!({"type":"dialogue","speaker":c,"line":"Fetch."}));
    let issues = rejected(validate(proposal(&req, "", intents), &req, &world));
    assert!(issues.iter().any(|i| i.contains("quest giver")));
}

#[test]
fn floor_packages_are_validated() {
    let world = World::new_campaign(5).expect("floor");
    let req = request(&world, "prep", NarrativePurpose::FloorPreparation);
    assert!(
        req.context.floor_brief.is_some(),
        "the director gets the brief"
    );
    assert!(
        req.context
            .floor_brief
            .as_ref()
            .is_some_and(|b| b.requestable_affordances.contains(&"vault".to_owned()))
    );

    // Hidden: no presentation; no dialogue or reveals.
    let issues = rejected(validate(
        proposal(&req, "You arrive.", package_intents()),
        &req,
        &world,
    ));
    assert!(issues.iter().any(|i| i.contains("presentation")));
    let mut talky = package_intents();
    talky
        .as_array_mut()
        .expect("array")
        .push(json!({"type":"dialogue","speaker":"@boss","line":"Hello."}));
    let issues = rejected(validate(proposal(&req, "", talky), &req, &world));
    assert!(issues.iter().any(|i| i.contains("not permitted")));

    // Unknown affordance; engine rules surface through the dry run.
    let mut odd = package_intents();
    odd[1] = json!({"type":"request_affordance","affordance":"throne_room"});
    let issues = rejected(validate(proposal(&req, "", odd), &req, &world));
    assert!(issues.iter().any(|i| i.contains("affordance")));
    let mut two_majors = package_intents();
    two_majors[3] = npc("@t", "technician", "major", "Pell Rusk", "office");
    let issues = rejected(validate(proposal(&req, "", two_majors), &req, &world));
    assert!(issues.iter().any(|i| i.contains("major")), "{issues:?}");

    // Package intents are refused outside floor preparation.
    let prepared = prepared_world();
    let req = request(&prepared, "late", NarrativePurpose::Opening);
    let issues = rejected(validate(
        proposal(
            &req,
            "x",
            json!([{"type":"request_affordance","affordance":"storage"}]),
        ),
        &req,
        &prepared,
    ));
    assert!(issues.iter().any(|i| i.contains("not permitted")));
    // Majors cannot appear on demand.
    let issues = rejected(validate(
        proposal(
            &req,
            "x",
            json!([npc("@m", "broker", "major", "Late Major", "lobby")]),
        ),
        &req,
        &prepared,
    ));
    assert!(issues.iter().any(|i| i.contains("cannot be introduced")));
}

// ---- Strict output schemas (schema.rs) ----

fn supported_purposes(world: &World) -> Vec<NarrativePurpose> {
    let speaker = world.characters().next().expect("a character").id;
    vec![
        NarrativePurpose::FloorPreparation,
        NarrativePurpose::Opening,
        NarrativePurpose::Dialogue { speaker },
    ]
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
    let world = prepared_world();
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
    let reserved = NarrativePurpose::NpcIntentBatch;
    assert!(schema::body_schema(&reserved).is_none());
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
    let world = prepared_world();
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
    let floor = schema::body_schema(&NarrativePurpose::FloorPreparation).expect("floor");
    schema::conforms(&floor, &json!({"intents": package_intents()})).expect("package");
    let opening = schema::body_schema(&NarrativePurpose::Opening).expect("opening");
    let body = json!({"presentation": "A queue of one.", "intents": clerk_intents()});
    // The fixture omits the nullable goals; the strict schema requires them.
    assert!(schema::conforms(&opening, &body).is_err());
    let mut fixed = body.clone();
    fixed["intents"][0]["short_goal"] = Value::Null;
    fixed["intents"][0]["long_goal"] = Value::Null;
    schema::conforms(&opening, &fixed).expect("opening");
    // Extra keys are refused by schema and parser alike.
    let mut extra = fixed.clone();
    extra["intents"][3]["damage"] = json!(5);
    assert!(schema::conforms(&opening, &extra).is_err());
}

#[test]
fn excess_threads_are_reported_with_numbers() {
    let world = World::new_campaign(5).expect("floor");
    let req = request(&world, "prep", NarrativePurpose::FloorPreparation);
    let mut intents = package_intents();
    for n in 0..3 {
        intents
            .as_array_mut()
            .expect("array")
            .push(json!({"type":"open_thread","ref":null,"stakes":format!("Question {n}?")}));
    }
    let issues = rejected(validate(proposal(&req, "", intents), &req, &world));
    assert!(
        issues
            .iter()
            .any(|i| i.contains("3 proposed, 0 already open, at most 2")),
        "{issues:?}"
    );
}
