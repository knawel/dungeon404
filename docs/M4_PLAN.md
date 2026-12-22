# M4 plan: RPG depth

Gate (PLAN.md): equipment, four provisional classes, skills, status effects, negotiation, a sponsor and loot-box economy with reward budgets, and knobs driven by inventory. Same workflow as before: commit each slice straight to main, with all four checks green. All mechanics are authored TOML in `content/mechanics/` and deterministic Rust. No new model calls.

## Progress
- Slice 1: done (all four checks green, 146 tests plus 2 ignored paid tests). Gear:
  - **Item kinds:** `weapon { die, attack }` (replaces the base damage die), `armor { armor }` and `trinket { attack | armor }` (one point). Each kind is worn in one `Slot`. Content validation bounds them (die 4|6|8|10|12, attack 0..2, armor 1..3, a trinket gives exactly one point, gear is never a quest target).
  - **Content:** five pieces. Intake has the letter opener (d6 +1) and the padded cardigan (+1 armor). The Showroom has the crowd-control baton (d8), the sponsor-branded vest (+2 armor) and the lucky lanyard (+1 attack).
  - **Domain:**
    - Worn gear stays in the inventory with `Item::equipped`.
    - `Equip` takes off whatever is in the slot first. `Unequip` refuses an item that is not worn. `Drop` and `Give` take worn gear off first.
    - Events `ItemEquipped` and `ItemUnequipped`. Gear takes a turn to put on, like using an item.
    - `World::player_stats()` derives attack, armor and damage die from base stats plus worn gear, and combat uses it. Base stats are untouched, which leaves room for classes in slice 2.
    - Worn gear comes along to the next floor.
  - **Report:** inventory kinds include `weapon`, `armor` and `trinket`. Which items are worn is slice 6.
  - **TUI:** `e` then a slot number wears or takes off an item. The side panel shows attack, armor and damage, and marks worn items.
  - **Autopilot:**
    - wears gear that beats what is worn (weapons by expected damage against armor 2, other gear by bonus points);
    - makes room when the inventory is full, dropping a read note, then a curio, then gear it isn't wearing, off the target's cell.

    The first cut of the letter opener (d4 +2) dealt less expected damage than bare hands; it is now d6 +1.
  - **Balance** over seeds 1–200 with the fallback rules:

    | Persona | Finish | Die on floor 1 | Die on floor 2 |
    |---|---|---|---|
    | Loyal | 168 (was 158) | 17 (was 29) | 15 (was 13) |
    | Whistleblower | 149 (was 150) | 17 (was 29) | 34 (was 21) |

    Floor 2 got harder for the whistleblower. That is left for slice 2's per-class balance pass.
  - **Versions:** `CONTENT_VERSION = campaign-m4.1`, `RULESET_VERSION = 5`, and the fixture was regenerated.
  - **Tests:**
    - `domain/tests/equipment.rs`: derived stats, only carried gear can be worn, dropping and giving take gear off, gear carries over and is replaced in its slot;
    - the catalog test `gear_is_bounded`.
