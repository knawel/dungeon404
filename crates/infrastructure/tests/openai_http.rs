//! The OpenAI adapter end to end against a local loopback HTTP server: no
//! external requests. Covers request shape and auth header, envelope
//! wrapping into a committed floor package, error classes, Retry-After,
//! repair requests and the budget ledger.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dungeon404_application::{BeatPolicy, GameSession, NarrativeOutcome, NarrativeProvider};
use dungeon404_infrastructure::{
    ApiKey, BudgetLedger, Caps, Config, MockProvider, NarrativeWorker, OpenAiProvider,
    OpenAiSettings, SqliteJournal, WorkerConfig,
};
use dungeon404_narrative::{NarrativePurpose, NarrativeRequest, ProviderError};
use serde_json::{Value, json};

const KEY: &str = "sk-test-loopback-key-0123456789";

/// One captured HTTP request.
#[derive(Debug, Clone)]
struct Captured {
    head: String,
    body: Value,
}

/// Serves `replies` (status, extra headers, body) to successive connections.
fn serve(replies: Vec<(u16, &'static str, String)>) -> (String, Arc<Mutex<Vec<Captured>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}/v1", listener.local_addr().expect("addr"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for (status, headers, body) in replies {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut raw = vec![0; length];
            reader.read_exact(&mut raw).expect("body");
            log.lock().expect("log").push(Captured {
                head,
                body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
            });
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nx-request-id: req_test\r\nConnection: close\r\n{headers}\r\n{body}",
                body.len()
            );
            let mut stream = reader.into_inner();
            stream.write_all(reply.as_bytes()).expect("reply");
        }
    });
    (base, seen)
}

fn completed(text: &str) -> String {
    json!({
        "id": "resp_1", "status": "completed", "model": "gpt-6.2-sol",
        "output": [
            {"type": "reasoning", "summary": []},
            {"type": "message", "content": [{"type": "output_text", "text": text}]}
        ],
        "usage": {"input_tokens": 1200, "output_tokens": 340}
    })
    .to_string()
}

fn error(code: &str) -> String {
    json!({"error": {"message": "nope", "type": "x", "param": null, "code": code}}).to_string()
}

/// What the model would write: the mock's proposal minus the envelope.
fn body_for(request: &NarrativeRequest) -> String {
    let out = MockProvider.generate(request.clone()).expect("mock").output;
    let mut v: Value = serde_json::from_str(&out).expect("json");
    let obj = v.as_object_mut().expect("object");
    for k in ["schema_version", "request_id", "base_revision"] {
        obj.remove(k);
    }
    v.to_string()
}

struct Rig {
    session: GameSession<SqliteJournal>,
    worker: NarrativeWorker,
    budget: Arc<BudgetLedger>,
    seen: Arc<Mutex<Vec<Captured>>>,
}

fn rig(
    seed: u64,
    caps: Caps,
    replies: impl FnOnce(&NarrativeRequest) -> Vec<(u16, &'static str, String)>,
) -> (Rig, dungeon404_application::Beat) {
    let mut session =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign");
    let beat = session
        .start_beat(talk(&session), BeatPolicy::default())
        .expect("beat");
    let (base, seen) = serve(replies(beat.request()));
    let config = Config::default();
    let mut settings = OpenAiSettings::from_config(&config);
    settings.base_url = base;
    let budget = Arc::new(BudgetLedger::in_memory(session.campaign().id, caps).expect("ledger"));
    let provider = OpenAiProvider::new(
        ApiKey::new(KEY.into()).expect("key"),
        settings,
        config.pricing(),
        Arc::clone(&budget),
    )
    .expect("provider");
    let worker = NarrativeWorker::new(
        Arc::new(provider),
        WorkerConfig {
            retry_backoff: Duration::from_millis(10),
            ..WorkerConfig::default()
        },
    )
    .expect("runtime");
    (
        Rig {
            session,
            worker,
            budget,
            seen,
        },
        beat,
    )
}

/// A dialogue with the authored clerk.
fn talk(s: &GameSession<SqliteJournal>) -> NarrativePurpose {
    let speaker = s.world().character_by_key("clerk").expect("clerk").id;
    NarrativePurpose::Dialogue { speaker }
}

fn drive(rig: &mut Rig, mut beat: dungeon404_application::Beat) -> NarrativeOutcome {
    loop {
        rig.worker.submit(beat.request().clone());
        let d = rig
            .worker
            .recv_timeout(Duration::from_secs(10))
            .expect("delivery");
        if let Some(outcome) = rig
            .session
            .advance_beat(&mut beat, d.response)
            .expect("advance")
        {
            return outcome;
        }
    }
}

fn generous() -> Caps {
    Caps::from_usd(2.0, 10.0)
}

#[test]
fn dialogue_commits_through_http_and_is_billed() {
    let (mut r, beat) = rig(31, generous(), |req| {
        vec![(200, "", completed(&body_for(req)))]
    });
    let outcome = drive(&mut r, beat);
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );
    assert_eq!(r.session.world().committed_request_count(), 1);

    let seen = r.seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 1);
    let head = seen[0].head.to_ascii_lowercase();
    assert!(head.starts_with("post /v1/responses "), "{head}");
    assert!(head.contains(&format!(
        "authorization: bearer {}",
        KEY.to_ascii_lowercase()
    )));
    let body = &seen[0].body;
    assert_eq!(body["store"], false);
    assert_eq!(body["text"]["format"]["strict"], true);
    assert!(!body.to_string().contains(KEY));

    // 1200 input and 340 output tokens at $2 / $10 per million.
    let spend = r.budget.spend().expect("spend");
    assert_eq!(
        (spend.session, spend.campaign, spend.reserved),
        (5800, 5800, 0)
    );
    r.session
        .verify_journal()
        .expect("replays without provider");
}

