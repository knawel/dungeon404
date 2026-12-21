# Testing and narrative evaluation

## Deterministic tests (no API)
Unit tests for combat, RNG, inventory, XP, pathfinding and quest transitions. Property tests for nonnegative resources, valid IDs, reward budgets and replay equivalence. Integration fixtures for save/load, migration, crash rollback, duplicate request, stale response, timeout, malformed JSON, unknown intent, dead NPC, impossible quest, secret leakage and terminal control injection. Mock provider returns scripted valid and invalid proposals. Assert no rejected proposal changes canonical state. Check same accepted journal produces same state hash and displayed story. CI runs format, clippy, tests and release builds on target platforms.

## Paid opt-in evaluation
Use fixed world snapshots and player actions, same prompt/schema version across models. Compare Sol, Terra and optionally Astra for creative roles; Luna for summaries. Collect at least 20 floor reports per candidate initially, including betrayal, unexpected kindness, ignored quests, NPC death, pacifist and looter runs, and unusual inventories. Record schema success, semantic rejection, latency, token usage and cost. Human score 1–5 for humour, originality, how strongly the adjustment reflects the player's choices, and continuity. Blind model labels when practical. No model is assumed superior for fiction solely because of general benchmarks.

## Initial gates (targets, not measured results)
100% deterministic invariant, content-validation and replay tests pass. Zero accepted adjustments that block the main path, resurrect the dead or exceed reward budgets in curated adversarial fixtures. >=95% schema-valid first responses; >=90% valid after at most one repair. Fallback adjuster always valid. Adaptation p95 latency hidden by prefetch in normal play. Human playtest: players notice and can name at least one change caused by their earlier choices on each new floor; median fun and agency >=4/5.

## v3.0 content and adaptation fixtures
Content load rejects broken references, unknown knob values, unreachable exits and unsolvable main quests. Dialogue conditions and effects; recurring character memories across floors; dead characters cannot be made present; stale prefetched adjustment is revalidated or discarded; duplicate adjustment request is idempotent; outage uses the fallback adjuster and records it; replay of accepted adjustments without API; two scripted playthroughs with different choices produce different adjustments with both the mock model and the fallback.

## Implemented in M0
Run `cargo test --workspace --all-features` (offline; no credentials). Coverage:
- Domain unit and integration tests: RNG stream stability (pinned sequence), rejected commands leave the state hash unchanged, atomic rollback of invalid narrative batches, stale and duplicate batches, unsupported archetypes and tiers, name uniqueness, control-character rejection, thread budget, directional relationships, death persistence, snapshot round trip, and a proptest that replays random command sequences.
- Narrative: strict schema (unknown fields and intents), terminal sanitization, purpose permissions, speaker impersonation, knowledge-filtered actor context, leak heuristic, unsupported purposes.
- Integration over SQLite: reload equivalence, snapshot path versus full replay, stale response, duplicate response, malformed or impossible output, refusal and authentication failures, outage with mechanics continuing, terminal injection, concurrent-writer conflict, tampered journal detection, newer-schema refusal.
- Replay fixture `crates/infrastructure/tests/fixtures/replay_v3.json` (M2: authored floor). After an intentional rules or content change (bump `RULESET_VERSION` or `CONTENT_VERSION`), regenerate it with `DUNGEON404_UPDATE_FIXTURES=1 cargo test -p dungeon404-infrastructure --test replay_fixture` and review the diff.
- Dependency boundaries: `crates/cli/tests/boundaries.rs`.
