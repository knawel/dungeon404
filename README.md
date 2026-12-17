# Dungeon404

An original ASCII-first RPG in Rust with deterministic mechanics and a dynamically generated story powered by OpenAI. Design stage; no executable yet.

Read [AGENTS.md](AGENTS.md) for engineering rules and [PLAN.md](PLAN.md) for milestones. Detailed specifications: [architecture](docs/ARCHITECTURE.md), [narrative](docs/NARRATIVE.md), [world bible](docs/WORLD_BIBLE.md), [OpenAI](docs/OPENAI.md), [testing](docs/TESTING.md).

Planned build: `cargo build --release`. Planned configuration: copy `config.example.toml` to a local configuration file and supply `OPENAI_API_KEY` via environment. Never commit credentials. Live narrative needs API access; mock and replay modes do not. Commands are planned, not currently implemented.

## v2.0 design additions
[Characters](docs/CHARACTERS.md) · [World simulation](docs/WORLD_SIMULATION.md) · [Generation strategy](docs/GENERATION.md). Major cast is prepared before floor entry; minor NPCs emerge on demand; all committed identities persist. NPCs pursue bounded goals independently. This is a specification package, not an implemented game.
