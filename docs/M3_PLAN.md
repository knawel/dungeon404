# M3 plan: floor transition adaptation

Gate (PLAN.md): floor report, floor-adjustment schema and validator, prefetch with stale check, fallback adjuster, intermission screen. Two floors where floor-1 choices visibly change floor 2. Replay without model calls. Commit each slice straight to main with all four checks green.

## Progress
- Slice 1: done (all four checks green, 113 tests plus 1 ignored). `content/campaign.toml` lists the floors in order, and each floor's files sit under `content/floors/<key>/`. The catalog holds per-floor content and validates the whole campaign:
  - character, quest, secret and dialogue keys are unique across floors;
  - dialogue may read flags, memories, quests and characters from earlier floors;
  - returning characters must be cast of an earlier floor;
  - a main quest's giver must be new cast on its floor.

  `Descend` completes a floor. A new journaled command, `EnterFloor { floor, knobs, source }` (source: `defaults`, `fallback` or `model`), builds the next floor:
  - unfinished quests expire;
  - carried items come along, except the exit pass and quest targets;
  - every character departs, and returning characters come back with their memories and regard;
  - a disposition knob shifts that regard rather than resetting it;
  - the player is healed to full;
  - IDs stay unique across floors.

  After the last floor, `CampaignCompleted` ends play. Replay rebuilds every floor from the journaled knobs, with no adjuster. The session, autopilot, demo and TUI move through both floors; for now the TUI and autopilot enter with authored defaults.
  - **Partly reordered from slice 2:** floor 2 must exist before it can be entered, so the Sponsor Showroom is already authored:
    - host Bettina Gloss, unboxer Ruben Achter and boss Fizzwick, the mascot;
    - Dani and Felix return;
    - Bettina's rigged-show secret;
    - the demo-unit main quest and the voucher side quest;
    - seven knobs;
    - dialogue that calls back to floor-1 flags and memories.

    Slice 2 is left with deepening those tie-ins and the balance pass.
  - Balance over seeds 1–200: 151 finish both floors, 29 fall on floor 1 and 20 on floor 2.
  - Versions: `CONTENT_VERSION = campaign-m3.1`, `RULESET_VERSION = 3`; replay fixture `replay_v4.json` (498 entries).
  - New tests: `domain/tests/floors.rs` (refused entries, carry-over, returning characters, introduction on a later floor, campaign end, knobs shaping floor 2) and a journal test that reloads and replays a floor built from adjusted knobs.
