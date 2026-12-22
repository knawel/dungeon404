# Content and adaptation strategy — v3.0

## Ownership and timing
| Content | When | Authority |
|---|---|---|
| Lore, tone, rules, factions | Development | Authored |
| Floors: layout template, cast, quests, boss, dialogue, knobs | Development (model drafts allowed, human-reviewed) | Authored |
| Map variation and encounter placement inside a template | Floor entry | Seeded engine |
| Generic enemies, loot rolls, stats | Spawn / reward | Engine |
| Knob values and text slots for the next floor | Floor transition | Model proposal or fallback adjuster; Rust validation |
| Recap episode | Floor transition | Model or authored default |

## Adaptation lifecycle
1. When the exit becomes reachable, the application builds a provisional floor report and starts the adaptation request (prefetch), with an idempotency key per floor transition.
2. On exit, the final report is built. If it differs from the provisional one in a way that matters to the adjustment, the prefetched result is revalidated, and if needed discarded and requested again.
3. The adjustment is validated and committed atomically together with the floor transition. If the provider fails, retries are exhausted or the budget is spent, the fallback adjuster's result is committed instead; the player is never blocked.
4. Once the floor is committed, the intermission shows the recap, achievements and what changed, then the sponsor stand (shop and loot box) of the floor just entered. The stand closes with the floor's first turn. It comes after the transition so that shopping never makes a prefetched adjustment stale.

Replay never calls the model; accepted adjustments and their text are stored in the journal.

## Development-time drafting
A model may draft dialogue, line variants, rumours and achievements while authoring. Drafts are edited by a human and committed as ordinary content files. This tool is not part of the game binary and has no access to saves.

## Content organization
`content/world/` lore and factions; `content/floors/<floor>/` layout template, cast, dialogue, quests, boss and knobs; `content/mechanics/` classes, abilities, items, enemies and loot tables. Versioned TOML or JSON, validated on load. Prompts and JSON schemas are versioned separately in `prompts/`.

## Acceptance
Content validation rejects broken references, unreachable exits and unsolvable main quests. Defaults alone produce a playable floor. Model and fallback adjustments are idempotent per transition. An invalid adjustment leaves state unchanged. The same journal reproduces the same floors. Two playthroughs with different choices produce visibly different next floors, with both the model and the fallback adjuster. Use mock fixtures before paid evaluation.
