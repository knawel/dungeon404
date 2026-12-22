# ADR 0007 — Floor transitions, the fallback rules and prefetch

Status: accepted, 2026-12-22 (records what M3 built). Builds on ADR 0005 and ADR 0006.

## Context
ADR 0005 makes the floor transition the only point where a model runs: it reads a factual report on the floor just finished and proposes values for the next floor's knobs. The game must stay fully playable offline, replay without any model, never present fallback output as generated, and hide the call's latency (25–50 s for M1's large requests) where it can. M3 had to decide:
- how a transition is journaled;
- what the offline adjuster is;
- how a model answer is checked against what already happened;
- what "stale" means for an answer fetched before the player leaves.

## Decision
1. **One journaled command per transition.** `Descend` on the open exit completes the floor (`FloorCompleted`). The world is then between floors until `EnterFloor { floor, knobs, source, recap }` commits. That command expires unfinished quests, leaves the floor and builds the next one from the seed, the floor index and the recorded knob values. `source` is `defaults`, `fallback` or `model { request }`. Replay re-executes the command with its recorded knobs, so no adjuster ever runs during replay. The domain refuses a recap without a model source and a model request already committed, so fallback output cannot carry generated text.
2. **The fallback adjuster is authored data.** It is `[[rule]]` entries in the next floor's `knobs.toml`, each a list of conditions on the report and a `set` table. Rules apply in file order from the defaults, and a later rule wins on the same knob. Content validation keeps every result valid: values are in their domains, rules never set text slots, and references exist by the end of the previous floor. The rules are deterministic and cannot fail, and writers can review them like dialogue. A scoring model or a hard-coded Rust table was rejected: neither is reviewable as content.
3. **The model adjusts the rules' answer.** The context carries the fallback's knob values and the rules that fired as a baseline, and every knob the model leaves out keeps it. Offline and online play therefore differ only where the model chose to differ. The schema is generated per floor from the knob declarations (enums per knob), so a conforming answer can only name declared values.
4. **Validation before commit.** In order:
   - duplicate, then stale;
   - the envelope;
   - knob kinds, domains and at most one setting per knob;
   - sanitised, bounded text;
   - `KnobSet::check`;
   - contradictions with committed events (the dead stay dead);
   - recap length, and no names of secrets the player has not learned;
   - a dry run of the `EnterFloor` command.

   A rejected proposal gets one repair request. A second rejection, a provider failure, the budget guard refusing or the player pressing Esc all lead to the fallback, and the reason is logged and shown.
5. **Prefetch when the exit opens; staleness by decision hash.** As soon as the player carries the pass with no boss in the way, the TUI sends the adjustment request in the background. The answer is held, unvalidated, until the player leaves. Then it is validated against the final report:
   - if still current, it is used;
   - if stale, it is requested again at the final report;
   - if it failed, the fallback is used;
   - if it is still in flight, the transition waits for it, and Esc sets the floor up offline.

   "Current" is decided by `FloorReport::decision_hash`. That is the report without the readings that change while the player walks to the exit (`VOLATILE`: turns, current HP, whether they have stepped through yet). Neither the rules nor the model's context contain those readings. The full `hash()` changes on every step, so a prefetch would always be stale under it. The revision is not used either, for the same reason.
6. **Labelling.** The model's recap is shown as "[Recap, model-written]". Rewritten lines are marked "[model-written]" in the intermission's "What changed" list. The intermission and the log name the adjuster, including the mock provider by name. The "What changed" list names a changed attitude but never its direction, because regard is hidden canon.

## Consequences
- An offline game and a replayed game are the same code path as an online one minus one validated command. The journal says which adjuster set up each floor.
- A prefetch costs one request per floor even when the player then drops the pass or picks something up and makes it stale. The stale answer is billed and thrown away, and a second request follows. Accepted: it happens only when the player changes something the adjuster reads after the exit opened.
- Writers own the offline experience. A floor with few rules adapts little offline.
- The model never sees turn counts or current HP, so a recap cannot mention them.
- A transition sends at most three requests: the first, one repair and one regeneration after a stale answer. After that it uses the fallback. Esc sets the floor up offline at any point.