- Slice 2: done (all four checks green, 152 tests plus 2 ignored paid tests). Classes:
  - **Content:** `content/mechanics/classes.toml` has four provisional classes, each with base stats, a pitch line and a starting kit:

    | Class | HP | Attack | Armor | Kit |
    |---|---|---|---|---|
    | Brawler | 22 | +2 | 1 | taped fists (d8) |
    | Fixer | 20 | +3 | 1 | multitool (d6 +1), ration bar |
    | Grifter | 18 | +4 | 0 | counterfeit staff badge (+1 armor), ration bar |
    | Medic | 22 | +2 | 1 | two first-aid kits, ration bar |

    Validation checks unique keys, bounded stats, a printable pitch of at most 80 characters, and that kit items exist, are not keys or quest items, and leave room in the inventory. Signature skills come with slice 3.
  - **Domain:**
    - `PlayerCommand::ChooseClass { class }` is valid only before the first move on floor 1, and only once. It takes no game time.
    - `ClassChosen { class, kit }` sets the base stats, fills HP, and adds the kit to the inventory, wearing the first piece of gear for each slot.
    - The choice is a journaled command, so replay needs no change to the database schema.
    - A campaign that never chooses plays with the `rules.toml` base stats; older tests and tools keep working. `Player::class` records the choice.
  - **TUI:** a new campaign opens on a sign-on screen (1–4) listing each class's stats and kit, with what each kit item adds. The log line reads "You sign on as a Grifter. Kit: …".
  - **`demo --class KEY`:** the default is brawler, and the class is chosen before the autopilot runs.
  - **Autopilot:**
    - `fetch` loops until the target itself is carried. `PickUp` takes the first item on a cell, and a full brawler once walked to the exit holding the wrong item from the pass's cell.
    - The pass uses `fetch`.
    - `make_room` may drop the smallest heal as a last resort.
  - **Balance** over seeds 1–200 with the fallback rules, finishers per class (loyal / whistleblower), target band 70–90%:

    | Class | Finish (loyal / whistleblower) |
    |---|---|
    | Brawler | 177 / 167 |
    | Fixer | 176 / 168 |
    | Grifter | 152 / 140 |
    | Medic | 180 / 167 |
    | Classless | 168 / 149 |

    - The first cut was out of band: Brawler at 24 HP and +3 finished 191 / 188; Medic at 20 HP finished 160 / 148.
    - **The whistleblower's extra deaths on floor 2 are not the mascot.** Both personas meet the same modifiers (87 armored, 96 plain, classless). Whistleblowers die more against both (21 vs 9 armored, 13 vs 6 plain). The most likely cause is the first-aid kit that a grateful Prisk gives on the loyal route only. That is a consequence of the floor-1 choice, and is kept.
  - **Versions:** `CONTENT_VERSION = campaign-m4.2`. `RULESET_VERSION` stays 5 (unreleased within M4), and the fixture was regenerated (classless).
  - **Tests:**
    - `domain/tests/classes.rs`: stats and kit for every class, worn kit gear, derived stats, one choice before anything else, kit IDs;
    - the catalog test `classes_are_checked`;
    - `every_class_gets_through` (ten seeds per class, replayed);
    - `demo` refuses an unknown class.
- Slice 3: done (all four checks green, 161 tests plus 2 ignored paid tests). Skills and statuses:
  - **Content:**
    - `content/mechanics/skills.toml` gives each skill a cooldown in turns, a target (`self`, or `foe`: an adjacent hostile for the player, the player for an enemy) and effects from a closed list: damage (never misses), heal, a status on self or foe, push.
    - Validation bounds them. A self-targeted skill may only heal and set the user's statuses. Class and archetype references must exist, and only hostile archetypes may have skills.
    - "Reveal" from the plan was dropped: the map has no fog of war, so there is nothing to reveal.
  - **Signature skills:**
    - Brawler, Haymaker: d8, cooldown 12.
    - Fixer, Overclock: hyped and shielded for 4 turns, cooldown 6.
    - Grifter, Cheap shot: d4, bleeding 2 and exposed 3, cooldown 7.
    - Medic, Patch up: heal 4, cooldown 12.
  - **Enemy skills:**
    - Supervisor Unit 7, Formal write-up: d4 and exposed 2, cooldown 6.
    - Fizzwick, Confetti cannon: d4 and stunned 1, cooldown 8.
    - Promo drone, Flashbulb: d4 and exposed 2, cooldown 6.
  - **Statuses** (`StatusKind`): stunned, bleeding, shielded, hyped and exposed, with magnitudes in `rules.toml [statuses]` (bleeding 1 per turn, ±2). They live on the player and on characters (`Mechanics::statuses`, `skill_ready`).
    - Every status ticks once at the end of each turn the player takes (`StatusTicked`, with bleeding damage) and expires at 0 (`StatusExpired`). Re-applying keeps the longer duration.
    - A stunned enemy skips its action. A stunned player can only `Wait`, and anything else is refused with `Stunned`.
    - Hyped, shielded and exposed enter `player_stats()` and the characters' combat stats.
    - A new floor clears the player's statuses. A hostile that bleeds out counts as the player's kill.
  - **Domain:**
    - `PlayerCommand::UseSkill { target }` takes the turn and checks the class, cooldown, target kind, hostility and adjacency.
    - Events: `SkillUsed { by, skill, target, ready_at }`, `SkillDamage`, `Healed`, `StatusApplied`, `StatusTicked`, `StatusExpired`. A push reuses `PlayerMoved` and `CharacterMoved`.
    - Hostiles use their skill instead of attacking when adjacent and ready.
    - The attack aftermath (defeat, death, XP) is shared as `check_down`.
  - **TUI:**
    - `s` uses the skill, on the first adjacent hostile for a foe skill.
    - The side panel shows the skill and its cooldown, the player's statuses, and each hostile's statuses next to its HP.
    - The sign-on screen shows each class's skill.
  - **Autopilot:**
    - waits out a stun;
    - heals with its skill when low before using items;
    - uses a foe skill, or a self skill that doesn't heal, whenever it is next to a hostile and the skill is ready.
  - **Balance** over seeds 1–200 (loyal / whistleblower), finishers:

    | Class | Finish |
    |---|---|
    | Classless | 161 / 143 |
    | Brawler | 183 / 172 |
    | Fixer | 154 / 143 |
    | Grifter | 178 / 157 |
    | Medic | 178 / 170 |

    The loyal Brawler, at 91.5%, sits just above the 70–90% band.
    - The first cut was far off: stuns and heals made Brawler, Medic and Grifter near-certain (193–200).
    - Making the boss skills hit hard swung the other way: classless fell to 121 / 100.
    - **Enemy skills that only moved or debuffed the player made bosses weaker.** A push costs the boss its next turn walking back. So every enemy skill now deals damage.
    - Class changes: Fixer to 22 HP, Brawler to 20 HP, Medic back to 20 HP.
  - **Versions:** `RULESET_VERSION = 6`, `CONTENT_VERSION = campaign-m4.3`, and the fixture was regenerated.
  - **Tests:**
    - `domain/tests/skills.rs`:
      - a self skill's statuses tick and expire, and the cooldown counts down;
      - a heal never overfills;
      - target checks (no class, missing target, friendly, not adjacent, unwanted target);
      - a foe skill's damage, bleed and exposure on the boss;
      - a stunned player can only wait;
      - bleeding and exposed;
      - the boss uses its skill;
      - a property test (24 cases): random moves, waits and skills keep HP and status durations in range and replay to the same state hash.
    - The catalog test `skills_are_checked`.
