//! Enforces the workspace dependency direction from docs/ARCHITECTURE.md:
//! domain <- narrative <- application <- infrastructure <- cli, with the
//! domain free of database, UI, HTTP and async dependencies.

use std::path::PathBuf;

fn dependencies(krate: &str) -> Vec<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(krate)
        .join("Cargo.toml");
    let text = std::fs::read_to_string(&path).expect("manifest");
    let mut deps = Vec::new();
    let mut in_deps = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // Only normal dependencies; dev-dependencies may use test tools.
            in_deps = line == "[dependencies]";
            continue;
        }
        if in_deps && let Some((name, _)) = line.split_once('=') {
            deps.push(name.trim().to_owned());
        }
    }
    deps
}

const FORBIDDEN_IN_CORE: &[&str] = &[
    "rusqlite",
    "ratatui",
    "crossterm",
    "reqwest",
    "tokio",
    "hyper",
];

fn assert_allowed(krate: &str, internal_allowed: &[&str], forbidden: &[&str]) {
    for dep in dependencies(krate) {
        if dep.starts_with("dungeon404") {
            assert!(
                internal_allowed.contains(&dep.as_str()),
                "{krate} must not depend on {dep}"
            );
        }
        assert!(
            !forbidden.contains(&dep.as_str()),
            "{krate} must not depend on {dep}"
        );
    }
}

#[test]
fn domain_has_no_internal_or_io_dependencies() {
    assert_allowed("domain", &[], FORBIDDEN_IN_CORE);
}

#[test]
fn narrative_depends_only_on_domain() {
    assert_allowed("narrative", &["dungeon404-domain"], FORBIDDEN_IN_CORE);
}

#[test]
fn application_does_not_know_infrastructure() {
    assert_allowed(
        "application",
        &["dungeon404-domain", "dungeon404-narrative"],
        FORBIDDEN_IN_CORE,
    );
}

#[test]
fn infrastructure_has_no_ui() {
    assert_allowed(
        "infrastructure",
        &[
            "dungeon404-domain",
            "dungeon404-narrative",
            "dungeon404-application",
        ],
        &["ratatui", "crossterm"],
    );
}

#[test]
fn parser_sees_dependencies() {
    assert!(dependencies("cli").contains(&"ratatui".to_owned()));
    assert!(dependencies("domain").contains(&"rand_chacha".to_owned()));
}
