# PLAN.md — Terms and Conditions

Status: proposed design; implementation not started. Working title and scope are provisional.

## 1. Vision
An original ASCII-first, turn-based narrative RPG in which humanity has been acquired by an intergalactic entertainment corporation. Survivors navigate a dungeon administered by an unstable bureaucracy. The player can fight, negotiate, investigate, craft and exploit rules. Audience reactions, faction politics and delayed consequences connect floors into a persistent campaign.

Design pillars: meaningful RPG mechanics; multiple solutions; contextual dark humour; coherent plot twists; replayability; offline-first operation. Do not adapt copyrighted characters or storylines.

## 2. Hybrid architecture — primary technical decision

```mermaid
flowchart TD
  UI[ASCII UI] --> APP[Application / turn coordinator]
  APP --> ENG[Deterministic domain engine]
  ENG --> EV[Canonical events]
  EV --> QUEST[Authored narrative rules]
  QUEST --> APP
  EV --> CTX[Bounded narrative context]
  CTX --> PORT[Narrative provider port]
  PORT --> OFF[Offline authored templates]
  PORT --> LLM[Optional LLM adapter]
  OFF --> VAL[Response validator]
  LLM --> VAL
  VAL --> UI
  VAL --> INT[Allowlisted intent proposal]
  INT --> APP
  APP --> DB[(SQLite saves and event journal)]
```

The diagram represents logical flows, not mandatory synchronous calls. Narrative rules evaluate in a bounded deterministic resolution cycle. Presentation commentary runs after commit and cannot recursively trigger turns.

| Responsibility | Authority | LLM role |
|---|---|---|
| Movement, combat, RNG | Domain engine | None |
| Inventory, XP, rewards | Domain engine | None |
| Quest transitions, factions | Authored rules + engine | Optional bounded intent proposal |
| Plot twists, secrets | Authored story graph | Presentation only |
| NPC dialogue | Authored dialogue and validated choices | Optional contextual phrasing |
| Achievements | Deterministic triggers | Cosmetic commentary |
| Audience/sponsors | Authored simulation rules | Flavour text |
| Saves and replay | Persistence + engine | None |

### 2.1 Turn lifecycle
1. UI submits a typed player command.
2. Engine validates preconditions and resolves actions, NPC turns and RNG in a stable order.
3. Authored narrative rules evaluate canonical events and schedule permitted consequences. Bound the number of chained effects; reject invalid cycles.
4. Commit state, events and RNG state atomically; render the outcome immediately.
5. Build a minimal narrative request from committed facts and permitted intents.
6. Offline provider supplies immediate text; optional asynchronous LLM may supply validated alternative commentary. Discard stale responses.
7. A proposed intent may become a displayed choice only after validation. On selection, submit a fresh engine command with current preconditions.

### 2.2 Provider interface
Define typed NarrativeRequest and NarrativeResponse contracts. Request fields: request ID, event ID, context revision, locale, known facts, recent event summaries, tone, allowed intent IDs and length budget. Response: schema version, text, optional intent ID. Providers implement generate(request); application orchestration handles deadlines, cancellation, fallback and caching. Start with one offline implementation and a fake provider. Add a configurable cloud/local adapter later.

Model output is untrusted. Strict schemas and allowlists constrain actions but cannot guarantee truthful prose. Keep plot-critical statements authored, hide undiscovered lore and never interpret generated text as facts. Replay canonical events without model calls. Record accepted generated text separately if desired for journal consistency. Offline and online modes must expose the same mechanical opportunities; the model may suggest existing choices but never create exclusive ones.

## 3. Gameplay and content design

### Core loop
Explore → encounter → choose approach → resolve tactical or social challenge → obtain consequences/rewards → develop character → unlock routes.

