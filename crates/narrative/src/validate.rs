//! Schema-to-domain translation and semantic validation.

use std::collections::BTreeSet;

use dungeon404_domain::{
    ArchetypeId, CharRef, CharacterId, CharacterSpec, Command, DomainError, FactId, FactRef,
    Identity, LocationRef, NarrativeBatch, NarrativeCommand, PartyRef, Psychology, RequestId,
    TempRef, Tier, Visibility, World, WorldRevision, map::Affordance,
};
use thiserror::Error;

use crate::SCHEMA_VERSION;
use crate::proposal::{NarrativeProposal, ProposedIntent};
use crate::purpose::NarrativePurpose;
use crate::request::NarrativeRequest;
use crate::sanitize::sanitize;

/// Maximum minor characters an opening beat may introduce.
pub const MAX_OPENING_INTRODUCTIONS: usize = 2;
/// Hidden-fact statements shorter than this are not used for leak detection.
const LEAK_MIN_CHARS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ValidationError {
    /// The world moved on; discard or regenerate.
    #[error("stale proposal: based on {base}, world is at {current}")]
    Stale {
        base: WorldRevision,
        current: WorldRevision,
    },
    /// The proposal was already committed (idempotent retry).
    #[error("request {0} already committed")]
    Duplicate(RequestId),
    #[error("purpose {0} is not supported in this milestone")]
    UnsupportedPurpose(&'static str),
    #[error("proposal rejected: {}", .0.join("; "))]
    Rejected(Vec<String>),
}

/// A proposal that passed every check and dry-ran successfully against the
/// world at its base revision. Only this crate can construct one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedProposal {
    batch: NarrativeBatch,
}

impl ValidatedProposal {
    pub fn batch(&self) -> &NarrativeBatch {
        &self.batch
    }

    pub fn request_id(&self) -> &RequestId {
        &self.batch.request_id
    }

    pub fn base_revision(&self) -> WorldRevision {
        self.batch.base_revision
    }

    pub fn into_command(self) -> Command {
        Command::Narrative(self.batch)
    }
}

/// Validate `proposal` for `request` against the current `world`.
pub fn validate(
    proposal: NarrativeProposal,
    request: &NarrativeRequest,
    world: &World,
) -> Result<ValidatedProposal, ValidationError> {
    if !request.purpose.is_supported() {
        return Err(ValidationError::UnsupportedPurpose(request.purpose.label()));
    }
    // Duplicate first: a redelivered response must not look merely stale.
    if world.is_request_committed(&request.request_id) {
        return Err(ValidationError::Duplicate(request.request_id.clone()));
    }
    if world.revision() != request.base_revision {
        return Err(ValidationError::Stale {
            base: request.base_revision,
            current: world.revision(),
        });
    }

    let mut v = Validator {
        world,
        purpose: &request.purpose,
        issues: Vec::new(),
        commands: Vec::new(),
        revealed: BTreeSet::new(),
        new_secrets: Vec::new(),
        spoken: Vec::new(),
        introductions: 0,
    };
    if proposal.schema_version != SCHEMA_VERSION {
        v.issue(format!("schema_version {}", proposal.schema_version));
    }
    if proposal.request_id != request.request_id.as_str() {
        v.issue("request_id does not match the request");
    }
    if proposal.base_revision != request.base_revision.get() {
        v.issue("base_revision does not match the request");
    }
    let presentation = sanitize(&proposal.presentation, true);
    if request.purpose == NarrativePurpose::FloorPreparation && !presentation.is_empty() {
        v.issue("floor preparation is hidden from the player; presentation must be empty");
    }
    // Checked up front with numbers, so a repair request can fix it; the
    // engine's own check stops at the first excess thread.
    let new_threads = proposal
        .intents
        .iter()
        .filter(|i| matches!(i, ProposedIntent::OpenThread { .. }))
        .count();
    let open = world.open_thread_count();
    let max = dungeon404_domain::world::limits::MAX_OPEN_THREADS;
    if open + new_threads > max {
        v.issue(format!(
            "too many open_thread intents: {new_threads} proposed, {open} already open, at most {max} may be open"
        ));
    }
    for intent in proposal.intents {
        v.intent(intent);
    }
    if let NarrativePurpose::Dialogue { .. } = request.purpose
        && v.spoken.is_empty()
    {
        v.issue("dialogue response contains no line");
    }
    v.check_leaks(&presentation);
    if !v.issues.is_empty() {
        return Err(ValidationError::Rejected(v.issues));
    }

    let batch = NarrativeBatch {
        request_id: request.request_id.clone(),
        base_revision: request.base_revision,
        presentation,
        commands: v.commands,
    };
    // Authoritative dry run on a scratch copy: the engine has the final word.
    match world.clone().execute(&Command::Narrative(batch.clone())) {
        Ok(_) => {}
        Err(DomainError::StaleRevision { base, current }) => {
            return Err(ValidationError::Stale { base, current });
        }
        Err(DomainError::DuplicateRequest(id)) => return Err(ValidationError::Duplicate(id)),
        Err(e) => return Err(ValidationError::Rejected(vec![e.to_string()])),
    }
    Ok(ValidatedProposal { batch })
}

