//! The project's library: the messages of a saved conversation. The commands here read one project or one conversation of an
//! authorized project, a bounded page at a time, and nothing here reaches a provider.

use std::path::PathBuf;

use lume_core::contracts::{Message, Role};
use lume_core::library::{MessagePage, MessagesRequest};
use lume_db::repositories::conversations::MessageRow;
use lume_db::store::Store;
use tauri::State;

use crate::bootstrap::Persistence;
use crate::commands::{blocking, lock};
use crate::error::CommandError;
use crate::services::authorized_workspace;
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