- Grid movement, line of sight, fog of war, action economy, melee/ranged combat, status effects and environmental interactions.
- Six provisional attributes: strength, dexterity, endurance, intelligence, charisma, luck. Define exact formulas and balance before content expansion.
- Initial classes: Unlicensed Necromancer, Compliance Officer, Applied Physicist, Freelance Barbarian. Start with two in the vertical slice; add the others after core mechanics stabilize.
- NPCs have stable identity, goals, knowledge, faction, relationship and alive/dead status. Initially use simple authored behavior and utility-based combat decisions.
- Audience popularity and sponsor rewards are explicit deterministic systems, not model judgments.
- Procedural maps use seeded generation and connectivity checks; important story locations are handcrafted or placed as validated templates.

### Branching story
Use authored quest graphs with typed predicates and effects. Store durable world flags, faction reputation and unresolved consequences. Branches may converge on the same floor while preserving different allies, enemies, prices and later quests.

Example: a goblin labour dispute can be resolved by negotiation, siding with management, supporting workers or avoiding involvement. The resolution changes faction control and later access. A subsequent floor references the recorded outcome rather than relying on model memory.

Content format: versioned JSON/TOML definitions for items, abilities, actors, encounters, quests, dialogue, achievements and floor templates. Use stable IDs and declarative predicates; no executable expressions. Validate all references at build/load time. Provide authored fallback lines for every narrative trigger.

## 4. Technical design

Proposed stack: stable Rust (edition 2024), Cargo workspace, Ratatui/Crossterm, Serde, rusqlite with bundled SQLite, rand_chacha, thiserror, tracing and proptest. Optional LLM integration uses Tokio and reqwest with rustls behind an opt-in `llm` Cargo feature. Default build is offline-only. Use a component-based entity model with explicit systems. Avoid a heavyweight ECS, web backend, vector database or multi-agent framework until a measured need exists.

Data model: EntityId, Position, Stats, Health, Inventory, Equipment, Faction, QuestState, WorldFlags, GameState, Command, DomainEvent, NarrativeRequest and NarrativeResponse. Define versioned serialization and content manifests. SQLite stores save metadata, snapshots, event journal and optional narrative cache. Use periodic snapshots plus accepted command/event records; replay from a compatible snapshot and content version. Test deterministic ordering and RNG restoration.

UI: ASCII map, status panel, combat log, dialogue choices, inventory and journal. Support keyboard navigation and a headless interface for tests. Keep terminal-specific code outside domain. Target native terminal executables on Linux, macOS and Windows; mobile and MCU ports are not initial targets.

### 4.1 Compilation and distribution
Use a Cargo workspace with domain, application, narrative, infrastructure and CLI crates. The domain has no UI, async runtime, database or HTTP dependencies. Use typed commands and private state mutation, with owned immutable narrative DTOs across async boundaries. Keep provider implementations behind a trait; the application owns deadlines and validation. Start with `cargo run` for offline development and `cargo run --features llm` for optional provider integration (expose the feature on the default CLI package). Build with `cargo build --release` and test both feature configurations. Native binaries are platform-specific; bundle content and any required runtime libraries. No Python runtime is required.

## 5. Implementation roadmap

### M0 — Repository and contracts (estimated 2–4 sessions)
- [ ] Initialize Cargo workspace, commit Cargo.lock, pin tested stable toolchain, configure fmt/clippy/test and CI. Enforce domain dependency boundaries at crate level.
- [ ] Establish domain/application/UI/provider boundaries and architecture decision record.
- [ ] Define typed commands, events, seeded RNG and content schema skeleton.
- [ ] Create headless runner and offline provider contract.

Exit: tests run locally; domain imports no infrastructure; sample command produces reproducible event.

### M1 — Deterministic playable prototype (1–2 weeks)
- [ ] ASCII rendering, input, grid, collision, FOV and seeded map.
- [ ] Turn scheduler, basic enemy AI, combat, death and victory.
- [ ] Inventory, equipment, consumables, XP and level-up.
- [ ] SQLite save/load and replay tests.

Exit: player can finish a small dungeon entirely offline; save/load preserves canonical state.

