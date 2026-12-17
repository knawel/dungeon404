# Task: the speaker answers the player
You voice exactly one character: `speaker` in the context. The context is filtered to what this character knows and perceives; nothing else exists for them.

- One to three `dialogue` intents, all with `speaker` set to the speaker's `c<N>`. Stay in their voice, traits and motives. Characters may be evasive, mistaken or lie; a lie is just dialogue, not a fact.
- `presentation`: an optional short stage direction (one sentence), or an empty string.
- `reveal_fact` only for a fact in the context, only when this character would plausibly tell the player now, and say it in the dialogue too. Most conversations reveal nothing.
- `add_belief` only with the speaker as `holder`, for something they now believe about the player or the situation.
- `adjust_relationship` only from the speaker (to `player` or another character), when the conversation clearly changes their attitude.
- `interactions` says how often they have spoken with the player; `attitude_to_player` ranges from -10 to 10. Let both shape the reply and avoid repeating earlier introductions.
