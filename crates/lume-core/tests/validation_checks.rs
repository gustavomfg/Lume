//! The fixed list of checks, what offers each one, and the request that starts one.

use lume_core::validation_checks::{CheckId, ValidationStartRequest, offered_checks};
use serde_json::json;

fn offered(files: &[(&str, &str)]) -> Vec<(CheckId, Option<String>)> {
    offered_checks(|name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, text)| text.to_string())
    })
    .into_iter()
    .map(|check| (check.id, check.script))
    .collect()
}

#[test]
fn every_command_is_the_one_written_in_the_list() {
    let commands: Vec<String> = CheckId::ALL.iter().map(|id| id.command_line()).collect();
    assert_eq!(
        commands,
        [
            "cargo check",
            "cargo test",
            "cargo clippy",
            "npm run test",
            "npm run lint",
            "npm run build",
            "npm run typecheck",
            "pytest"
        ]
    );
}

#[test]
fn a_project_offers_only_what_its_manifests_have() {
    assert!(offered(&[("README.md", "cargo test")]).is_empty());
    assert_eq!(
        offered(&[("Cargo.toml", "[package]")]),
        [
            (CheckId::CargoCheck, None),
            (CheckId::CargoTest, None),
            (CheckId::CargoClippy, None)
        ]
    );
    let node = r#"{"scripts":{"lint":"eslint .","test":"echo \"Error: no test specified\" && exit 1","build":"","deploy":"rm -rf /","typecheck":7}}"#;
    assert_eq!(
        offered(&[("package.json", node)]),
        [(CheckId::NpmLint, Some("eslint .".to_string()))]
    );
    assert!(offered(&[("package.json", "{ not json")]).is_empty());
    assert!(offered(&[("package.json", r#"{"scripts":"test"}"#)]).is_empty());
    assert!(offered(&[("pyproject.toml", "[project]\nname = \"x\"")]).is_empty());
    for (name, text) in [
        ("pytest.ini", ""),
        ("pyproject.toml", "[tool.pytest.ini_options]\n"),
        ("setup.cfg", "[tool:pytest]\n"),
        ("tox.ini", "[tox]\n[pytest]\n"),
    ] {
        assert_eq!(
            offered(&[(name, text)]),
            [(CheckId::Pytest, None)],
            "{name}"
        );
    }
}

#[test]
fn the_script_of_a_project_is_shown_as_bounded_plain_text() {
    let script = format!("vitest\u{1b}[31m\nrun {}", "x".repeat(1_000));
    let manifest = json!({ "scripts": { "test": script } }).to_string();
    let shown = offered(&[("package.json", &manifest)])[0]
        .1
        .clone()
        .unwrap();
    assert!(shown.starts_with("vitestrun x"), "{shown}");
    assert_eq!(shown.chars().count(), 300);
}

#[test]
fn a_start_names_a_project_and_a_listed_check_and_nothing_else() {
    let read = |value| serde_json::from_value::<ValidationStartRequest>(value);
    assert_eq!(
        read(json!({ "workspace": "/w", "check": "cargo-test" }))
            .unwrap()
            .check,
        CheckId::CargoTest
    );
    for refused in [
        json!({ "workspace": "/w" }),
        json!({ "workspace": "/w", "check": "cargo-run" }),
        json!({ "workspace": "/w", "check": "cargo test" }),
        json!({ "workspace": "/w", "check": "cargo-test", "args": ["--", "x"] }),
        json!({ "workspace": "/w", "check": "cargo-test", "command": "sh" }),
        json!({ "workspace": "/w", "check": "cargo-test", "cwd": "/" }),
        json!({ "workspace": "/w", "check": "cargo-test", "env": { "A": "b" } }),
    ] {
        assert!(read(refused.clone()).is_err(), "{refused}");
    }
}
