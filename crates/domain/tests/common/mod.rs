//! Shared helpers for domain integration tests.
#![allow(dead_code)]

use dungeon404_domain::map::Affordance;
use dungeon404_domain::*;

pub fn person(
    temp: &str,
    archetype: &str,
    tier: Tier,
    name: &str,
    location: &str,
) -> NarrativeCommand {
    let goals = (tier == Tier::Major).then(|| "Keep the floor running.".to_owned());
    NarrativeCommand::IntroduceCharacter {
        temp: TempRef(temp.into()),
        spec: Box::new(CharacterSpec {
            archetype: ArchetypeId::new(archetype),
            tier,
            identity: Identity {
                name: name.into(),
                species: "human".into(),
                appearance: "Neat.".into(),
                voice: "dry".into(),
            },
            psychology: Psychology {
                traits: vec!["careful".into(), "tired".into()],
                public_motive: "Do the job.".into(),
                private_motive: "Leave early.".into(),
                short_goal: goals.clone(),
                long_goal: goals,
            },
            faction: None,
            location: LocationRef::Key(location.into()),
        }),
    }
}

/// The commands of a valid floor package for the generated Intake floor.
pub fn package_commands() -> Vec<NarrativeCommand> {
    vec![
        NarrativeCommand::PrepareFloor {
            theme: "Paperwork that files itself".into(),
        },
        NarrativeCommand::RequestAffordance {
            affordance: Affordance::Vault,
        },
        person("@clerk", "clerk", Tier::Major, "Ilse Varga", "lobby"),
        person("@tech", "technician", Tier::Minor, "Rook Malley", "office"),
        person("@rival", "competitor", Tier::Minor, "Sana Holt", "archive"),
        person("@guard", "guard", Tier::Minor, "Ox Bellamy", "vault"),
        person("@broker", "broker", Tier::Minor, "Lio Strand", "office"),
        NarrativeCommand::CommitFact {
            temp: Some(TempRef("@secret".into())),
            subject: Some(CharRef::Temp(TempRef("@clerk".into()))),
            statement: "The clerk signed the acquisition order in someone else's name.".into(),
            visibility: Visibility::Hidden,
            known_by: vec![CharRef::Temp(TempRef("@clerk".into()))],
        },
        NarrativeCommand::PlaceClue {
            fact: FactRef::Temp(TempRef("@secret".into())),
            location: LocationRef::Key("vault".into()),
            text: "A draft signature, practised twelve times, none of them the clerk's own.".into(),
        },
        NarrativeCommand::OfferQuest {
            temp: None,
            giver: CharRef::Temp(TempRef("@clerk".into())),
            item_template: "sealed_report".into(),
            location: LocationRef::Key("archive".into()),
            reward: RewardTier::Standard,
        },
    ]
}

pub fn batch(world: &World, id: &str, commands: Vec<NarrativeCommand>) -> Command {
    Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse(id).expect("request id"),
        base_revision: world.revision(),
        presentation: String::new(),
        commands,
    })
}

/// A generated campaign with the sample package committed.
pub fn prepared_campaign(seed: u64) -> World {
    let mut w = World::new_campaign(seed).expect("floor");
    let cmd = batch(&w, "prep", package_commands());
    w.execute(&cmd)
        .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    w
}
