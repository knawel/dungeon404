# PLAN.md — Dungeon404

Status: v3.0 design specification, 2026-12-21. Replaces the v2.0 runtime-generation design; see docs/adr/0005-authored-spine-adaptive-floors.md. M0–M4 are implemented (docs/M0_REPORT.md to docs/M4_REPORT.md).

## Vision
A native terminal RPG with tactical turn-based combat, exploration, loot and absurd humour. Humanity has been enrolled in a corporate, televised dungeon. Its administration is unreliable, but the game rules are not. Each floor is a hand-made adventure with a cast, a main quest and a boss. Between floors the show adapts to you: NPCs remember what you did, sponsors pitch to your build, the recap mocks your choices, and the next floor shifts within authored limits. Play is instant during a floor. The LLM works only at floor transitions.

## Design pillars
- Fun and pace first: no waiting during a floor.
- An authored spine with meaningful variation.
- Consequences that persist as state, not as branch trees.
- Original game-show satire: no copied characters, dialogue, floors or plots from existing works.
- Rust is the authority over all mechanics and canon. Model output is untrusted data, validated before it is committed.
- Fully playable offline. The provider adds personal flavour and never gates progress.

## Core loop
1. Play an authored floor: explore, fight, talk through authored dialogue, take quests, and collect loot.
2. Reach the exit. Rust builds a factual floor report: choices, quest outcomes, relationships, achievements and an inventory profile.
3. Adaptation: one provider call, prefetched once the exit becomes reachable, proposes a typed floor adjustment. The adjustment sets values for the knobs the next floor declares and fills rewritable text slots. Rust validates it and commits it atomically. If the provider is unavailable, a deterministic fallback adjuster runs instead.
4. Intermission: recap episode, achievements, sponsor offers and a loot box. Then the next floor, with its adjustments applied.

## Roadmap
| Milestone | Deliverable | Acceptance gate |
|---|---|---|
| M0 ✔ | Workspace, domain contracts, mock provider, SQLite journal, basic TUI | Native build; replay fixture; dependency boundaries |
| M1 ✔ | Small playable dungeon and real OpenAI integration | Move, fight, talk, save; typed validation of model output; outage does not corrupt the save (manual TUI run outstanding) |
| M2 ✔ | Authored content pipeline and first offline floor | Versioned `content/` format validated on load. Authored cast, dialogue trees with conditions, quests, items and boss. Knob declarations. One floor playable from start to finish with no provider. Per-dialogue model calls removed. (manual TUI run outstanding) |
| M3 ✔ | Floor transition adaptation | Floor report, floor-adjustment schema and validator, prefetch with staleness revalidation, fallback adjuster, intermission screen. Two floors in which the choices on floor 1 visibly change floor 2. Replay works without model calls. (manual TUI run outstanding) |
| M4 ✔ | RPG depth | Equipment, four provisional classes, skills, status effects, negotiation, sponsor and loot-box economy with reward budgets, inventory-driven synergy knobs. (paid live test of prompt set v3 and manual TUI run outstanding) |
| M5 | Short campaign | Three to four complete floors with recurring NPCs and delayed consequences, a closing finale, a human playtest of 1–3 hours, and save migrations |
| M6 | Distribution | Linux/macOS/Windows CI builds, user configuration, documentation, cost controls and terminal compatibility |

## MVP scope (M2–M3)
- Two authored floors, each a seeded layout inside an authored template, with rooms, doors, hazards and an exit.
- Five NPCs per floor (two recurring across floors), two factions, three enemy archetypes, about fifteen items, and one boss per floor.
- Basic melee and ranged combat, inventory, XP, authored dialogue and achievements.
- Quest primitives: retrieve, investigate and negotiate (retrieve and negotiate implemented). Combat is optional.
- Adaptation knobs, roughly ten per floor: NPC disposition and availability, side-quest offers, line variants, rumour pool, sponsor offers, loot table bias, boss modifier and announcer slots.
- One model call per floor transition. No model calls during a floor.

## Limits on adaptation
An adjustment may change attitudes, availability, side content, rewards, text in slots marked rewritable, and boss modifiers chosen from authored lists. It may not:
- block the main quest or the exit;
- contradict committed events or bring the dead back;
- invent mechanics, items or abilities outside authored templates;
- exceed the floor's reward budget.

Inventory-driven knobs favour synergy over hidden counters.

## Architecture and content
- docs/ARCHITECTURE.md: authority and transactions.
- docs/WORLD_BIBLE.md: original setting.
- docs/OPENAI.md: model routing and the API.
- docs/TESTING.md: gates.
- docs/NARRATIVE.md: authored floors, knobs, floor report and adjustment.
- docs/GENERATION.md: content ownership and the adaptation lifecycle.
- docs/CHARACTERS.md and docs/WORLD_SIMULATION.md: characters and world state.

M1 code for the v2.0 floor package and per-dialogue calls is removed or adapted in M2–M3. Content lives in `content/` as TOML or JSON, versioned and validated on load. Prompts and schemas are versioned separately. A model may draft content at development time, but drafts are edited by a human and committed as ordinary content. Keep the engine reusable, but do not build a generic framework before the second floor works.

## Non-goals
Multiplayer, a graphics engine, voice, live LLM dialogue during play, per-turn or per-dialogue inference, runtime generation of a new plot, unrestricted tool-using agents, procedurally generated arbitrary mechanics, model fine-tuning, a vector DB and monetization.

## Open decisions
- Final game title, class balance, death policy and the number of floors in the first campaign.
- The size of the knob vocabulary (to be reviewed after the first complete floor).
- Whether rare, optional free-form dialogue returns after M5 (it would need its own ADR).
- Commercial licensing and the distribution model.
- API costs and model access must be checked before release.