### M2 — Authored narrative vertical slice (2–4 weeks)
- [ ] Quest graph, typed conditions/effects, dialogue and journal.
- [ ] Faction reputation, persistent flags and delayed consequences.
- [ ] Two classes, one multi-solution quest, two endings and a boss encounter.
- [ ] Deterministic achievement triggers and offline administrator commentary.
- [ ] Content validation and automated branch traversal.

Exit: at least two distinct routes to an ending; prior choices demonstrably change a later encounter. No LLM required.

### M3 — Hybrid narrative director (1–2 weeks)
- [ ] Context builder, strict response schema and intent validation.
- [ ] Fake provider, one optional external/local adapter and configuration.
- [ ] Asynchronous requests, timeout, fallback, stale-response rejection, cache and budgets.
- [ ] Tests for malformed output, injection, unauthorized intents and unavailable network.
- [ ] Compare offline and online canonical replay hashes for identical commands.

Exit: generated commentary improves presentation without changing rules; disabling the provider mid-game does not interrupt progression. No model-only choices.

### M4 — First-floor content and polish (3–6 weeks)
- [ ] Expand toward four classes, 15 enemy types, 50 items, 30 achievements, 10 NPCs and three factions.
- [ ] Three meaningful plot twists and three endings; target 2–4 hours of play.
- [ ] Balance combat, alternative solutions, narrative pacing and UI accessibility.
- [ ] Build native release binaries for Linux, macOS and Windows on appropriate CI runners. Bundle default content (embedded or versioned files), document terminal requirements and test clean installs. Verify runtime dependencies; do not assume fully static linking.

Exit: complete first-floor campaign, all endings reachable offline, no known critical progression blockers.

### M5 — Campaign expansion (future)
Multiple floors, inter-floor consequences, companions, richer faction simulation, crafting and sponsors. Expand only after playtesting confirms the first floor is enjoyable. Consider mod support and additional providers later.

## 6. Verification and quality gates

| Gate | Acceptance criterion |
|---|---|
| Determinism | Same seed, content version and commands yield identical canonical state hashes |
| Offline parity | Every critical quest, reward and ending available without network |
| Authority | Invalid or unauthorized model intent cannot mutate state |
| Resilience | Timeout, malformed response or provider outage falls back without blocking turns |
| Persistence | Save/load and compatible replay reproduce state; failed migration preserves original |
| Narrative | Required quest nodes reachable; authored secrets not exposed in model context |
| Performance | Measure turn latency and memory on reference hardware; no synchronous model calls in turn loop |
| Playability | Manual playtests cover combat, negotiation, alternate endings and failure recovery |

Use unit, integration, property-based where useful, headless end-to-end and content tests. Track model latency, token usage, fallback rate and rejected intents without storing sensitive raw prompts by default. Assess generated dialogue manually for coherence, variety and tone; automated validation alone is insufficient.

## 7. Risks and scope controls
- Branch explosion: converge story locations while preserving state; budget branches per quest.
- Model hallucinations: authored critical facts, minimal context, noncanonical generated prose and explicit choices.
- Cost and latency: offline default, optional providers, bounded requests and cache; do not call a model on every movement.
- Procedural incoherence: handcrafted narrative landmarks and seeded validated maps.
- Content workload: finish one excellent floor before expanding; prioritize meaningful interactions over item counts.
- Save compatibility: version schemas/content and document migration policy.
- Intellectual property: original universe, names, art and prose; verify third-party asset and dependency licenses before release.

## 8. Decisions to confirm
The working title, Rust/Ratatui stack, native terminal target, turn-based combat, class roster and milestone estimates are proposed defaults, not user-approved commitments. Choose provider(s), distribution/license strategy, target OS and final tone during implementation. Do not block M0 on these unless a decision changes the core architecture.

Estimated schedule: prototype in weeks, polished first floor in roughly 2–4 months of part-time work depending on content and testing; deeper campaign potentially 6–12+ months. These are planning estimates, not delivery commitments.

## 9. Immediate next task
Implement M0 and a headless deterministic movement/combat scenario. Demonstrate that the same accepted commands produce the same state with the offline provider, a fake LLM provider and no narrative provider. Only then add UI and richer content.
