# World bible — initial creative proposal

## Immutable premise
Humanity has been acquired by an interstellar corporation through a disputed insolvency proceeding. Survivors are enrolled in a televised underground competition. The dungeon is an infrastructure of rooms, floors and regulated trials. Its administrator must operate within enforceable competition rules. Sponsors seek attention and profit; factions have independent goals. The administrator can mislead but cannot arbitrarily override mechanical rules.

## Broad narrative directions (not scripts)
- Survival and learning the rules; discover that compliance can be a weapon.
- Competing loyalties: solidarity, sponsorship, self-interest and resistance.
- Investigate who benefits from the acquisition and whether its legal basis is valid.
- Escalate from personal survival to a possible challenge to the institution.
- Endings emerge from committed alliances, evidence, survival and engine-supported resolution conditions; no mandatory predetermined betrayal.

## Initial factions
Maintenance Collective: wants autonomy and safe working conditions; controls repair routes and technical knowledge. Broadcast Office: wants ratings and contract compliance; controls announcements and sponsor access. Neither is uniformly good or evil. Their secrets and individual NPC motives may be generated subject to canon.

## Initial floor
Department of Intake: abandoned offices, service corridors, archive and exit checkpoint. Five NPCs, authored from the archetypes clerk, technician, competitor, guard and broker. Mechanical constraints: exits require an achievable condition; no invented teleportation or invincible enemies; new content must use supported templates. Hidden truths are generated and committed as needed; the immutable premise cannot be rewritten.

## Floor 3: the Underworks
Run by the Maintenance Collective. The notice of humanity's acquisition was posted once, returned as NO SUCH ADDRESS and never delivered, so the insolvency behind the competition was never lawful. This is canon, held by the `notice_unserved` secret. The steward has known for nine seasons and hid it as leverage (`steward_knew`). The player gives the notice to the postmaster (certified proof), the Collective (leverage) or the Broadcast Office (a live broadcast). For floor 4 the floor leaves these flags: `notice_certified`, `notice_to_collective` or `notice_to_broadcast`; `ottilie_will_testify`, `prisk_will_testify`, `oskar_knows` or `covered_for_ines`, `inspection_signed`, `regulator_vented`.

## Floor 4: the Appeals Tribunal
A department that does not exist, and the live season final. The thirty days to object run from service of the notice, which never happened, so the player can still object. Administrator Emeric Thole was appointed for thirty days, eleven seasons ago, and has renewed himself since (`interim_administrator`). Every sponsor bet on day one that Dani Ferreira would reach the final and die there (`sponsor_book`).

The objection is filed in one name, or sold. The endings (`content/endings.toml`) read:
- **Name:** `objected_for_all`, `objected_for_collective`, `objected_for_audience`, `settled`, or none of them (nothing filed). `settled` never occurs with an objection.
- **How it ended:** `administrator_conceded` (argued down), `left_by_settlement` (he opened the door), or Thole dead. An objection can be filed after he concedes, before the player leaves.
- **People:** `dani_off_script` (it wins over `dani_in_the_dark`, which stays set after a lie is taken back), `prisk_sworn`, `prisk_against_you`, `ottilie_sworn`, `oskar_sworn`, `pike_sworn`, `ines_at_the_door`, `twill_on_cue`, `feed_is_live`, `felix_tore_contract`, `registrar_attends`.

## Style examples (original)
Achievement: "Per My Last Stabbing" — You resolved a workplace dispute without scheduling a follow-up meeting.
Announcement: "Your appeal has been escalated to a department that does not exist."

## Authored content versus adaptation
Since v3.0 (ADR 0005) the premise, factions, competition rules, floors, cast, bosses and main quests are all authored. Between floors, adaptation may only set declared knobs and fill marked text slots based on the player's record. It cannot add characters, secrets or mechanics, or remove the main path. The tone may resemble other game-show dungeon fiction, but all names, characters and events here are original.
