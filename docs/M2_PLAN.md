# M2 work breakdown: authored content pipeline and first offline floor

Gate (PLAN.md v3.0): versioned `content/` validated on load; one authored floor playable start to finish with no provider; per-dialogue model calls removed. Committed straight to main in slices, with all four checks green after each one. No paid calls in M2.

Answers to the open questions (taken as proposed, 2026-12-21): content is TOML; a simple boss is in M2; the Intake theme is kept and re-voiced in the new tone.

## Progress
- Slice 1: done (all four checks green, 110 tests). `content/` holds factions, rules, archetypes, items and the Intake floor definition as TOML. Deviation from the plan: the domain embeds the files with `include_str!` and parses them once into a static `Catalog` (no IO in the domain; replay always sees the content the binary was built with), so infrastructure does no file reading. Parsing denies unknown fields; validation covers duplicate keys, broken references and semantic rules (exit pass is a non-quest key, clue template is a note, the floor enemy is hostile, cast slots allow major and minor). `content/MANIFEST` pins `CONTENT_VERSION` and a hash per file. Values are unchanged, so `CONTENT_VERSION` stays `intake-m1.1` and the replay fixture still matches. New domain dependency: `toml` (already in the lockfile via infrastructure).
- Slice 2: done (all four checks green, 103 tests plus 2 ignored paid tests). `floor.toml` now authors the layout bounds, the boss (Supervisor Unit 7, hostile, in the checkpoint), five named NPCs with profiles and content keys, the clerk's secret, a clue memo and two quests (main: the clerk's audit ledger; side: the technician's keycard). `World::new_campaign` places all of it at genesis (not journaled; replay rebuilds it from seed and content version). If a layout cannot hold the floor solvably, genesis discards it and continues the same map stream (7 of 3000 seeds needed one retry). Characters, facts and quests carry an optional content `key`. `CONTENT_VERSION = intake-m2.0`; replay fixture regenerated as `replay_v3.json` (153 entries; the autopilot beats the boss). Fixed a pre-existing pathfinding bug: `step_toward_adjacent` could target a cell occupied by another character and oscillate forever.
  - **Reordered from slice 5:** removing the preparation gate made the floor-package machinery dead, so it went now rather than later: the `floor_prep`, `opening` and reserved v2.0 purposes, their prompts and schema snapshots, the `prepare_floor` / `request_affordance` / `place_clue` / `introduce_character` / `add_secret` / `open_thread` intents, `CharacterSpec`, the package rules, `FloorNotPrepared`, the floor-gate dialog and the v2.0 contracts module. The paid smoke and playthrough tests compile against the authored floor but were not run. Still left for slice 5: the dialogue purpose and prompt, threads, `CommitFact`, the `simulation` module and the floor-specific config knobs.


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

## Slice 6: playthrough and report
- Extend the autopilot to finish the floor via dialogue, side quest and boss. Add a manual TUI playthrough with the network off.
- Write `docs/M2_REPORT.md` and an ADR for the content format.

