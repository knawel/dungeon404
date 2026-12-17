# World simulation — v2.0

## Principle
The world is not a plot script. Factions and NPCs pursue goals under the same authoritative constraints as the player. LLM proposes intentions; Rust resolves outcomes. No real-time autonomous agents, background wall-clock progression or API calls per NPC per turn.

## Time and scope
Mechanical clock advances on accepted game commands; narrative clock triggers at meaningful beats, floor transitions or a configurable minimum turn interval. Dialogue and menus follow explicit turn rules. Pause/save/quit and API latency do not advance either clock. MVP simulates only active floor and a bounded set of relevant actors; off-floor developments are deferred until a supported transition or scheduled event. No retroactive invented resource changes.

## State and actions
Faction record: stable ID, authored public goals, campaign-specific secrets, relationships, influence, owned resources, territory, active objectives. NPC records follow CHARACTERS.md. Scheduled intentions carry actor, target, prerequisites, earliest turn, expiry, priority and source revision. Use finite action variants: travel, investigate, communicate, negotiate, transfer owned resource, change stance, schedule encounter. Engine resolves path, costs, conflicts and RNG; unsupported actions rejected. Faction influence changes only through explicit rules/events, never prose.

## Beat processing
1. Commit player action and mechanical consequences.
2. Select eligible actors and relevant goals deterministically; cap actor count and requests.
3. Build knowledge-filtered context and ask director for bounded intentions, including idle when appropriate.
4. Validate actor existence, status, knowledge, resources, location, time, permissions and preconditions. Revalidate revision on commit.
5. Resolve conflicts in stable priority/ID order with explicit RNG. Failed actions may produce failure events; invalid proposals produce no canonical changes.
6. Commit resulting events atomically; update derived relationships, threads and knowledge only via explicit events. Reveal to player only through supported observation or communication.

No transaction spans inference. Batch intents can be accepted atomically into a schedule; execution later rechecks preconditions. A valid intention may fail at execution. Do not force success to preserve a planned twist. Never change player location, possessions or decisions through a narrative shortcut.

## Scheduling and budgets
MVP: one simulation batch at a significant beat or after 20 mechanical turns if relevant changes occurred; at most 5 actors and 3 intents per batch, configurable. Coalesce triggers; avoid recursive director calls. Ordinary tactical enemy AI uses deterministic policies. On outage, already committed scheduled actions may resolve; new creative intentions wait. No hidden catch-up from wall time.

## Example
A technician wants to retrieve a report. Director proposes travel to archive and investigation. Engine finds the archive locked; technician cannot teleport or acquire a key by narration. Failure is recorded. Later the technician may ask the player for help. The player can refuse; the story adapts.

## MVP tests
Two factions with incompatible objectives; one independent NPC action succeeds and one fails; resource conservation; dead actor cannot act; stale schedule rejected; deterministic conflict order and replay; player knowledge does not include unseen events; outage does not advance clocks. Defer full economy, off-floor population simulation and continuous planning until playtests justify them.
