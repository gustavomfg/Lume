//! The contracts of the project's library: the messages of a saved conversation, the project's memories and a suggestion the
//! person writes. Every request is strict, names one conversation or one project, and asks for a bounded page.

use serde::{Deserialize, Serialize};

use crate::contracts::Message;
use crate::limits::library::MESSAGE_PAGE;
use crate::validation::{ContractError, uuid_text};

/// The argument of `conversation_messages`: one page of the messages of a conversation, counted from the newest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MessagesRequest {
    pub conversation_id: String,
    /// How many of the newest messages the earlier pages already read.
    pub offset: u32,
    pub limit: usize,
}

impl MessagesRequest {
    pub fn validated(self) -> Result<Self, ContractError> {
        uuid_text("conversationId", &self.conversation_id)?;
        page_limit(self.limit, MESSAGE_PAGE)?;
        Ok(self)
    }
}

/// One page of messages, oldest first. `has_more` says whether older messages exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MessagePage {
    pub items: Vec<Message>,
    pub has_more: bool,
}

fn page_limit(limit: usize, most: usize) -> Result<(), ContractError> {
    if (1..=most).contains(&limit) {
        Ok(())
    } else {
        Err(ContractError::invalid("limit"))
    }
}
