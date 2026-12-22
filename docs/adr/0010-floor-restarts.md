# ADR 0010 — Starting a floor again after a defeat

Status: accepted, 2026-12-22 (M5 slice 4).

## Context
A defeat ended the campaign. Over four floors that loses an hour of play to one bad fight, and playtesters would rarely see the later floors. The M5 plan decided that a defeated player may start the current floor again and that the ending mentions it. The journal is append-only and replays by re-executing commands, so the restart must be a command like any other.

## Decision
1. **`Command::RestartFloor`**, accepted only after a defeat, emits `FloorRestarted` and puts the world back as it was when the floor was entered: at the intermission, with the stand open, or before the class is picked on floor 1. There is no limit on restarts.
2. **The world keeps that state itself** (`World::checkpoint`), taken when a floor is built. The domain needs no journal access, and replay and snapshots work unchanged.
3. **Four things do not go back:** the revision, the used request IDs, the restart count, and the combat dice, so repeating the same moves does not lose the same fight. Loot and negotiation dice do go back: dying is not a way to roll them again.
4. **The floor stays as it was set up.** Its knob values are kept and no model is asked again. An adjustment already prefetched for the next floor is dropped.
5. **The finale is derived, not stored** (`World::finale`). It is a pure function of the state and `content/endings.toml`.

## Consequences
- The saved state holds a second state, so snapshots and hashing cost about twice as much.
- `UpgradeStep`s run on the checkpoint too. A step may assume it sees one whole state.
- A floor entered before ruleset 11 has no checkpoint and cannot be started again; the game says so. The next floor can.
- If later content changes the endings, a finished save shows the new text.
