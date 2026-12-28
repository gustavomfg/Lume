//! The contracts of the project's library: the messages of a saved conversation, the project's memories and a suggestion the
//! person writes. Every request is strict, names one conversation or one project, and asks for a bounded page.

use serde::{Deserialize, Serialize};

use crate::brain_memory::{BrainMemory, BrainMemoryStatus};
use crate::contracts::Message;
use crate::limits::collection_page::BRAIN_MEMORIES;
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

/// The argument of `brain_list`: one page of the memories of a project, the last changed first, in every status or in one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MemoryListRequest {
    pub workspace: String,
    pub offset: u32,
    pub limit: usize,
    #[serde(default, deserialize_with = "crate::wire::present")]
    pub status: Option<BrainMemoryStatus>,
}

impl MemoryListRequest {
    pub fn validated(self) -> Result<Self, ContractError> {
        page_limit(self.limit, BRAIN_MEMORIES as usize)?;
        Ok(self)
    }
}

/// One page of memories. `has_more` says whether another memory follows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryPage {
    pub items: Vec<BrainMemory>,
    pub has_more: bool,
}

fn page_limit(limit: usize, most: usize) -> Result<(), ContractError> {
    if (1..=most).contains(&limit) {
        Ok(())
    } else {
        Err(ContractError::invalid("limit"))
    }
}
