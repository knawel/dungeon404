# ADR 0009 — Save upgrades

Status: accepted, 2026-12-22 (M5 slice 1). Amends ADR 0002, decision 8.

## Context
A journal is verified by re-executing its commands, so it is only valid under the rules and content that wrote it. Until now any other version was refused. M5 changes content repeatedly while people playtest, and losing a campaign to each change is not acceptable. Keeping every old ruleset in the binary, so old journals could still be executed, is not affordable either.

## Decision
1. **Carry the state over, not the history.** A chain of `UpgradeStep`s, one per version change, edits the saved state as JSON. The upgraded state becomes the campaign's new replay base, stored in the `upgrades` table. Entries up to that revision stay for reading with outside tools; the game never executes or parses them again.
2. **Check before storing.** The old state's hash is checked over its stored bytes. The new state must load as the current `World`, keep its revision and refer only to content that exists (`World::check_content`). Any failure refuses the upgrade.
3. **Back up first, commit once.** The database is copied beside the save, never over an existing file. The upgrade and the removal of the old version's snapshots are then one transaction that checks the head revision.
4. **The head state is stored with every commit.** Snapshots every 20 revisions would leave up to 19 entries that only the old rules could execute. The store keeps genesis, the last three checkpoints (every 20 revisions) and the head. Opening a save still starts from a checkpoint and re-executes the rest, so recent entries are verified as before.
5. **Only `play` upgrades.** `replay` verifies and never changes a save.
6. **Support starts at ruleset 9, `campaign-m4.6`.** Earlier saves have no step and are refused.

## Consequences
- Every change of `RULESET_VERSION` or `CONTENT_VERSION` now needs a step in the same commit, even if it only changes the version.
- An upgraded campaign can be verified only from its last upgrade on. What happened before is taken on trust; the backup and the build that wrote it can still verify it.
- A floor in progress keeps the layout and cast it was built with. Content added to that floor does not appear until a new campaign.
- Renaming or removing a content key that a save may hold needs a step that maps it, or that save is refused.
- A save opened at a checkpoint is verified over its last 20 entries at most, not in full; `replay` does the full check.