#[test]
fn authentication_failure_is_final_and_not_billed() {
    let (mut r, beat) = rig(32, generous(), |_| {
        vec![
            (401, "", error("invalid_api_key")),
            (200, "", completed("{}")),
        ]
    });
    let outcome = drive(&mut r, beat);
    assert_eq!(
        outcome,
        NarrativeOutcome::Failed(ProviderError::Authentication)
    );
    assert_eq!(
        r.seen.lock().expect("seen").len(),
        1,
        "no retry on auth errors"
    );
    assert_eq!(r.budget.spend().expect("spend").session, 0);
    assert_eq!(r.session.world().committed_request_count(), 0);
}

#[test]
fn rate_limit_waits_for_retry_after_then_succeeds() {
    let (mut r, beat) = rig(33, generous(), |req| {
        vec![
            (429, "Retry-After: 1\r\n", error("rate_limit_exceeded")),
            (200, "", completed(&body_for(req))),
        ]
    });
    let started = std::time::Instant::now();
    let outcome = drive(&mut r, beat);
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );
    assert!(started.elapsed() >= Duration::from_secs(1));
    assert_eq!(r.seen.lock().expect("seen").len(), 2);
    assert_eq!(r.budget.spend().expect("spend").session, 5800);
}

#[test]
fn invalid_dialogue_gets_one_repair_with_reasons() {
    // The world does not change between attempts, so the valid body built
    // for the first request also answers the repair.
    let (mut r, beat) = rig(34, generous(), |req| {
        vec![
            (200, "", completed(r#"{"presentation":"x","intents":[]}"#)),
            (200, "", completed(&body_for(req))),
        ]
    });
    let outcome = drive(&mut r, beat);
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );
    let seen = r.seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 2);
    let input = |i: usize| {
        seen[i].body["input"][0]["content"][0]["text"]
            .as_str()
            .expect("text")
            .to_owned()
    };
    assert!(!input(0).contains("Repair notes"));
    assert!(input(1).contains("Repair notes"), "{}", input(1));
    // Both calls were billed.
    assert_eq!(r.budget.spend().expect("spend").session, 11_600);
}

#[test]
fn budget_cap_refuses_before_sending() {
    let (mut r, beat) = rig(35, Caps::from_usd(0.001, 0.001), |req| {
        vec![(200, "", completed(&body_for(req)))]
    });
    let outcome = drive(&mut r, beat);
    assert_eq!(
        outcome,
        NarrativeOutcome::Failed(ProviderError::BudgetExceeded)
    );
    assert!(r.seen.lock().expect("seen").is_empty(), "nothing was sent");
    r.budget.approve_raise();
    // 0.002 is still below the dialogue estimate (1500 output tokens).
    let purpose = talk(&r.session);
    let beat = r
        .session
        .start_beat(purpose, BeatPolicy::SINGLE)
        .expect("beat");
    assert_eq!(
        drive(&mut r, beat),
        NarrativeOutcome::Failed(ProviderError::BudgetExceeded)
    );
}