struct Validator<'a> {
    world: &'a World,
    purpose: &'a NarrativePurpose,
    issues: Vec<String>,
    commands: Vec<NarrativeCommand>,
    /// Facts revealed by this proposal (may be leaked in text).
    revealed: BTreeSet<String>,
    /// Statements of secrets created by this proposal.
    new_secrets: Vec<String>,
    /// Dialogue lines, for leak checks.
    spoken: Vec<String>,
    introductions: usize,
}

impl Validator<'_> {
    fn issue(&mut self, msg: impl Into<String>) {
        self.issues.push(msg.into());
    }

    fn speaker(&self) -> Option<CharacterId> {
        match self.purpose {
            NarrativePurpose::Dialogue { speaker } => Some(*speaker),
            _ => None,
        }
    }

    fn text(&mut self, field: &str, raw: &str) -> String {
        let clean = sanitize(raw, false);
        if clean.is_empty() {
            self.issue(format!("{field} is empty"));
        }
        clean
    }

    fn char_ref(&mut self, raw: &str) -> Option<CharRef> {
        if raw.starts_with('@') {
            return Some(CharRef::Temp(TempRef(raw.to_owned())));
        }
        match CharacterId::parse_ref(raw) {
            Some(id) if self.world.character(id).is_some() => Some(CharRef::Id(id)),
            _ => {
                self.issue(format!("unknown character reference {:?}", short(raw)));
                None
            }
        }
    }

    fn party_ref(&mut self, raw: &str) -> Option<PartyRef> {
        if raw == "player" {
            Some(PartyRef::Player)
        } else {
            self.char_ref(raw).map(PartyRef::Character)
        }
    }

    fn fact_ref(&mut self, raw: &str) -> Option<FactRef> {
        if raw.starts_with('@') {
            return Some(FactRef::Temp(TempRef(raw.to_owned())));
        }
        match FactId::parse_ref(raw) {
            Some(id) if self.world.fact(id).is_some() => Some(FactRef::Id(id)),
            _ => {
                self.issue(format!("unknown fact reference {:?}", short(raw)));
                None
            }
        }
    }

    fn allowed(&mut self, intent: &ProposedIntent) -> bool {
        let package_only = matches!(
            intent,
            ProposedIntent::PrepareFloor { .. }
                | ProposedIntent::RequestAffordance { .. }
                | ProposedIntent::PlaceClue { .. }
        );
        let allowed = matches!(
            (self.purpose, intent),
            (NarrativePurpose::FloorPreparation, _) if !matches!(
                intent,
                ProposedIntent::Dialogue { .. } | ProposedIntent::RevealFact { .. }
            )
        ) || matches!(
            (self.purpose, intent),
            (NarrativePurpose::Opening, _) if !package_only
        ) || matches!(
            (self.purpose, intent),
            (
                NarrativePurpose::Dialogue { .. },
                ProposedIntent::Dialogue { .. }
                    | ProposedIntent::AdjustRelationship { .. }
                    | ProposedIntent::AddBelief { .. }
                    | ProposedIntent::RevealFact { .. }
                    | ProposedIntent::OfferQuest { .. },
            )
        );
        if !allowed {
            self.issue(format!(
                "intent not permitted for purpose {}",
                self.purpose.label()
            ));
        }
        allowed
    }

    /// In a dialogue the speaker can only act as itself.
    fn require_speaker(&mut self, who: &Option<CharRef>, field: &str) {
        if let Some(speaker) = self.speaker()
            && who.as_ref() != Some(&CharRef::Id(speaker))
        {
            self.issue(format!("{field} must be the speaker {speaker}"));
        }
    }

    fn intent(&mut self, intent: ProposedIntent) {
        if !self.allowed(&intent) {
            return;
        }
        match intent {
            ProposedIntent::PrepareFloor { theme } => {
                let theme = self.text("theme", &theme);
                self.commands.push(NarrativeCommand::PrepareFloor { theme });
            }
            ProposedIntent::RequestAffordance { affordance } => {
                match Affordance::from_key(&affordance).filter(|a| a.is_requestable()) {
                    Some(affordance) => self
                        .commands
                        .push(NarrativeCommand::RequestAffordance { affordance }),
                    None => self.issue(format!("unknown affordance {:?}", short(&affordance))),
                }
            }
            ProposedIntent::PlaceClue {
                secret,
                location,
                text,
            } => {
                let text = self.text("clue text", &text);
                if let Some(fact) = self.fact_ref(&secret) {
                    self.commands.push(NarrativeCommand::PlaceClue {
                        fact,
                        location: LocationRef::Key(location),
                        text,
                    });
                }
            }
            ProposedIntent::IntroduceCharacter {
                reference,
                archetype,
                tier,
                name,
                species,
                appearance,
                voice,
                traits,
                public_motive,
                private_motive,
                short_goal,
                long_goal,
                faction,
                location,
            } => {
                let preparing = *self.purpose == NarrativePurpose::FloorPreparation;
                self.introductions += 1;
                if !preparing && self.introductions > MAX_OPENING_INTRODUCTIONS {
                    self.issue("too many introductions in one beat");
                }
                // Major profiles are prepared with the floor package.
                if !(tier == Tier::Minor || preparing && tier == Tier::Major) {
                    self.issue(format!(
                        "tier {tier:?} cannot be introduced by {}",
                        self.purpose.label()
                    ));
                }
                let faction = match faction.as_deref() {
                    None => None,
                    Some(key) => match self.world.faction_by_key(key) {
                        Some(f) => Some(f.id),
                        None => {
                            self.issue(format!("unknown faction {:?}", short(key)));
                            None
                        }
                    },
                };
                // Location keys are resolved by the engine at commit time,
                // so rooms requested earlier in a package can be named.
                let location = LocationRef::Key(location);
                let identity = Identity {
                    name: self.text("name", &name),
                    species: self.text("species", &species),
                    appearance: self.text("appearance", &appearance),
                    voice: self.text("voice", &voice),
                };
                let traits = traits.iter().map(|t| self.text("trait", t)).collect();
                let psychology = Psychology {
                    traits,
                    public_motive: self.text("public_motive", &public_motive),
                    private_motive: self.text("private_motive", &private_motive),
                    short_goal: short_goal.map(|g| self.text("short_goal", &g)),
                    long_goal: long_goal.map(|g| self.text("long_goal", &g)),
                };
                self.commands.push(NarrativeCommand::IntroduceCharacter {
                    temp: TempRef(reference),
                    spec: Box::new(CharacterSpec {
                        archetype: ArchetypeId::new(archetype),
                        tier,
                        identity,
                        psychology,
                        faction,
                        location,
                    }),
                });
            }
            ProposedIntent::AddSecret {
                reference,
                subject,
                statement,
                known_by,
            } => {
                let statement = self.text("statement", &statement);
                let subject = subject.as_deref().and_then(|s| self.char_ref(s));
                let known_by = known_by.iter().filter_map(|k| self.char_ref(k)).collect();
                self.new_secrets.push(statement.clone());
                self.commands.push(NarrativeCommand::CommitFact {
                    temp: reference.map(TempRef),
                    subject,
                    statement,
                    visibility: Visibility::Hidden,
                    known_by,
                });
            }
            ProposedIntent::RevealFact { fact } => {
                let Some(fact_ref) = self.fact_ref(&fact) else {
                    return;
                };
                // An actor can only reveal what its character knows.
                if let (Some(speaker), FactRef::Id(id)) = (self.speaker(), &fact_ref) {
                    let known = self.world.fact(*id).is_some_and(|f| {
                        f.visibility == Visibility::Public || f.known_by.contains(&speaker)
                    });
                    if !known {
                        self.issue(format!("speaker {speaker} does not know {id}"));
                    }
                }
                if matches!(fact_ref, FactRef::Temp(_)) && self.speaker().is_some() {
                    self.issue("a dialogue cannot reveal a secret it just invented");
                }
                if let FactRef::Id(id) = &fact_ref {
                    self.revealed.insert(id.to_string());
                }
                self.commands
                    .push(NarrativeCommand::RevealFactToPlayer { fact: fact_ref });
            }
            ProposedIntent::AddBelief { holder, statement } => {
                let holder_ref = self.char_ref(&holder);
                self.require_speaker(&holder_ref, "belief holder");
                let statement = self.text("belief", &statement);
                if let Some(holder) = holder_ref {
                    self.commands
                        .push(NarrativeCommand::RecordBelief { holder, statement });
                }
            }
            ProposedIntent::AdjustRelationship { from, to, delta } => {
                let from = self.party_ref(&from);
                let to = self.party_ref(&to);
                if self.speaker().is_some() {
                    let from_char = match &from {
                        Some(PartyRef::Character(c)) => Some(c.clone()),
                        _ => None,
                    };
                    self.require_speaker(&from_char, "relationship source");
                }
                if let (Some(from), Some(to)) = (from, to) {
                    self.commands
                        .push(NarrativeCommand::AdjustRelationship { from, to, delta });
                }
            }
            ProposedIntent::OpenThread { reference, stakes } => {
                let stakes = self.text("stakes", &stakes);
                self.commands.push(NarrativeCommand::OpenThread {
                    temp: reference.map(TempRef),
                    stakes,
                });
            }
            ProposedIntent::Dialogue { speaker, line } => {
                let speaker_ref = self.char_ref(&speaker);
                self.require_speaker(&speaker_ref, "dialogue speaker");
                let line = self.text("line", &line);
                self.spoken.push(line.clone());
                if let Some(speaker) = speaker_ref {
                    self.commands
                        .push(NarrativeCommand::Dialogue { speaker, line });
                }
            }
            ProposedIntent::OfferQuest {
                reference,
                giver,
                primitive: crate::proposal::QuestPrimitiveKind::Retrieve,
                item,
                location,
                reward_tier,
            } => {
                let giver_ref = self.char_ref(&giver);
                // In a dialogue only the speaker can offer work.
                self.require_speaker(&giver_ref, "quest giver");
                if !dungeon404_domain::content::item_template(&item).is_some_and(|t| t.quest_target)
                {
                    self.issue(format!("{:?} is not a quest item", short(&item)));
                }
                if let Some(giver) = giver_ref {
                    self.commands.push(NarrativeCommand::OfferQuest {
                        temp: reference.map(TempRef),
                        giver,
                        item_template: item,
                        location: LocationRef::Key(location),
                        reward: reward_tier,
                    });
                }
            }
        }
    }

    /// Heuristic: player-visible text must not quote hidden canon that the
    /// player does not know and this proposal does not reveal. Semantic
    /// paraphrase detection needs an editor pass (later milestone).
    fn check_leaks(&mut self, presentation: &str) {
        let visible: Vec<String> = std::iter::once(presentation.to_owned())
            .chain(self.spoken.iter().cloned())
            .map(|t| normalize(&t))
            .collect();
        let mut secrets: Vec<(String, String)> = self
            .world
            .facts()
            .filter(|f| {
                !self.world.player_knows(f.id) && !self.revealed.contains(&f.id.to_string())
            })
            .map(|f| (f.id.to_string(), normalize(&f.statement)))
            .collect();
        secrets.extend(
            self.new_secrets
                .iter()
                .map(|s| ("new secret".to_owned(), normalize(s))),
        );
        for (id, secret) in secrets {
            if secret.chars().count() >= LEAK_MIN_CHARS
                && visible.iter().any(|v| v.contains(&secret))
            {
                self.issue(format!("visible text leaks hidden fact ({id})"));
            }
        }
    }
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn short(text: &str) -> String {
    sanitize(&text.chars().take(40).collect::<String>(), false)
}