- Slice 2: done (all four checks green, 117 tests plus 1 ignored). Floor 2 now reads floor 1 more deeply.
  - **Prisk and Pike** are returning characters whose presence knobs default to `absent`. The slice 4 fallback rules and the model will decide whether they come back.
    - Prisk, demoted after being reported, gives up the host's rigged-loot-box secret if the player apologises.
    - If her secret was kept, she gives a first-aid kit.
    - If she bribed the player, she stays pointedly silent.
    - Pike thanks the player who brought him the ledger, and remembers being mocked or being treated kindly.
  - **Other callbacks:** the host greets a contestant who took Prisk's bribe; Ruben greets whoever finished Oskar's keycard quest (both are Maintenance Collective).
  - **New knobs:** `clerk_presence`, `clerk_disposition`, `guard_presence`, and text slots for Dani's and Prisk's greetings (12 knobs on floor 2).
  - The rumour pool is deferred again: there are still no rumours to pool.
  - **Balance** over seeds 1–200, among the 171 runs that reach floor 2, by Fizzwick modifier:
    - default: 11.7% die;
    - `armored`: 17%;
    - `hyped`: 24%. Lowered `hyped` from +4 to +2 HP, giving 21%, about the same as Intake's `overclocked`.
  - **End-of-demo screen:** the TUI shows a summary after the last floor (floors cleared, turns, XP, tasks, bosses switched off, people talked to); `demo` prints the same.
  - `CONTENT_VERSION = campaign-m3.2`; fixture regenerated (498 entries).
  - New tests: the default leaves Prisk and Pike behind; the report route (Prisk's tip unlocks the host's secret node, Pike's gift); the keep-secret route; the summary of a fresh campaign.
- Slice 3: done (all four checks green, 122 tests plus 1 ignored). `report::FloorReport` (`World::floor_report()`, `REPORT_VERSION = 1`) is a pure function of the world, documented in docs/NARRATIVE.md. It covers:
  - this floor's quests with status;
  - every authored character met so far: on the floor or not, alive, hostile or dead, talked to, regard and its change this floor, memories, helped or let down;
  - all flags, and those new this floor;
  - secrets by key and whether the player knows them (never their text);
  - carried items with their kind, and the boss's fate and modifier;
  - habit counters, and tags from fixed rules.

  `FloorReport::hash()` (FNV-1a over canonical JSON) is the staleness key for slice 6. The counters and the floor-start baseline (regard, flags, turn) live in a `FloorLog` in the world. It is updated as events are applied, so replay rebuilds it, and reset when a floor is built. `RULESET_VERSION = 4`, and the fixture was regenerated. Tests in `domain/tests/report.rs`: a fresh floor, purity and hash, the report-Prisk run, the keep-secret run (different statuses, flags, memories, regard changes and hashes), and the report after entering floor 2. The route helpers moved to `tests/common`. Achievements and faction standing are not reported yet, because they do not exist.
- Slice 4: done (all four checks green, 126 tests plus 1 ignored). The fallback adjuster is in `content/rules.rs` and documented in docs/NARRATIVE.md.
  - **Rules:** `[[rule]] key / when / set` entries in the next floor's `knobs.toml`, with 20 report conditions. Rules are applied in order from the defaults, and the result is always a valid `KnobSet`. Validation checks:
    - values are in the knob's domain, and text slots are never set;
    - references (flags, memories, characters, quests, secrets) must exist by the previous floor;
    - the first floor has no rules.
  - **Showroom content:** 12 rules, tied to the Prisk outcome, Pike, Dani, Felix, the keycard quest and the habit tags.
  - **Wiring:** `GameSession::enter_floor_with_fallback()` journals `source = fallback`. The TUI and `autopilot::run` now use the fallback between floors instead of the defaults.
  - **Autopilot persona:** `Loyal` (as before) or `Whistleblower`, which takes a quest item to anyone whose dialogue can turn the giver in.
  - **Gate test** (`infrastructure/tests/adaptation.rs`, seed 404):
    - the loyal run keeps Prisk's secret, and she returns friendly (`prisk2_grateful`) without Pike;
    - the whistleblower reports her, and she returns wary (`prisk2_demoted`) with Pike thanking the player (`pike2_hero`);
    - both journals replay with no adjuster;
    - the fallback recomputed from the replayed floor-1 world matches the journal.
  - **Other tests:** rule validation (`fallback_rules_are_checked`) and rules against the scripted routes.
  - **Balance** (200 seeds): loyal 158 finish / 29 die on floor 1 / 13 die on floor 2; whistleblower 150 / 29 / 21.
  - `CONTENT_VERSION = campaign-m3.3`; fixture regenerated (its transition is now `fallback`).
- Slice 5: done (all four checks green, 134 tests plus 1 ignored).
  - **Purpose:** `NarrativePurpose::FloorAdjustment { floor }` is supported. `SCHEMA_VERSION = 2`; prompt set v2 (`prompts/v1` renamed, `system.md` rewritten for the adaptation role, plus `floor_adjustment.md`).
  - **Context:** the floor report without unlearned secrets, knob descriptions, and the fallback rules' choice as the baseline.
  - **Schema:** generated from the knob declaration, one enum-keyed intent variant per knob.
  - **Validator:** duplicate, stale by report hash (`NarrativeRequest::report_hash`), envelope, knob kinds and domains, sanitised and bounded text, `FloorContent::contradictions` (a dead character cannot be present), recap length, unlearned-secret names, and a dry run of `EnterFloor`.
  - **Commit:** an accepted adjustment commits `EnterFloor` with `source = model`, the request ID and the recap (`FloorEntry.recap`, `FloorEntered.recap`). The domain refuses a recap without a model source and a reused request.
  - **Session:** `GameSession::adjust_next_floor` (one repair, then the fallback) and `after_adjustment` for the TUI's async path.
  - **Mock:** returns the baseline with `[mock]` text.
  - **Autopilot transitions:** `Fallback`, `Adjust`, `Fixed` and `Stop`. The demo uses `Adjust` with the mock.
  - **TUI:** the transition runs through the worker; Esc or a refused budget falls back, and the log names the adjuster.
  - **Tests rebuilt:**
    - adapter wire test (strict schema, no tools, `store: false`, repair notes, conforming and non-conforming bodies);
    - schema strictness for every floor;
    - invalid adjustments (nine kinds) change nothing;
    - a model adjustment commits, reloads and replays without the model;
    - repair once, then success;
    - two rejections or an outage lead to the fallback;
    - terminal injection is stripped;
    - stale and duplicate responses change nothing;
    - the mock is labelled;
    - unlearned secrets stay out of context and text;
    - a dead character cannot be brought back;
    - the worker round trip commits a real adjustment.

    Infrastructure tests share helpers in `tests/common`.
  - No world-state change, so `RULESET_VERSION` and the replay fixture are unchanged.
- Slice 6: done (all four checks green, 141 tests plus 2 ignored paid tests). M3 complete apart from the runs listed in docs/M3_REPORT.md "Not yet run".
  - **Prefetch:** `World::exit_open()` and `GameSession::prefetch_purpose()`. The TUI sends the request when the exit opens (once per floor) and holds the answer unvalidated. After `Descend` it validates the answer against the final report (`advance_beat`), waits for it if still in flight, or replaces it with a fresh request if the budget guard refused it. `GameSession::adjust_next_floor_prefetched` is the synchronous form.
  - **Staleness:** `FloorReport::decision_hash()` and `decision_view()` leave out `VOLATILE` (turns, current HP, completed). The request's `report_hash` and the validator use it, and the model's context is the decision view. The full `hash()` changed on every step.
  - **Intermission:** a TUI dialog after each transition shows the floor, the adjuster (and why the model's answer was not used), the labelled recap, and "What changed" (`presentation::floor_setup`). Attitudes are named without direction, and model lines are marked. Dialog height now accounts for wrapping.
  - **Live test:** `live_floor_adjustment_commits_and_replays` (billed, $0.25 cap, opt-in) was run once on 2026-12-22: the whistleblower save's first request was accepted with no repair, cost $0.0106, took about 7 s in total, and the journal replayed (311 entries) without a provider.
  - **Tests:** `infrastructure/tests/prefetch.rs` (7):
    - nothing is prefetched before the exit opens or after leaving;
    - the decision hash ignores dawdling and leaving;
    - a prefetch is reused;
    - a prefetch in flight is awaited;
    - a prefetch made stale is asked again;
    - a failed prefetch leads to the fallback;
    - the intermission labels only model text.

    The stale journal test now drops the pass at the open exit (a single step no longer makes an answer stale).
  - **Smoke runs:** the TUI under tmux with the mock (the prefetch was used) and with the OpenAI provider behind a dead proxy (fallback, labelled). Both saves replay. See the report.
  - ADR 0007 (transitions, fallback rules, prefetch) and docs/M3_REPORT.md. The CLI help banner says M3.

## Open questions (defaults in brackets)
- Floor 2 theme and boss [a new authored floor, "Sponsor Showroom": loot-box and sponsor satire, with a new boss].
- Who returns on floor 2 [Dani and Felix carry over with their memories and relationships; Prisk and Pike may reappear depending on the floor-1 outcome].
- Model text shown to the player [the recap and the text slots, labelled as generated in the intermission; fallback uses authored defaults, labelled as such].
- After floor 2 [an end-of-demo screen; no floor 3 in M3].

## Slice 1: multi-floor engine
- A floor registry in content (order and keys); the catalogue holds several floors, each with its own validation.
- A journaled `FloorEntered { floor, knobs, source }` event: the next floor is built from the seed, the floor index and the recorded knobs, so replay rebuilds a non-default floor with no model call.
- The player's HP, XP and inventory carry over (quest items do not). Characters keyed as recurring keep their memories and relationships.
- `Descend` ends floor 1 and enters floor 2 with default knobs, atomically. Replay fixture v4.

## Slice 2: floor 2 content
- Authored layout bounds, cast, dialogue, main and side quest, boss and knobs. Dialogue conditions read floor-1 facts (for example "betrayed the clerk", "signed with Glimmer").
- Knobs on floor 2 tied to floor 1: dispositions of returning cast, sponsor gift, boss modifier, greeting text slots, a rumour pool if cheap.

## Slice 3: floor report
- A pure function from the world: quest outcomes and how they were resolved, characters helped, betrayed or killed, relationship deltas, flags, notable items and tags, habits computed by rules (fights, avoided fights, items looted).
- Facts only, typed, serialised for the prompt; hash it for staleness. Tests cover the betray and keep-secret runs.

## Slice 4: fallback adjuster
- Authored rules in the next floor's `knobs.toml` (`[[rule]] when = <condition on the report>`, `set = {knob = value}`), validated against the knob domains. Rules are applied in order and always produce a valid `KnobSet`.
- The adjustment is committed with the transition (source = fallback). Gate test: two autopilot runs (help the clerk / report her) yield visibly different floor 2 states.

## Slice 5: `floor_adjustment` purpose
- Strict schema generated from the knob declaration (enums per knob, bounded text slots, recap). Prompt set v2.
- Validator: `KnobSet::check`, consistency with committed events (dead or absent characters), reward budget, text sanitising, repair once, then fallback.
- Mock provider returns a deterministic adjustment. Rebuild the tests lost in M2 slice 5: wire, stale, duplicate, invalid, repair and terminal injection, outage leading to fallback.

## Slice 6: prefetch, intermission, live check
- Prefetch when the exit opens (pass carried, boss down). On `Descend`, compare the report hash: reuse the result, re-request it, or fall back. Never block; the budget guard applies.
- TUI intermission: recap, what changed (source shown), continue key. The paid opt-in test makes one real adjustment and replays it.
- Manual TUI run over both floors with the network off, M3 report, ADR for transitions and fallback rules.
