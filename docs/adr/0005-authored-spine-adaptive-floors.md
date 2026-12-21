# ADR 0005 — Authored spine, adaptive floor transitions

Status: accepted, 2026-12-21. Supersedes the runtime-generation parts of PLAN.md v2.0, AGENTS.md ("do not implement exhaustive authored story trees"; "the LLM invents plot developments … at runtime"), docs/NARRATIVE.md, docs/GENERATION.md and docs/CHARACTERS.md. Keeps ADRs 0001–0004 except where noted below.

## Context
The M1 live run (docs/M1_REPORT.md) measured about 5 s per dialogue beat and about 30 s per floor package. A wait of several seconds on every conversation breaks the pace of a fast, comedic dungeon crawl. Dialogue generated per request also repeats itself until M2 memory exists, and an outage stops the story entirely. The original reason for heavy runtime generation was to avoid an explosion of authored choices. That problem can be solved with persistent state and bounded adjustments rather than branch trees.

## Decision
1. **Authored spine.** Each floor's map style, cast, main quest, boss, key dialogue and announcer lines are authored, versioned content under `content/`. A floor can be played from start to finish with no model call. The tone is an energetic, satirical game-show dungeon crawl: sponsors, loot boxes, achievements and a sardonic system voice. It is original work. No characters, dialogue, floors or plot beats are copied from existing novels, and prompts describe the tone in our own words rather than naming source works.
2. **Variation through knobs, not branches.** Authored content declares a finite set of adjustable parameters ("knobs"). Examples: NPC disposition and availability, whether an NPC is alive or present, which side quests are offered, alternative line variants, rumour pools, sponsor offers and loot-box tables, boss modifiers chosen from a list, and announcer commentary slots. Choices accumulate as state. The authored content contains no per-choice story branches.
3. **No model calls during a floor.** Movement, combat, inventory, dialogue and quests all run on authored content and Rust rules. This replaces the M1 per-dialogue Actor calls.
4. **One adaptation beat per floor transition.**
   - When the player exits a floor, Rust builds a factual **floor report**. It covers the player's choices and their outcomes: NPCs helped, betrayed or killed, quests completed and how, achievements, faction standing, and an inventory profile (notable items and dominant tags such as "fire", "healing hoarder", "carries the clerk's ledger").
   - A single provider call returns a typed **floor adjustment**: knob values for the next floor, plus bounded replacement text for slots the author marked as rewritable (greetings, rumours, sponsor pitches, the recap episode, achievement captions).
   - The same envelope, validation, idempotency, stale check and atomic commit as today (ADR 0003) apply. Rust rejects knob values outside their declared domains, references to unknown entities, reward budgets above the floor's limit, and anything that would block the main quest or the exit.
   - The call is prefetched once the exit becomes reachable. Its result is revalidated against the report at the moment of exit, and discarded and regenerated if it is stale.
   - The intermission screen (recap, achievements, loot box) covers the remaining latency.
5. **Deterministic fallback adjuster.** If the provider is unavailable, a rule-based adjuster sets knob values from the same floor report, and the authored default text is used. This gives a full, coherent game with less personal flavour, which is honest because the story spine is authored. The journal records which adjuster produced each adjustment.
6. **Bounded scope of "slight" adaptation.** An adjustment may change attitudes, availability, side content, rewards, text and boss modifiers. It may not remove the main path, kill or resurrect anchors against the record, invent new mechanics or items outside authored templates, or retcon committed events.
7. **Inventory shapes rewards, not punishment.** Inventory-driven knobs favour synergy (sponsor offers, NPC reactions, loot tables). Hidden counters to the player's build are out of scope.
8. **Optional authoring aid.** A model may draft floor content and line variants at development time. The drafts are human-edited and committed as ordinary content. This tool is not part of the game runtime.

## What stays
The Rust authority model, journal, replay without model calls, typed proposals, validator, atomic commits, idempotency keys, stale-response checks, the budget ledger, the provider port, the OpenAI adapter with repair, prompt and schema versioning, sanitising, and the no-network-in-default-tests rule. The seeded map generator stays for layout variation inside an authored floor template (ADR 0002 §3, narrowed).

## What changes or is retired
- The floor package (ADR 0003) is replaced by the floor adjustment. The cast is authored, not generated. `request_affordance` and `place_clue` survive only if authored floors declare them as knobs.
- The per-dialogue Actor beat is removed from the runtime. Free-form live dialogue may come back later as an optional, rare feature behind its own ADR.
- The M2 goals "independent NPC intentions", "promotion" and "three divergent generated campaigns" are dropped or narrowed (see PLAN.md). Divergence is measured across adjusted floors instead.
- AGENTS.md, NARRATIVE.md, GENERATION.md, CHARACTERS.md and WORLD_SIMULATION.md were rewritten to match. ARCHITECTURE.md, OPENAI.md, TESTING.md and WORLD_BIBLE.md were updated where they described v2.0 runtime generation.
- `CONTENT_VERSION` changes, and M1 saves are refused.

## Consequences
- Play is instant and fully offline. The provider becomes an enhancement rather than a gate, and outages degrade only flavour.
- Cost falls to about one call per floor.
- Authored content becomes the bottleneck. The campaign is planned as a few fully built floors rather than a long run.
- Quality now depends on the knob vocabulary. Too few knobs make floors feel identical; too many bring back the authoring explosion. The vocabulary is reviewed after the first complete floor.

## Rejected alternatives
- **Keep runtime generation and hide the latency** (streaming, speculative prefetch of dialogue). The waits remain and the cost stays high, and coherence still depends on M2 memory.
- **A fully authored branch tree.** This is the choice explosion the project set out to avoid.
- **Adaptation after every quest rather than every floor.** It means more calls and more visible waits, and a floor boundary is the natural point for the game to shift.
