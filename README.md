# Dungeon404

An original ASCII-first RPG in Rust: a game-show dungeon crawl with deterministic mechanics and an authored story. Each floor's cast, quests, dialogue and boss are hand-written content; between floors one model call adjusts the next floor to your choices and inventory, with an offline fallback. Milestones M0–M4 are implemented ([M4 report](docs/M4_REPORT.md)), and M5 is under way with four floors ([plan](docs/M5_PLAN.md)); design in [ADR 0005](docs/adr/0005-authored-spine-adaptive-floors.md).

Read [AGENTS.md](AGENTS.md) for engineering rules and [PLAN.md](PLAN.md) for milestones. Detailed specifications: [architecture](docs/ARCHITECTURE.md), [narrative](docs/NARRATIVE.md), [world bible](docs/WORLD_BIBLE.md), [OpenAI](docs/OPENAI.md), [testing](docs/TESTING.md). Playtesters: [tester guide](docs/playtest/TESTER_GUIDE.md) and [feedback form](docs/playtest/FEEDBACK_FORM.md).

Build: `cargo build --release` (Rust 1.93.1, pinned in `rust-toolchain.toml`). Run:

```
dungeon404 play [--db PATH] [--seed N] [--new]   # terminal UI, autosaves every action
dungeon404 replay [--db PATH]                     # re-execute and verify the journal, no provider
dungeon404 demo [--seed N]                        # headless autopilot plays one floor
```

A save from an older supported version (from ruleset 9 on) is backed up and upgraded when `play` opens it; one that cannot be upgraded is left untouched.

After a defeat, `r` starts the current floor again as you entered it; the ending counts how often. The last floor leads to one of five endings and tells you what became of the people you met.

In the TUI: hjkl/arrows move (bump to attack or open doors), `t` talk, `g` pick up, `u`/`d`/`v` + slot number to use/drop/give, `>` leave through the exit (needs the checkpoint pass, and the floor boss must be down), `.` wait, `q` quit. Between floors, the sponsor stand sells gear for credits (`1`–`9`) and gives one free loot box (`o`); `b` reopens it until your first turn. In a conversation, `1`–`9` choose and Esc walks away.

Settings: copy `config.example.toml` to `config.toml`, or pass `--config PATH`. Unknown keys are errors (settings removed in M2 are ignored with a warning). Logs go to the journal's path with a `.log` extension (set the filter with `DUNGEON404_LOG=debug`). They contain request IDs and statuses only: no story text, prompts or keys.

Narrative provider: the default is `offline`: no network, no credentials, no cost; authored rules adapt each floor to what you did. `provider = "mock"` is for development and shows placeholder text labelled `[mock]`. For live story generation set `provider = "openai"` under `[openai]` in `config.toml` and put the key in the environment variable named by `api_key_env` (default `OPENAI_API_KEY`); a git-ignored `.env` can be loaded with `set -a; . ./.env; set +a`. The key is never stored or logged. Spending is guarded locally: each call reserves its estimated maximum cost before it is sent, and the game asks before going past `[budget]` caps ($2 per session, $10 per campaign by default; prices per model under `[pricing]`). The status panel shows the spend. Play on a floor makes no model calls: floors, cast, quests and dialogue are authored. The model makes one floor adjustment per floor transition (about $0.01–0.02). `demo` always uses the mock.

Provider smoke test (opt-in; checks the key and the configured models, and makes one billed floor adjustment, capped at $0.25): `set -a; . ./.env; set +a; DUNGEON404_PAID_TESTS=1 cargo test -p dungeon404-infrastructure --test openai_live -- --ignored --nocapture`.

Workspace: `crates/domain` (rules and state), `crates/narrative` (proposal schema, validation and context), `crates/application` (transaction protocol and ports), `crates/infrastructure` (SQLite, OpenAI adapter, budget ledger, worker, config), `crates/cli` (binary and TUI). Decisions: [docs/adr](docs/adr).

## v2.0 design additions
[Characters](docs/CHARACTERS.md) · [World simulation](docs/WORLD_SIMULATION.md) · [Generation strategy](docs/GENERATION.md). Major cast is prepared before floor entry; minor NPCs emerge on demand; all committed identities persist. NPCs pursue bounded goals independently. The v2.0 generation contracts exist as typed interfaces; their behaviour is scheduled for M1–M2.
