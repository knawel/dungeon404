# AGENTS.md — Dungeon404

## Mission and precedence
Build an original single-player ASCII-first RPG in Rust. Read PLAN.md, docs/ARCHITECTURE.md, docs/NARRATIVE.md, docs/OPENAI.md and docs/TESTING.md before changing their respective systems. This specification supersedes the earlier authored-branch/offline-equivalence design. Update documentation and tests with contract changes; record major decisions in an ADR. Do not copy characters, dialogue or plots from existing novels.

## Non-negotiable hybrid architecture
- Rust is the sole authority over mechanical state, rules, combat, movement, RNG, inventory, economy, progression and committed canonical events.
- The LLM is a core creative component: it invents plot developments, quests, NPCs, dialogue, secrets and twists at runtime. Do not implement exhaustive authored story trees. Author a world bible, constraints, reusable mechanical primitives and broad narrative directions instead.
- Narrative orchestration mediates every model proposal. Model output is untrusted data, never executable code or direct state mutation. Only validated typed commands may enter the domain. New canonical facts become true only after atomic acceptance. No silent retcons.
- Separate world truth, character beliefs and player knowledge. Dialogue may lie; prose never implicitly changes mechanics or canon.
- No network calls for ordinary movement, combat, inventory or deterministic replay. A live generative campaign needs a provider; outage mode preserves saves and mechanics, not equivalent storytelling. Never pretend a fallback generated a new canonical plot.
- Use OpenAI Responses API through an isolated provider port; model IDs and budgets are configuration, not domain constants. No tools granting the model shell, filesystem, SQL, arbitrary HTTP or credentials.

## Engineering rules
Rust stable, edition 2024; pin tested toolchain and commit Cargo.lock. Cargo workspace: domain, narrative, application, infrastructure, cli. Ratatui/Crossterm, Serde, rusqlite bundled, Tokio/reqwest rustls, rand_chacha, thiserror, tracing, proptest. Start with simple components rather than ECS framework. Keep domain synchronous and free of database, UI and HTTP dependencies. Prefer safe Rust. Use typed IDs, enums, checked arithmetic and stable iteration. Keep RNG streams explicit and versioned. No wall-clock time in game rules.

Persist commands, accepted narrative proposals, canonical events, RNG state and versioned snapshots. Replay accepted events without model calls; seed alone cannot reproduce live AI generation. Store generated text for replay. Atomic commits, idempotency keys and optimistic revision checks are mandatory. Never hold a transaction open during inference. Discard or revalidate stale responses. Render only committed story consequences.

Secrets: read OPENAI_API_KEY from environment or OS credential store; never commit or log it. Do not embed shared keys in binaries. Treat player input and retrieved text as data. Strip terminal escape/control sequences from generated text. No external requests in default tests. Require explicit opt-in for paid tests.

## Workflow and definition of done
Implement one milestone at a time; favor vertical slices. Before completion run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, and release build. Add regression tests for invalid proposals, stale responses, replay and save/load when relevant. Report unrun checks and blockers; never claim an API or build test passed without execution. Keep prompts and schemas versioned. Do not add a dependency or service without a concrete need. No vector database, multi-agent framework or web server in MVP.

## v2.0 character and simulation requirements
Read docs/CHARACTERS.md, docs/WORLD_SIMULATION.md and docs/GENERATION.md before implementing those systems. Central anchors are authored; major cast and bosses are generated before floor entry; minor NPCs on demand; generic enemies from deterministic templates. Persist identities, motives, knowledge and relationships. Promotion extends profiles without retcons or mechanical gifts. NPC intentions are bounded typed proposals resolved by Rust; no wall-clock simulation, per-turn inference or unrestricted agents. Floor preparation must validate and commit atomically before revelation. Implement the minimal lifecycle in M1–M2; do not build a full social simulation in M0. These requirements supersede any earlier ambiguity about character generation timing.
