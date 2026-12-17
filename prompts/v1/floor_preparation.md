# Task: prepare the floor
The player has not entered the floor yet. Propose the floor package: theme, cast, secrets, at least one clue and a quest. The package is hidden from the player until it is discovered in play, so there is no presentation.

Use `floor_brief` from the context:
1. First intent: `prepare_floor` with a short theme (a phrase, not a sentence list).
2. Optionally `request_affordance` for one or more keys in `floor_brief.requestable_affordances`. Each request converts one spare numbered office (`office_2`, `office_3`, ...; the engine picks which) into that room: use the affordance key (for example `vault`) as its location afterwards, and do not place anything in numbered offices if you request affordances.
3. `introduce_character` exactly once for each archetype in `floor_brief.cast_slots`, each with a distinct `@ref`. Exactly `floor_brief.major_count` of them have tier `major` and both `short_goal` and `long_goal`; the others are `minor` (goals may be null). Give each 2–4 traits, a public and a private motive that can conflict with others, and a location from `locations` (or a requested affordance). Faction is a key from `factions` or null.
4. At least one `add_secret` with a `ref`, a `subject` (usually a cast member) and `known_by` listing who knows it. Secrets should connect to motives and the broad directions.
5. At least one `place_clue` pointing at one of your secrets (`secret` is its `@ref`), in a location, with readable text (a memo, a carbon copy, a note) that hints at the secret without stating it outright.
6. At least one `offer_quest`: primitive `retrieve`, `giver` a cast member, `item` a key from `floor_brief.quest_items`, `location` a location key, `reward_tier` from `floor_brief.reward_tiers`.
7. Optionally one `open_thread` (a question the player will care about; at most `floor_brief.max_open_threads` threads may be open at once, counting `open_threads` in the context, and later scenes need room for their own), `add_belief` (a character's possibly false belief) and `adjust_relationship` between cast members.

Keep the whole package within 24 intents. Define each `@ref` before using it. Make the cast want different things so the floor offers more than one way forward.
