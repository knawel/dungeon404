# M2 work breakdown: authored content pipeline and first offline floor

Gate (PLAN.md v3.0): versioned `content/` validated on load; one authored floor playable start to finish with no provider; per-dialogue model calls removed. Committed straight to main in slices, with all four checks green after each one. No paid calls in M2.

Answers to the open questions (taken as proposed, 2026-12-21): content is TOML; a simple boss is in M2; the Intake theme is kept and re-voiced in the new tone.

## Progress
- Slice 1: done (all four checks green, 110 tests). `content/` holds factions, rules, archetypes, items and the Intake floor definition as TOML. Deviation from the plan: the domain embeds the files with `include_str!` and parses them once into a static `Catalog` (no IO in the domain; replay always sees the content the binary was built with), so infrastructure does no file reading. Parsing denies unknown fields; validation covers duplicate keys, broken references and semantic rules (exit pass is a non-quest key, clue template is a note, the floor enemy is hostile, cast slots allow major and minor). `content/MANIFEST` pins `CONTENT_VERSION` and a hash per file. Values are unchanged, so `CONTENT_VERSION` stays `intake-m1.1` and the replay fixture still matches. New domain dependency: `toml` (already in the lockfile via infrastructure).
- Slice 2: done (all four checks green, 103 tests plus 2 ignored paid tests). `floor.toml` now authors the layout bounds, the boss (Supervisor Unit 7, hostile, in the checkpoint), five named NPCs with profiles and content keys, the clerk's secret, a clue memo and two quests (main: the clerk's audit ledger; side: the technician's keycard). `World::new_campaign` places all of it at genesis (not journaled; replay rebuilds it from seed and content version). If a layout cannot hold the floor solvably, genesis discards it and continues the same map stream (7 of 3000 seeds needed one retry). Characters, facts and quests carry an optional content `key`. `CONTENT_VERSION = intake-m2.0`; replay fixture regenerated as `replay_v3.json` (153 entries). Correction (found in slice 3): the autopilot does not fight the boss; it only fights the drone. Fixed a pre-existing pathfinding bug: `step_toward_adjacent` could target a cell occupied by another character and oscillate forever.
  - **Reordered from slice 5:** removing the preparation gate made the floor-package machinery dead, so it went now rather than later: the `floor_prep`, `opening` and reserved v2.0 purposes, their prompts and schema snapshots, the `prepare_floor` / `request_affordance` / `place_clue` / `introduce_character` / `add_secret` / `open_thread` intents, `CharacterSpec`, the package rules, `FloorNotPrepared`, the floor-gate dialog and the v2.0 contracts module. The paid smoke and playthrough tests compile against the authored floor but were not run. Still left for slice 5: the dialogue purpose and prompt, threads, `CommitFact`, the `simulation` module and the floor-specific config knobs.
- Slice 3: done (all four checks green, 115 tests plus 2 ignored paid tests). `content/floors/intake/dialogue.toml` holds one tree per cast member (39 nodes, 55 choices), with the format documented in its header. Conditions: met, flags, speaker memories, quest state, items carried, character alive or dead, secrets known, and trust bands. Effects: set flag, remember, relationship, start/complete/fail quest, give/take item, reveal secret, turn hostile. New commands `Choose { option }` and `Leave` take no game time, and other commands are refused while a conversation is open. New journaled events: `DialogueNodeEntered`, `DialogueChoiceMade`, `ConversationEnded`, `FlagSet`, `MemoryRecorded`, `QuestStarted`, `QuestFailed`, `ItemReceived` and `CharacterTurnedHostile`. Authored quests now start as `Available` and are handed out in conversation. Talking no longer triggers a model beat (`PlayerOutcome::triggers` is always empty until M3). The TUI draws the open conversation over the map with numbered choices, and the transcript goes to the log. The autopilot talks to everyone, reads the clue, and starts and hands in both quests through dialogue. `CONTENT_VERSION = intake-m2.1`; replay fixture regenerated (255 entries).
  - Found: the boss does not guard anything. It chases only within sight, and the player can take the pass and leave before it arrives. Added to slice 6.
  - Memory tags and flags are free-form strings checked by content validation, not typed IDs. That is enough for one floor, but should be revisited when floors carry state across (M3/M5).
