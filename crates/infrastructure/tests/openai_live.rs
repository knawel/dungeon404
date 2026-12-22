//! Paid-key smoke test against the real OpenAI API (docs/OPENAI.md).
//!
//! Ignored by default and skipped unless `DUNGEON404_PAID_TESTS=1`. Needs
//! the API key in the configured variable (default `OPENAI_API_KEY`). Uses
//! `config.toml` at the workspace root if present, else the defaults.
//!
//! ```text
//! set -a; . ./.env; set +a
//! DUNGEON404_PAID_TESTS=1 cargo test -p dungeon404-infrastructure \
//!     --test openai_live -- --ignored --nocapture
//! ```
//!
//! Two tests:
//! - `live_key_and_models_are_available` checks the key and that the
//!   configured models exist (`GET /models/{id}`, not billed);
//! - `live_floor_adjustment_commits_and_replays` makes one real, billed
//!   floor adjustment (a few cents at most; the session cap is $0.25),
//!   requires the model's answer to be accepted, and replays the journal
//!   without any provider.

use std::path::Path;
use std::sync::Arc;

use dungeon404_application::autopilot::Persona;
use dungeon404_application::presentation::floor_setup;
use dungeon404_application::{Adjuster, CampaignId, NarrativeProvider};
use dungeon404_domain::{AdjustmentSource, DomainEvent};
use dungeon404_infrastructure::{
    ApiKey, AsyncNarrativeProvider, BudgetLedger, Caps, Config, OpenAiProvider, OpenAiSettings,
};
use dungeon404_narrative::{NarrativeRequest, ProviderError, ProviderResponse};

mod common;

fn paid_tests_enabled() -> bool {
    if std::env::var("DUNGEON404_PAID_TESTS").as_deref() == Ok("1") {
        return true;
    }
    eprintln!("skipped: set DUNGEON404_PAID_TESTS=1 to run the provider smoke test");
    false
}

fn live_provider(caps: Caps) -> (OpenAiProvider, OpenAiSettings, Arc<BudgetLedger>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config.toml");
    let config = Config::load(&root, false).expect("config");
    let var = &config.openai.api_key_env;
    let key = std::env::var(var)
        .ok()
        .and_then(ApiKey::new)
        .unwrap_or_else(|| panic!("{var} is not set"));
    let budget = Arc::new(BudgetLedger::in_memory(CampaignId(1), caps).expect("ledger"));
    let settings = OpenAiSettings::from_config(&config);
    let provider =
        OpenAiProvider::new(key, settings.clone(), config.pricing(), Arc::clone(&budget))
            .expect("provider");
    (provider, settings, budget)
}

/// The async adapter driven synchronously, as the session's port expects.
struct Blocking {
    rt: tokio::runtime::Runtime,
    inner: OpenAiProvider,
}

impl NarrativeProvider for Blocking {
    fn name(&self) -> &str {
        AsyncNarrativeProvider::name(&self.inner)
    }

    fn generate(&self, request: NarrativeRequest) -> Result<ProviderResponse, ProviderError> {
        self.rt.block_on(self.inner.generate(request))
    }
}

#[test]
#[ignore = "needs DUNGEON404_PAID_TESTS=1 and an API key; run with --ignored"]
fn live_key_and_models_are_available() {
    if !paid_tests_enabled() {
        return;
    }
    // Nothing billed is sent; the ledger is required by the adapter.
    let (provider, settings, budget) = live_provider(Caps::from_usd(0.01, 0.01));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    for model in [&settings.director.model, &settings.actor.model] {
        rt.block_on(provider.check_model(model))
            .unwrap_or_else(|e| panic!("model {model}: {e}"));
        eprintln!("model {model}: available");
    }
    assert_eq!(budget.spend().expect("spend").session, 0, "nothing billed");
}

#[test]
#[ignore = "billed: needs DUNGEON404_PAID_TESTS=1 and an API key; run with --ignored"]
fn live_floor_adjustment_commits_and_replays() {
    if !paid_tests_enabled() {
        return;
    }
    let (provider, _, budget) = live_provider(Caps::from_usd(0.25, 0.25));
    let live = Blocking {
        rt: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime"),
        inner: provider,
    };
    let mut session = common::between_floors(Persona::Whistleblower);
    let t = session.adjust_next_floor(&live).expect("transition");
    let request = match &t.adjuster {
        Adjuster::Model { request } => request.clone(),
        Adjuster::Fallback { reason, .. } => {
            panic!("the model's adjustment was not accepted: {reason:?}")
        }
    };
    let recap = t.committed.events.iter().find_map(|e| match e {
        DomainEvent::FloorEntered {
            source: AdjustmentSource::Model { request: r },
            recap,
            ..
        } if *r == request => Some(recap.clone()),
        _ => None,
    });
    let recap = recap.expect("floor entered by the model");
    eprintln!("accepted {request}");
    eprintln!("recap: {recap:?}");
    for line in floor_setup(session.world()) {
        eprintln!("changed: {line}");
    }
    // No escape or control characters survived into the committed text.
    if let Some(r) = &recap {
        assert!(!r.chars().any(char::is_control), "{r:?}");
    }
    let spend = budget.spend().expect("spend");
    eprintln!("spent ${:.4}", spend.session as f64 / 1_000_000.0);
    assert!(spend.session > 0, "the adjustment was billed");

    // Replay rebuilds the same world from the journal, with no provider.
    let report = session.verify_journal().expect("replay");
    eprintln!(
        "replayed {} entries to {}",
        report.entries, report.final_revision
    );
}
