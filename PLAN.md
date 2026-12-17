# PLAN.md — Dungeon404

Status: v2.0 design specification; M0 implemented 2026-12-17 (see docs/M0_REPORT.md). Revised 2026-12-17.

## Vision
A native terminal RPG with tactical turn-based combat, exploration, equipment, skills, factions, absurd humour and a dynamically generated campaign. Humanity is trapped in a corporate entertainment dungeon; its administration is unreliable, but the game rules are not. Players can fight, negotiate, investigate and exploit legal or environmental rules. Decisions have persistent consequences. Each campaign may develop a different plot, not merely select a different authored branch.

## Design pillars
Mechanical depth first; meaningful agency; original satire; coherent long-term mysteries; bounded generative narrative; native distribution. Death/reload policy is provisional (normal saves in MVP). No mandatory online call per turn. Full dynamic story requires an LLM; a mock provider supports development and replay.

## Roadmap
| Milestone | Deliverable | Acceptance gate |
|---|---|---|
| M0 | Workspace, domain contracts, mock provider, SQLite journal, basic TUI | Native build; replay fixture; dependency boundaries; no credentials required |
| M1 | Tiny playable dungeon and real OpenAI integration | Move, fight, talk, save; generated floor cast and quest accepted via typed validation; stable NPC identity; outage does not corrupt save |
| M2 | Narrative memory, character lifecycle and bounded world simulation | Two factions, five initial NPCs, on-demand NPC, promotion, independent intentions, persistent secrets and twists; three divergent recorded test campaigns |
| M3 | RPG depth | Equipment, four provisional classes, skills, status effects, negotiation, reward budgets and quest solvability |
| M4 | First complete floor | 30–60 minute playable arc with setup, escalation and resolution; no authored branch tree; human playtest |
| M5 | Multi-floor campaign | Delayed consequences, returning NPCs, closure of major threads, long-run eval and save migrations |
| M6 | Distribution | Linux/macOS/Windows CI builds, user configuration, documentation, cost controls and terminal compatibility |

## MVP scope
One small map with rooms, doors, hazards and exit; player and five NPCs; two factions; three enemy archetypes; ten items; basic melee/ranged combat, inventory, XP and dialogue. Three reusable quest primitives: retrieve, investigate, negotiate (combat optional). One major mystery, two open threads maximum initially. One director call per significant beat, not per action. Aim for 30–60 minutes; expand only after narrative quality is demonstrated.

## Architecture and content
See docs/ARCHITECTURE.md for authority and transactions; docs/NARRATIVE.md for story memory and generation; docs/WORLD_BIBLE.md for original setting; docs/OPENAI.md for model routing and API; docs/TESTING.md for gates. Keep the engine reusable but do not build a generic framework before the first playable floor.

## Non-goals
Multiplayer, graphics engine, voice, unrestricted tool-using agents, full offline narrative parity, procedurally generated arbitrary mechanics, model fine-tuning, vector DB, and monetization are out of MVP scope.

## Open decisions
Final game title, class balance, death policy, campaign length, commercial licensing and distribution model, model quality thresholds after playtests. API costs and model access must be checked before release.

## v2.0 implementation limits
M0 establishes typed boundaries and fixtures only. M1 validates floor preparation and stable character profiles with real API. M2 adds promotion, knowledge-filtered dialogue, bounded NPC/faction actions and boss foreshadowing. M4 evaluates a complete floor with a supported resolution. Do not implement continuous agents, full companion management or off-floor economy before playtests. See docs/CHARACTERS.md, docs/WORLD_SIMULATION.md and docs/GENERATION.md for contracts. A campaign seed controls mechanics, not fresh LLM output; compare recorded journals for replay.
