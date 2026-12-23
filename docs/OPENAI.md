# OpenAI integration

Decision: use OpenAI Responses API (`POST https://api.openai.com/v1/responses`) through reqwest with rustls. Provider trait accepts owned request DTO and returns typed result plus usage. Keep API-specific types in infrastructure. Model selection is configurable per role. No agent framework or model-side tools needed for MVP.

## Recommended initial routing (2026-12-17)
| Role | Model ID | Reasoning starting point | Input/output USD per 1M tokens |
|---|---|---|---|
| Adapter (floor adjustment and recap) | gpt-6.2-sol | medium | 2 / 10 |
| Optional cheaper adapter | gpt-6.1-terra | low | 1 / 5 |
| Optional development-time drafting | gpt-6.3-astra | medium | 8 / 40 |

Start with Sol for adaptation to establish quality; compare Terra in offline evals. Since v3.0 (ADR 0005) the runtime makes about one call per floor transition and none during a floor; the M1 per-dialogue routing is retired. Do not silently downgrade creative roles. Model recommendations are hypotheses, not measured game-specific results. Verify availability, supported reasoning settings and schema features with a paid opt-in smoke test.

## Request design
Use Responses API structured outputs (`text.format` JSON schema, strict mode); schema generated or maintained alongside Serde DTOs, with required fields, additionalProperties false and supported schema subset. Test actual schema acceptance. Set model, instructions, input, reasoning effort where supported, max_output_tokens and store:false where supported. Explicitly supply relevant local context each request; do not rely on provider conversation state. Handle refusal, incomplete status, truncation and unexpected output items before parsing. Stream only noncanonical progress or buffer until validation; never show uncommitted narrative. No tool calls in MVP. Treat instructions as trusted versioned assets and player text/retrieved facts as untrusted input. Never transmit API keys or full save files as context. Review provider data handling before distribution; store:false is not a guarantee of zero retention.

## Operational defaults (provisional)
4k target input tokens, 2k maximum output tokens including reasoning, 60s request timeout for adaptation (prefetched, so normally hidden), one retry for transient failures with jitter and Retry-After, no retry for auth or invalid schema. One repair attempt for invalid proposals within budget. Limit concurrent calls to two; cancel on campaign switch. Circuit breaker after repeated failures. Record model, token usage, latency, request ID, error class, prompt/schema version and estimated cost; redact content by default. Local budget guard reserves estimated maximum cost before dispatch, reconciles actual usage; uncertain timeout usage remains reserved until resolved. User-configurable $2/session and $10/campaign soft starting caps with explicit approval to raise; never silently exceed local reservation limit. Provider billing may differ; local guard is not a provider-side hard cap.

## Cost illustration
v3.0: one call per floor, so a 10-floor campaign at about 4000 input + 1500 billed output tokens costs about $0.23 on Sol, plus repairs. The v2.0 estimate was 10 hours × 30 calls/hour × (4000 input + 600 billed output tokens) = $4.20. Reasoning tokens count toward billed output; retries and longer context can increase cost. Cache savings not assumed. Track actual usage before promising costs.

## Sources
- https://developers.openai.com/api/docs/models
- https://developers.openai.com/api/docs/models/compare
- https://developers.openai.com/api/docs/pricing
- https://developers.openai.com/api/docs/guides/structured-outputs

Model catalog and pricing checked 2026-12-17. Integration verified on 2026-12-17 by the paid smoke test (`crates/infrastructure/tests/openai_live.rs`): `gpt-6.2-sol` is available for the test key; reasoning effort `medium` (director) and `low` (actor), `store: false` and the strict v1 schemas were accepted; a floor package and a dialogue validated and committed. Four smoke runs and one TUI session: the first two runs failed the floor package on both attempts (more than two open threads; an empty thread `stakes`), which led to clearer limits in the prompts and in rejection messages; the third needed one repair (it placed a character in a numbered office that the requested vault had replaced, now explained in the prompt and the error); the fourth run and the TUI session were accepted first time. Floor package 25–50 s and $0.017–0.034 including repairs; opening and dialogue 3–4 s and about $0.005. Sample size is tiny; these are not evaluation results. `gpt-6-luna`, `gpt-6.1-terra` and `gpt-6.3-astra` were not called.

