# Narrative design — v3.0

The story is authored. Each floor has a hand-made main quest, cast, boss and dialogue. Choices do not select branches; they change state (relationships, quest outcomes, deaths, inventory), and authored content reads that state through conditions and knobs. Between floors one adaptation beat personalises the next floor within the limits the author declared. See docs/adr/0005-authored-spine-adaptive-floors.md.

## Authored floor
A floor contains:
- a layout template (fixed rooms plus seeded variation from the `map_gen` stream), an exit condition and hazards;
- a cast of named characters with profiles, dialogue trees and quests;
- a main quest that is always completable, and optional side quests;
- a boss with an encounter archetype, a list of allowed modifiers and at least one discoverable clue before the encounter; with `guards_exit = true` the exit stays sealed while the boss lives (Intake's Supervisor does);
- announcer lines, achievements and loot tables;
- a knob declaration (see below).

Dialogue is a tree of nodes with conditions (flags, relationships, quest state, items carried, knob values) and effects (typed commands such as give item, start quest, change relationship). Lines can have alternative variants and rewritable slots. Effects are validated on content load, and they run through the same domain commands as everything else. The format is documented at the top of `content/floors/intake/dialogue.toml`. A choice is offered only when its conditions hold and every effect can apply, so a committed choice never half-applies. Choosing takes no game time; the open conversation is part of the saved state. Characters remember what the player did to them as journaled memory tags (set by dialogue, and `received:<item>` on a hand-over), and conditions read them. Load-time validation also checks that every node is reachable, every flag and memory read is set somewhere, item gifts are `once`, and every authored quest can be started in conversation.

Negotiation (M4 slice 4) is a choice with a `check` instead of effects. The game rolls a d20 on its own `talk` RNG stream. To that it adds the speaker's regard for the player, capped at ±3 by `rules.toml [negotiation]`, plus the authored modifiers whose conditions hold. The modifiers are leverage: secrets known, items carried, the player's class, flags.

At or above the difficulty, the success outcome applies. Up to `partial_band` (4) below it, the partial outcome applies when one is authored. Otherwise the fail outcome applies. Each outcome is a list of ordinary effects and an optional next node.

- **Odds:** the exact odds are computed from the same function that resolves the roll and shown with the choice. The roll is journaled as `CheckRolled`.
- **Once:** a check is `once`, so it cannot be rerolled.
- **Negotiate quests:** a `[[quest]]` with `negotiate = "<cast key>"` instead of an item and room is completed by a check's success (or partial) outcome in that character's dialogue, and failed by its fail outcome. Validation requires a successful check that completes it. The main quest is never a negotiation, so the exit never hangs on a roll.
- **Investigate quests** (M5 slice 2): `investigate = "<secret key>"`. The player learns the secret (its clue is always on the floor) and tells the giver; a `complete_quest` choice in the giver's dialogue is offered only once the player knows it. Validation requires the clue, that choice, and a giver who does not already know. The task text never names the secret. The dialogue may also offer a cover-up (`fail_quest`).
- **Quest items and gifts** (M5 slice 5): a quest item changes hands only through a dialogue choice, never with the plain give command, because the choice decides what it means. A gift never hides a choice: with full pockets it is put at the player's feet.
- **Talking to hostiles:** a hostile character talks only through an entry node that requires `hostile = true`. The `stand_down` effect makes a hostile stop fighting, and a boss that stands down no longer guards the exit (but gives no kill XP). `status = ["kind", turns]` puts a status on the speaker.

## Rewards
Implemented in M4 slice 5 (`content/economy.rs` in the domain). Quests, bounties and achievements pay sponsor credits. The next floor's sponsor stand, open from entering the floor until its first turn, sells one of each offer and gives one free loot box whose exact odds are shown first. Achievements are authored in `floor.toml`, awarded on leaving from the final floor report, and may not depend on hidden facts. A floor's `reward_budget` caps the worst case of all of these plus items picked by knobs, in points (1 XP = 1 credit = 1 point of item `value`); a knob set that would exceed it is refused.

## Knobs
A knob is a named, typed parameter that an authored floor exposes to adaptation. Every knob has a finite domain and a default, and defaults alone must produce a good floor. Initial kinds:
- `disposition` of an NPC (hostile, wary, neutral, friendly, devoted);
- `presence` of a non-essential NPC (absent, present, in a named alternative room);
- `side_quest` offer (offered or not, from an authored list);
- `line_variant` choice for a marked dialogue line;
- `rumour_pool` selection;
- `sponsor_offer` and `loot_bias` from authored item templates within the floor reward budget;
- `boss_modifier` from the boss's authored list;
- `text_slot`: a bounded remark said before a node's authored line, which always follows it because the choices reply to it (ADR 0011). Default: no remark.

Main-quest givers, the exit and the boss's presence are not knobs.

Implemented in M2 (declared in `content/floors/<floor>/knobs.toml`, whose header documents the format): `disposition`, `presence`, `side_quest`, `line_variant`, `text_slot`, `item` (used by the `give_knob_item` dialogue effect) and `boss_modifier` (bonuses from the boss's authored `[[boss.modifier]]` list, bounded). M4 slice 6 added `sponsor_offer` (the stand's featured offer, from `[[shop.featured]]`) and `loot_bias` (the loot box's table, from `[[loot_box.bias]]`). `rumour_pool` waits until a floor has rumours. A `KnobSet` maps knob keys to values; keys it leaves out take their default. `KnobSet::check` refuses unknown keys, values outside the domain and bad text, listing every issue. Content validation refuses knobs that could block the main quest: no presence knob or hostile option for the main-quest giver, no presence knob for a character a secret refers to, no side-quest knob on the main quest, and presence rooms that every layout has. Dialogue conditions can read knobs (`knob = ["key", "value"]`). The floor is built with its knob set at genesis, and the world keeps the set. Until M3 journals floor adjustments, campaigns use the defaults, because replay rebuilds genesis from the seed alone.

## Floor report
When the player exits, Rust builds a factual report from the journal. It is the only input to adaptation, besides the next floor's knob declaration and the authored bible:
- quests completed, failed or ignored, and how they were resolved;
- characters helped, harmed, betrayed, killed or spared; relationship changes;
- achievements earned; faction standing;
- an inventory profile: notable items by ID and dominant item tags;
- notable player habits computed by rules (for example "avoided combat", "looted everything").

The report contains facts only, no prose interpretation.

Implemented in M3 slice 3 as `dungeon404_domain::report::FloorReport` (`World::floor_report()`, `REPORT_VERSION = 2` since M4 slice 6). It is a pure function of the world, so it can be built at any moment (a provisional report for the prefetch, the final one at the exit). `FloorReport::hash()` identifies it exactly. `FloorReport::decision_hash()` leaves out the readings that change while the player walks to an open exit (turns, current HP, whether they have left), and is the staleness key for adjustments (ADR 0007). It contains:
- the floor key and index, whether the player has left, and the turns spent on it;
- the player's class, HP, XP and credits;
- this floor's authored quests with their status (`None` when never placed);
- every authored character met in the campaign, in content order:
  - whether they are on this floor;
  - alive, hostile or dead;
  - whether the player ever talked to them;
  - their regard for the player and its change on this floor;
  - their memories of the player;
  - whether the player completed (`helped`) or failed (`let_down`) a quest of theirs;
- all flags, and the flags new on this floor;
- authored secrets by key, with their subject and whether the player knows them (never the statement);
- carried item templates with their kind, and the slot of those worn;
- achievements earned in the campaign, including those this floor pays on leaving (their credits are counted too, so leaving does not make a prefetch stale; ADR 0008);
- the boss: defeated or stood down, and the modifier it was built with;
- habit counters for the floor (attacks, kills, hostiles left standing, damage taken, items picked up and used, conversations, dialogue choices, skill uses, harmful statuses suffered);
- tags derived by fixed rules (`brawler`, `avoider`, `sociable`, `loner`, `collector`, `battered`, `snoop`, `completionist`).

The counters live in the world's `FloorLog`. They are updated as events are applied, so replay rebuilds them, and they are reset when a floor is built. The log also keeps each character's regard and the flags as they were at the start of the floor. Not yet in the report: faction standing, which does not exist yet.

## Floor adjustment
The provider returns a typed adjustment: a value for some or all knobs of the next floor, text for text slots and a short recap. Rust validates domains, references, lengths, reward budgets, main-path reachability and consistency with committed events (a dead NPC cannot be present). Invalid adjustments get one repair attempt; otherwise the fallback adjuster runs. Accepted adjustments are committed atomically before the next floor is revealed, with their source (model or fallback), model, prompt and schema version.

Implemented in M3 slice 5; docs/OPENAI.md has the schema and the validation order. The model's starting point is the fallback rules' answer (the baseline), so it adjusts the rules rather than replacing them, and it may leave any knob alone. Generated text is labelled where it is shown: the recap appears as "[Recap, model-written]", and the TUI says which adjuster set each floor up. Fallback output carries no recap and is never presented as generated.

Prefetch and the intermission (M3 slice 6, ADR 0007):
- When the exit opens (pass carried, no boss in the way), the TUI sends the adjustment request in the background.
- After `Descend`, the held answer is validated against the final report. The outcomes are:
  - used, if the decision hash is unchanged;
  - asked again, if stale;
  - the fallback, if it failed;
  - awaited if still in flight, with Esc setting the floor up offline.
- The intermission then shows:
  - the floor;
  - which adjuster set it up, and why the model's answer was not used;
  - the labelled recap;
  - "What changed" against the authored defaults (`presentation::floor_setup`). Model-written lines are marked, and attitudes are named without their direction.

## Fallback adjuster
A deterministic rule set maps report facts to knob values (for example: betrayed this NPC's ally → `wary`; carries fire items → fire-synergy sponsor offer). Text slots stay empty, so only the authored lines are said. It must always produce a valid adjustment.

Implemented in M3 slice 4. The rules live as `[[rule]]` entries in the next floor's `knobs.toml`; the file header documents the format. Each rule has a `key`, a list of `when` conditions on the report of the floor just finished, and a `set` table of knob values. The conditions cover flags, a character's memories, helped or let down, talked to, alive, hostile or dead, regard bands, the finished floor's quest outcomes, secrets known, habit tags and carried items, and since M4 the class, worn slots and achievements.

How a rule set is applied (`FloorContent::fallback(&FloorReport)`):
- start from the defaults;
- apply every rule whose conditions all hold, in file order (a later rule wins on the same knob);
- return the knob set and the keys of the rules that fired.

Content validation keeps the result valid:
- values must be in the knob's domain;
- text slots are never set by rules;
- every flag, memory, character, secret or quest referenced must exist by the end of the previous floor;
- the first floor has no rules.

`GameSession::enter_floor_with_fallback()` commits the transition with `source = fallback`. The TUI and the autopilot use it between floors, and the TUI says the floor was set up offline. The Sponsor Showroom has 17 rules:
- whether Prisk was reported, kept quiet or bribed sets her presence and disposition, Pike's presence and the host's warmth;
- Pike also returns for whoever was kind to him;
- Dani is wary after a rivalry and friendly after a shared scoop;
- Felix is friendly to a client and wary to someone who declined him;
- an ignored keycard quest withholds Ruben's;
- the `battered` tag earns a first-aid kit, the `brawler` tag earns an armored mascot, and a reported-and-exposed audit hypes it;
- the featured offer follows the build: accuracy for a grifter, medicine for a medic, armor for anyone wearing none;
- the loot box holds souvenirs for whoever earned `small_talk`, and medicine for the `battered`.

## Memory
Characters remember through journal events: what the player did to them and in front of them. Dialogue conditions query these facts. Store facts, beliefs (possibly false) and player discoveries separately. No embeddings or retrieval system is needed.

## Pacing
Floor arc: arrival, complication, escalation, boss, resolution, intermission. Delayed consequences are authored as conditions on later floors that read earlier facts, plus knobs that adaptation can set. Every reveal must be prepared by an earlier clue.

## Finale
Leaving the last floor shows the finale from `content/endings.toml`, whose header documents the format. One of five endings is chosen by whose name is on the objection (everyone, the Collective, the audience), or because the player settled or filed nothing. Then come one entry for each person the player met, a line for the player's class, a line if floors were started again after a defeat, and the sign-off. Every list is read in order and the first entry that fits is used. Validation requires a last entry that always fits, an entry for every cast member, and only flags, memories and quests that some floor can set. No model is involved, and the same state always gives the same finale.

## Tone
Original, energetic game-show satire: a sardonic system announcer, sponsors, loot boxes, absurd achievements, bureaucratic cruelty and occasional sincere moments. Humour reacts to what the player actually did. Keep lines short for a terminal. Do not copy existing characters, catchphrases or plots, and describe the tone in our own words in prompts. Achievements never reveal hidden facts.
