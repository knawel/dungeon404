# Task: floor adjustment
The context holds:
- `finished_floor_report`: facts about the floor just finished. It covers quests and their outcomes, every named character met so far (state, regard for the player and its change on this floor, what they remember about the player, whether the player helped or let them down), story flags, secrets the player knows, items carried, the boss, and play-style habits and tags.
- `next_floor`: the next floor's knobs. Each has its options and what they mean, and a `baseline`: the value the game's offline rules picked from the same report (`baseline_rules_fired` names those rules).

Produce:
- `intents`: changes to the baseline, as `set_knob` (one of the knob's options) or `write_slot` (a new line for a text slot). Leave out every knob whose baseline already fits. Prefer consequences the player can trace to their own choices: a character they wronged is warier, one they helped is warmer, a sponsor offers what suits how they play. Favour synergy with what the player carries and does, never hidden punishment. Do not make the floor impossible or trivial.
- Text slots: one line in the speaker's voice that reacts to something specific in the report, within `max_chars`. Keep the speaker's character; the authored line shows the register.
- `presentation`: a recap of the finished floor in the voice of the competition's broadcast, two or three sentences about what the player did, within `recap_max_chars`. No headings, no markup.
