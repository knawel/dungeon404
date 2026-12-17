# M1 work breakdown

Gate (PLAN.md): move, fight, talk, save; generated floor cast and quest accepted via typed validation; stable NPC identity; outage does not corrupt the save. Decisions: docs/adr/0002-m1-decisions.md.

Each slice ends with all four checks green (fmt, clippy, tests, release build). No paid API calls happen before slice 5.

## Progress
- Slice 1: done (all four checks green). Notes: hazards are kept off doorways and corridor mouths, and every room must be reachable without crossing a hazard; enemies now use deterministic BFS (no doors, no hazards); `World::step_toward_adjacent` gives player pathfinding; replay fixture regenerated as `replay_v2.json`; `CONTENT_VERSION = intake-m1.0`.
- Slice 2: done (all four checks green, 66 tests). Ten-item catalogue; inventory (capacity 8) with pick up / drop / use / give; XP for kills and quests; retrieve quest primitive (`offer_quest` intent, engine places the item, checks solvability, one active quest per giver, at most 3 active, 100 XP floor reward budget); `Descend` requires the checkpoint pass, which the engine places at genesis so that the exit never depends on a narrative beat. The mock opening offers a quest. `application::autopilot` plays a floor deterministically and drives the demo and the replay fixture (now a full floor, 145 entries). Pathfinding fix: other characters block only the next step, which stops two walkers mirroring each other.
- Slice 3: done (all four checks green, 75 tests). Floor package = ordinary narrative batch led by `prepare_floor` (ADR 0003); domain-enforced slot/major/quest/clue rules; `request_affordance` and `place_clue` (readable memo reveals its secret); `LocationRef` keys resolved at execution; placement keeps the floor solvable; play and other beats refused until the package commits. Mock provider produces packages; tests cover idempotent preparation, duplicate delivery, stale package, invalid-package rollback, outage at the gate and provider-free replay. TUI prepares on start (`r` retries on failure).
- Slice 4: done (all four checks green, 85 tests). `infrastructure::worker`: Tokio runtime (2 workers) owned by the worker, `AsyncNarrativeProvider` port (`BlockingProvider` wraps synchronous providers), std channel delivery, semaphore (`max_concurrent`), per-attempt timeout (longer for floor preparation), bounded transient retry, abort and abort-on-drop. Application `Beat` driver: one repair request carrying sanitized rejection reasons (`NarrativeRequest::repair`), one regeneration after a stale response; `run_beat` uses the same driver. TUI: input polled every 50 ms, commits only on the UI thread, a neutral progress line while a beat is pending (Esc skips; abandoned requests are recorded as failed), the floor-gate dialog (retry / save and quit; "keep playing the current floor" is shown disabled because M1 has no earlier floor), and "[story unavailable]" for failed optional beats. `config.toml` loading (strict, defaults equal `config.example.toml`, range checks; `provider = "openai"` is refused until slice 5). `tracing` to `<journal>.log`, ids and statuses only, with key redaction. The seed is shown in the status panel and `replay` output.
- Slice 5: done (all four checks green, 106 tests plus 1 ignored paid test; paid smoke test passed against the live API on 2026-12-17). `infrastructure::openai`: reqwest + rustls, `POST /v1/responses` with `store: false`, strict `text.format` schema, per-role model and reasoning effort, no tools; refusal, incomplete/failed status, unexpected output items, auth, quota, schema and rate-limit errors classified before parsing; `Retry-After` honoured by the worker (jittered backoff, give up beyond 20 s). Prompts in `prompts/v1/` embedded with a hash manifest test; strict schemas built in `narrative::schema` with snapshot and strict-subset tests; the model writes only the proposal body and the adapter adds the request's envelope (ADR 0004). `budget_ledger` (journal schema v2, older journals backed up as `*.v1.bak`): reserve before dispatch, settle on reported usage, release on error statuses, keep unknown outcomes reserved; caps from `[budget]`, prices from `[pricing]`; the TUI asks before exceeding a cap and shows the spend. Loopback HTTP tests cover the whole path without external requests.
- Slice 6: scripted part done (`crates/infrastructure/tests/playthrough_live.rs`, paid opt-in; passed against the live API on 2026-12-17, about $0.04 settled). Results in docs/M1_REPORT.md. The manual TUI run with a real network cut is still open.
- Not covered by tests yet: `InventoryFull` (the floor has too few items to fill eight slots). Quest failure (giver dies) is not implemented because nothing can harm passive NPCs yet; revisit in M3.

## Slice 1 — Seeded map generator (engine only)
- Domain `mapgen`: rooms, corridors, doors, simple hazards and an exit, generated from the `map_gen` stream within size bounds.
- A finite `Affordance` enum (archive, checkpoint, office, storage, vault, service_corridor). The engine assigns affordances to rooms and returns typed `LocationId`s.
- Validation: BFS reachability of every room and the exit; no overlapping rooms; stable iteration.
- Tests: proptest over seeds (connectivity, bounds, determinism), with a pinned map for one seed.
- Keep the Intake layout as a test map; bump `CONTENT_VERSION`; regenerate the replay fixture as v2.

## Slice 2 — Mechanics needed by the gate
- Items (a small authored catalogue), inventory, pickup/drop commands, an XP award on defeat.
- Exit condition primitive (e.g. holding a pass item or quest complete); stepping on the exit triggers floor completion.
- Retrieve quest primitive: giver, target item template, location, reward tier (engine-chosen), with state transitions.
- Tests: quest solvability, reward budget, inventory conservation.

## Slice 3 — Floor preparation contract (mock first)
- Support the floor preparation purpose (shipped as ordinary intents; see ADR 0003). The validator checks archetype slots (5, with exactly 1 major), unique names, affordance requests, secrets before clues, quest feasibility on the generated map, and the thread budget.
- Commit the map, cast, secrets, clues and quest as one atomic batch before entry. A failed package leaves the previous state intact.
- `MockProvider` gains floor packages; scripted invalid packages cover rollback.
- Tests: idempotent preparation, duplicate request, stale package, invalid package rollback, replay without a provider.

## Slice 4 — Async provider plumbing and UX
- Tokio runtime in the CLI, channel delivery, a semaphore, abort on quit; the async provider port in infrastructure.
- UI "thinking" status, the required-beat modal (retry / keep playing / save and quit), and the optional-beat notice.
- Automatic transient retry and one repair attempt with rejection reasons.
- Config: `toml` loading of `config.toml` with typed validation; `tracing` with redaction.
- Seed shown in the status panel and `replay` output.

## Slice 5 — OpenAI Responses adapter
- reqwest with rustls, `POST /v1/responses`, `store: false`, strict `text.format` schema, per-role model and reasoning from config.
- Handle refusal, incomplete status, truncation and unexpected output items before parsing; Retry-After; no retry on authentication or schema errors.
- Prompts in `prompts/v1/` with a hash manifest test; schemas built in code with snapshot tests.
- Budget ledger: reserve, reconcile, caps of $2 per session and $10 per campaign, explicit approval to raise.
- Paid smoke test (`#[ignore]`, `DUNGEON404_PAID_TESTS=1`): model availability, reasoning settings, schema acceptance, one floor package, one dialogue.

## Slice 6 — Gate playthrough
- Manual run: new campaign, generated floor, talk to the same NPC across a save/load (stable identity), fight, complete or abandon the quest, kill the network mid-beat (save intact).
- Record results, cost and latency in docs/M1_REPORT.md; report anything left unrun.

## Out of scope for M1
Promotion, NPC intention batches and narrative memory retrieval (M2); classes, skills and status effects (M3); multi-floor play (M5); keychain and distribution (M6).
