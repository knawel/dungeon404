# Dungeon404

An original ASCII-first RPG in Rust with deterministic mechanics and a dynamically generated story powered by OpenAI. Milestone M0 is implemented: workspace, domain contracts, SQLite journal, deterministic replay, mock narrative provider and a basic terminal UI. See [docs/M0_REPORT.md](docs/M0_REPORT.md).

Read [AGENTS.md](AGENTS.md) for engineering rules and [PLAN.md](PLAN.md) for milestones. Detailed specifications: [architecture](docs/ARCHITECTURE.md), [narrative](docs/NARRATIVE.md), [world bible](docs/WORLD_BIBLE.md), [OpenAI](docs/OPENAI.md), [testing](docs/TESTING.md).

Build: `cargo build --release` (Rust 1.93.1, pinned in `rust-toolchain.toml`). Run:

```
dungeon404 play [--db PATH] [--seed N] [--new]   # terminal UI, autosaves every action
dungeon404 replay [--db PATH]                     # re-execute and verify the journal, no provider
dungeon404 demo [--seed N]                        # headless autopilot plays one floor
```

In the TUI: hjkl/arrows move (bump to attack or open doors), `t` talk, `g` pick up, `u`/`d`/`v` + slot number to use/drop/give, `>` leave through the exit (needs the checkpoint pass), `.` wait, `q` quit.

M0 uses a local mock narrative provider only: no network and no credentials. Its narration is labelled `[mock]`. Live generation (OpenAI) arrives in M1. Configuration (`config.example.toml`) is not read yet. When it is, supply `OPENAI_API_KEY` via the environment and never commit credentials.

Workspace: `crates/domain` (rules and state), `crates/narrative` (proposal schema, validation and context), `crates/application` (transaction protocol and ports), `crates/infrastructure` (SQLite and providers), `crates/cli` (binary and TUI). Decisions: [docs/adr](docs/adr).

## v2.0 design additions
[Characters](docs/CHARACTERS.md) · [World simulation](docs/WORLD_SIMULATION.md) · [Generation strategy](docs/GENERATION.md). Major cast is prepared before floor entry; minor NPCs emerge on demand; all committed identities persist. NPCs pursue bounded goals independently. The v2.0 generation contracts exist as typed interfaces; their behaviour is scheduled for M1–M2.
