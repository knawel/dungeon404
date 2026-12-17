# Hybrid architecture

```mermaid
flowchart TD
 UI[Ratatui UI] --> APP[Application coordinator]
 APP --> D[Deterministic domain]
 D --> J[(SQLite event journal and snapshots)]
 J --> C[Context builder]
 C --> P[Provider port]
 P --> O[OpenAI Responses API]
 O --> V[Schema and semantic validator]
 V --> APP
 APP --> UI
```

Workspace dependency direction: domain has no internal dependencies; narrative depends on domain contracts; application depends on domain and narrative; infrastructure implements application ports; cli wires them together. Use a single executable. Domain mutation is private and accessible only through validated commands. Infrastructure must not bypass domain invariants.

## Two clocks
Mechanical turns advance on accepted player commands. Narrative beats occur at dialogue, room discoveries, faction changes, quest milestones and floor transitions. Neither API latency nor wall time advances game time. Background generation may propose future content but cannot commit it until its preconditions hold.

## Transaction protocol
1. Resolve player command using explicit RNG; commit mechanical events and state revision atomically.
2. Select a narrative trigger and construct bounded immutable context at revision R; assign request ID and purpose.
3. Call provider asynchronously outside transaction. Ordinary mechanics continue unless a meaningful story decision requires a response.
4. Parse strict schema, reject unknown fields, enforce lengths and references. Check permissions, world constraints, reachability, budget and player agency. Semantic consistency beyond machine checks is imperfect; use editor review for major twists.
5. Recheck revision and relevant preconditions; discard stale proposal or regenerate once. Translate intents into typed domain commands. Commit all effects, canon and presentation together or none. Deduplicate request ID.
6. Render accepted result; retain exact accepted text and event payload. Rejected proposals cannot leak into canon or player-facing story.

## Contracts
`PlayerCommand`, `DomainEvent`, `NarrativeRequest`, `NarrativeProposal`, `ValidatedProposal`, `WorldRevision`, `ProviderError`. Use a finite set of intent variants: introduce NPC from archetype, create quest from primitive, add secret, reveal fact, adjust relationship within rules, schedule encounter, resolve thread, dialogue only. Engine allocates IDs and stats. Use temporary references within proposals; resolve atomically. No arbitrary SQL, scripts or numeric reward overrides. Player choices map to typed actions, with explicit confirmation for irreversible actions. Free-text player intent may be interpreted by model but never auto-executed without validation and confirmation.

## Persistence
SQLite tables: campaigns, snapshots, events (sequence, type, version, payload), narrative_requests (request ID, revision, status, model, prompt/schema version, usage), accepted_proposals, facts, beliefs, threads, relationships, quests. Derived indexes can be rebuilt from journal. Snapshot and events share transaction; schema migrations and backup before migration. Persist RNG algorithm/version/state, content version and accepted generated text. Replay uses recorded events and commands, not fresh model inference. Canonical serialization and state hashes test determinism. Never store credentials. Raw rejected prompts/responses off by default; optional redacted debug traces.

## Failure handling
Timeout, refusal, malformed or impossible output: no mutation; retry boundedly or defer. Outage allows ordinary mechanics and existing quests; gate new story beats with retry/save/quit, never fabricate success. Mock provider for tests; optional local adapter later. Cancel requests on campaign switch; terminal stays responsive. Cap pending requests and avoid recursive narrative triggers.

## Character lifecycle and world simulation
Narrative orchestration owns preparation and context, not state mutation. Application coordinates `CampaignPreparation`, `FloorPreparation`, `CharacterProposal`, `PromotionProposal`, `NpcIntentBatch` and `ScheduledIntent` contracts (names provisional). Domain validates supported archetypes, identity, knowledge, resources and mechanics; infrastructure persists accepted events. Extend the finite intent variants with profile creation/extension, goal updates and bounded scheduling. Store character profiles, goal states, faction resources, scheduled intentions and knowledge provenance as projections of the journal. Floor preparation commits a validated map/cast package atomically; scheduled execution rechecks prerequisites. See CHARACTERS.md, WORLD_SIMULATION.md and GENERATION.md. No separate simulation service or agent framework.

## M0 implementation notes
Contracts map to code as follows: `PlayerCommand`, `DomainEvent` and `WorldRevision` are in `dungeon404-domain`; `NarrativeRequest`, `NarrativeProposal`, `ValidatedProposal` and `ProviderError` are in `dungeon404-narrative`; the ports and the `GameSession` coordinator are in `dungeon404-application`. Validated proposals become a `NarrativeBatch` of finite `NarrativeCommand`s that commits atomically as one revision. Replay re-executes journaled commands; event application is private to the domain. See docs/adr/0001-m0-foundations.md for M0 decisions and deviations (synchronous provider port, snapshot-held projections).
