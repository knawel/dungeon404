//! The finale's content (`content/endings.toml`): the endings, what became
//! of each person, and the player's own lines. [`crate::finale`] picks from
//! it.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::catalog::{Catalog, ContentError, unique};
use super::dialogue::{Condition, StoryKeys, check_text};

/// In every list the first entry that fits is used.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endings {
    pub ending: Vec<EndingDef>,
    pub epilogue: Vec<EpilogueDef>,
    pub you: Vec<TextDef>,
    /// Most restarts first.
    pub restarts: Vec<RestartLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndingDef {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub when: Vec<Condition>,
    /// Paragraphs; the `how` line goes after the first.
    pub text: Vec<String>,
    pub sign_off: String,
    pub how: Vec<TextDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextDef {
    #[serde(default)]
    pub when: Vec<Condition>,
    pub text: String,
}

/// What became of one cast member or boss.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EpilogueDef {
    pub character: String,
    pub entry: Vec<EpilogueEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EpilogueEntry {
    /// Only with one of these endings; any if left out.
    pub endings: Option<Vec<String>>,
    /// The "speaker" is the person this is about.
    #[serde(default)]
    pub when: Vec<Condition>,
    pub text: String,
}

/// Said when floors were started again at least this often; `{n}` is how
/// often.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartLine {
    pub at_least: u32,
    pub text: String,
}

/// The last of a list must always fit, and nothing before it may.
fn check_fallback(at: &str, always: &[bool], needed: bool) -> Result<(), ContentError> {
    let bad = |why: &str| Err(ContentError::Invalid(format!("{at}: {why}")));
    match always.split_last() {
        None => bad("no entries"),
        Some((_, rest)) if rest.contains(&true) => bad("an entry after one that always fits"),
        Some((false, _)) if needed => bad("the last entry must have no conditions"),
        Some(_) => Ok(()),
    }
}

impl Catalog {
    /// Called after every floor was validated, with everything they set.
    pub(super) fn validate_endings(&self, story: &StoryKeys) -> Result<(), ContentError> {
        let e = &self.endings;
        let bad = |msg: String| Err(ContentError::Invalid(msg));

        unique("ending", e.ending.iter().map(|d| d.key.as_str()))?;
        let always: Vec<bool> = e.ending.iter().map(|d| d.when.is_empty()).collect();
        check_fallback("endings", &always, true)?;
        for d in &e.ending {
            let at = format!("ending {}", d.key);
            check_text(&at, &d.title)?;
            check_text(&at, &d.sign_off)?;
            if d.text.is_empty() {
                return bad(format!("{at}: no text"));
            }
            for t in &d.text {
                check_text(&at, t)?;
            }
            self.check_ending_conditions(&at, &d.when, None, story)?;
            self.check_texts(&at, &d.how, story)?;
        }
        self.check_texts("you", &e.you, story)?;

        unique("epilogue", e.epilogue.iter().map(|p| p.character.as_str()))?;
        let endings: BTreeSet<&str> = e.ending.iter().map(|d| d.key.as_str()).collect();
        for p in &e.epilogue {
            let at = format!("epilogue {}", p.character);
            // The boss of an earlier floor may be left out: it has a
            // future only if it was talked down.
            let earlier_boss = self
                .floors
                .iter()
                .rev()
                .skip(1)
                .any(|f| f.def.boss.key == p.character);
            let always: Vec<bool> = p
                .entry
                .iter()
                .map(|x| x.endings.is_none() && x.when.is_empty())
                .collect();
            check_fallback(&at, &always, !earlier_boss)?;
            for x in &p.entry {
                check_text(&at, &x.text)?;
                for key in x.endings.iter().flatten() {
                    if !endings.contains(key.as_str()) {
                        return Err(ContentError::UnknownRef {
                            owner: at,
                            kind: "ending",
                            key: key.clone(),
                        });
                    }
                }
                if x.endings.as_ref().is_some_and(Vec::is_empty) {
                    return bad(format!("{at}: an entry for no ending"));
                }
                self.check_ending_conditions(&at, &x.when, Some(&p.character), story)?;
            }
        }
        // Nobody the player can meet is left out, and nobody else is in.
        let told: BTreeSet<&str> = e.epilogue.iter().map(|p| p.character.as_str()).collect();
        let last = self.floors.last().map(|f| f.def.boss.key.as_str());
        let cast = self.floors.iter().flat_map(|f| &f.def.cast);
        for key in cast.map(|c| c.key.as_str()).chain(last) {
            if !told.contains(key) {
                return bad(format!("endings: no epilogue for {key}"));
            }
        }
        let index = self.floors.len().saturating_sub(1);
        if let Some(key) = told.iter().find(|k| !self.character_upto(index, k)) {
            return Err(ContentError::UnknownRef {
                owner: "endings".into(),
                kind: "character",
                key: (*key).to_owned(),
            });
        }

        for r in &e.restarts {
            check_text("restarts", &r.text)?;
        }
        if !e.restarts.is_sorted_by(|a, b| a.at_least > b.at_least)
            || e.restarts.last().map(|r| r.at_least) != Some(1)
        {
            return bad("restarts: must go down to at_least = 1".into());
        }
        Ok(())
    }

    fn check_texts(
        &self,
        at: &str,
        texts: &[TextDef],
        story: &StoryKeys,
    ) -> Result<(), ContentError> {
        let always: Vec<bool> = texts.iter().map(|t| t.when.is_empty()).collect();
        check_fallback(at, &always, true)?;
        for t in texts {
            check_text(at, &t.text)?;
            self.check_ending_conditions(at, &t.when, None, story)?;
        }
        Ok(())
    }

    /// Conditions as in dialogue, read at the very end. Those about a
    /// speaker need `about`.
    fn check_ending_conditions(
        &self,
        at: &str,
        when: &[Condition],
        about: Option<&str>,
        story: &StoryKeys,
    ) -> Result<(), ContentError> {
        let last = self.floors.len().saturating_sub(1);
        for c in when {
            let personal = matches!(
                c,
                Condition::Met(_)
                    | Condition::Remembers(_)
                    | Condition::NotRemembers(_)
                    | Condition::TrustAtLeast(_)
                    | Condition::TrustBelow(_)
                    | Condition::Hostile(_)
            );
            if personal && about.is_none() {
                return Err(ContentError::Invalid(format!(
                    "{at}: {c:?} is about a person, and this text is not"
                )));
            }
            let mut flags = Vec::new();
            let mut memories = Vec::new();
            self.check_condition(last, at, c, &mut flags, &mut |m| memories.push(m))?;
            if let Some(f) = flags.iter().find(|f| !story.has_flag(f)) {
                return Err(ContentError::UnknownRef {
                    owner: at.to_owned(),
                    kind: "flag",
                    key: (*f).to_owned(),
                });
            }
            let known = |m: &str| about.is_some_and(|who| story.has_memory(who, m));
            if let Some(m) = memories.iter().find(|m| !known(m)) {
                return Err(ContentError::UnknownRef {
                    owner: at.to_owned(),
                    kind: "memory",
                    key: (*m).to_owned(),
                });
            }
        }
        Ok(())
    }
}
