//! The project's library: the messages of a saved conversation, the memories of the project
//! and a suggestion the person writes. The commands here read one project or one conversation of an
//! authorized project, a bounded page at a time, and nothing here reaches a provider.

use std::path::PathBuf;

use lume_core::contracts::{Message, Role};
use lume_core::library::{
    ManualSuggestionRequest, MemoryListRequest, MemoryPage, MessagePage, MessagesRequest,
};
use lume_core::suggestions::{Suggestion, SuggestionInput, suggestion_identity};
use lume_db::repositories::conversations::MessageRow;
use lume_db::store::Store;
use tauri::State;

use crate::bootstrap::Persistence;
use crate::commands::{blocking, lock};
use crate::error::CommandError;
use crate::services::{authorized_workspace, conversation_create};
use crate::suggestion_analysis::LISTED_SUGGESTIONS;
use crate::workspace_scope::default_blocked_roots;

/// One page of the messages of a conversation, oldest first, counted from the newest. The conversation's project must be
/// authorized, as for a write.
pub fn messages_page(
    store: &Store,
    blocked: &[PathBuf],
    request: &MessagesRequest,
) -> Result<MessagePage, CommandError> {
    let conversation = store
        .conversations()
        .get(&request.conversation_id)
        .map_err(|_| CommandError::Persistence)?
        .ok_or(CommandError::UnknownConversation)?;
    authorized_workspace(store, blocked, &conversation.workspace)?;
    let page = store
        .conversations()
        .page_messages(&conversation.id, request.offset as usize, request.limit)
        .map_err(|_| CommandError::Persistence)?;
    Ok(MessagePage {
        items: page
            .items
            .into_iter()
            .map(message_of)
            .collect::<Result<_, _>>()?,
        has_more: page.has_more,
    })
}

fn message_of(row: MessageRow) -> Result<Message, CommandError> {
    let role = match row.role.as_str() {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        "system" => Role::System,
        _ => return Err(CommandError::Persistence),
    };
    Ok(Message {
        id: row.id,
        conversation_id: row.conversation_id,
        role,
        content: row.content,
        metadata: row.metadata,
        created_at: row.created_at,
    })
}

/// The messages of a saved conversation. The argument is `{ conversationId, offset, limit }`, with at most
/// `limits::library::MESSAGE_PAGE` messages in one page.
#[tauri::command]
pub async fn conversation_messages(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<MessagePage, CommandError> {
    let request = serde_json::from_value::<MessagesRequest>(input)
        .ok()
        .and_then(|request| request.validated().ok())
        .ok_or(CommandError::InvalidInput)?;
    let store = state.store.clone();
    blocking(move || {
        let guard = lock(&store)?;
        messages_page(&guard, &default_blocked_roots(), &request)
    })
    .await
}

/// One page of the memories of an authorized project, the last changed first. The memories are read for the window only: no
/// provider call carries them.
pub fn memories_page(
    store: &Store,
    blocked: &[PathBuf],
    request: &MemoryListRequest,
) -> Result<MemoryPage, CommandError> {
    authorized_workspace(store, blocked, &request.workspace)?;
    let page = store
        .brain_memories()
        .list_page(
            &request.workspace,
            request.offset as usize,
            Some(request.limit),
            "",
            request.status,
        )
        .map_err(|_| CommandError::Persistence)?;
    Ok(MemoryPage {
        items: page.items,
        has_more: page.has_more,
    })
}

/// The memories of a project. The argument is `{ workspace, offset, limit, status? }`, with at most
/// `limits::collection_page::BRAIN_MEMORIES` memories in one page.
#[tauri::command]
pub async fn brain_list(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<MemoryPage, CommandError> {
    let request = serde_json::from_value::<MemoryListRequest>(input)
        .ok()
        .and_then(|request| request.validated().ok())
        .ok_or(CommandError::InvalidInput)?;
    let store = state.store.clone();
    blocking(move || {
        let guard = lock(&store)?;
        memories_page(&guard, &default_blocked_roots(), &request)
    })
    .await
}

/// Stores a suggestion the person writes, as new. It joins the conversation of the project's latest suggestions, so the next
/// analysis is reconciled with it, or a new conversation when there is none. A title that is open already in the same category
/// is refused, because the next analysis would match only one of them.
pub fn suggestion_add(
    store: &Store,
    blocked: &[PathBuf],
    workspace: &str,
    input: &SuggestionInput,
) -> Result<Suggestion, CommandError> {
    authorized_workspace(store, blocked, workspace)?;
    let suggestions = store.suggestions();
    let identity = suggestion_identity(input.category, &input.title);
    let open = suggestions
        .for_workspace(workspace, LISTED_SUGGESTIONS)
        .map_err(|_| CommandError::Persistence)?
        .iter()
        .any(|other| {
            other.status.is_active()
                && suggestion_identity(other.category, &other.title) == identity
        });
    if open {
        return Err(CommandError::SuggestionExists);
    }
    let conversation = match suggestions
        .latest_conversation(workspace)
        .map_err(|_| CommandError::Persistence)?
    {
        Some(id) => id,
        None => conversation_create(store, blocked, workspace)?.id,
    };
    suggestions
        .add(&conversation, workspace, input)
        .map_err(|_| CommandError::Persistence)
}

/// Stores a suggestion the person writes. The argument is `{ workspace, title, description, category, severity,
/// affectedFiles }`; nothing is sent to a provider.
#[tauri::command]
pub async fn suggestions_create(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<Suggestion, CommandError> {
    let (workspace, suggestion) = serde_json::from_value::<ManualSuggestionRequest>(input)
        .ok()
        .and_then(|request| request.into_input().ok())
        .ok_or(CommandError::InvalidInput)?;
    let store = state.store.clone();
    blocking(move || {
        let guard = lock(&store)?;
        suggestion_add(&guard, &default_blocked_roots(), &workspace, &suggestion)
    })
    .await
}
