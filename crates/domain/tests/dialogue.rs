//! Authored dialogue trees: conditions, effects, memories and the
//! conversation lifecycle (docs/NARRATIVE.md, M2 slice 3).

use dungeon404_domain::*;

mod common;
use common::{campaign, cast, goto, line, say, talk_to};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

/// Walk to the first floor item of `template` and pick it up.
fn fetch(w: &mut World, template: &str) -> ItemId {
    let (id, at) = w
        .items()
        .find_map(|i| match i.location {
            ItemLocation::Floor { at } if i.template == template => Some((i.id, at)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {template} on the floor"));
    goto(w, at, false);
    act(w, PlayerCommand::PickUp).expect("pick up");
    id
}

/// Pick up and read the archive memo, learning the clerk's secret.
fn read_memo(w: &mut World) {
    let memo = fetch(w, &content::first_floor().def.clue_template);
    act(w, PlayerCommand::Use { item: memo }).expect("read");
}

fn start_ledger_quest(w: &mut World) {
    talk_to(w, "clerk");
    say(w, "What kind of favour?");
    say(w, "Fine.");
}

fn trust(w: &World, key: &str) -> i8 {
    w.relationship(Party::Character(cast(w, key)), Party::Player)
}

fn quest(w: &World, key: &str) -> QuestStatus {
    w.quest_by_key(key).expect("quest").status
}

#[test]
fn conversation_holds_the_player_and_takes_no_time() {
    let mut w = campaign(21);
    let c = talk_to(&mut w, "clerk");
    let clerk = cast(&w, "clerk");
    assert!(
        c.events
            .contains(&DomainEvent::ConversationStarted { with: clerk })
    );
    assert!(line(&w).starts_with("Welcome to Intake!"));
    assert_eq!(w.conversation().map(|c| c.with), Some(clerk));
    let texts: Vec<_> = w.dialogue_options().iter().map(|o| o.text).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");

    // Nothing else happens until the conversation ends.
    let before = w.clone();
    assert_eq!(
        act(&mut w, PlayerCommand::Wait),
        Err(DomainError::InConversation)
    );
    assert_eq!(
        act(&mut w, PlayerCommand::Choose { option: 9 }),
        Err(DomainError::NoSuchOption(9))
    );
    assert_eq!(w, before);

    let turn = w.turn();
    say(&mut w, "What kind of favour?");
    assert_eq!(w.turn(), turn, "choices take no game time");
    assert!(line(&w).starts_with("My audit ledger"));
    act(&mut w, PlayerCommand::Leave).expect("leave");
    assert!(w.conversation().is_none());
    assert_eq!(
        act(&mut w, PlayerCommand::Leave),
        Err(DomainError::NotInConversation)
    );
    act(&mut w, PlayerCommand::Wait).expect("free again");
}

#[test]
fn entry_node_depends_on_history() {
    let mut w = campaign(22);
    talk_to(&mut w, "clerk");
    act(&mut w, PlayerCommand::Leave).expect("leave");
    talk_to(&mut w, "clerk");
    assert!(line(&w).starts_with("Oh. You again."), "{}", line(&w));
    // The favour is still on offer and leads back into the quest pitch.
    say(&mut w, "About that favour");
    say(&mut w, "Fine.");
    assert_eq!(quest(&w, "ledger"), QuestStatus::Active);
    talk_to(&mut w, "clerk");
    assert!(line(&w).starts_with("Any luck with my ledger?"));
}

#[test]
fn quest_is_started_and_completed_in_conversation() {
    let mut w = campaign(23);
    start_ledger_quest(&mut w);
    assert_eq!(trust(&w, "clerk"), 1);

    // Without the ledger only "still looking" is on offer.
    talk_to(&mut w, "clerk");
    let texts: Vec<_> = w.dialogue_options().iter().map(|o| o.text).collect();
    assert_eq!(texts, ["Still looking."]);
    act(&mut w, PlayerCommand::Leave).expect("leave");

    fetch(&mut w, "audit_ledger");
    let xp = w.player().xp;
    talk_to(&mut w, "clerk");
    let c = say(&mut w, "Here it is.");
    let id = w.quest_by_key("ledger").expect("quest").id;
    assert!(
        c.events
            .contains(&DomainEvent::QuestCompleted { quest: id })
    );
    assert_eq!(quest(&w, "ledger"), QuestStatus::Completed);
    assert_eq!(w.player().xp, xp + RewardTier::Standard.xp());
    assert_eq!(trust(&w, "clerk"), 3);
    let clerk = w.character(cast(&w, "clerk")).expect("clerk");
    assert!(clerk.memories.contains("returned_ledger"));
    assert!(clerk.memories.contains("received:audit_ledger"));

    act(&mut w, PlayerCommand::Leave).ok();
    talk_to(&mut w, "clerk");
    assert!(line(&w).starts_with("Ah, my favourite contestant."));
}

#[test]
fn knowing_the_secret_opens_a_bribe_offered_once() {
    let mut w = campaign(24);
    start_ledger_quest(&mut w);
    read_memo(&mut w);
    fetch(&mut w, "audit_ledger");

    talk_to(&mut w, "clerk");
    assert!(
        line(&w).starts_with("You've got that look."),
        "{}",
        line(&w)
    );
    // The innocent hand-over is gone once the player knows.
    assert!(
        w.dialogue_options()
            .iter()
            .all(|o| !o.text.starts_with("Here it is."))
    );
    say(&mut w, "You've been processing");
    let kits = |w: &World| {
        w.inventory()
            .filter(|i| i.template == "first_aid_kit")
            .count()
    };
    let before = kits(&w);
    let c = say(&mut w, "Make it worth my while");
    assert!(c.events.iter().any(
        |e| matches!(e, DomainEvent::ItemReceived { item, .. } if item.template == "first_aid_kit")
    ));
    assert_eq!(kits(&w), before + 1);
    assert!(w.has_flag("took_prisk_bribe"));
    assert_eq!(quest(&w, "ledger"), QuestStatus::Completed);
    // Accused (-1) and bribed (-2).
    assert_eq!(trust(&w, "clerk"), -2);
}

#[test]
fn reporting_the_clerk_fails_her_quest() {
    let mut w = campaign(25);
    start_ledger_quest(&mut w);
    read_memo(&mut w);
    let ledger = fetch(&mut w, "audit_ledger");

    talk_to(&mut w, "guard");
    assert!(line(&w).starts_with("That's an audit ledger."));
    let c = say(&mut w, "Prisk marked living contestants");
    let guard = cast(&w, "guard");
    assert!(c.events.contains(&DomainEvent::ItemGiven {
        item: ledger,
        to: guard
    }));
    assert_eq!(quest(&w, "ledger"), QuestStatus::Failed);
    assert!(w.has_flag("prisk_reported"));
    assert_eq!(trust(&w, "guard"), 3);

    act(&mut w, PlayerCommand::Leave).ok();
    let c = talk_to(&mut w, "clerk");
    let said = c.events.iter().find_map(|e| match e {
        DomainEvent::DialogueSpoken { line, .. } => Some(line.as_str()),
        _ => None,
    });
    assert!(said.is_some_and(|l| l.starts_with("Security has my ledger.")));
    assert!(w.conversation().is_none(), "a node without choices ends it");
}

#[test]
fn mocking_the_guard_twice_turns_him_hostile() {
    let mut w = campaign(26);
    talk_to(&mut w, "guard");
    say(&mut w, "Nice whistle.");
    let guard = cast(&w, "guard");
    assert!(
        w.character(guard)
            .expect("guard")
            .memories
            .contains("mocked")
    );
    let c = say(&mut w, "Do it again?");
    assert!(
        c.events
            .contains(&DomainEvent::CharacterTurnedHostile { id: guard })
    );
    assert!(w.conversation().is_none());
    assert!(w.character(guard).expect("guard").is_hostile());
    assert_eq!(
        act(&mut w, PlayerCommand::Talk { target: guard }),
        Err(DomainError::Hostile(guard))
    );
}

#[test]
fn once_choices_are_spent() {
    let mut w = campaign(27);
    talk_to(&mut w, "broker");
    say(&mut w, "What's the deal?");
    say(&mut w, "Sign me up.");
    assert!(w.has_flag("glimmer_sponsored"));
    assert!(w.inventory().any(|i| i.template == "first_aid_kit"));
    act(&mut w, PlayerCommand::Leave).ok();

    // The client greeting replaces the pitch; asking for the deal again is
    // impossible because the sign-up was a one-off.
    talk_to(&mut w, "broker");
    assert!(line(&w).starts_with("My favourite client!"));
}

#[test]
fn sharing_the_secret_with_the_competitor_sets_a_flag() {
    let mut w = campaign(28);
    talk_to(&mut w, "competitor");
    say(&mut w, "Here to survive");
    say(&mut w, "Thanks for the tip.");
    assert!(w.has_flag("dani_tipped_clerk"));
    read_memo(&mut w);
    talk_to(&mut w, "competitor");
    assert!(line(&w).starts_with("You've got a scoop face."));
    say(&mut w, "Prisk has been");
    assert!(w.has_flag("prisk_exposed"));
    act(&mut w, PlayerCommand::Leave).ok();
    talk_to(&mut w, "competitor");
    assert!(line(&w).starts_with("Back for more screen time?"));
}

#[test]
fn conversation_state_survives_serialisation() {
    let mut w = campaign(29);
    talk_to(&mut w, "technician");
    say(&mut w, "Who actually runs this place?");
    let json = serde_json::to_string(&w).expect("serialise");
    let back: World = serde_json::from_str(&json).expect("deserialise");
    assert_eq!(back, w);
    assert_eq!(
        back.state_hash().expect("hash"),
        w.state_hash().expect("hash")
    );
    assert_eq!(back.dialogue_options().len(), 2);
}
