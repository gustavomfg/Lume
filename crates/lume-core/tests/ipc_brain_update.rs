//! The request of `brain_update`. A request must change something, and each field that is present is checked the way
//! the schema checks it.

use lume_core::brain_memory::{BrainMemoryKind, BrainMemoryStatus};
use lume_core::ipc::brain::BrainMemoryUpdateRequest;
use serde_json::{Value, json};

const PROJECT: &str = "/work/alpha";
const MEMORY: &str = "7a1d2c3e-4f50-4a61-8b72-9c83d4e5f607";

fn with(change: Value) -> Value {
    let mut value = json!({ "workspace": PROJECT, "memoryId": MEMORY });
    for (key, field) in change.as_object().expect("a change is an object") {
        value[key] = field.clone();
    }
    value
}

fn parse(value: Value) -> Result<BrainMemoryUpdateRequest, serde_json::Error> {
    serde_json::from_value(value)
}

fn refused(value: Value) -> bool {
    parse(value).is_err()
}

#[test]
fn a_single_change_is_read_and_the_other_fields_stay_absent() {
    let request = parse(with(json!({ "status": "active" }))).expect("the request is valid");
    assert_eq!(request.status, Some(BrainMemoryStatus::Active));
    assert_eq!(request.content, None);
    assert_eq!(request.kind, None);
}

#[test]
fn a_request_that_changes_nothing_is_refused() {
    assert!(refused(json!({ "workspace": PROJECT, "memoryId": MEMORY })));
}

#[test]
fn content_follows_the_create_rules() {
    let request = parse(with(json!({ "content": "  A changed note  " }))).expect("valid");
    assert_eq!(request.content.as_deref(), Some("A changed note"));
    assert!(
        refused(with(json!({ "content": "   " }))),
        "empty after trimming"
    );
    assert!(
        refused(with(json!({ "content": "token=abcdefghijklmnop" }))),
        "a credential"
    );
    assert!(
        refused(with(json!({ "content": "a".repeat(8_001) }))),
        "too long"
    );
}

#[test]
fn kind_and_status_must_be_in_the_schema_and_no_other_field_is_changed() {
    let request = parse(with(json!({ "kind": "learning", "status": "archived" }))).expect("valid");
    assert_eq!(request.kind, Some(BrainMemoryKind::Learning));
    assert_eq!(request.status, Some(BrainMemoryStatus::Archived));
    for change in [
        json!({ "status": "deleted" }),
        json!({ "kind": "opinion" }),
        json!({ "status": "active", "scope": "conversation" }),
        json!({ "status": "active", "confidence": 100 }),
    ] {
        assert!(refused(with(change.clone())), "{change} is refused");
    }
}

#[test]
fn ids_are_required_uuids_and_unknown_fields_are_refused() {
    assert!(
        refused(json!({ "workspace": PROJECT, "status": "active" })),
        "no memory id"
    );
    assert!(
        refused(json!({ "memoryId": MEMORY, "status": "active" })),
        "no project"
    );
    assert!(refused(with(
        json!({ "memoryId": "not-a-uuid", "status": "active" })
    )));
    assert!(refused(with(
        json!({ "status": "active", "theme": "dark" })
    )));
}
