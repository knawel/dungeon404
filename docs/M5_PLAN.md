# M5 plan: a short campaign

Goal (PLAN.md): three to four complete floors with recurring characters and delayed consequences, a closing finale, save migrations, and a human playtest of 1–3 hours.

Same workflow as M4: one slice at a time, all four checks green, straight to `main`. No new model calls beyond one per floor transition.

## Progress
- Slice 1: done (all four checks green). Save migrations (ADR 0009):
  - **Upgrade steps** (`application/src/upgrade.rs`): a typed chain from version to version edits the saved state. The result must load, keep its revision and pass `World::check_content`, which checks every content key it uses.
  - **New replay base:** the upgraded state is stored in the `upgrades` table. Opening and `verify_journal` start from it. Older entries stay in the database and are never executed or parsed.
  - **Backup first:** `<save>.r9-campaign-m4.6.bak` next to the save, never over an existing file.
  - **Refusal:** no chain of steps, a damaged state, a failed step, missing content, or a state behind the journal. The campaign is left as it was and the message suggests `--new`.
  - **Snapshots:** the head is now stored with every commit, because an upgrade cannot re-execute the last entries under old rules. Besides it, genesis and three checkpoints (every 20 revisions) are kept. Opening still re-executes from a checkpoint, so tampering is still detected.
  - **Commands:** `play` upgrades and says so in the log; `replay` never changes a save.
  - **Versions:** `DB_SCHEMA_VERSION = 3`. Rules and content are unchanged, so there are no real steps yet; slice 2 adds the first.
  - **Tests:** `infrastructure/tests/upgrade.rs` (4) with a pretend old version.
- Slice 2: done. Floor 3, the Underworks (`content/floors/underworks/`), its dialogue read and approved by the user before commit:
  - **Investigate quests:** learn a secret, then tell its giver or cover it up (docs/NARRATIVE.md).
  - **Main choice:** who gets the undelivered notice of acquisition. The flags left for floor 4 are listed in WORLD_BIBLE.md.
  - **First real save upgrade:** ruleset 9/`campaign-m4.6` to 10/`campaign-m5.1`. A campaign that had finished two floors goes on to floor 3; tested with a state saved by the old build.
  - **Balance** (seeds 1-400 per row, fallback rules, boss always fought): 59-82% finish three floors by class and persona, 73% classless loyal. Of those who reach floor 3, 10-19% fall there. The boss went from 28 to 22 HP. The Fixer is weakest (64% loyal, 59% whistleblower), mostly because of floors 2 and 3: for slice 5.
  - **Tests:** `domain/tests/underworks.rs` (5), a catalogue test for investigate quests, and the upgrade test. No paid model run was made on the new transition.
- Slice 3: done. Floor 4, the Appeals Tribunal (`content/floors/tribunal/`), its dialogue read and approved by the user before commit:
  - **Main choice:** in whose name the objection is filed, or whether it is sold to Counsel. Which names are offered depends on floor 3.
  - **The Administrator** can be fought, argued down (two of three questions, 6% to 92% by preparation) or, after settling, asked to open the door.
  - **Guests:** up to seven earlier characters come, by fallback rules that read the whole campaign's record.
  - **Upgrade:** `campaign-m5.1` to `campaign-m5.2`; finished three-floor campaigns go on to floor 4, tested with a state saved by that build.
  - **Balance** (seeds 1-200 per row, fallback rules, boss always fought): 45-68% finish four floors by class and persona, 60% classless loyal. Of those who reach floor 4, 12-19% fall there for most builds and 27% for the classless whistleblower. Thole's attack went from 4 to 3. The autopilot's win guard went from 70% (two floors) to 45% (four). Slice 5 sets the campaign target.
  - **Tests:** `domain/tests/tribunal.rs` (6). No paid model run was made on the new transition.
- Slice 4: done (all four checks green). The finale and floor restarts (ADR 0010):
  - **Endings:** five in `content/endings.toml`, chosen by whose name is on the objection, plus an epilogue for everyone the player met. Text read and approved by the user. A paged screen replaces "End of demo".
  - **Checked** on 4,000 random end states: each gets exactly one ending, and the game picks the same texts as an independent script.
  - **Restarts:** after a defeat, `r` starts the floor again as it was entered. Loot and negotiation rolls stay the same; fights are rolled anew.
  - **Upgrade:** ruleset 10 / `campaign-m5.2` to 11 / `campaign-m5.3`, tested with a finished state saved by that build. A floor already in progress in an older save cannot be started again; the next one can.
