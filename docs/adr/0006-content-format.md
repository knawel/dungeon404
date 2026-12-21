# ADR 0006 — Authored content format

Status: accepted, 2026-12-21 (records what M2 built). Builds on ADR 0005.

## Context
ADR 0005 moved the story spine into authored content: floors, cast, quests, dialogue, the boss and the knobs that adaptation may set. The engine must load that content deterministically, reject mistakes before play, and replay old journals against the content they were played with. AGENTS.md allows TOML or JSON and requires validation on load and a `CONTENT_VERSION`. The open M2 question "TOML or JSON?" was answered with the proposed default, TOML.

## Decision
1. **TOML, one tree under `content/`.** `world/factions.toml`; `mechanics/rules.toml`, `archetypes.toml`, `items.toml`; one folder per floor with `floor.toml` (layout bounds, boss, cast, secrets, clues, quests), `dialogue.toml` (one tree per cast member) and `knobs.toml`. Each file's header documents its format. TOML was chosen over JSON because writers edit it by hand: comments, multi-line strings and arrays of tables (`[[tree.node.choice]]`) keep dialogue readable, and diffs stay small.
2. **Embedded, parsed once, in the domain.** The files are compiled into the binary with `include_str!` and parsed on first use into a static `Catalog` (`OnceLock`). The domain does no file IO, so a binary always plays and replays the content it was built with. The runtime never writes content. Mods or hot reload are out of scope.
3. **Strict parsing, then validation.** Every struct denies unknown fields. Validation runs on load and stops at the first issue, naming the file (parse errors) or the owner, kind and key. It checks:
   - duplicate keys and broken references (archetypes, factions, items, rooms, characters, quests, secrets, flags, memories, knobs);
   - semantic rules (the exit pass is a non-quest key, the floor enemy and the boss are hostile, boss modifiers are bounded);
   - dialogue: reachable nodes, an unconditional fallback start, flags and memories that are read are also set somewhere, only a quest's giver starts or completes it, every quest can be started, item gifts happen once, and text is printable and bounded;
   - knobs: finite domains with defaults, one knob per aspect, and nothing a knob can do may block the main quest or the exit (no presence knob or hostile option for the main-quest giver, no side-quest knob on the main quest, rooms every layout has).

   Solvability on a generated map is checked at genesis: a layout that cannot hold the floor reachably is discarded.
4. **String keys, typed at the edge.** Content refers to things by stable string keys (`clerk`, `audit_ledger`, `supervisor`). Genesis turns them into typed IDs, and the world keeps the content key on characters, facts and quests. Flags and memory tags are free-form strings checked by validation. That is enough for one floor; floors that read earlier floors' state (M3/M5) should revisit it.
5. **Versioning.**
   - `CONTENT_VERSION` (`intake-m2.3` at the end of M2) is stored with each campaign, and replay refuses a mismatch.
   - `content/MANIFEST` pins the version and a hash per file. A test fails when a file changes without the manifest being regenerated (`DUNGEON404_UPDATE_FIXTURES=1`), so any change to content is a deliberate version decision.
   - Bump the version for any change that alters genesis or the events play produces, and regenerate the replay fixture. Dialogue text counts, because events carry the lines shown and replay compares them.
6. **Model-drafted content is ordinary content.** A model may draft content at development time, but only human-reviewed files are committed (AGENTS.md). Content carries no prompts. The floor adjustment (M3) reads knob declarations and text slots from the same catalogue.

## Consequences
- Content mistakes are start-up errors (and test failures in CI), not mid-game surprises. The cost is a strict format that writers must follow, fixed one error at a time.
- One binary plays exactly one content version. Old saves need the binary they were made with, until a migration story exists (not before M6).
- Adding a floor means adding a folder and registering it. A multi-floor catalogue (floor order, per-floor versions) is M3 work.
- Hashing every file makes harmless edits visible in review, which is intended.
