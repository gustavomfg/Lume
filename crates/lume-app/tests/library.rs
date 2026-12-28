//! The project's library: what the reads return, and what they refuse.

mod common;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::error::CommandError;
use lume_app::{library, services};
use lume_core::ipc::ai::SaveAssistantRequest;
use lume_core::library::MessagesRequest;
use lume_db::store::Store;
use serde_json::{Value, json};

/// The shell over an empty data folder, with one real folder saved as a project.
fn opened(name: &str) -> (Scratch, Persistence, String) {
    let scratch = Scratch::new(name);
    let project = scratch.path().join("project");
    std::fs::create_dir(&project).expect("the folder is created");
    let path = project.to_string_lossy().into_owned();
    let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
    persistence
        .store
        .lock()
        .expect("not poisoned")
        .workspaces()
        .touch(&path)
        .expect("the project is saved");
    (scratch, persistence, path)
}

fn save(store: &Store, conversation: &str, content: &str, metadata: Option<Value>) {
    services::ai_save_assistant(
        store,
        &[],
        &SaveAssistantRequest {
            conversation_id: conversation.to_string(),
            content: content.to_string(),
            metadata,
        },
    )
    .expect("the answer is saved");
}

fn messages(conversation: &str, offset: u32, limit: usize) -> MessagesRequest {
    MessagesRequest {
        conversation_id: conversation.to_string(),
        offset,
        limit,
    }
}

#[test]
fn the_messages_of_a_conversation_are_read_in_pages_from_the_newest() {
    let (_scratch, persistence, path) = opened("library-messages");
    let store = persistence.store.lock().expect("not poisoned");
    let conversation = services::conversation_create(&store, &[], &path).expect("created");
    let metadata = json!({ "question": "Q", "agents": [{ "mode": "review", "answer": "c" }] });
    save(&store, &conversation.id, "a", None);
    save(&store, &conversation.id, "b", None);
    save(&store, &conversation.id, "c", Some(metadata.clone()));

    let newest =
        library::messages_page(&store, &[], &messages(&conversation.id, 0, 2)).expect("read");
    let texts: Vec<_> = newest.items.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(texts, ["b", "c"], "oldest first inside the page");
    assert!(newest.has_more);
    let stored: Value =
        serde_json::from_str(newest.items[1].metadata.as_deref().expect("metadata")).unwrap();
    assert_eq!(stored, metadata, "each agent's answer comes back apart");

    let older =
        library::messages_page(&store, &[], &messages(&conversation.id, 2, 2)).expect("read");
    assert_eq!(older.items[0].content, "a");
    assert!(!older.has_more);
}

#[test]
fn messages_are_refused_without_the_conversation_or_its_project() {
    let (_scratch, persistence, path) = opened("library-messages-refused");
    let store = persistence.store.lock().expect("not poisoned");
    let conversation = services::conversation_create(&store, &[], &path).expect("created");
    let absent = messages("3f0c7a52-8d1e-4b6a-9c2f-5e7d8a9b0c1d", 0, 5);
    assert_eq!(
        library::messages_page(&store, &[], &absent),
        Err(CommandError::UnknownConversation)
    );
    services::workspace_remove(&store, &path).expect("removed");
    assert_eq!(
        library::messages_page(&store, &[], &messages(&conversation.id, 0, 5)),
        Err(CommandError::UnknownWorkspace),
        "a conversation is read only while its project is authorized"
    );
}

#[test]
fn the_first_saved_question_names_its_conversation_and_a_later_one_does_not() {
    let (_scratch, persistence, path) = opened("library-title");
    let store = persistence.store.lock().expect("not poisoned");
    let conversation = services::conversation_create(&store, &[], &path).expect("created");
    let title = || {
        store
            .conversations()
            .get(&conversation.id)
            .expect("read")
            .expect("saved")
            .title
    };
    save(&store, &conversation.id, "a", None);
    assert_eq!(title(), "Nova conversa", "an answer without its question");
    save(
        &store,
        &conversation.id,
        "b",
        Some(json!({ "question": "Onde fica  o parser?" })),
    );
    assert_eq!(title(), "Onde fica o parser?");
    save(
        &store,
        &conversation.id,
        "c",
        Some(json!({ "question": "Outra" })),
    );
    assert_eq!(title(), "Onde fica o parser?");
}
