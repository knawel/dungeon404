//! The asynchronous provider worker (M1 slice 4). Local providers only.

mod common;
use dungeon404_application::autopilot::Persona;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use dungeon404_application::{BeatPolicy, GameSession, NarrativeOutcome, NarrativeProvider};
use dungeon404_infrastructure::{
    BlockingProvider, MockProvider, NarrativeWorker, SqliteJournal, WorkerConfig,
};
use dungeon404_narrative::{
    NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse, Usage,
};

const WAIT: Duration = Duration::from_secs(5);

/// Sleeps, counts concurrency and fails the first `fail_first` calls.
#[derive(Default)]
struct Probe {
    delay_ms: u64,
    fail_first: usize,
    calls: AtomicUsize,
    running: AtomicUsize,
    max_running: AtomicUsize,
}

impl NarrativeProvider for Probe {
    fn name(&self) -> &str {
        "probe"
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_running.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(self.delay_ms));
        self.running.fetch_sub(1, Ordering::SeqCst);
        if call < self.fail_first {
            return Err(ProviderError::Unavailable("flaky".into()));
        }
        Ok(ProviderResponse {
            output: request.request_id.to_string(),
            model: "probe".into(),
            usage: Usage::default(),
        })
    }
}

fn worker(probe: Arc<Probe>, config: WorkerConfig) -> NarrativeWorker {
    struct Shared(Arc<Probe>);
    impl NarrativeProvider for Shared {
        fn name(&self) -> &str {
            "probe"
        }
        fn generate(&self, r: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
            self.0.generate(r)
        }
    }
    NarrativeWorker::new(Arc::new(BlockingProvider::new(Shared(probe))), config).expect("runtime")
}

fn session(seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign")
}

/// The floor adjustment; the worker does not care what it carries.
fn talk(s: &GameSession<SqliteJournal>) -> NarrativePurpose {
    s.floor_adjustment_purpose().expect("a next floor")
}

#[test]
fn beats_round_trip_through_the_worker() {
    let mut s = common::between_floors(Persona::Loyal);
    let mut w = NarrativeWorker::new(
        Arc::new(BlockingProvider::new(MockProvider)),
        WorkerConfig::default(),
    )
    .expect("runtime");
    let before = s.world().state_hash().expect("hash");
    let mut beat = s
        .start_beat(talk(&s), BeatPolicy::default())
        .expect("start");
    let outcome = loop {
        w.submit(beat.request().clone());
        let d = w.recv_timeout(WAIT).expect("delivered");
        assert_eq!(&d.request_id, &beat.request().request_id);
        if let Some(o) = s.advance_beat(&mut beat, d.response).expect("advance") {
            break o;
        }
    };
    // The mock's adjustment is validated and committed on this thread.
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );
    assert_ne!(s.world().state_hash().expect("hash"), before);
    assert_eq!(s.world().floor_index(), 1);
    assert_eq!(w.in_flight(), 0);
    s.verify_journal().expect("replays without a provider");
}

#[test]
fn slow_requests_time_out() {
    let probe = Arc::new(Probe {
        delay_ms: 400,
        ..Probe::default()
    });
    let mut w = worker(
        Arc::clone(&probe),
        WorkerConfig {
            timeout: Duration::from_millis(50),
            transient_retries: 0,
            ..WorkerConfig::default()
        },
    );
    let s = session(22);
    let mut s = s;
    let req = s.begin_narrative(talk(&s)).expect("req");
    w.submit(req);
    let d = w.recv_timeout(WAIT).expect("delivered");
    assert_eq!(d.response, Err(ProviderError::Timeout));
}

#[test]
fn transient_failures_are_retried_within_bounds() {
    let probe = Arc::new(Probe {
        fail_first: 1,
        ..Probe::default()
    });
    let mut w = worker(Arc::clone(&probe), WorkerConfig::default());
    let mut s = session(23);
    w.submit(s.begin_narrative(talk(&s)).expect("req"));
    assert!(w.recv_timeout(WAIT).expect("delivered").response.is_ok());
    assert_eq!(probe.calls.load(Ordering::SeqCst), 2);

    // Two failures with one retry: the failure is delivered.
    let probe = Arc::new(Probe {
        fail_first: 2,
        ..Probe::default()
    });
    let mut w = worker(Arc::clone(&probe), WorkerConfig::default());
    w.submit(s.begin_narrative(talk(&s)).expect("req"));
    assert!(matches!(
        w.recv_timeout(WAIT).expect("delivered").response,
        Err(ProviderError::Unavailable(_))
    ));
    assert_eq!(probe.calls.load(Ordering::SeqCst), 2);
}

#[test]
fn concurrency_is_capped() {
    let probe = Arc::new(Probe {
        delay_ms: 80,
        ..Probe::default()
    });
    let mut w = worker(
        Arc::clone(&probe),
        WorkerConfig {
            max_concurrent: 2,
            ..WorkerConfig::default()
        },
    );
    let mut s = session(24);
    for _ in 0..5 {
        w.submit(s.begin_narrative(talk(&s)).expect("req"));
    }
    for _ in 0..5 {
        assert!(w.recv_timeout(WAIT).is_some());
    }
    assert_eq!(probe.calls.load(Ordering::SeqCst), 5);
    assert!(probe.max_running.load(Ordering::SeqCst) <= 2);
}

#[test]
fn aborted_requests_are_never_delivered() {
    let probe = Arc::new(Probe {
        delay_ms: 150,
        ..Probe::default()
    });
    let mut w = worker(Arc::clone(&probe), WorkerConfig::default());
    let mut s = session(25);
    let req = s.begin_narrative(talk(&s)).expect("req");
    let id = req.request_id.clone();
    w.submit(req);
    w.abort(&id);
    assert_eq!(w.in_flight(), 0);
    assert!(w.recv_timeout(Duration::from_millis(400)).is_none());
    // Dropping the worker with work in flight returns promptly.
    w.submit(s.begin_narrative(talk(&s)).expect("req"));
    drop(w);
}