- Slice 4: done (all four checks green). Negotiation:
  - **Checks:** a dialogue choice may carry a `check`: d20 on a new `talk` RNG stream, plus the speaker's regard (capped ±3), plus authored modifiers whose conditions hold (secrets known, items carried, class via the new `class = "key"` condition, flags, memories), against a difficulty.
    - Outcomes are success, optional partial (within 4 below) and fail. Each is a list of ordinary effects and a next node.
    - The exact odds come from the same function that resolves the roll. The TUI shows them next to the choice, e.g. `[check: 35% success, 20% partial]`.
    - Checks are `once`, and `CheckRolled` is journaled.
  - **Quest primitive** `QuestPrimitive::Negotiate { with }`: a `[[quest]]` with `negotiate = "<cast key>"` and no item.
    - A successful check in that character's tree completes it (with XP); the fail outcome fails it.
    - Validation:
      - a successful check must complete it;
      - only a check in the other party's tree may complete it;
      - the giver cannot be the other party;
      - the main quest is never a negotiation.
    - A side quest whose giver or other party starts absent or hostile (by a knob) is not placed. `QuestOffered.item` is now optional.
  - **Floor 1:** Holloway Pike's `transfer`: get Prisk to stamp his ninth transfer request. Difficulty 14.
    - Modifiers: her secret known +5, her ledger in hand +3, grifter +3, she remembers you were rude −2.
    - Success: stamped. Partial: stamped under protest, regard −2. Fail: denied, the quest fails.
  - **Floor 2:** Dani Ferreira's `spotlight`: get Bettina Gloss to feature Dani. Difficulty 15.
    - Modifiers: the rigging secret +5, grifter +3, Dani's Intake exposé aired +2, you delivered Gloss's demo unit +2, the rigging exposé aired −4.
  - **De-escalation:** Fizzwick, the floor-2 boss, can be talked to while hostile through a `hostile = true` entry node. "The cameras are off, Fizzwick" is a check at difficulty 17.
    - Modifiers: rigging secret +4, foam finger +3, grifter +3, rigging exposé +2.
    - Success (`stand_down`): Fizzwick stops fighting, its statuses clear, it no longer guards the exit, it gives no XP, and it sets `fizzwick_on_break`.
    - Partial: Fizzwick is exposed for 3 turns. Fail: Fizzwick is hyped for 3 turns.
    - A hostile without such an entry node still refuses to talk (Pike after being mocked).
  - **Autopilot:** scores a check by its success outcome. It takes the negotiate quests and goes to the other party to roll.
  - **Balance:** the sweep over seeds 1–200 is unchanged from slice 3. Checks roll on their own stream and change nothing combat reads, so fights play out the same. The autopilot never talks to the boss.
  - **Report:** the floor report is unchanged. A stood-down boss shows as `defeated: false` with the `fizzwick_on_break` flag. A report field for it waits for REPORT_VERSION 2 in slice 6.
  - **Versions:** `RULESET_VERSION = 7`, `CONTENT_VERSION = campaign-m4.4`, and the fixture was regenerated.
  - **Tests:**
    - `domain/tests/negotiation.rs` (6):
      - the quest's shape;
      - shown odds match the roll and the quest outcome;
      - leverage, class and regard raise the odds (bonus 12 → 95%);
      - determinism;
      - a hostile without a hostile entry node will not talk;
      - the mascot stands down, or is exposed or hyped, across seeds, and the check is once.
    - Catalog `negotiation_is_checked`.
    - A TUI render test of the odds label.
