//! The finale: which authored ending a finished campaign gets, and what
//! became of the people in it. Read-only and deterministic: the same state
//! always has the same finale, so nothing about it is stored.

use crate::character::Character;
use crate::content::{self, Condition};
use crate::world::World;

/// The texts of a finished campaign's ending, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finale {
    /// Key of the ending in `content/endings.toml`.
    pub key: &'static str,
    pub title: &'static str,
    pub text: Vec<&'static str>,
    /// Character key and what became of them, for everyone the player met.
    pub people: Vec<(&'static str, &'static str)>,
    pub you: &'static str,
    /// Present if floors were started again after a defeat.
    pub restarts: Option<String>,
    pub sign_off: &'static str,
}

impl World {
    /// The ending, once the campaign is complete.
    pub fn finale(&self) -> Option<Finale> {
        if !self.is_campaign_completed() {
            return None;
        }
        let content = &content::catalog().endings;
        let last_boss = content::catalog().floors.last()?.def.boss.key.as_str();
        // Validation lets only epilogue entries ask about their speaker; the
        // other texts are read as if to the last boss.
        let boss = self.known_character_by_key(last_boss)?;
        let holds = |about: &Character, when: &[Condition]| {
            when.iter().all(|c| self.condition_holds(about, c))
        };

        let ending = content.ending.iter().find(|e| holds(boss, &e.when))?;
        let how = ending.how.iter().find(|h| holds(boss, &h.when))?;
        let mut text: Vec<&str> = ending.text.iter().map(String::as_str).collect();
        text.insert(1.min(text.len()), &how.text);

        let mut people = Vec::new();
        for p in &content.epilogue {
            let Some(c) = self.known_character_by_key(&p.character) else {
                continue;
            };
            if c.interactions == 0 && p.character != last_boss {
                continue;
            }
            let fits = p.entry.iter().find(|x| {
                x.endings.as_ref().is_none_or(|e| e.contains(&ending.key)) && holds(c, &x.when)
            });
            if let Some(x) = fits {
                people.push((p.character.as_str(), x.text.as_str()));
            }
        }

        let n = self.restarts();
        Some(Finale {
            key: &ending.key,
            title: &ending.title,
            text,
            people,
            you: &content.you.iter().find(|y| holds(boss, &y.when))?.text,
            restarts: content
                .restarts
                .iter()
                .find(|r| n >= r.at_least)
                .map(|r| r.text.replace("{n}", &n.to_string())),
            sign_off: &ending.sign_off,
        })
    }
}
