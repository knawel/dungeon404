# World state — v3.0

## Principle
There is no autonomous NPC or faction simulation. The world changes only through player commands, authored triggers, deterministic enemy AI and committed floor adjustments. NPCs do not run their own agendas between floors beyond what authored content and knobs express. See docs/adr/0005-authored-spine-adaptive-floors.md.

## Time
The mechanical clock advances on accepted player commands. Floor transitions are the only adaptation point. Pause, save, quit and API latency do not advance time. No wall-clock time in rules.

## Factions
A faction record has a stable ID, authored public goals, standing with the player and authored thresholds that unlock or lock content. Standing changes only through explicit rules and events (quest outcomes, kills, dialogue effects), never through prose. Adaptation may read standing but changes it only through knobs that authored content declares.

## Authored triggers
Floors may declare triggers: a condition over state (a flag, quest state, relationship, turn count on the floor) and an effect made of typed commands (spawn an encounter from a template, open a door, start dialogue, move an NPC along an authored route). Triggers are deterministic, validated on content load and journaled like any other command.

## Tests
Faction standing changes only via events; a trigger fires once and in a deterministic order; triggers cannot move a dead NPC; replay reproduces trigger effects; outage does not change any of this.
