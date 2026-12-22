# Task: floor adjustment
The context holds:
- `player_class`: who the player signed on as and their signature skill (null if they never chose).
- `finished_floor_report`: facts about the floor just finished. It covers quests and their outcomes, every named character met so far (state, regard for the player and its change on this floor, what they remember about the player, whether the player helped or let them down), story flags, secrets the player knows, items carried and worn, credits, achievements, the boss (defeated, or talked into standing down), and play-style habits, skill use, statuses suffered and tags.
- `next_floor`: the next floor's knobs. Each has its options and what they mean, and a `baseline`: the value the game's offline rules picked from the same report (`baseline_rules_fired` names those rules). `sponsor_offer` picks the item the sponsor stand features for this player; `loot_bias` picks which table their free loot box rolls on; the player sees both.
- `next_floor.reward_budget`: `fixed` points plus the `reward_points` of the option in force on every knob that has them must not exceed `cap`. A proposal over it is rejected, baseline values included in the sum.

Produce:
- `intents`: changes to the baseline, as `set_knob` (one of the knob's options) or `write_slot` (a new line for a text slot). Leave out every knob whose baseline already fits. Prefer consequences the player can trace to their own choices: a character they wronged is warier, one they helped is warmer, a sponsor offers what suits how they play. For sponsor offers and loot, favour synergy: something that strengthens the class, gear and habits the player already has, or fills an empty slot. Never pick something to counter them, and never punish in secret. Do not make the floor impossible or trivial.
- Text slots: one line in the speaker's voice that reacts to something specific in the report, within `max_chars`. Keep the speaker's character; the authored line shows the register.
- `presentation`: a recap of the finished floor in the voice of the competition's broadcast, two or three sentences about what the player did, within `recap_max_chars`. No headings, no markup.
