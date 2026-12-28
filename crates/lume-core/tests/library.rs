//! The requests of the project's library.

use lume_core::library::{ManualSuggestionRequest, MemoryListRequest, MessagesRequest};
use serde_json::{Value, json};

const ID: &str = "3f0c7a52-8d1e-4b6a-9c2f-5e7d8a9b0c1d";

fn messages(value: Value) -> bool {
    serde_json::from_value::<MessagesRequest>(value)
        .is_ok_and(|request| request.validated().is_ok())
}

#[test]
fn a_page_of_messages_names_its_conversation_and_is_bounded() {
    assert!(messages(
        json!({ "conversationId": ID, "offset": 0, "limit": 20 })
    ));
    for refused in [
        json!({ "conversationId": ID, "offset": 0, "limit": 21 }),
        json!({ "conversationId": ID, "offset": 0, "limit": 0 }),
        json!({ "conversationId": ID, "offset": -1, "limit": 5 }),
        json!({ "conversationId": "x", "offset": 0, "limit": 5 }),
        json!({ "conversationId": ID, "limit": 5 }),
        json!({ "conversationId": ID, "offset": 0, "limit": 5, "role": "user" }),
    ] {
        assert!(!messages(refused.clone()), "{refused} is refused");
    }
}

#[test]
fn a_page_of_memories_names_its_project_and_is_bounded() {
    let read = |value: Value| {
        serde_json::from_value::<MemoryListRequest>(value).is_ok_and(|r| r.validated().is_ok())
    };
    assert!(read(json!({ "workspace": "/w", "offset": 0, "limit": 50 })));
    assert!(read(
        json!({ "workspace": "/w", "offset": 50, "limit": 50, "status": "candidate" })
    ));
    for refused in [
        json!({ "workspace": "/w", "offset": 0, "limit": 51 }),
        json!({ "workspace": "/w", "offset": 0, "limit": 5, "status": null }),
        json!({ "workspace": "/w", "offset": 0, "limit": 5, "status": "deleted" }),
        json!({ "offset": 0, "limit": 5 }),
    ] {
        assert!(!read(refused.clone()), "{refused} is refused");
    }
}

#[test]
fn a_written_suggestion_is_bounded_and_names_only_files_of_the_project() {
    let read = |field: &str, value: Value| {
        let mut input = json!({
            "workspace": "/w", "title": " Um  título ", "description": " d ",
            "category": "bug", "severity": "high", "affectedFiles": ["./src/a.rs", "src/a.rs"],
        });
        input[field] = value;
        serde_json::from_value::<ManualSuggestionRequest>(input)
            .ok()
            .and_then(|request| request.into_input().ok())
    };
    let (workspace, input) = read("workspace", json!("/w")).expect("inside the contract");
    assert_eq!(workspace, "/w");
    assert_eq!(input.title, "Um título");
    assert_eq!(input.description, "d");
    assert_eq!(input.affected_files, ["src/a.rs"]);
    for (field, value) in [
        ("title", json!("\u{7}")),
        ("title", json!("x".repeat(201))),
        ("description", json!(" ")),
        ("description", json!("x".repeat(4_001))),
        ("category", json!("other")),
        ("affectedFiles", json!(["/etc/passwd"])),
        ("affectedFiles", json!([".env"])),
        ("affectedFiles", json!(vec!["a.rs"; 21])),
        ("source", json!("Análise do agente")),
    ] {
        assert!(
            read(field, value.clone()).is_none(),
            "{field} {value} is refused"
        );
    }
}
