# M2 completion report (draft)

Date: 2026-12-21. Toolchain: rustc/cargo 1.93.1 (pinned), edition 2024. Commits a1348d9 … slice 6 on main. Status: **gate met by automated play; the manual TUI playthrough with the network off is still open** (see "Not yet run").

## Acceptance gate (PLAN.md v3.0: versioned `content/` validated on load; one authored floor playable start to finish with no provider; per-dialogue model calls removed)
| Gate | Status | Evidence |
|---|---|---|
| Versioned content validated on load | Met | `content/` (TOML, about 900 lines) embedded and parsed into a static catalogue; strict parsing plus reference, dialogue and knob validation; `content/MANIFEST` pins `CONTENT_VERSION = intake-m2.3` and a hash per file (ADR 0006) |
| Authored cast, dialogue with conditions, quests, items, boss | Met | Department of Intake: 5 named NPCs and Supervisor Unit 7; 40 dialogue nodes and 58 choices with 18 condition and 11 effect kinds; main quest (the clerk's ledger, with keep-the-secret, bribe and report outcomes) and a side quest (the technician's keycard); a sponsor deal |
| Knob declarations | Met | 10 knobs of 7 kinds in `knobs.toml`, applied at genesis; tests flip each one by hand, and a property test builds floors from random option combinations. Campaigns use the defaults until M3 journals adjustments |
| Floor playable start to finish, no provider | Met (automated) | `tests/autopilot.rs`: on seeds 1–40 the scripted player talks to everyone, reads the clue, completes both quests through dialogue, collects supplies, takes the pass, fights the boss and leaves (32 wins), or dies to the boss (8); never stuck. Every journal replays without a provider. `dungeon404 demo` (seed 404): floor complete, 316 entries |
| Per-dialogue model calls removed | Met | No model call during play. The dialogue purpose, prompt, schema and validator rules were deleted (slice 5). The provider pipeline stays generic for the M3 floor adjustment, which is declared and refused as unsupported |

## Slices
1. Content catalogue loaded from versioned TOML.
2. Authored Intake floor placed at genesis; the floor-package gate removed.
3. Authored dialogue trees replace model dialogue.
4. Knob declarations and `KnobSet` applied at floor entry.
5. Remaining v2.0 narrative code retired.
6. The boss guards the exit, autopilot playthrough, this report and ADR 0006.

Details per slice: docs/M2_PLAN.md "Progress".

## Findings
- **The boss did not matter until slice 6.** It chased only within sight, so the pass alone finished the floor. With `guards_exit` the checkpoint refuses the exit while the boss lives, and the TUI side panel shows the exit status ("needs Checkpoint pass" / "sealed by Supervisor Unit 7" / "open") and hostile HP.
- **A friendly NPC in a corridor trapped the pathfinder.** The first 200-seed sweep left the autopilot stuck on 46 seeds (23%). Friendly NPCs never move but counted as obstacles only when adjacent, so the planner kept routing through Pike standing in a one-wide passage and stepped back and forth. A human player was never trapped (placement guarantees a way round), but the TUI has no auto-travel yet, so only the scripted player hit it. Friendly characters are now walls for planning.
- **Boss balance.** Player: 20 HP, +3, armor 1, d6. Supervisor: 18 HP, armor 2, d6. At attack +3 the boss killed the healing, fully supplied autopilot on 41 of 200 seeds (20.5%). At +2 it kills on 29 of 200 (14.5%). +2 is kept for the first floor, so the `overclocked` modifier (+1 attack, +4 HP) is the hard setting adaptation can choose. The `armored` and `overclocked` variants were not measured (campaigns cannot start with non-default knobs until M3). The autopilot is not a strong player: it never retreats, does not use doors, and heals at a fixed 9 HP.
- **Choices persist, but nothing reads them yet.** Betraying the clerk, mocking the guard or signing the sponsor deal is journaled as flags, memories and relationship changes, but nothing reads them after the floor ends. That is M3's floor report.
- **Tests lost in slice 5** (by decision): narrative validator tests, OpenAI wire tests, stale, duplicate, repair and terminal-injection journal tests over a real proposal, and the paid scripted playthrough. M3 rebuilds them for `floor_adjustment`.

## Checks (end of slice 6)
`cargo fmt --all -- --check`: clean. `cargo clippy --workspace --all-targets --all-features -- -D warnings`: clean. `cargo test --workspace --all-features`: 106 passed, 1 ignored (the opt-in provider smoke test). `cargo build --release`: OK.

## Not yet run
- **Manual TUI playthrough with the network off.** An offline smoke session was run instead: TUI started under tmux with the mock provider, no API key and every proxy variable pointed at a dead port (user namespaces were not available to cut the network properly). It covered talking to Felix, choosing, receiving the sponsor gift, the exit status line, quitting, and `replay` of the saved file. Walking the floor, the quests and the boss fight by hand are still open.
- **`openai_live`** (now an unbilled key-and-model check) was not run.
- **CI** on slices 3–6 has not been observed; those commits were not pushed when this was written.

## Carried into M3
- Journal the floor adjustment (or knob set) so replay can rebuild a non-default genesis; then measure boss balance per modifier.
- Floor report from the flags, memories, quest outcomes, relationships and inventory that M2 already journals.
- Rebuild the slice 5 pipeline tests around `floor_adjustment`; prompt set v2.
- Flags and memory tags are free-form strings; revisit before floors read earlier floors' state.
- Unknown-cost ledger reservations still never clear (M1 finding).
