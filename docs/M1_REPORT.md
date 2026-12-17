# M1 completion report (draft)

Date: 2026-12-17. Toolchain: rustc/cargo 1.93.1 (pinned), edition 2024. Status: **the scripted gate run passed; the manual TUI run is still open** (see "Not yet run").

## Acceptance gate (PLAN.md: move, fight, talk, save; generated floor cast and quest accepted via typed validation; stable NPC identity; outage does not corrupt save)
| Gate | Status | Evidence |
|---|---|---|
| Move, fight, talk, save | Met (scripted) | `tests/playthrough_live.rs`: 106 player commands on a seeded map; one hostile (maintenance drone) defeated; three accepted dialogues; save/load four times from the SQLite file, the reloaded world equal to the saved one each time |
| Generated floor cast and quest via typed validation | Met | Live floor package: 5 characters (1 major), theme, thread, clue and retrieve quest committed atomically; one rejected attempt (empty thread `stakes`) repaired on the second call |
| Stable NPC identity | Met (scripted) | Identity, psychology, archetype, tier, faction and profile revision of the major character unchanged across dialogue → save/load → dialogue → outage → dialogue |
| Outage does not corrupt save | Met (simulated) | Connection dropped after the request was sent: the beat failed, revision and state hash unchanged, journal verified, save reopened, the next live beat was accepted |
| Quest | Met | The generated retrieve quest (audit ledger for the clerk) was completed: item picked up, handed over, reward XP granted |
| Replay without a provider | Met | Final journal (111 entries, r111) replays from genesis without model calls and matches the live state |

## Scripted gate run
`crates/infrastructure/tests/playthrough_live.rs`, ignored by default, needs `DUNGEON404_PAID_TESTS=1` and the API key, with a $1 ledger cap:

```text
set -a; . ./.env; set +a
DUNGEON404_PAID_TESTS=1 cargo test -p dungeon404-infrastructure --test playthrough_live -- --ignored --nocapture
```

It drives the same session, worker, OpenAI adapter and budget ledger as the TUI, on a journal file under `target/tmp/`. The sequence: floor package → opening → walk to the major character and talk → close the store and reopen the campaign from the file → talk again → fight the nearest hostile → fetch and deliver the quest item → one dialogue through a local endpoint that drops the connection mid-request → reopen → one dialogue with the network back → exit pass → exit → reopen and replay.

### Results (seed 4040, `gpt-6.2-sol`, director reasoning `medium`, actor `low`)
| Beat | Outcome | Calls | Seconds | Cost (USD) |
|---|---|---|---|---|
| Floor package | accepted at r1 (after one repair) | 2 | 29.4 | 0.0227 |
| Opening | accepted at r2 | 1 | 5.5 | 0.0057 |
| Dialogue (clerk) | accepted at r8 | 1 | 5.6 | 0.0053 |
| Dialogue (clerk, after load) | accepted at r10 | 1 | 4.8 | 0.0050 |
| Dialogue (network down) | failed: connection to the provider failed | 1 | 1.0 | 0.0402 reserved, unknown |
| Dialogue (network back) | accepted at r41 | 1 | 5.6 | 0.0051 |

Settled spend $0.044; $0.040 stays reserved for the dropped call (see below). An earlier run that day (same seed, failing only on a wrong assertion in the test about that reservation) was accepted first time at every beat: floor package 31 s / $0.018, dialogues 4–5 s / $0.005. Two runs are not an evaluation.

## Findings
- **Repeated dialogue.** The three conversations with the clerk restate the same point in nearly the same words ("acknowledgment of receipt" versus "consent"). Each dialogue request gets the profile and the floor's canon but not what the character said before. This is the expected M1 limit: narrative memory retrieval is M2. Players will notice it in the TUI.
- **Unknown-cost reservations never clear.** A call whose connection drops after sending stays reserved in the ledger by design (the provider may have billed it). Nothing reconciles it later, so every such outage reduces the session and campaign headroom by the call's estimated maximum (about $0.04 for a dialogue). This is harmless at current caps. It needs a policy before M6 (expiry, or reconciliation against usage reports).
- **Repair works on live output.** The first floor attempt left a thread's `stakes` empty; the rejection reason went back in the repair request and the second attempt was accepted.
- **Coherence.** The opening and the dialogues referred to the generated theme, the clerk's secret and the quest item (the audit ledger) consistently, without changing canon outside proposals.

## Not yet run
- **Manual TUI session with a real network cut** (turning off the interface while the "writing" line is shown): the failed-beat dialog, Esc to skip, and the spend display, as a person sees them. The scripted test covers the same failure path below the UI, with a local endpoint instead of a real outage.
- **Abandoning a quest.** No command for it exists in M1; quest failure is deferred to M3 (docs/M1_PLAN.md).
- **Cap-exceeded prompt with live spending.** Covered by loopback tests only.

## Checks run (all passed)
`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features` (106 passed, 2 paid tests ignored), `cargo build --release`. The paid tests `openai_live` and `playthrough_live` were run separately with the opt-in.
