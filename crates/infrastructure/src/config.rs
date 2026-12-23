//! Typed `config.toml` (docs/OPENAI.md). Unknown keys are errors, every
//! section is optional and defaults to the values in `config.example.toml`.
//! The file never holds secrets: `api_key_env` names the environment
//! variable that does.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

use crate::budget::{Caps, ModelPrice, Pricing};
use crate::worker::WorkerConfig;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("invalid config: {0}")]
    Parse(String),
    #[error("invalid config: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// No model at all: the fallback rules set up every floor.
    Offline,
    /// Local deterministic stand-in; no network.
    Mock,
    /// OpenAI Responses API (M1 slice 5).
    Openai,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reasoning {
    None,
    Minimal,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub openai: OpenAiConfig,
    pub budget: BudgetConfig,
    /// USD per million tokens, by model id. Entries given in the file
    /// override or extend the built-in table (docs/OPENAI.md, provisional).
    pub pricing: BTreeMap<String, PriceConfig>,
    pub logging: LoggingConfig,
    pub generation: GenerationConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            openai: OpenAiConfig::default(),
            budget: BudgetConfig::default(),
            pricing: default_pricing(),
            logging: LoggingConfig::default(),
            generation: GenerationConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceConfig {
    pub input_usd_per_million: f64,
    pub output_usd_per_million: f64,
}

/// Standard short-context list prices checked 2026-12-17 (docs/OPENAI.md).
fn default_pricing() -> BTreeMap<String, PriceConfig> {
    [
        ("gpt-6.2-sol", 2.0, 10.0),
        ("gpt-6-luna", 0.10, 0.50),
        ("gpt-6.1-terra", 1.0, 5.0),
        ("gpt-6.3-astra", 8.0, 40.0),
    ]
    .into_iter()
    .map(|(m, i, o)| {
        (
            m.to_owned(),
            PriceConfig {
                input_usd_per_million: i,
                output_usd_per_million: o,
            },
        )
    })
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct OpenAiConfig {
    pub provider: ProviderKind,
    pub api_key_env: String,
    pub director_model: String,
    pub actor_model: String,
    pub editor_model: String,
    pub director_reasoning: Reasoning,
    pub actor_reasoning: Reasoning,
    pub editor_reasoning: Reasoning,
    pub max_output_tokens: u32,
    pub target_input_tokens: u32,
    pub timeout_seconds: u64,
    pub max_concurrent: u8,
    pub max_transient_retries: u8,
    pub max_repair_attempts: u8,
    pub store: bool,
}

impl Default for OpenAiConfig {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Offline,
            api_key_env: "OPENAI_API_KEY".into(),
            director_model: "gpt-6.2-sol".into(),
            actor_model: "gpt-6.2-sol".into(),
            editor_model: "gpt-6-luna".into(),
            director_reasoning: Reasoning::Medium,
            actor_reasoning: Reasoning::Low,
            editor_reasoning: Reasoning::Low,
            max_output_tokens: 3000,
            target_input_tokens: 4000,
            timeout_seconds: 60,
            max_concurrent: 2,
            max_transient_retries: 1,
            max_repair_attempts: 1,
            store: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BudgetConfig {
    pub session_usd: f64,
    pub campaign_usd: f64,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self {
            session_usd: 2.0,
            campaign_usd: 10.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LoggingConfig {
    /// Log prompts and model output. Off by default; never logs secrets.
    pub raw_prompts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GenerationConfig {
    /// Request the next floor's adjustment before the floor ends (M3).
    pub prefetch_next_floor: bool,
}

/// Keys of the v2.0 runtime-generation design (removed in M2). They are
/// dropped with a warning, so an old `config.toml` still loads.
const OBSOLETE_KEYS: &[(&str, &[&str])] = &[
    (
        "generation",
        &[
            "max_initial_npcs",
            "max_major_threads",
            "floor_max_output_tokens",
            "floor_timeout_seconds",
        ],
    ),
    ("simulation", &[]),
];

/// Remove obsolete keys (a whole table when its list is empty) and name
/// what was removed.
fn drop_obsolete(table: &mut toml::Table) -> Vec<String> {
    let mut dropped = Vec::new();
    for (section, keys) in OBSOLETE_KEYS {
        if keys.is_empty() {
            if table.remove(*section).is_some() {
                dropped.push(format!("[{section}]"));
            }
            continue;
        }
        if let Some(toml::Value::Table(t)) = table.get_mut(*section) {
            for key in *keys {
                if t.remove(*key).is_some() {
                    dropped.push(format!("{section}.{key}"));
                }
            }
        }
    }
    dropped
}

impl Config {
    /// Load `path`. A missing file at the default location means defaults;
    /// a missing file the player named explicitly is an error.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => Ok(Self::default()),
            Err(source) => Err(ConfigError::Read {
                path: path.display().to_string(),
                source,
            }),
        }
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut table: toml::Table =
            toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        let dropped = drop_obsolete(&mut table);
        if !dropped.is_empty() {
            tracing::warn!(
                keys = %dropped.join(", "),
                "config: ignoring settings that no longer exist; remove them from config.toml"
            );
        }
        let config: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|e: toml::de::Error| ConfigError::Parse(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let o = &self.openai;
        let bad = |m: String| Err(ConfigError::Invalid(m));
        let env = &o.api_key_env;
        if env.is_empty()
            || !env
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            return bad(format!(
                "openai.api_key_env {env:?} is not an environment variable name"
            ));
        }
        for (name, model) in [
            ("director_model", &o.director_model),
            ("actor_model", &o.actor_model),
            ("editor_model", &o.editor_model),
        ] {
            if model.is_empty() || model.len() > 64 || model.chars().any(char::is_whitespace) {
                return bad(format!("openai.{name} {model:?} is not a model id"));
            }
        }
        check_range(
            "openai.max_output_tokens",
            o.max_output_tokens.into(),
            64,
            32_000,
        )?;
        check_range(
            "openai.target_input_tokens",
            o.target_input_tokens.into(),
            256,
            128_000,
        )?;
        check_range("openai.timeout_seconds", o.timeout_seconds, 1, 300)?;
        check_range("openai.max_concurrent", o.max_concurrent.into(), 1, 8)?;
        check_range(
            "openai.max_transient_retries",
            o.max_transient_retries.into(),
            0,
            3,
        )?;
        check_range(
            "openai.max_repair_attempts",
            o.max_repair_attempts.into(),
            0,
            2,
        )?;
        let b = &self.budget;
        for (name, v) in [
            ("session_usd", b.session_usd),
            ("campaign_usd", b.campaign_usd),
        ] {
            if !v.is_finite() || v <= 0.0 || v > 1000.0 {
                return bad(format!("budget.{name} must be in (0, 1000]"));
            }
        }
        if b.session_usd > b.campaign_usd {
            return bad("budget.session_usd exceeds budget.campaign_usd".into());
        }
        for (model, p) in &self.pricing {
            for v in [p.input_usd_per_million, p.output_usd_per_million] {
                if !v.is_finite() || !(0.0..=1000.0).contains(&v) {
                    return bad(format!("pricing.{model:?} prices must be in [0, 1000]"));
                }
            }
        }
        Ok(())
    }

    /// Built-in prices merged with the configured ones.
    pub fn pricing(&self) -> Pricing {
        let mut table = default_pricing();
        table.extend(self.pricing.clone());
        Pricing::new(
            table
                .into_iter()
                .map(|(m, p)| {
                    (
                        m,
                        ModelPrice {
                            input_usd_per_million: p.input_usd_per_million,
                            output_usd_per_million: p.output_usd_per_million,
                        },
                    )
                })
                .collect(),
        )
    }

    pub fn caps(&self) -> Caps {
        Caps::from_usd(self.budget.session_usd, self.budget.campaign_usd)
    }

    pub fn worker(&self) -> WorkerConfig {
        WorkerConfig {
            max_concurrent: usize::from(self.openai.max_concurrent),
            timeout: Duration::from_secs(self.openai.timeout_seconds),
            transient_retries: self.openai.max_transient_retries,
            ..WorkerConfig::default()
        }
    }
}

fn check_range(name: &str, value: u64, min: u64, max: u64) -> Result<(), ConfigError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(ConfigError::Invalid(format!(
            "{name} = {value} is outside {min}..={max}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_file_parses_and_defaults_match_it() {
        let example = include_str!("../../../config.example.toml");
        let parsed = Config::parse(example).expect("example parses");
        assert_eq!(parsed, Config::default());
        assert_eq!(Config::parse("").expect("empty"), Config::default());
        // Without settings nobody is shown the mock's placeholder lines.
        assert_eq!(parsed.openai.provider, ProviderKind::Offline);
    }

    #[test]
    fn unknown_keys_and_bad_values_are_rejected() {
        assert!(matches!(
            Config::parse("[openai]\napi_key = \"sk-oops\"\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::parse("[openai]\nmax_concurrent = 0\n"),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            Config::parse("[openai]\napi_key_env = \"sk-123 secret\"\n"),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            Config::parse("[budget]\nsession_usd = 20.0\ncampaign_usd = 10.0\n"),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            Config::parse("[openai]\nprovider = \"llama\"\n"),
            Err(ConfigError::Parse(_))
        ));
        assert!(matches!(
            Config::parse(
                "[pricing.m]\ninput_usd_per_million = -1.0\noutput_usd_per_million = 1.0\n"
            ),
            Err(ConfigError::Invalid(_))
        ));
        let p = Config::parse(
            "[pricing.custom]\ninput_usd_per_million = 1.0\noutput_usd_per_million = 2.0\n",
        )
        .expect("custom price")
        .pricing();
        assert!(p.price("custom").is_some() && p.price("gpt-6.2-sol").is_some());
        let c = Config::parse("[openai]\ntimeout_seconds = 5\n").expect("partial");
        assert_eq!(c.worker().timeout, Duration::from_secs(5));
        assert_eq!(c.openai.max_concurrent, 2);
    }

    #[test]
    fn obsolete_v2_settings_are_ignored() {
        let old = "[generation]\nmax_initial_npcs = 5\nfloor_timeout_seconds = 90\n\
                   prefetch_next_floor = true\n\n[simulation]\nmin_turn_interval = 20\n";
        let c = Config::parse(old).expect("old config still loads");
        assert!(c.generation.prefetch_next_floor);
        let mut t: toml::Table = toml::from_str(old).expect("toml");
        assert_eq!(
            drop_obsolete(&mut t),
            [
                "generation.max_initial_npcs",
                "generation.floor_timeout_seconds",
                "[simulation]"
            ]
        );
        // Anything else unknown is still an error.
        assert!(Config::parse("[generation]\nprefetch = true\n").is_err());
    }

    #[test]
    fn missing_default_file_means_defaults_but_named_file_must_exist() {
        let path = std::env::temp_dir().join("dungeon404-no-such-config.toml");
        assert_eq!(
            Config::load(&path, false).expect("defaults"),
            Config::default()
        );
        assert!(matches!(
            Config::load(&path, true),
            Err(ConfigError::Read { .. })
        ));
    }
}
