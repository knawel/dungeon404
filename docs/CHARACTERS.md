# Character lifecycle — v2.0

## Authority and tiers
| Tier | Creation | Required profile | Lifetime |
|---|---|---|---|
| Central figure | Authored anchor; campaign initialization fills permitted gaps | Full motives, limits, secrets, relationships | Campaign |
| Major NPC / boss | Floor preparation, before clues or encounter | Full profile, goals, capabilities, clue and encounter affordances | Campaign |
| Minor NPC | On demand before first interaction | Identity, role, voice, immediate motive, knowledge | Persistent after introduction |
| Generic enemy | Seeded mechanical template | Species, stats, equipment, AI policy | Encounter; persist meaningful consequences |

Tier is narrative importance, not combat power. A central figure may be weak; a generic enemy may be dangerous. Authored anchors cannot be contradicted. Generated characters are committed once, not recreated per conversation. A floor boss is not guaranteed to be hostile or require combat.

## Data contract (conceptual; implement minimal typed subset first)
- `CharacterId`, `ArchetypeId`, `FactionId`, `LocationId`, tier, lifecycle status (alive, dead, missing), profile revision.
- Identity: name, species, appearance, background facts, voice, authored anchors. Stable once committed; corrections require explicit canonical events, not overwritten prose.
- Psychology: 2–4 stable traits, core values, fears, public motive, private motive, boundaries, short and long goals. Optional bounded trait scores are presentation aids, not required psychological simulation.
- Mechanics: engine-derived level, stats, inventory, abilities, resistances, position, action policy. LLM proposes supported archetype and flavor; never assigns unrestricted power or rewards.
- Dynamic state: injuries, resources, relationships, obligations, beliefs, memories, goal status. Facts and beliefs have provenance, visibility and event references; a false belief is not a world fact.
- Death is canonical. No resurrection unless a supported rule and explicit event permit it. Missing is not dead. Returning NPCs reuse IDs and recorded history.

## Generation and promotion
Generate a batch of major profiles and relationship edges during floor preparation. Validate uniqueness, faction membership, location, resource and ability references, and lore compatibility before commit. Minor NPC generation is triggered by discovery or meaningful interaction; generic combat needs no inference. If unavailable, use an existing committed NPC or defer introduction; do not silently fabricate a major profile.

Promotion triggers: repeated meaningful interactions, rescue, betrayal, promises, quest participation, faction significance. Use simple event counters and explicit director requests; do not require a fixed score. Promotion adds compatible depth to the existing profile, never rewrites established facts or grants free stats. Demotion reduces context priority, not persistence. NPCs may become allies, rivals or companions without predetermined arcs.

## Agency and evolution
Each major NPC has a goal and a feasible next action or explicit idle state. At narrative beats the director may propose bounded actions (travel, negotiate, investigate, transfer owned resources, communicate). Rust checks location, time, knowledge, permissions and costs. Resolve using normal rules; NPCs may fail. Personality changes require a causal event and bounded update, not arbitrary regeneration. Relationships are directional and may be asymmetric. Dialogue can deceive but cannot implicitly transfer items or reveal unknown facts as knowledge.

## Bosses and companions
Prepare boss identity, motives, supported encounter archetype and at least one discoverable clue before the encounter. Provide alternative resolutions where mechanically feasible; do not guarantee all bosses can be negotiated with. Secrets needed for twists must be committed before clues that depend on them. Do not invent a new combat ability at runtime; select and parameterize supported primitives within balance bounds. Companions retain goals and may refuse, leave or disagree; MVP supports allied NPCs without full companion inventory UI.

## Player character
Player chooses supported class/species/stats and optional background. Free text is untrusted flavor; proposed background facts require confirmation and validation, never free mechanical advantages. Player controls their own decisions; director cannot dictate thoughts or irreversible actions.

## MVP acceptance
Five initial NPCs, at least one major encounter, one on-demand minor NPC and one promotion fixture. Test repeated dialogue identity, death persistence, knowledge isolation, goal failure, bounded personality changes and promotion preserving facts. Full social simulation and trait tuning are deferred.