- Slice 5: free checks done (all four checks green). The paid run of the three transitions was made on 2026-12-23; the problem it showed is fixed (below).
  - **Target:** the scripted player, which always fights the boss, should finish 50-70% of campaigns without dying, with every class within 10 points of the others, each floor harder than the one before, and at least 85% finishing with three restarts or fewer.
  - **Measured** (1,000 seeds for each class or none, loyal and whistleblower: 10,000 games). Nobody got stuck. 58% finish without dying: brawler 65/60, grifter 62/58, fixer 60/55, medic 59/55, no class 56/50. Of those who arrive, 5%, 11%, 14% and 19% die on floors 1 to 4. With restarts 78% need one at most and 91% three at most.
  - **Fixer:** 22 to 24 HP, which closed the gap (48/46 before, 400 seeds). A longer or faster Overclock helped less.
  - **Open:** 87 games (0.9%) died ten times on one floor, nearly always at Thole with poor gear. The scripted player never tries to argue or settle, as a person could. Watch for it in the playtest.
  - **Endings:** `every_ending_can_be_reached` plays from a new campaign to each of the five with ordinary commands.
  - **Two bugs found.** The give key could hand over a quest item silently: the objection was then filed in nobody's name, and an item given to the wrong person was lost. Quest items now change hands in dialogue only. And choices that come with a gift vanished when the pockets were full, which could close off the audience ending. They now stay, and the gift lies at the player's feet.
  - **Earlier choices on floors 3 and 4** (from the content's conditions). Read there: Prisk's secret kept, reported or exposed; Pike's transfer; Oskar's keycard; Felix's contract; Dani as rival or scoop; Gloss exposed or kept; the apology to Prisk; Ruben helped. Read on floor 2 only: taking Prisk's bribe. Read only in the epilogue: talking Fizzwick down.
  - **Upgrade:** ruleset 11 / `campaign-m5.3` to 12 / `campaign-m5.4`; nothing in the state changes.
  - **Paid run** (once, `gpt-6.2-sol`, prompt set v3, seed 414, whistleblower, `live_campaign_adjusts_every_floor`): all three adjustments accepted on the first request, no repair, 9.2, 6.1 and 8.9 s, $0.0473 in total. The campaign finished without a defeat and its 1,194 journal entries replayed without a provider. One run says nothing about rates. The recaps and lines match the report's facts, except that the floor 2 recap retells the ledger, which was handed over on floor 1.
  - **Fixed: rewritten greetings orphaned the replies under them.** The model's line stood in for the authored one, and in 5 of the 8 lines it wrote, a reply answered something the new line no longer said (Prisk, Ottilie, Ines, Philippa, and Dani on floor 4). Ottilie's introduced the main quest. Now the model writes a remark of at most 160 characters, and the authored line always follows it (ADR 0011). The longest remark still fits the conversation panel with every choice. Prompt set v4 asks for such a remark, and for a recap of the finished floor only.
  - **Upgrade:** ruleset 12 / `campaign-m5.4` to 13 / `campaign-m5.5`; greetings written the old way are dropped from the floor in progress.
  - **Second paid run** (once, 2026-12-23, prompt set v4, same campaign, $0.0573): two of three adjustments accepted on the first request (6.4 and 7.7 s). The one for floor 3 failed after 18.6 s with `incomplete response: max_output_tokens`, and the fallback set the floor up; the campaign finished and its journal replayed. All five remarks react to the player's record, are 72 to 115 characters and repeat no introduction. Weakest: Philippa's, which speaks to the player before her authored "Oh! A member of the public."
  - **Output limit raised.** `max_output_tokens` was 1500 and also has to hold the model's hidden reasoning; the failed answer used all of it. It is now 3000, and `timeout_seconds` went from 30 to 60, because 3000 tokens take about 40 s at the speed seen. One call can now cost up to about $0.045 instead of $0.03. No paid run has been made since, and prompt set v4 has not been seen on floor 3.
- Slice 6: ready for testers. The [tester guide](playtest/TESTER_GUIDE.md) and the [feedback form](playtest/FEEDBACK_FORM.md) are written; nobody has played yet.
  - **Offline is now the default provider.** Without a `config.toml` the game used the development mock, which shows testers `[mock]` placeholder lines. `provider = "offline"` makes no request and uses the fallback rules. Checked in the real terminal from a save between floors 1 and 2.
  - **Who plays how:** the user with the model, the others offline.
  - **Reading the form:** a change counts for the target if the tester names it and the earlier choice behind it, and the save shows that choice. A change noticed only on the "What changed" screen is counted separately.

## Slices
1. **Save migrations.** Today a save from another ruleset or content version is refused.
   - Upgrade the saved state step by step, back up the file first, and journal the upgrade as a new starting point.
   - Replay runs from that point; the older history stays readable but is not re-executed.
   - A save that cannot be upgraded safely is refused with a clear message and left untouched.
   - Goes first, so playtest saves survive later content changes. Also prunes old snapshots (ADR 0002).
2. **Floor 3: the Underworks** (working name), run by the Maintenance Collective.
   - About five characters, some returning: Oskar, Ruben, Prisk or Pike, depending on what happened to them.
   - Main quest: find proof that the acquisition of humanity was not legal. A side quest uses the unbuilt "investigate" type.
   - New enemy, boss with a non-combat way out, gear, stand, loot tables, knobs and fallback rules.
3. **Floor 4: the Appeals Tribunal** (working name), the live season final.
   - Characters you helped or wronged testify for or against you; earlier evidence and secrets count as leverage.
   - The administrator is the final opponent, beaten by fighting or by argument, with odds shown.
4. **Finale.** Three or four authored endings, chosen by rules from alliances, evidence and choices.
   - An epilogue says what became of each main character. It replaces the "end of demo" screen.
5. **Whole-campaign pass.** Check that floor 1 and 2 choices pay off on floors 3 and 4, not just on the next floor.
   - Four-floor autopilot runs over 1,000 seeds, tests that every ending is reachable, and a difficulty curve.
   - A paid run of all three transitions, only with your go-ahead (roughly $0.05 at the last run's price).
6. **Playtest and report.** I prepare a short tester guide and feedback form; people play; I fix what they find.
   - Targets: each tester names a change caused by their choices on every new floor; median fun and agency at least 4 of 5.

## Risks
- The scripted player cannot judge fun or pacing, and nobody has played M1–M4 by hand yet. I suggest you play the current two floors before slice 2.
- Four floors compound deaths: at today's 73–91% for two floors, about half to four fifths would finish four. Slice 5 sets a whole-campaign target.

## Decisions (the plan's defaults, accepted 2026-12-22)
- Four floors: two new ones, the last being the finale.
- Death ends the run, but the player may restart the current floor from its intermission; the ending records it.
- M4 saves are not upgraded. Support starts with the first M5 build (ruleset 9, `campaign-m4.6`).
- New dialogue is read by the user before it is committed.
- Playtesters: the user plus two or three others.
