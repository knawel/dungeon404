# Content generation strategy — v2.0

## Ownership and timing
| Content | When | Authority |
|---|---|---|
| Lore, tone, rules, broad arcs | Development | Authored versioned content |
| Campaign secrets and central cast | New campaign | LLM proposal + validation |
| Floor theme, local cast, boss, clues | Floor preparation | Hybrid |
| Map and encounter placement | Floor preparation | Seeded engine; LLM requests supported affordances |
| Minor NPCs | Discovery / interaction | Hybrid |
| Generic enemies, loot, stats | Spawn / reward | Engine |
| Quests, dialogue, twists | Meaningful narrative triggers | Hybrid |
| NPC intentions | Narrative beats | LLM proposal; engine resolution |
| Ending | Eligible resolution beat | Hybrid; engine-supported conditions |

## Lifecycle and commitments
Authored content is immutable within a campaign version. At initialization commit campaign-specific hidden facts, central character anchors and initial faction state. Floor preparation creates a feasible map and cast in a bounded batch: director proposes requirements, engine constructs/validates map and supported encounter templates, director may repair once. Commit floor package atomically before revealing clues or entering. No mandatory full-campaign plot tree. Future plans remain tentative; committed secrets are canonical. Prefetch next floor only when useful; discard or revalidate stale packages.

On demand, generate a character or quest only when a trigger requires it. Use stable IDs and idempotency keys; retries cannot create duplicates. Persist exact accepted text, model/prompt/schema versions and events. Replay never regenerates content. Reject contradictions, unsupported mechanics, impossible paths, excess reward budgets and unauthorized revelations. Never expose uncommitted text. If generation fails, retry within budget, defer or offer save/quit at required gates.

## Content organization (planned, not implemented)
`content/world/` lore and factions; `content/characters/` central anchors, NPC and boss archetypes; `content/mechanics/` species, classes, abilities, items; `content/narrative/` directions, constraints and tone. TOML or JSON versioned data validated on load. Do not create large content libraries before M1. Prompts and JSON schemas are versioned separately from game content. LLM cannot write files or executable mechanics.

## Generation quality
Prepare only enough future content to support foreshadowing and coherent choices. Major twists need established causes and clues; no forced outcomes or arbitrary retcons. Keep at most two active major threads in MVP. Use meaningful distinct solutions where supported. Character generation and floor preparation use primary creative model; summaries may use cheaper model only after factual preservation evaluation. No model call for ordinary combat or movement.

## Acceptance
Campaign initialization and floor preparation are idempotent; same accepted journal reproduces cast and map; two campaigns can differ without violating lore; boss clue precedes encounter; on-demand character persists; no impossible quest accepted; invalid floor package leaves previous state intact. Use mock fixtures before paid evaluation.
