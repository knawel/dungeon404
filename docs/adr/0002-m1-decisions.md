# ADR 0002 — M1 decisions

Status: accepted, 2026-12-17. Resolves the open M1 questions in docs/M0_REPORT.md.

## 1. Async runtime: Tokio worker and channel
The CLI owns one Tokio multi-thread runtime with 2 workers. Domain, narrative and application stay synchronous. A beat runs as follows:
1. `GameSession::begin_narrative` runs synchronously and records the request as pending.
2. The UI thread spawns `provider.generate(request)` on the runtime.
3. The result returns over a channel.
4. `complete_narrative` runs synchronously, with the existing stale and duplicate checks.

The UI polls input with a ~50 ms timeout and shows only a neutral "thinking" status, never draft text. A semaphore enforces `max_concurrent`. Requests are aborted on campaign switch or quit. The provider port becomes async in infrastructure only.

*Rejected:* a blocking thread per request (clumsy cancellation and concurrency caps); an async application layer (invasive, no benefit for a single player).

## 2. Failed required beats show a modal
Each beat gets one automatic retry for transient errors and one repair attempt for invalid proposals (rejection reasons are fed back), within budget. If a required beat (floor preparation before entry) still fails, a modal offers **Retry**, **Keep playing the current floor** or **Save and quit**. Optional beats (dialogue, ambience) show a UI-only "[story unavailable]" notice. Nothing fabricated is ever committed.

## 3. Floor scope: seeded map and generated cast
M1 generates the floor map from the campaign's `map_gen` RNG stream as well as the cast. The director asks for affordances from a finite list; the engine places them or rejects the package. The director also fills the five archetype slots (one major) and one retrieve quest on generated locations. The floor package is validated and committed atomically before entry. Validation covers reachability, quest solvability, exit-condition achievability, references and budgets. One repair attempt is allowed. `CONTENT_VERSION` is bumped, the replay fixture is regenerated as v2, and the authored Intake layout stays as a test map.

*Consequence:* this is the largest M1 item and is built first, as its own slice (docs/M1_PLAN.md).

## 4. Prompts in files, schemas in code
Prompts live in `prompts/v1/*.md` and are embedded at build time. `PROMPT_VERSION` follows the directory. A test compares prompt hashes against a committed manifest, so an edit without a version bump fails CI.

Strict JSON schemas are built in Rust next to the DTOs, one per purpose. Every field is required, optional fields are nullable as `["T","null"]`, and every object has `additionalProperties: false`. Intents are an `anyOf` keyed by a constant `type`. Snapshot tests pin each schema and check the strict-subset rules.

*Rejected:* `schemars`, whose output needs post-processing to fit strict mode.

## 5. Seeds are shown, with limits stated
The status panel and `replay` output show the seed. Documentation states that a seed reproduces mechanics and the map, not AI-generated story. Sharing a story means sharing the journal; an export command is planned for M5/M6.

## 6. API key from the environment only
`OPENAI_API_KEY` is read from the environment (a local, git-ignored `.env` may be sourced by the shell). It is never logged, persisted or sent anywhere except the provider. OS keychain support is deferred to M6.

## 7. Budget caps: $2 per session, $10 per campaign
A `budget_ledger` SQLite table reserves the estimated maximum cost before dispatch and reconciles actual usage afterwards. Usage from a timed-out request stays reserved. Exceeding a cap requires explicit player approval. These are local soft guards, not provider-side limits.

## 8. Snapshots unchanged
A snapshot every 20 revisions and no compaction until M5. From M5, prune to genesis plus the last three snapshots. (Done in M5 slice 1; the head is also stored with every commit, see ADR 0009.)
