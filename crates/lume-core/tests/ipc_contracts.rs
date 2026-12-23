//! The settings, project and conversation contracts, checked against the samples in `fixtures/ipc`: the values each
//! one accepts and the values it refuses.

use lume_core::contracts::Conversation;
use lume_core::ipc::settings::{AppSettings, SettingsUpdate};
use lume_core::ipc::workspaces::WorkspacePage;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const SETTINGS_SET: &str = include_str!("fixtures/ipc/settings-set.json");
const SETTINGS_GET: &str = include_str!("fixtures/ipc/settings-get.json");
const WORKSPACES_LIST: &str = include_str!("fixtures/ipc/workspaces-list.json");
const CONVERSATIONS_LIST: &str = include_str!("fixtures/ipc/conversations-list.json");

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).expect("the sample file is JSON")
}

fn samples(fixture: &Value, key: &str) -> Vec<Value> {
    let samples = fixture[key]
        .as_array()
        .expect("an array of samples")
        .clone();
    assert!(!samples.is_empty(), "the samples cover {key}");
    samples
}

/// A sample the Rust type accepts must come back unchanged: the same keys and the same values.
fn accepts<T: DeserializeOwned + Serialize>(sample: &Value) -> T {
    let value: T = serde_json::from_value(sample.clone())
        .unwrap_or_else(|error| panic!("refused {sample}: {error}"));
    assert_eq!(&serde_json::to_value(&value).expect("serializes"), sample);
    value
}

fn refuses<T: DeserializeOwned>(sample: &Value) {
    assert!(
        serde_json::from_value::<T>(sample.clone()).is_err(),
        "accepted {sample}"
    );
}

#[test]
fn settings_set_accepts_what_zod_accepts_and_gives_the_output_zod_gives() {
    for sample in samples(&fixture(SETTINGS_SET), "valid") {
        let update: SettingsUpdate = serde_json::from_value(sample["input"].clone())
            .unwrap_or_else(|error| panic!("refused {}: {error}", sample["input"]));
        assert_eq!(
            serde_json::to_value(&update).expect("serializes"),
            sample["output"],
            "input {}",
            sample["input"]
        );
    }
}

#[test]
fn settings_set_refuses_what_zod_refuses() {
    for sample in samples(&fixture(SETTINGS_SET), "invalid") {
        refuses::<SettingsUpdate>(&sample["input"]);
    }
}

#[test]
fn settings_get_accepts_and_refuses_the_samples() {
    let fixture = fixture(SETTINGS_GET);
    for sample in samples(&fixture, "valid") {
        accepts::<AppSettings>(&sample);
    }
    for sample in samples(&fixture, "invalid") {
        refuses::<AppSettings>(&sample);
    }
}

#[test]
fn workspaces_list_accepts_and_refuses_the_samples() {
    let fixture = fixture(WORKSPACES_LIST);
    for sample in samples(&fixture, "valid") {
        accepts::<WorkspacePage>(&sample);
    }
    for sample in samples(&fixture, "invalid") {
        refuses::<WorkspacePage>(&sample);
    }
}

#[test]
fn conversations_list_accepts_and_refuses_the_samples() {
    let fixture = fixture(CONVERSATIONS_LIST);
    for sample in samples(&fixture, "valid") {
        accepts::<Vec<Conversation>>(&sample);
    }
    for sample in samples(&fixture, "invalid") {
        refuses::<Vec<Conversation>>(&sample);
    }
}