- Slice 5: done (all four checks green). Economy:
  - **Credits** (`Player::credits`, event `CreditsGained`): quests pay by tier (`rules.toml [credits]`: 10, 20, 40), hostile archetypes carry a `credits` bounty, and achievements pay their own amount. Credits carry over between floors.
  - **Achievements:** `[[achievement]]` in `floor.toml`, with the same conditions as the fallback rules. They are awarded on `Descend` from the final floor report (`AchievementEarned`). Validation refuses conditions on regard or on secrets not known, because an achievement is shown to the player. Five on Intake, four in the Showroom.
  - **Sponsor stand:** `[shop]` and `[loot_box]` of the floor being entered.
    - It opens on `EnterFloor` and closes with the floor's first turn. `Buy { offer }` and `OpenLootBox` take no game time.
    - It comes after the transition, not before, for two reasons: shopping cannot make a prefetched adjustment stale, and slice 6 can let the adjustment choose the stand's stock.
    - One of each offer. A purchase needs room in the pockets; a loot prize lands at the player's feet if there is none.
    - Loot chances are whole percentages that add up to 100, shown before opening, and rolled as a d100 on a new `loot` RNG stream.
  - **Reward budget:** one cap per floor, in points (1 XP = 1 credit = 1 point of item `value`).
    - It counts the worst case: quest XP and credits, bounties, achievements, the item each knob picks (once per choice that hands it over), the shop's whole stock and the best loot prize. Kill XP, loose items and authored gifts are the floor's fixed design and stay outside.
    - Content validation requires the defaults and everything the fallback rules can set to fit. `KnobSet::check` refuses any other set over the cap, so model validation, the dry run and `EnterFloor` all do.
    - Budgets are now 180 (Intake) and 260 (Showroom).
  - **TUI:** credits in the status panel. The intermission lists achievements, then the stand opens as a second page (`1`-`9` buy, `o` opens the box, Enter starts the floor, `b` reopens the stand until the first turn). A game reloaded at the stand shows it again.
  - **Autopilot:** opens the box, buys gear that beats what is worn, then healing, keeping three pockets free.
  - **Balance** over seeds 1-200 (loyal / whistleblower), finishers. The stand alone put the loyal Brawler at 186 and the loyal Medic at 184, above the 70-90% band, so Fizzwick went from 20 to 23 HP:

    | Class | Finish |
    |---|---|
    | Classless | 165 / 157 |
    | Brawler | 179 / 174 |
    | Fixer | 158 / 145 |
    | Grifter | 169 / 161 |
    | Medic | 175 / 159 |

  - **Report:** unchanged. Credits and achievements join it in slice 6 (REPORT_VERSION 2).
  - **Versions:** `RULESET_VERSION = 8`, `CONTENT_VERSION = campaign-m4.5`, and the fixture was regenerated.
  - **Tests:** `domain/tests/economy.rs` (5), catalog `the_economy_is_checked` and `a_knob_set_over_the_reward_budget_is_refused`, a TUI render test of the stand, and a check over the 40 autopilot seeds that what each floor paid fits its budget.
