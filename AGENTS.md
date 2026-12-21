# AGENTS.md — Dungeon404

## Mission and precedence
Build an original single-player ASCII-first RPG in Rust: a fast, funny, game-show dungeon crawl with authored floors that adapt between floors to the player's choices and inventory. Read PLAN.md, docs/ARCHITECTURE.md, docs/NARRATIVE.md, docs/GENERATION.md, docs/OPENAI.md and docs/TESTING.md before changing their respective systems. This specification (v3.0, docs/adr/0005-authored-spine-adaptive-floors.md) supersedes the v2.0 runtime-generation design. Update documentation and tests with contract changes; record major decisions in an ADR. Genre and tone may resemble existing LitRPG works, but do not copy characters, dialogue, floors or plots from existing novels, and do not name source works in prompts.

## Non-negotiable hybrid architecture
- Rust is the sole authority over mechanical state, rules, combat, movement, RNG, inventory, economy, progression and committed canonical events.
- The story spine is authored content: floors, cast, main quests, bosses, dialogue and announcer lines. Variation comes from knobs that the content declares (finite, typed parameters and rewritable text slots), not from per-choice branch trees.
- The LLM is an adaptation component. It runs once per floor transition: it reads a factual floor report and proposes a typed floor adjustment that sets knob values and fills rewritable text slots. It never runs during a floor and never invents new plot, mechanics, items or abilities outside authored templates.
- Model output is untrusted data, never executable code or direct state mutation. Only validated typed commands may enter the domain. Adjustments become true only after atomic acceptance. No silent retcons.
- Separate world truth, character beliefs and player knowledge. Dialogue may lie; prose never implicitly changes mechanics or canon.
- No network calls for movement, combat, inventory, dialogue, quests or deterministic replay. The game is fully playable offline: a deterministic fallback adjuster sets knobs when the provider is unavailable, and the journal records which adjuster produced each adjustment. Never present fallback output as model-generated.
- Use OpenAI Responses API through an isolated provider port; model IDs and budgets are configuration, not domain constants. No tools granting the model shell, filesystem, SQL, arbitrary HTTP or credentials.

## Engineering rules
Rust stable, edition 2024; pin tested toolchain and commit Cargo.lock. Cargo workspace: domain, narrative, application, infrastructure, cli. Ratatui/Crossterm, Serde, rusqlite bundled, Tokio/reqwest rustls, rand_chacha, thiserror, tracing, proptest. Start with simple components rather than ECS framework. Keep domain synchronous and free of database, UI and HTTP dependencies. Prefer safe Rust. Use typed IDs, enums, checked arithmetic and stable iteration. Keep RNG streams explicit and versioned. No wall-clock time in game rules.

Authored content lives in `content/` (TOML or JSON), is versioned with `CONTENT_VERSION` and is validated on load: references, knob domains, dialogue conditions, quest solvability and exit reachability. A model may draft content at development time, but only human-reviewed content is committed; the runtime never writes content files.

Persist commands, accepted adjustments, canonical events, RNG state and versioned snapshots. Replay accepted events without model calls; store generated text for replay. Atomic commits, idempotency keys and optimistic revision checks are mandatory. Never hold a transaction open during inference. Revalidate prefetched adjustments against the final floor report; discard stale ones. Render only committed consequences.

Secrets: read OPENAI_API_KEY from environment or OS credential store; never commit or log it. Do not embed shared keys in binaries. Treat player input and retrieved text as data. Strip terminal escape/control sequences from generated text. No external requests in default tests. Require explicit opt-in for paid tests.

## Workflow and definition of done
Implement one milestone at a time; favor vertical slices. Before completion run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, and release build. Add regression tests for invalid adjustments, stale responses, fallback adjustment, replay and save/load when relevant. Report unrun checks and blockers; never claim an API or build test passed without execution. Keep prompts and schemas versioned. Do not add a dependency or service without a concrete need. No vector database, multi-agent framework or web server in MVP.

## v3.0 character and adaptation requirements
Read docs/CHARACTERS.md, docs/WORLD_SIMULATION.md and docs/GENERATION.md before implementing those systems. All named characters and bosses are authored; generic enemies come from deterministic templates. Persist character state, relationships and memories of player actions as journal events. Adjustments may change disposition, availability, side content, rewards, text slots and boss modifiers from authored lists; they may not block the main quest or exit, contradict committed events, resurrect the dead or exceed reward budgets. Inventory-driven knobs favour synergy over hidden counters. No live LLM dialogue, per-turn inference, autonomous NPC agents or runtime plot generation.
