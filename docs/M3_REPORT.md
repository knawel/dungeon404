# M3 completion report (draft)

Date: 2026-12-22. Toolchain: rustc/cargo 1.93.1 (pinned), edition 2024. Commits 272d1ff … slice 6 on main. Status: **gate met by automated tests, a scripted TUI smoke run and one paid live adjustment. Still open: a manual playthrough by a person** (see "Not yet run").

## Acceptance gate (PLAN.md: floor report, floor-adjustment schema and validator, prefetch with staleness revalidation, fallback adjuster, intermission screen; floor-1 choices visibly change floor 2; replay without model calls)
| Gate | Status | Evidence |
|---|---|---|
| Floor report | Met | `domain::report::FloorReport` (`REPORT_VERSION = 1`). It is a pure function of the world, built from typed facts only: quests, characters (state, regard and change, memories, helped or let down), flags, secret keys and whether the player knows them, inventory, the boss, habit counters and tags. Tests: `domain/tests/report.rs` |
| Floor-adjustment schema and validator | Met | Strict schema generated per floor from the knob declarations, with schema version 2 and prompt set v2. The validator's checks are in ADR 0007 §4. Tests: wire, schema strictness for every floor, nine kinds of invalid adjustment, repair, two rejections or an outage leading to the fallback, terminal injection, stale and duplicate, secret names, dead characters (`infrastructure/tests/journal.rs`, `openai/tests.rs`, `domain/tests/floors.rs`) |
| Prefetch with staleness revalidation | Met | The TUI requests the adjustment when the exit opens and validates the answer after `Descend` against `FloorReport::decision_hash`. Outcomes: reused, asked again at the final report, fallback, or awaited. Tests in `infrastructure/tests/prefetch.rs`: decision-hash invariance, prefetch reused after dawdling, in-flight prefetch, made stale (dropping and picking up the pass) then asked again, failure leading to the fallback |
| Fallback adjuster | Met | 12 authored `[[rule]]`s for the Sponsor Showroom, validated as content (ADR 0007 §2). Always valid; the journal records `source = fallback` |
| Intermission screen | Met | After each transition the TUI shows: the floor name, which adjuster set it up (and why the model's answer was not used), the labelled recap, and "What changed" against the authored defaults, with model text marked. Seen in the smoke runs below |
| Floor-1 choices visibly change floor 2 | Met (automated) | `infrastructure/tests/adaptation.rs`. On one seed, the loyal and whistleblower runs get different knobs (Prisk's disposition, whether Pike is there). Different dialogue nodes play on floor 2: Prisk's grateful line, or Pike's thanks. Both journals replay |
| Replay without model calls | Met | `EnterFloor` journals the knob values, source and recap. `a_model_adjustment_commits_and_replays_without_the_model`; `dungeon404 replay` on both smoke-run saves |

## Slices
1. Multi-floor engine and the Sponsor Showroom (272d1ff).
2. Floor 2 reads floor 1, and the end-of-demo screen (a8bdf23).
3. The floor report (91bff26).
4. The fallback adjuster (abdd073).
5. The `floor_adjustment` purpose (7a8eee8).
6. Prefetch, the intermission, the billed live test, this report and ADR 0007.

Details per slice: docs/M3_PLAN.md "Progress".

## Findings
- **The report hash could not be the staleness key.** It includes turns, current HP and whether the player has left, so any step after the exit opened made a prefetch stale. Slice 6 added `decision_hash`, which leaves those readings out. The model's context leaves them out too, so the hash covers exactly what the model saw.
- **A prefetch cannot be validated early.** The dry run of `EnterFloor` needs the world between floors, and the answer must be checked against the final report anyway. So the TUI holds the raw answer and validates it after `Descend`.
- **The baseline makes the model a refinement.** With the fallback's choice in the context, the mock (and in principle the model) differs from offline play only where it chooses to. This keeps adjustments small and explainable in the intermission.
- **Balance with the fallback adjuster** over 200 seeds:

  | Persona | Finish | Die on floor 1 | Die on floor 2 |
  |---|---|---|---|
  | Loyal | 158 | 29 | 13 |
  | Whistleblower | 150 | 29 | 21 |

  The whistleblower meets a wary Prisk, Pike, and a hyped mascot if the audit was exposed.
- **The CLI help still said "M1 in progress"**; fixed.
- **Prompt v2 was not edited** in slice 6. The context changed (volatile readings removed), but the prompt does not mention them.

## Checks (end of slice 6)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: clean.
- `cargo test --workspace --all-features`: 141 passed, 2 ignored (both opt-in paid tests).
- `cargo build --release`: OK.

## Smoke runs (scripted, not a playthrough)
Each run drove the release TUI under tmux from a save at floor 1's open exit, built by replaying the autopilot's floor-1 commands. The steps were `>`, Enter, then reading the intermission and quitting. Both saves passed `dungeon404 replay`.
- **Mock provider (whistleblower save).** The prefetch went out at startup (request base revision r309, before the descend) and was the only request. It was accepted after leaving. The intermission listed the mock's `[model-written]` lines and the labelled recap.
- **OpenAI provider, network off (loyal save).** The run used a dummy key, with every proxy variable pointed at a dead local port. User namespaces were not available, so the network could not be cut properly. The request failed with "cannot connect to the provider" and was recorded as failed. The floor was set up by the fallback (5 rules), and the intermission said so and showed no recap. The dummy key did not appear in the logs.

## Paid live run
`live_floor_adjustment_commits_and_replays` was run once on 2026-12-22: the whistleblower save's first request was accepted with no repair, cost $0.0106, took about 7 s in total, and the journal replayed (311 entries) without a provider. The model (the configured director, `gpt-6.2-sol`):
- kept the fallback's choices: Prisk present, Pike present, the first-aid kit and the armored mascot;
- rewrote the three greeting slots;
- wrote a factual recap of floor 1, naming the boss, the quests, the ledger given to Pike, and the damage taken.

One run is a smoke test, not an evaluation of schema validity or repair rates.

## Not yet run
- **Manual TUI playthrough of both floors by a person** with the network off. Also still open from M1 and M2.
- **Human playtest metrics** from docs/TESTING.md (players naming a change caused by their choices; fun and agency) are M5 work.

## Carried into M4
- Unknown-cost budget reservations still never clear (M1 finding).
- The mock rewrites every text slot. A real model's answers need measuring for schema validity and repair rate (TESTING.md targets ≥95% / ≥90%) once paid runs are allowed.
- Reward budgets are checked by the dry run, but floor 2's knobs barely touch rewards. M4's economy and synergy knobs will exercise this.
- Achievements and faction standing are not in the report yet, because they do not exist yet.