- Slice 4: done (all four checks green, 127 tests plus 2 ignored paid tests). `content/floors/intake/knobs.toml` declares 10 knobs of 7 kinds: three dispositions, two presences, the keycard side quest, a variant of Felix's greeting, a text slot for Dani's greeting, the sponsor gift item and the Supervisor modifier (`armored` or `overclocked`, from `[[boss.modifier]]` in `floor.toml`). `World::new_campaign_with(seed, &KnobSet)` checks the set and applies it at genesis. Disposition sets the starting regard, and hostile also turns the character hostile. Presence removes or moves a character, and an absent giver's quests are not placed. A withheld side quest is not placed. Line variants and text slots change what a node says. The item knob picks the sponsor gift. The boss modifier adds bounded stat bonuses. New dialogue: a wary-guard greeting reached through the trust that disposition sets. Tests flip each knob by hand, and a property test builds floors for random option combinations across seeds. `CONTENT_VERSION = intake-m2.2`; fixture regenerated (same play, new genesis).
  - For M3: replay rebuilds genesis with default knobs, so a non-default set must be journaled (as the accepted adjustment) before it can be used in a real campaign. `rumour_pool` and `loot_bias` are deferred until rumours and loot tables exist.


## Slice 1: content format and loader
- New `content/` tree (TOML): `world/factions`, `mechanics/items`, `mechanics/enemies`, `floors/intake/floor.toml`.
- Pure parsing goes in the domain as plain data plus validation. File reading goes in infrastructure, embedded with `include_str!` and covered by a hash manifest test, like the prompts.
- Move the hard-coded catalogues (archetypes, factions, items) out of `domain/content.rs` into data.
- Validation on load covers broken references, duplicate IDs and unknown item templates.

## Slice 2: authored floor and cast
- The floor template lists fixed named rooms and lets mapgen fill the rest from the `map_gen` stream.
- Five authored NPCs (clerk, technician, competitor, guard, broker), an authored main quest, and the boss with its clue. One side quest.
- Validation proves exit reachability and main-quest solvability on the generated map (proptest over seeds).
- Remove the floor-package gate: `new_campaign` loads the floor, and there is no `FloorNotPrepared` error. Bump `CONTENT_VERSION` and regenerate the replay fixture.

## Slice 3: dialogue trees
- Node graph with conditions (flag, quest state, relationship band, item held, character alive) and typed effects (start or complete quest, give or take item, change relationship, set flag, reveal fact).
- Effects run as ordinary domain commands and are journaled. Replay needs no provider.
- TUI dialogue view: numbered choices, and a dialogue log.
- Memories: events record what the player did to each NPC, and conditions read them.

## Slice 4: knob declarations (no adaptation yet)
- Declare knobs and text slots per floor, each with a finite domain and a default. Apply a `KnobSet` at floor entry.
- Floor entry uses only defaults in M2. Tests flip knobs by hand to prove they change dialogue, presence and offers.
- This prepares M3 without needing a provider.

## Slice 5: retire v2.0 narrative code
- Delete the floor_prep, opening and dialogue purposes, their prompts, schemas and validator rules, and the unused domain intents (introduce character, place clue, request affordance, threads).
- Keep the provider port, worker, OpenAI adapter, budget ledger and validate-commit pipeline, generic and ready for `floor_adjustment`.
- Disable the paid tests or reduce them to a provider smoke test, until M3.
- **Done (2026-12-21).** The user chose to delete the dialogue purpose now rather than keep it as a test vehicle. Removed: the dialogue purpose, prompt, schema snapshot and validator rules; the domain narrative commands (`NarrativeCommand` is empty), temporary references, beliefs, threads, the NPC-intent `simulation` module and their events; the threads panel in the TUI; the v2.0 config settings (an old `config.toml` still loads, with a warning). Kept, generic: provider port, worker, OpenAI adapter, budget ledger, envelope parsing, duplicate/stale/envelope checks, sanitisation, dry run and the strict-schema builders. `NarrativePurpose::FloorAdjustment` is declared and refused as unsupported until M3. Lost until M3 rebuilds them around `floor_adjustment`: narrative validator tests, `openai_http` wire tests, the stale/duplicate/repair/terminal-injection journal tests over a real proposal, the scripted paid playthrough. `openai_live` is now an unbilled key-and-model check. `RULESET_VERSION` went to 2 because the world state lost fields (the genesis hash changed); the replay fixture was regenerated.

## Slice 6: playthrough and report
- Make the boss matter: the checkpoint stays sealed while the boss is operational (or an authored alternative, e.g. a dialogue route), so the floor cannot be finished without facing it. Today the autopilot walks past it.
- Extend the autopilot to finish the floor via dialogue, side quest and boss. Add a manual TUI playthrough with the network off.
- Write `docs/M2_REPORT.md` and an ADR for the content format.

