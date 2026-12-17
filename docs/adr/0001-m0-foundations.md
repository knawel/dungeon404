# ADR 0001 — M0 foundations

Status: accepted (M0), 2026-12-17.

## Context
M0 must establish workspace boundaries, typed commands and events, a persistent journal, deterministic replay, character identity contracts and a mock narrative provider, without credentials or network access, and without pre-building M1/M2 functionality.

## Decisions

1. **Commands are journaled; replay re-executes them.** `World::execute(&Command)` is the only mutation entry point. It validates the command on a scratch copy and swaps it in only on success, which makes every command (and every narrative batch) atomic. The journal stores the command, the resulting events and the state hash. Replay re-executes recorded commands and requires identical events and hashes. Event application stays private to the domain, so neither infrastructure nor replay can inject arbitrary events. Narrative batches carry their accepted text, so replay never calls a provider.
2. **One revision per accepted command.** A player command or a whole narrative batch advances `WorldRevision` by exactly one. Narrative batches carry `base_revision`; the domain rejects stale batches. The store also enforces `revision == head + 1` (optimistic concurrency).
3. **Idempotency is enforced at three layers.** The domain records committed request IDs (`NarrativePresented`) and rejects duplicates. The validator checks for a duplicate *before* staleness, so a redelivered response is not downgraded to stale. SQLite has a primary key on `accepted_proposals(campaign_id, request_id)`.
4. **The validator dry-runs on a copy of the world.** After schema, permission, reference, knowledge and leak checks, the narrative crate runs the translated batch on a clone of the world. Engine invariants therefore produce rejections rather than surprises at commit time. The application re-executes the batch for real after rechecking the revision.
5. **The provider port is synchronous in M0.** The only provider is an in-process mock, and Tokio/reqwest have no concrete use until the OpenAI adapter exists. The coordinator already separates `begin_narrative` (build an immutable request at revision R and record it as pending) from `complete_narrative` (parse, validate, recheck, commit). M1 can run inference on a worker without holding a transaction or a borrow of the session.
6. **State hash: FNV-1a 64 over canonical JSON.** All state collections are `BTreeMap`/sorted `Vec`, so serialization is canonical. The hash detects divergence; it is not a security mechanism.
7. **RNG: ChaCha8 with explicit named streams** (`map_gen`, `combat`), persisted as `(algorithm, version, seed, stream, word_pos)`. Range sampling is implemented in the domain (rejection sampling) so that a `rand` upgrade cannot silently change outcomes. A unit test pins a reference sequence.
8. **M0 authored content lives in Rust** (`domain::content`). This covers the Department of Intake test map, the two factions and the archetype slots. It carries `CONTENT_VERSION`. Moving to versioned TOML/JSON under `content/` is deferred to M1, when there is more than one floor's worth of data (GENERATION.md says not to build large content libraries before M1).
9. **Fact/belief/thread/relationship projections live in snapshots, not separate SQL tables.** ARCHITECTURE.md lists `facts`, `beliefs`, `threads`, `relationships` and `quests` tables. In M0 these are part of the snapshotted `World` and are rebuilt from the journal. SQL projections will be added when context retrieval needs indexed queries (M2 narrative memory).
10. **On-demand introductions are minor-tier only.** Major characters and bosses require floor preparation (M1). The validator rejects `tier: major` outside that purpose.
11. **Mock output is labelled.** Mock presentation text begins with `[mock]`, the UI shows the provider name, and the request audit records `model = mock-v1`. Provider failures never produce substitute story.

## Consequences
- Determinism is guarded by a property test (random command sequences replay identically), a committed replay fixture, tamper detection on load, and identical hashes in debug and release builds.
- Cloning the world per command is O(state). That is fine for one floor; revisit if profiles show cost (e.g. apply-with-undo).
- Changing rules, content or RNG usage changes the replay fixture. Such changes must bump `RULESET_VERSION` or `CONTENT_VERSION` and regenerate the fixture deliberately.
