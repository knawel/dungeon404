# M0 completion report

Date: 2026-12-17. Toolchain: rustc/cargo 1.93.1 (pinned in `rust-toolchain.toml`), edition 2024.

## Acceptance gate (PLAN.md)
| Gate | Status | Evidence |
|---|---|---|
| Native build | Met | `cargo build --release`; single binary `dungeon404` |
| Replay fixture | Met | `crates/infrastructure/tests/fixtures/replay_v1.json` (44 entries, mock narrative, conversations, combat, death) replays with no provider; re-recording reproduces it exactly |
| Dependency boundaries | Met | `crates/cli/tests/boundaries.rs` checks crate manifests; domain has no DB/UI/HTTP/async dependencies |
| No credentials required | Met | No network code; mock provider only; all tests run offline |

## Checks run (all passed)
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo test --workspace --all-features`: 53 tests, 0 failures
- `cargo build --release`; `dungeon404 demo` reports the same final state hash in debug and release
- The TUI was smoke-tested in a pseudo-terminal: it rendered, accepted moves, quit cleanly, and `dungeon404 replay` verified the resulting journal

Note: rustfmt and clippy are not installed on the development machine. They were run from Ubuntu's matching `rustfmt-1.93` / `rust-1.93-clippy` 1.93.1 packages, unpacked locally without system installation. The added CI workflow (`.github/workflows/ci.yml`) runs all four gates on Linux but has **not been executed** yet.

## What was built
- **Workspace** `crates/{domain,narrative,application,infrastructure,cli}` with the dependency direction from ARCHITECTURE.md.
- **domain**: typed IDs, `WorldRevision`, `Turn`, `PlayerCommand`, `NarrativeCommand`/`NarrativeBatch` with temporary references, `DomainEvent` (versioned), the `World` aggregate with private mutation, movement/doors, bump combat on an explicit RNG stream, a deterministic hostile policy, death as canonical status, the character identity contract (tier, lifecycle, identity, psychology, engine-derived mechanics, interaction counter), facts / beliefs / player knowledge / directional relationships / threads with provenance, thread budget and text limits, and a state hash. `simulation.rs` defines the `ScheduledIntent`/`IntentAction` contracts only.
- **narrative**: `NarrativePurpose` and role, `NarrativeRequest`, a knowledge-filtered bounded `ContextView` (director sees hidden canon, actor sees only what its speaker knows), a strict proposal schema v1 (`deny_unknown_fields`, a finite set of intent variants), terminal sanitization, and a validator. The validator checks purpose permissions, references, speaker identity, knowledge-based revelation, a leak heuristic and a dry run, and produces a `ValidatedProposal`. It also defines `ProviderError`/`ProviderResponse`. `contracts.rs` holds the provisional DTOs for campaign preparation, floor packages, character proposals, promotion and NPC intent batches.
- **application**: `JournalStore` and `NarrativeProvider` ports, the `GameSession` coordinator implementing the transaction protocol, replay/restore/verify, request audit records, and presentation text derived only from committed events.
- **infrastructure**: `SqliteJournal` (bundled SQLite, migrations through `user_version`, backup before migrating an older database, refusal of newer schemas, atomic append with an optimistic head check) and `MockProvider`/`ScriptedProvider`.
- **cli**: `dungeon404 play | replay | demo`, a Ratatui map/status/log UI, autosave on every committed command.

## Prepared but intentionally not implemented
Floor preparation, campaign preparation, promotion and NPC intention batches exist as purposes and DTOs. The validator returns `UnsupportedPurpose` for them, and no domain command creates scheduled intents. There is no OpenAI adapter, configuration loading, budget guard, quests, inventory, XP, floor exit condition or narrative memory retrieval beyond the bounded context view.

## Deviations from the specification
1. Synchronous provider port; Tokio, reqwest and tracing are not yet dependencies (ADR 0001 §5). The protocol split for async is in place.
2. No `facts`/`beliefs`/`threads`/`relationships`/`quests` SQL tables; these projections live in snapshots (ADR 0001 §9).
3. M0 content is Rust constants, not files under `content/` (ADR 0001 §8).
4. `config.example.toml` is not read yet; there is nothing to configure without a live provider.
5. Leak detection is a normalized substring heuristic; paraphrased leaks need the editor review planned for later milestones.
6. `rand_core` is used through `rand_chacha`'s re-export rather than as a direct dependency.

## Unresolved decisions (need an owner)
- **Async runtime shape for M1**: a Tokio worker with channels versus a blocking thread per request. Recommendation: one Tokio runtime owned by the CLI, with requests sent over a channel and results delivered to the UI loop. This keeps `GameSession` single-threaded.
- **Prompt and schema storage**: embedded strings versus versioned files. Strict-mode JSON schema generation for the proposal DTOs: hand-maintained schema plus a test, or derived.
- **Player-visible handling of rejected or failed beats**: M0 shows a status-line notice. Gating rules (retry/save/quit) for required beats are an M1 UX decision.
- **Campaign seed source**: currently random per process when `--seed` is not given. Decide whether players can see or share seeds.
- **Snapshot interval** (20 revisions) and journal compaction policy.
- Open items carried from PLAN.md (title, death policy, licensing, model thresholds) remain open.

## Running
```
cargo run --release -- play            # TUI; continues ./dungeon404.sqlite3
cargo run --release -- play --new --seed 7
cargo run --release -- replay          # verify the latest campaign from genesis
cargo run --release -- demo            # headless scripted session
```
