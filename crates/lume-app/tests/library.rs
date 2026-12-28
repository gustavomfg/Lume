//! The project's library: what the reads return, and what they refuse.

mod common;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::error::CommandError;
use lume_app::{consent, library, services};
use lume_core::ai::consent::ProjectConsentRequest;
use lume_core::brain_memory::{BrainMemoryKind, BrainMemoryStatus};
use lume_core::ipc::ai::SaveAssistantRequest;
use lume_core::ipc::brain::{BrainMemoryCreateRequest, BrainMemoryUpdateRequest};
use lume_core::library::{ManualSuggestionRequest, MemoryListRequest, MessagesRequest};
use lume_core::suggestions::{SuggestionCategory, SuggestionSeverity, SuggestionStatus};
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

#[test]
fn the_memories_of_a_project_are_read_in_pages_and_by_status() {
    let (_scratch, persistence, path) = opened("library-memories");
    let store = persistence.store.lock().expect("not poisoned");
    let ids: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|content| {
            let request = BrainMemoryCreateRequest {
                workspace: path.clone(),
                kind: BrainMemoryKind::Fact,
                content: content.to_string(),
            };
            services::brain_create(&store, &[], &request)
                .expect("created")
                .id
        })
        .collect();
    let change = BrainMemoryUpdateRequest {
        workspace: path.clone(),
        memory_id: ids[0].clone(),
        kind: None,
        content: None,
        status: Some(BrainMemoryStatus::Active),
    };
    services::brain_update(&store, &[], &change).expect("approved");

    let request = |offset, limit, status| MemoryListRequest {
        workspace: path.clone(),
        offset,
        limit,
        status,
    };
    let first = library::memories_page(&store, &[], &request(0, 2, None)).expect("read");
    let rest = library::memories_page(&store, &[], &request(2, 2, None)).expect("read");
    assert_eq!((first.items.len(), first.has_more), (2, true));
    assert_eq!((rest.items.len(), rest.has_more), (1, false));
    let active = Some(BrainMemoryStatus::Active);
    let active = library::memories_page(&store, &[], &request(0, 5, active)).expect("read");
    assert_eq!(active.items.len(), 1);
    assert_eq!(active.items[0].id, ids[0]);

    services::workspace_remove(&store, &path).expect("removed");
    assert_eq!(
        library::memories_page(&store, &[], &request(0, 5, None)),
        Err(CommandError::UnknownWorkspace)
    );
}

#[test]
fn a_written_suggestion_joins_the_latest_ones_and_is_not_repeated_while_it_is_open() {
    let (_scratch, persistence, path) = opened("library-suggestion");
    let store = persistence.store.lock().expect("not poisoned");
    let add = |title: &str| {
        let (workspace, input) = ManualSuggestionRequest {
            workspace: path.clone(),
            title: title.to_string(),
            description: "Falta um teste".to_string(),
            category: SuggestionCategory::Testing,
            severity: SuggestionSeverity::Low,
            affected_files: vec!["src/lib.rs".to_string()],
        }
        .into_input()
        .expect("inside the contract");
        library::suggestion_add(&store, &[], &workspace, &input)
    };
    let first = add("Testar o parser").expect("stored");
    assert_eq!(first.status, SuggestionStatus::New);
    assert!(first.evidence.is_empty(), "nothing was verified");
    let second = add("Testar a leitura").expect("stored");
    assert_eq!(second.conversation_id, first.conversation_id);
    assert_eq!(add("testar  o PARSER"), Err(CommandError::SuggestionExists));
    store
        .suggestions()
        .set_status(&first.id, SuggestionStatus::Resolved, None)
        .expect("resolved");
    add("Testar o parser").expect("a closed one can be written again");
}

#[test]
fn a_removed_project_loses_its_consent_and_keeps_its_conversations() {
    let (_scratch, persistence, path) = opened("library-remove");
    let request = ProjectConsentRequest {
        workspace: path.clone(),
    };
    consent::grant(&persistence.store, request).expect("granted");
    let store = persistence.store.lock().expect("not poisoned");
    let conversation = services::conversation_create(&store, &[], &path).expect("created");
    services::workspace_remove(&store, &path).expect("removed");
    store.workspaces().touch(&path).expect("added again");
    assert_eq!(consent::is_granted(&store, &path), Ok(false));
    let kept = library::messages_page(&store, &[], &messages(&conversation.id, 0, 5));
    assert!(kept.is_ok(), "the conversations come back with the project");
}
