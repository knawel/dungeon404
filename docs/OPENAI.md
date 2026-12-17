# OpenAI integration

Decision: use OpenAI Responses API (`POST https://api.openai.com/v1/responses`) through reqwest with rustls. Provider trait accepts owned request DTO and returns typed result plus usage. Keep API-specific types in infrastructure. Model selection is configurable per role. No agent framework or model-side tools needed for MVP.

## Recommended initial routing (2026-12-17)
| Role | Model ID | Reasoning starting point | Input/output USD per 1M tokens |
|---|---|---|---|
| Director / GM | gpt-6.2-sol | medium for major beats, low for routine | 2 / 10 |
| Actor / administrator | gpt-6.2-sol initially | low | 2 / 10 |
| Editor / summaries | gpt-6-luna | low or none | 0.10 / 0.50 |
| Optional cheaper actor | gpt-6.1-terra | low or none | 1 / 5 |
| Optional complex arc review | gpt-6.3-astra | medium | 8 / 40 |

Start with Sol for all creative work to establish quality; use Luna for low-risk summaries only after checking factual preservation. Compare Terra for dialogue and Astra for difficult arcs in offline evals. Do not silently downgrade creative roles. Model recommendations are hypotheses, not measured game-specific results. Verify availability, supported reasoning settings and schema features with a paid opt-in smoke test.

## Request design
Use Responses API structured outputs (`text.format` JSON schema, strict mode); schema generated or maintained alongside Serde DTOs, with required fields, additionalProperties false and supported schema subset. Test actual schema acceptance. Set model, instructions, input, reasoning effort where supported, max_output_tokens and store:false where supported. Explicitly supply relevant local context each request; do not rely on provider conversation state. Handle refusal, incomplete status, truncation and unexpected output items before parsing. Stream only noncanonical progress or buffer until validation; never show uncommitted narrative. No tool calls in MVP. Treat instructions as trusted versioned assets and player text/retrieved facts as untrusted input. Never transmit API keys or full save files as context. Review provider data handling before distribution; store:false is not a guarantee of zero retention.

## Operational defaults (provisional)
4k target input tokens, 1.5k maximum output tokens including reasoning, 30s request timeout (tune for director), one retry for transient failures with jitter and Retry-After, no retry for auth or invalid schema. One repair attempt for invalid proposals within budget. Limit concurrent calls to two; cancel on campaign switch. Circuit breaker after repeated failures. Record model, token usage, latency, request ID, error class, prompt/schema version and estimated cost; redact content by default. Local budget guard reserves estimated maximum cost before dispatch, reconciles actual usage; uncertain timeout usage remains reserved until resolved. User-configurable $2/session and $10/campaign soft starting caps with explicit approval to raise; never silently exceed local reservation limit. Provider billing may differ; local guard is not a provider-side hard cap.

## Cost illustration
10 hours × 30 calls/hour × (4000 input + 600 billed output tokens) on Sol = $4.20 uncached at listed standard short-context rates. Reasoning tokens count toward billed output; retries and longer context can increase cost. Cache savings not assumed. With 20% Luna calls at same token counts: about $3.40. Track actual usage before promising costs.

## Sources
- https://developers.openai.com/api/docs/models
- https://developers.openai.com/api/docs/models/compare
- https://developers.openai.com/api/docs/pricing
- https://developers.openai.com/api/docs/guides/structured-outputs

Model catalog and pricing checked 2026-12-17. Integration verified on 2026-12-17 by the paid smoke test (`crates/infrastructure/tests/openai_live.rs`): `gpt-6.2-sol` is available for the test key; reasoning effort `medium` (director) and `low` (actor), `store: false` and the strict v1 schemas were accepted; a floor package and a dialogue validated and committed. Four smoke runs and one TUI session: the first two runs failed the floor package on both attempts (more than two open threads; an empty thread `stakes`), which led to clearer limits in the prompts and in rejection messages; the third needed one repair (it placed a character in a numbered office that the requested vault had replaced, now explained in the prompt and the error); the fourth run and the TUI session were accepted first time. Floor package 25–50 s and $0.017–0.034 including repairs; opening and dialogue 3–4 s and about $0.005. Sample size is tiny; these are not evaluation results. `gpt-6-luna`, `gpt-6.1-terra` and `gpt-6.3-astra` were not called.

## Implementation (M1 slice 5, ADR 0004)
`infrastructure::openai` builds the request (instructions = `prompts/v1/system.md` + the purpose prompt; one user message with request metadata, repair notes and the context JSON marked as data), sends it, classifies the answer and wraps the model's body in the request envelope. `infrastructure::budget` keeps the ledger in the journal database. Logged per call: request id, model, provider request id, prompt and schema version, token usage, latency, reserved and actual cost, outcome; never prompts or output unless `logging.raw_prompts` is set (debug level, key-redacted).

## v2.0 request purposes
Use the configured director model for campaign initialization, floor package planning, major character creation, promotion and bounded NPC intention batches; actor model for dialogue and minor profiles; editor only for derived summaries and continuity flags. Batch preparation rather than one call per NPC. Floor packages may need a larger output budget and timeout than routine dialogue; reserve costs before dispatch and enforce configured limits. Keep separate strict schemas per purpose, knowledge-filter actor requests, and persist accepted output. Mock all purposes in CI. Model IDs/prices above are carried forward from v1 and are provisional until an opt-in API smoke test confirms availability and compatibility; no new model benchmark or pricing check was performed for this revision.
