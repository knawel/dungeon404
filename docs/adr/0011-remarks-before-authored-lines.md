# ADR 0011 — Text slots add a remark; they do not replace the authored line

Status: accepted, 2026-12-23 (M5 slice 5). Changes ADR 0005 and ADR 0007, where a text slot's text replaced the authored line.

## Context
In the first paid run of a whole campaign, all three adjustments were valid, but 5 of the 8 greetings the model wrote left out something a player reply refers to. One of them was the hook of floor 3's main quest. Rust can check a text's length and characters, not whether a reply still makes sense after it.

## Decision
1. **The authored line is always said.** A text slot holds a remark of at most 160 characters, and the speaker says it first (`FloorContent::node_line`). With no remark, only the authored line is said.
2. **The prompt says so** (set v4): react to the report, do not repeat the authored line, and leave the greeting, name and questions to it. A remark that ignores this reads clumsily but breaks nothing.
3. **Old greetings are dropped on upgrade** (ruleset 13, `campaign-m5.5`). They were written as whole greetings and may be longer than a remark.

Showing the model the replies and asking it to fit them was rejected: nothing could check that it did.

## Consequences
- Writers can rely on every word of an authored line having been said.
- The model can no longer change a greeting's tone completely; `line_variant` knobs do that with authored lines.
- Greetings are longer. A test keeps the longest one, with all its choices, inside the conversation panel.
