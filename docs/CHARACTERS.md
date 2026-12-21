# Characters — v3.0

## Tiers
| Tier | Source | Lifetime |
|---|---|---|
| Central figure (announcer, administrators, recurring faction leads) | Authored | Campaign |
| Floor NPC and boss | Authored per floor | Campaign (state persists) |
| Generic enemy | Deterministic template | Encounter; meaningful consequences persist |

All named characters are authored. Adaptation cannot create characters. Tier is narrative importance, not combat power. A boss is not guaranteed to be hostile or to require combat.

## Data contract
- Stable `CharacterId`, faction, tier, lifecycle status (alive, dead, missing), home floor and location.
- Authored profile: name, species, appearance, voice notes, public and private motive, secrets, and the dialogue tree ID.
- Mechanics: level, stats, inventory, abilities and AI policy from templates.
- Dynamic state, as journal events: relationship to the player (and to other named characters where authored), memories of player actions, obligations, goal status, injuries, and the current disposition and presence knobs.
- Death is canonical. No resurrection unless a supported rule and an explicit event permit it. Missing is not dead. Returning NPCs keep their ID and history.

## Recurring characters
A character may appear on several floors. Their later dialogue reads their memories through conditions. Adaptation may set their disposition and presence and fill marked text slots, but never rewrites their profile or history.

## Bosses
Each boss has an authored encounter archetype, a list of allowed modifiers, at least one clue placed earlier on the floor, and alternative resolutions where mechanically supported. Adaptation picks a modifier from the list only.

## Player character
The player chooses a supported class, species and stats. Free-text background is untrusted flavour with no mechanical effect. The game never dictates the player's thoughts or irreversible actions.

## MVP acceptance
Five NPCs per floor, two of them recurring across floors. Tests: identity and state persist across save/load and floors; dead characters stay dead and cannot be set present by an adjustment; dialogue conditions read memories correctly; disposition knobs change available dialogue; knowledge isolation between characters.
