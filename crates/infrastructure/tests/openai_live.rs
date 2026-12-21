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
//! Since M2 play makes no model calls, and the floor adjustment (the one
//! call left) arrives in M3. Until then this test only checks that the key
//! works and the configured director and actor models exist
//! (`GET /models/{id}`, which is not billed). M3 restores a billed
//! end-to-end adjustment here.

use std::path::Path;
use std::sync::Arc;

use dungeon404_application::CampaignId;
use dungeon404_infrastructure::{
    ApiKey, BudgetLedger, Caps, Config, OpenAiProvider, OpenAiSettings,
};

#[test]
#[ignore = "needs DUNGEON404_PAID_TESTS=1 and an API key; run with --ignored"]
fn live_key_and_models_are_available() {
    if std::env::var("DUNGEON404_PAID_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set DUNGEON404_PAID_TESTS=1 to run the provider smoke test");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config.toml");
    let config = Config::load(&root, false).expect("config");
    let var = &config.openai.api_key_env;
    let key = std::env::var(var)
        .ok()
        .and_then(ApiKey::new)
        .unwrap_or_else(|| panic!("{var} is not set"));
    // Nothing billed is sent; the ledger is required by the adapter.
    let budget = Arc::new(
        BudgetLedger::in_memory(CampaignId(1), Caps::from_usd(0.01, 0.01)).expect("ledger"),
    );
    let settings = OpenAiSettings::from_config(&config);
    let provider =
        OpenAiProvider::new(key, settings.clone(), config.pricing(), Arc::clone(&budget))
            .expect("provider");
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