- Slice 6: done (all four checks green, 182 tests plus 2 ignored paid tests). Build-aware knobs, report v2 and prompt set v3:
  - **Knob kinds:** `sponsor_offer` picks one of `[[shop.featured]]`, sold last at the stand and marked "picked for you". `loot_bias` picks `none` or one of `[[loot_box.bias]]`, each a complete table with a line saying why. Both count against the reward budget per option.
  - **Showroom:** the autographed bat moved to the featured list, next to three new items: the prop breastplate (+2 armor), the encore pin (+1 attack) and the field surgery kit (heals 12). Loot biases: medical, souvenirs and backstage (no rule picks backstage; it is there for the model).
  - **Fallback rules** (5 new, 17 in total): the grifter is offered accuracy, the medic medicine, anyone without armor a breastplate; `small_talk` earns souvenirs, `battered` medicine.
  - **Report v2:** class, worn gear, skill uses, harmful statuses suffered, credits, achievements and `boss.stood_down`. `damage_taken` now counts skill and bleeding damage. Achievements due on leaving are listed from the start, so `Descend` does not make a prefetch stale.
  - **Rule conditions:** `class`, `wearing`, `not_wearing` and `achievement` (not allowed inside an achievement).
  - **Model side:** prompt set v3 and schema version 3. The context gains the class, item effects, loot tables, and the budget's cap, fixed part and points per option.
  - **Versions:** `RULESET_VERSION = 9`, `CONTENT_VERSION = campaign-m4.6`, `REPORT_VERSION = 2`; fixture and manifests regenerated.
  - **Balance** (1000 seeds) and findings: docs/M4_REPORT.md. Decisions: ADR 0008.
  - **Paid live test:** run once on 2026-12-22, accepted first time, $0.0148 (docs/M4_REPORT.md).
  - **Not run:** a manual TUI run.

## Slice 1: equipment
- Item kinds `weapon` (damage die, attack bonus), `armor` (armor value) and `trinket` (a small modifier), each with a slot.
- Commands `Equip` and `Unequip`. A player's stats are derived: base stats plus class plus gear. Bump `RULESET_VERSION` and regenerate the replay fixture.
- Place a few pieces of gear on both floors. The TUI shows equipped items and `e` equips.

## Slice 2: classes and character creation
- Four provisional classes in `classes.toml`, each with base stats, starting kit and one signature skill. Working names: Brawler, Fixer, Grifter, Medic; the names are open.
- A new-campaign screen to choose a class, journaled in genesis (`Command::Genesis` or a first `ChooseClass`). The autopilot plays each class.
- Balance sweep: 200 seeds per class, with a target band for deaths per floor.

## Slice 3: skills and status effects
- Skills: an active ability with a cooldown in turns, a target rule and an effect from a closed list (damage, heal, apply status, push, reveal).
- Status effects: `stunned`, `bleeding`, `shielded`, `hyped` and `exposed`, each with a duration and a tick effect, on the player and on enemies.
- Bosses and some enemies get one authored skill. Property tests: statuses expire, ticks never underflow HP, and replay stays deterministic.

## Slice 4: negotiation
- A quest primitive `negotiate`: a dialogue check against the character's regard, the player's class or skill, items they carry and the flags they know (secrets as leverage).
- Outcomes are authored dialogue nodes (success, partial, fail). The roll comes from the explicit RNG stream and is shown as odds, never hidden.
- One negotiate quest on each existing floor, and a way to talk past or de-escalate one hostile encounter.

## Slice 5: economy, sponsors and loot boxes
- A currency (sponsor credits) from quests, kills and achievements; a sponsor shop at the intermission; a loot box rolled from authored loot tables with displayed odds.
- Reward budgets enforced per floor in the domain: quest rewards, the shop, loot and knob-granted items all count against `reward_budget`. Validation and the dry run reject anything over it.
- Achievements: authored, earned by rules on the floor report, shown in the intermission. They never reveal hidden facts.

## Slice 6: inventory-driven knobs, report and adaptation
- Knob kinds `sponsor_offer` and `loot_bias` choose from authored lists that favour synergy with what the player carries and their class, never hidden counters.
- The floor report gains class, equipment, skills used, statuses suffered, credits and achievements (REPORT_VERSION 2); new fallback rules and the prompt set v3 and schema v3 to match.
- Rebuild the validator tests for the new knob kinds (reward budget exceeded, item outside its list), and the paid live test again with your go-ahead.
- M4 report and an ADR on classes, statuses and the economy; a manual TUI run.

## Open questions (defaults in brackets)
- Class names and fantasy [the four working names above, game-show roles rather than fantasy classes].
- Death policy [unchanged: death ends the run; revisit in M5].
- Currency persistence [credits carry over between floors and are spent only in the intermission shop].
- Loot-box tone [satirical but fair: odds always shown, no pity timers, no real-money anything].
