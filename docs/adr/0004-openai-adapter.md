# ADR 0004 — OpenAI adapter, prompts, schemas and budget ledger

Status: accepted, 2026-12-17 (M1 slice 5). Builds on ADR 0002 §4, §6 and §7.

## 1. The model writes the body, the adapter adds the envelope
The strict schema covers only `presentation` (absent for floor preparation, which is hidden) and `intents`. The adapter inserts `schema_version`, `request_id` and `base_revision` from the request it sent, then the narrative crate parses and validates as for any provider. Asking the model to echo identifiers adds tokens and failure modes without adding safety: the binding between response and request is the adapter's own call. Output that is not a JSON object is passed through unchanged so the parser rejects it and the beat can repair.

## 2. Static schemas per purpose, a subset of what the validator permits
Schemas are built in code (`narrative::schema`), pinned by snapshot files and checked against a conservative strict subset (`type`, `properties`, `required`, `additionalProperties: false`, `items`, `anyOf`, `enum`, `description`). Keys (locations, archetypes, items, factions) stay strings checked by the validator; the context lists them. Dialogue does not offer `offer_quest` in schema v1 because the actor's context has no item catalogue. A test generates a minimal instance of every intent variant and checks that serde parses it and the validator permits it.

*Considered:* per-request enums for keys. Would prevent some invalid keys but makes schemas dynamic and unpinnable; revisit if first-attempt validity is poor in evaluation.

## 3. Prompts embedded with a hash manifest
`prompts/v1/*.md` are embedded with `include_str!`. `prompts/v1/MANIFEST` pins an FNV-1a hash per file (change detection, not security). A behavioural change starts `prompts/v2` and bumps `PROMPT_VERSION`; v1 was edited in place during slice 5 only because it had not shipped.

## 4. Budget ledger semantics
Integer micro-dollars in `budget_ledger` (journal schema v2), written through a second SQLite connection with a busy timeout. Estimate = ceil(body bytes / 3) input tokens plus `max_output_tokens`, at configured prices; a missing price for the director or actor model refuses to start. Settle with reported usage when the provider answered 2xx (including refusals and incomplete responses); release when it answered an error status or the connection was refused; keep the reservation when the outcome is unknown (timeout, cancellation, dropped connection), so an aborted call keeps counting at its estimate. Session spend is this process's rows; campaign spend is all rows of the campaign. Approval raises both caps by the session cap for the rest of the session only.

## 5. Retry classes
Not retried: authentication, invalid request (including schema errors), quota exhaustion, refusal, incomplete or unexpected output, budget refusal. Retried once (configurable): timeout, 5xx/failed status, transport errors, rate limits — after `Retry-After` if given and at most 20 s, otherwise after a 500 ms backoff, with up to 25% jitter. Invalid proposals get the separate repair attempt (ADR 0002 §2).
