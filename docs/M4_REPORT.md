# M4 completion report

Date: 2026-12-22. Toolchain: rustc/cargo 1.93.1 (pinned), edition 2024. Commits 5baa1bf … slice 6 on main. Status: **gate met by automated tests and one paid live adjustment. Still open: a manual playthrough by a person** (see "Not yet run").

## Acceptance gate (PLAN.md)
| Gate | Status | Evidence |
|---|---|---|
| Equipment | Met | Weapon, armor and trinket slots; stats derived from worn gear. `domain/tests` for equipment, catalog validation |
| Four provisional classes | Met | Brawler, Fixer, Grifter, Medic, chosen on the sign-on screen and journaled. `domain/tests/classes.rs`, `every_class_gets_through` |
| Skills and status effects | Met | One signature skill per class, three enemy skills, five statuses. `domain/tests/skills.rs`, including a property test |
| Negotiation | Met | Checks with displayed odds, a `negotiate` quest primitive, a boss that can be talked down. `domain/tests/negotiation.rs` |
| Sponsor and loot-box economy with reward budgets | Met | Credits, achievements, the stand, one points budget per floor. `domain/tests/economy.rs`, `the_economy_is_checked`; the autopilot test checks what each floor really paid against its budget |
| Inventory-driven synergy knobs | Met | `sponsor_offer` and `loot_bias`, five new fallback rules, report v2. `fallback_rules_favour_the_build`, `knobs_pick_the_featured_offer_and_the_loot_table`, and the validator tests in `infrastructure/tests/journal.rs` |

Details per slice: docs/M4_PLAN.md "Progress". Decisions: ADR 0008.

## Findings
- **Achievements would have made every prefetch stale.** They are paid on `Descend`, after the prefetch is sent. The report now lists what is due before leaving (ADR 0008 §9), and `walking_and_leaving_do_not_change_the_decision_hash` covers it.
- **Two report gaps closed.** `damage_taken` missed skill and bleeding damage, so the `battered` tag can now fire on fights it missed before. A boss that was talked down has its own field, `stood_down`.
- **Two hundred seeds are too few to tune by.** Halving the attack trinket's chance in one loot table moved the loyal Brawler from 183 to 185 wins, the wrong way. The final figures use 1000 seeds.
- **Some adaptation is hard to see with a scripted player.** The autopilot talks to everyone and always wears armor. It therefore gets the souvenir or medical table every time, and never meets the armor rule. Unit tests cover both; how varied it feels needs people.

## Balance
Autopilot finishers over seeds 1–1000 with the fallback rules, target band 70–90% (standard error about 1 point):

| Class | Loyal | Whistleblower |
|---|---|---|
| Classless | 81.7% | 75.8% |
| Brawler | 90.6% | 84.7% |
| Fixer | 80.6% | 73.3% |
| Grifter | 86.9% | 80.0% |
| Medic | 88.6% | 84.5% |

The loyal Brawler is at the top edge of the band, within the measurement error. It was left there: the lever at hand (Fizzwick's HP) would push the whistleblower Fixer towards the bottom.

## Checks (end of slice 6)
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: clean.
- `cargo test --workspace --all-features`: 182 passed, 2 ignored (both opt-in paid tests).
- `cargo build --release`: OK.

## Paid live run
Both tests in `openai_live.rs` were run once on 2026-12-22 with prompt set v3 and schema version 3 (`gpt-6.2-sol`, whistleblower save, no class). The API accepted the schema, the first request was accepted with no repair, it cost $0.0148, both tests together took 14 s, and the journal replayed (399 entries) without a provider. The model:
- changed one baseline knob: the featured offer, from the default autographed bat to the prop breastplate, for a battered brawler wearing only a cardigan (+1 armor). That is synergy, and inside the reward budget;
- kept every other choice of the fallback rules, including the medical loot table;
- rewrote the three greeting slots and wrote a factual recap.

One run is a smoke test, not an evaluation of schema validity, repair rates or budget discipline.

## Not yet run
- **A manual TUI playthrough by a person**, network off. Also open from M1, M2 and M3. No scripted TUI run was made for M4 either; the stand and sign-on screens have render tests only.

## Carried into M5
- Save migrations: M4 changed rules and state several times, and older saves do not replay.
- Unknown-cost budget reservations still never clear (M1 finding).
- Schema validity and repair rates for a real model are still unmeasured (docs/TESTING.md).
- Faction standing is not in the report, because it does not exist yet.
