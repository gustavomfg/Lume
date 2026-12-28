//! The requests of the project's library.

use lume_core::library::MessagesRequest;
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
