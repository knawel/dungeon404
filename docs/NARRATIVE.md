# Generative narrative design

Do not author branching quest trees. Author rules, motives, affordances and broad arcs. The director proposes the next few beats, not a fixed future. Replan when player actions invalidate assumptions. A planned twist is tentative until accepted; a committed hidden fact is canonical even before revelation.

## Roles (logical prompts, not autonomous agents)
Director: plans escalation, foreshadowing, reversals and closure at major milestones. Game Master: generates immediate encounters and achievable quests. Actor: dialogue using only NPC knowledge and voice. Administrator: contextual achievements and satire, never mechanical rewards. Editor: checks continuity, summarizes and flags contradictions; cannot overwrite canon. Start with Director/GM combined and Actor/Administrator combined; split only after evaluation.

## Memory and context
Store immutable facts with IDs, provenance event, visibility, subject and scope. Store beliefs separately (may be false), player discoveries separately, NPC commitments and relationships, open threads with stakes, clues, last touch and resolution conditions. Track narrative phase, tension, joke history and unresolved promises. Retrieve by current entities, location, active quests and linked threads; include relevant hidden facts only for director/editor. Actor receives knowledge-filtered view. Summaries are derived and never replace facts. Start with SQL indexes and recency; no embeddings required. Context budget: target 4k input tokens per call, prioritize canon and constraints over prose history; fail safely if essential context cannot fit.

## Pacing
Floor arcs: introduction, complication, escalation, reversal, resolution. Not mandatory event order; track pressure and unresolved questions. Limit new threads while old ones remain open. Every major twist must connect to an established motive or clue; avoid retroactive contradictions, arbitrary rescues and endless cliffhangers. Provide multiple mechanically distinct solutions where plausible. Player can ignore a quest, fail, negotiate or leave; do not force predetermined outcomes. Track consequences rather than branching scripts.

## Example proposal (illustrative, schema to be implemented)
```json
{"schema_version":1,"request_id":"r42","base_revision":18,"presentation":"The clerk slides a sealed envelope across the desk.","intents":[{"type":"offer_quest","primitive":"retrieve","giver_id":"npc_clerk","target_template":"sealed_report","location_id":"archive","reward_tier":"standard"}],"thread_updates":[{"type":"open","temporary_id":"missing_report","stakes":"A faction's audit may expose fraud"}]}
```
Validator checks giver alive, target and location valid or constructible, reachable route, reward tier allowed, no duplicate quest, thread budget, and no secret leakage. Engine creates IDs, chooses stats and rewards. Reject whole proposal if invalid. The final schema should use discriminated variants, explicit required fields and bounded arrays; no free-form mutation payloads.

## Tone
Original dry bureaucratic satire, absurd achievements, occasional sincere character moments. Humour should react to actual actions, not repeat stock insults. Avoid copying a living author's distinctive wording or existing characters. Keep dialogue concise for terminal UI. Do not reveal hidden facts in achievements. No automatic jokes on every turn.

## Character-driven development
Prepare major cast and boss motives before floor entry; generate minor NPCs on demand and persist their identity. Director selects developments based on actual goals, faction conflict and player choices. Promote recurring minor NPCs by adding compatible depth, not replacing their biography. Boss clues depend on committed hidden facts; encounter outcomes remain open. Independent NPC intentions use WORLD_SIMULATION.md; dialogue uses knowledge-filtered CHARACTERS.md profiles. GENERATION.md defines timing and ownership. Never use a future planned twist as a canonical fact.