## Implementation (M1 slice 5, ADR 0004)
`infrastructure::openai` builds the request (instructions = `prompts/v4/system.md` + the purpose prompt `prompts/v4/floor_adjustment.md`; one user message with request metadata, repair notes and the context JSON marked as data), sends it, classifies the answer and wraps the model's body in the request envelope. `infrastructure::budget` keeps the ledger in the journal database. Logged per call: request id, model, provider request id, prompt and schema version, token usage, latency, reserved and actual cost, outcome; never prompts or output unless `logging.raw_prompts` is set (debug level, key-redacted).

## v3.0 request purposes
One purpose at runtime: `floor_adjustment` (input: floor report, the next floor's knob declaration and text slots, world bible excerpt; output: knob values, slot text, recap). Strict schema generated from the knob declaration's kinds. The M1 purposes (`floor_prep`, dialogue, opening) are retired with ADR 0005 and were deleted in M2 slice 5, with `prompts/v1/dialogue.md`. Implemented in M3 slice 5 (schema version 2, prompt set v2); M4 slice 6 moved to schema version 3 and prompt set v3. Prompt set v4 (M5 slice 5) asks for a remark that goes before a text slot's authored line instead of a replacement (ADR 0011); run once: two of three accepted, one cut off at `max_output_tokens` (docs/M5_PLAN.md, slice 5).

The context, built from facts only, has these parts:
- the player's class and signature skill (v3);
- the floor report, with secrets the player has not learned removed;
- the next floor's knobs, with what each option means (character names and voices, the lines a variant would say, the authored line that follows a text slot's remark, item names and effects, loot tables, boss modifier descriptions), and since v3 the reward budget: the cap, the fixed part and the points of each option;
- the offline baseline: the values the fallback rules pick, and which rules fired.

The strict schema is generated per floor (`schema::floor_adjustment`). It has one `anyOf` intent variant per knob. The knob key and its options are enums, so a conforming answer can only name declared values. A `set_knob` intent picks an option and a `write_slot` intent writes a text slot; `presentation` is the recap.

The validator (`validate.rs`) checks, in this order:
1. duplicate before stale;
2. stale by the report's decision hash, not the revision, so an answer prefetched when the exit opened stays good while nothing the adjuster reads has changed (turns, current HP and leaving are left out of both the hash and the context; ADR 0007);
3. the envelope;
4. every intent names a declared knob of the matching kind, at most once;
5. text is sanitised (terminal escapes and bidi controls removed) and bounded;
6. `KnobSet::check` (domains and the reward budget);
7. no contradiction with committed events (a dead character cannot be present or have a disposition);
8. the recap is at most 600 characters, and no generated text names an unlearned secret;
9. a dry run of the resulting `EnterFloor` (reward budget, solvable placement).

Knobs the model leaves out keep the baseline. An accepted adjustment commits `EnterFloor` with `source = model { request }` and the recap, so replay needs no model. A rejected one gets one repair; after that, or on any provider failure, the fallback sets the floor up (`GameSession::adjust_next_floor`).

`openai.provider` is `offline` by default since M5 slice 6: the TUI makes no request and enters each floor with the fallback rules. `mock` is for development. The mock returns the baseline plus `[mock]`-labelled text slots and recap. In the TUI the transition runs through the worker; Esc or a refused budget sets the floor up offline, and the log says which adjuster was used. `openai_live` has three ignored, opt-in tests (`DUNGEON404_PAID_TESTS=1`, `--ignored`):
- one checks that the key and the configured models exist (`GET /models/{id}`, unbilled);
- `live_campaign_adjusts_every_floor` plays one campaign through all three transitions (budget cap $0.15) and requires every adjustment to be accepted; `mock_campaign_adjusts_every_floor` plays the same campaign offline in the default tests. Run once on 2026-12-23: three first requests accepted, $0.0473 (docs/M5_PLAN.md, slice 5);
- `live_floor_adjustment_commits_and_replays` makes one billed adjustment between floors (budget cap $0.25), requires it to be accepted, prints the recap and the changes, and replays the journal without a provider. It was run once on 2026-12-22: the whistleblower save's first request was accepted with no repair, cost $0.0106, took about 7 s in total, and the journal replayed (311 entries) without a provider (docs/M3_REPORT.md). That was prompt set v2. Prompt set v3 with schema version 3 was run once the same day: accepted with no repair, $0.0148, 399 entries replayed (docs/M4_REPORT.md). The v2.0 settings `generation.max_initial_npcs`, `max_major_threads`, `floor_max_output_tokens`, `floor_timeout_seconds` and the `[simulation]` table were removed; an old `config.toml` still loads, with a warning naming them. Mock all purposes in CI. Model IDs and prices are provisional until an opt-in smoke test confirms them.
