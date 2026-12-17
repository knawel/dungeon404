# ADR 0003 — Floor package as an ordinary narrative batch

Status: accepted, 2026-12-17 (M1 slice 3). Refines ADR 0002 §3.

## Decision
A floor package is a normal narrative proposal for the `floor_prep` purpose whose first intent is `prepare_floor`. It uses the same envelope, parser, sanitizer, validator and commit path as every other beat. M0 had sketched a separate `FloorPackageProposal` DTO; that DTO is removed.

New intents:
- `prepare_floor {theme}`: must come first.
- `request_affordance {affordance}`: turns the lowest-numbered spare office into a vault, storage room or service corridor.
- `place_clue {secret, location, text}`: places a note linked to a committed hidden fact; reading the note reveals the fact.

Majors carry `short_goal` and `long_goal`.

The **domain** enforces the package rules, so they also hold in replay and against any future caller:
- one cast member per archetype slot (`FLOOR_CAST_SLOTS`, five), exactly `FLOOR_MAJORS` (one) major;
- at least one quest and one clue;
- the existing thread, quest and reward budgets;
- a secret must exist before a clue names it (temp references resolve in order);
- `request_affordance`, `place_clue` and major introductions are allowed only inside a package;
- a second package is refused.

Until a package commits, player commands and other beats fail with `FloorNotPrepared`. The batch is atomic: any failure leaves the world unchanged.

Location references in commands are `LocationRef::Key` and are resolved when the command executes, so a package can place a character or clue in a room it requested a few intents earlier.

Engine placement keeps the floor solvable. Characters never stand on items. A character, clue or quest item is placed only where the exit, every floor item and a cell next to every friendly character stay reachable. Passive NPCs count as walls, and hazards are avoided.

The package has no presentation (it is hidden setup). The UI shows only "The floor is ready."; the opening beat then narrates arrival.

## Consequences
- `CONTENT_VERSION` is `intake-m1.1`. Earlier M1 saves are refused by the version check, and the replay fixture was regenerated.
- `needs_opening` is a heuristic: the floor is prepared and exactly one proposal (the package) has been accepted.
- The failed-gate modal (ADR 0002 §2) arrives in slice 4. Until then the TUI shows the failure, and `r` retries.
- One repair attempt with fed-back rejection reasons belongs to the OpenAI adapter (slice 5); with the mock provider it is meaningless.
