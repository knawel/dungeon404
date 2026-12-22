# ADR 0008 — Classes, statuses, the economy and build-aware knobs

Status: accepted, 2026-12-22 (records what M4 built). Builds on ADR 0005, 0006 and 0007.

## Context
M4 adds RPG depth to two authored floors: gear, classes, skills, statuses, negotiation, credits, a sponsor stand and loot boxes. AGENTS.md sets the limits. Rust owns every rule, content is authored and validated, nothing is hidden from the player that would make the show unfair, and adaptation favours synergy and stays inside reward budgets. The questions were how a build is represented, what the adjuster may do with it, and how to stop rewards from running away.

## Decision
1. **Stats are derived, never edited.** `World::player_stats()` is the class's base stats plus worn gear plus statuses. Gear stays in the inventory with a flag. Taking off an item or losing a status cannot leave a stale bonus behind.
2. **A class is a journaled command.** `ChooseClass` is valid once, before the first move. A campaign may go without one. This needed no database change, and replay treats it like any other command.
3. **Skills and statuses are closed lists.** Content composes damage, heal, status and push effects and five statuses, all with bounded numbers. New behaviour needs Rust, not a cleverer TOML file.
4. **Rolls the player bets on show their odds.** Negotiation checks and loot boxes compute the displayed odds from the data that resolves the roll. Each uses its own RNG stream (`talk`, `loot`), so they do not disturb combat.
5. **The stand opens after the transition.** It belongs to the floor being entered and closes on that floor's first turn. Shopping therefore cannot make a prefetched adjustment stale, and the adjustment can choose what is on sale.
6. **One reward budget in points.** 1 XP = 1 credit = 1 point of item `value`. The budget counts the worst case: quests, bounties, achievements, gifts picked by knobs, the whole shop and the best loot prize. Content validation requires the defaults and everything the rules can set to fit. `KnobSet::check` refuses any other set over the cap.
7. **The adjuster picks from authored lists.** `sponsor_offer` chooses the stand's featured offer from `[[shop.featured]]`; `loot_bias` chooses the loot table from `[[loot_box.bias]]`. It cannot set prices, chances or items. The context gives the model each option's points, the fixed part and the cap, so it can stay inside the budget.
8. **Synergy, in the open.** The fallback rules read the class, the worn gear and the habits, and only add to them. The player sees the featured offer marked "picked for you", the reason for a biased box, and its exact odds.
9. **The report states what leaving pays.** Achievements are awarded on `Descend`, after the prefetch was sent. Reported naively, credits and achievements would change at that moment and every prefetch would be stale. Report v2 includes the achievements that are due and their credits from the start, and `Descend` awards exactly those the report lists. Achievements may not read other achievements, so there is no order of evaluation to get wrong.

## Consequences
- Report v2, prompt set v3 and schema version 3 go together. Saves from earlier M4 builds do not replay under the new rules; save migrations are M5 work.
- Earning an achievement or credits after the exit opens makes a prefetch stale, which is correct: the adjuster reads them.
- The budget is conservative. Nobody buys the whole shop and wins the best prize, so real payouts stay well below the cap, and an option can be refused although the player could never collect it all.
- A new reward knob must be added to the reward table in `content/economy.rs`, or it escapes the budget.
- Balance is measured with a scripted player. It says whether numbers are out of line, not whether they are fun.
