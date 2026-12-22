//! Prompt set `prompts/v4`, embedded at build time (ADR 0002 §4).
//!
//! Prompts are trusted, versioned assets. `prompts/v4/MANIFEST` pins a hash
//! of each file; a test fails when a prompt changes without the manifest
//! (and, for a behavioural change, `PROMPT_VERSION`) being updated.

use dungeon404_narrative::NarrativePurpose;

/// Directory name of the embedded set; equals `dungeon404_narrative::PROMPT_VERSION`.
pub const PROMPT_SET: &str = "v4";

pub const SYSTEM: &str = include_str!("../../../../prompts/v4/system.md");
pub const FLOOR_ADJUSTMENT: &str = include_str!("../../../../prompts/v4/floor_adjustment.md");
pub const MANIFEST: &str = include_str!("../../../../prompts/v4/MANIFEST");

/// Every embedded prompt file, by file name.
pub const FILES: &[(&str, &str)] = &[
    ("system.md", SYSTEM),
    ("floor_adjustment.md", FLOOR_ADJUSTMENT),
];

/// Instructions for `purpose`: the shared system prompt plus the task.
pub fn instructions(purpose: &NarrativePurpose) -> Option<String> {
    let task: Option<&str> = match purpose {
        NarrativePurpose::FloorAdjustment { .. } => Some(FLOOR_ADJUSTMENT),
    };
    task.map(|t| format!("{}\n{}", SYSTEM.trim_end(), t))
}

/// Manifest line for a file: `<fnv1a-64 hex>  <name>`.
pub fn manifest_line(name: &str, text: &str) -> String {
    let hash = dungeon404_domain::StateHash::of_bytes(text.as_bytes());
    format!("{:016x}  {name}", hash.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_set_matches_version_and_manifest() {
        assert_eq!(PROMPT_SET, dungeon404_narrative::PROMPT_VERSION);
        let expected: String = FILES
            .iter()
            .map(|(name, text)| manifest_line(name, text) + "\n")
            .collect();
        if std::env::var_os("DUNGEON404_UPDATE_FIXTURES").is_some() {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../prompts/v4/MANIFEST");
            std::fs::write(path, &expected).expect("write manifest");
            return;
        }
        assert_eq!(
            MANIFEST, expected,
            "prompts/v4 changed: if behaviour changed, start prompts/v5 and bump \
             PROMPT_VERSION; for a typo fix regenerate the manifest with \
             DUNGEON404_UPDATE_FIXTURES=1"
        );
    }

    #[test]
    fn supported_purposes_have_prompts() {
        let p = NarrativePurpose::FloorAdjustment {
            floor: "showroom".into(),
        };
        assert_eq!(instructions(&p).is_some(), p.is_supported());
    }
}
