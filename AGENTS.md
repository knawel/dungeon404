# AGENTS.md — Terms and Conditions

## 1. Mission
Build an original, single-player, ASCII-first narrative RPG combining tactical turn-based combat, persistent consequences, absurd humour and branching stories. Use an original setting and characters; do not reproduce Dungeon Crawler Carl characters, dialogue or plots.

## 2. Non-negotiable: hybrid architecture
The game is a deterministic RPG with an optional LLM narrative director, not an LLM simulation of an RPG.

- **Engine:** sole authority over world state, time, RNG, combat, movement, inventory, progression, NPC status, faction reputation, quests and rewards.
- **Narrative engine:** authored conditions, dialogue trees, quest graphs, story flags and consequences. It operates through validated engine commands.
- **LLM director:** generates contextual dialogue, descriptions, commentary and cosmetic achievement text; may propose bounded narrative intents from an explicit allowlist. It never directly changes state, executes code, grants items, determines combat outcomes or invents canonical facts.
- **Offline provider:** authored templates and seeded selection provide complete gameplay without network access, credentials or model availability.
- **Presentation:** renders authoritative state and submits commands; never owns game rules.

Dependency direction: UI → application services → domain. Infrastructure implements domain/application ports. The domain must not import UI, database, network or model SDKs.

### 2.1 Narrative request contract
Supply only relevant canonical facts, recent events, permitted intent IDs, tone and output limits. Treat player text, retrieved lore and model output as untrusted data. Do not send secrets, full saves or unrelated personal data. Use typed structured responses, for example:

```json
{"schema_version":1,"text":"Your complaint has been filed under recreational screaming.","intent_id":null}
```

Validate schema, length, intent allowlist and current preconditions. Unknown fields, malformed responses, stale intents or contradictions detected by validation trigger fallback. Semantic consistency cannot be guaranteed by schema validation alone; generated prose is noncanonical. Critical facts must be rendered from authored templates or engine data. An accepted intent is translated into a normal command and revalidated by the engine; never execute arbitrary model-provided commands. Require player confirmation for consequential choices. Never infer a state mutation from free text.

### 2.2 Reliability and reproducibility
- All mechanics use explicit seeded RNG streams and stable ordering. Never use wall-clock time or LLM output as mechanical randomness.
- Persist accepted commands, canonical events, RNG state and content version. Replay must reproduce canonical state without calling a model.
- Cache accepted narrative text by request/event ID and context version for consistent presentation; keep it separate from canonical state.
- Model requests run outside the turn-resolution transaction, with bounded timeouts, output limits, retry policy and circuit breaker. Late results must not overwrite newer context. Failure falls back to authored text without blocking gameplay.
- Default to offline mode; external providers require explicit configuration and consent. Never log credentials or raw sensitive prompts by default.

## 3. Proposed stack and layout
Rust stable, edition 2024, Cargo workspace, Ratatui + Crossterm, Serde, SQLite via rusqlite (bundled), optional Tokio + reqwest (rustls), rand_chacha, thiserror, tracing and proptest. Start with a simple component-based model; adopt hecs only if justified. Commit Cargo.lock and pin the tested toolchain. Produce native release executables; embed default content or distribute a versioned content bundle.

```text
Cargo.toml
Cargo.lock
crates/
  domain/          # pure rules, commands, events, RNG
  application/     # orchestration and ports
  narrative/       # authored graphs and response validation
  infrastructure/  # SQLite, content loader, optional LLM adapters
  cli/             # Ratatui rendering and executable
content/           # versioned authored data
tests/             # workspace integration scenarios
```

Enforce dependency boundaries through Cargo crate dependencies. Use enums and newtypes for commands, events and IDs; keep GameState mutation private to the domain. Providers receive immutable owned context DTOs, never mutable game state. Keep async/network dependencies out of the domain. Provide an offline-only build with default features and an opt-in `llm` feature. Prefer safe Rust; avoid unsafe code unless explicitly approved. Use stable ordering and versioned RNG algorithms and canonical serialization for replay hashes.

## 4. Engineering rules
- Prefer small typed functions, explicit invariants, composition and stable entity IDs. Avoid premature abstraction, global mutable state and hidden side effects.
- Commands express intent; events record accepted outcomes. Reject invalid commands without partial mutation. Resolve turns atomically.
- Use versioned content schemas, stable IDs and reference validation. Use declarative JSON/TOML; never evaluate content as code. Keep authored prose separate from rules.
- Use parameterized SQL, explicit transactions, schema migrations and save backups before migration. Never silently discard incompatible saves.
- Keep provider-specific code behind a NarrativeProvider interface. Test with fake providers, not paid APIs.
- Avoid unrelated refactors and new dependencies without justification. Document architectural changes and update PLAN.md when milestones change.

## 5. Narrative design
Use branching-and-converging story graphs with persistent flags, faction relationships and delayed consequences. Ensure every critical quest has an authored completion path. Humour should be contextual, varied and occasionally serious; do not turn every line into a joke. Achievements have deterministic triggers and rewards; generated titles or commentary are cosmetic. NPCs have canonical goals, knowledge and secrets; context construction must not reveal secrets the player has not discovered.

## 6. Required tests
- Unit tests for combat, inventory, progression, RNG and quest conditions.
- Invariants: no duplicate item ownership, negative currency or impossible entity references; HP bounded by rules; dead actors cannot act unless explicitly permitted.
- Same seed + same accepted commands + same content version → identical canonical state, regardless of provider.
- Save/load and replay round trips; migration and rollback tests.
- Content validation: missing references, unreachable required nodes, invalid conditions and missing offline dialogue.
- Provider tests: timeout, malformed JSON, unauthorized intent, prompt injection, stale response, offline mode and contradictory text fallback where detectable.
- End-to-end headless scenario from new game to first-floor ending with network disabled.

## 7. Agent workflow and definition of done
Read this file and PLAN.md before implementation. Inspect existing code and tests. Select one bounded milestone task, implement the smallest coherent change, add tests, run relevant checks and update documentation. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace`, `cargo test --workspace --all-features`, and `cargo build --release` for release gates. Test the offline executable with network disabled. Report actual test results, assumptions and unresolved issues; never claim checks passed if not run. Do not commit credentials, generated saves or local caches.

A feature is done when rules are enforced by the engine, offline behavior works, tests pass, content validates, failure paths are handled and relevant documentation is updated. Any exception to the hybrid boundary requires explicit maintainer approval.
