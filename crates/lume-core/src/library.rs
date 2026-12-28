//! The contracts of the project's library: the messages of a saved conversation, the project's memories and a suggestion the
//! person writes. Every request is strict, names one conversation or one project, and asks for a bounded page.

use serde::{Deserialize, Serialize};

use crate::brain_memory::{BrainMemory, BrainMemoryStatus};
use crate::contracts::Message;
use crate::limits::collection_page::BRAIN_MEMORIES;
use crate::limits::library::{MANUAL_TITLE_CHARACTERS, MESSAGE_PAGE};
use crate::limits::suggestion_analysis::{MAXIMUM_AFFECTED_FILES, MAXIMUM_TEXT_CHARACTERS};
use crate::suggestion_analysis::project_file;
use crate::suggestions::{
    SuggestionCategory, SuggestionInput, SuggestionLevel, SuggestionSeverity,
    sanitize_suggestion_title,
};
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

/// Who a suggestion written by the person comes from, in the fields an analysis fills with its agent.
pub const MANUAL_SOURCE: &str = "Manual";
pub const MANUAL_RESPONSIBLE: &str = "Você";
const MANUAL_REASONING: &str = "Escrita por você, sem análise do código.";

/// The argument of `suggestions_create`: a suggestion the person writes for a project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ManualSuggestionRequest {
    pub workspace: String,
    pub title: String,
    pub description: String,
    pub category: SuggestionCategory,
    pub severity: SuggestionSeverity,
    pub affected_files: Vec<String>,
}

impl ManualSuggestionRequest {
    /// The suggestion to store, or the field that is refused. A file that is not a path of the project a change may be
    /// proposed for is refused, not dropped, because the person wrote it.
    pub fn into_input(self) -> Result<(String, SuggestionInput), ContractError> {
        let within = |text: &str, most: usize| !text.is_empty() && text.chars().count() <= most;
        let title = sanitize_suggestion_title(&self.title);
        if !within(&title, MANUAL_TITLE_CHARACTERS) {
            return Err(ContractError::invalid("title"));
        }
        let description = self.description.trim().to_string();
        if !within(&description, MAXIMUM_TEXT_CHARACTERS) {
            return Err(ContractError::invalid("description"));
        }
        let input = SuggestionInput {
            title,
            description,
            reasoning: MANUAL_REASONING.to_string(),
            category: self.category,
            severity: self.severity,
            affected_files: project_files(&self.affected_files)?,
            proposed_changes: String::new(),
            expected_benefits: Vec::new(),
            complexity: SuggestionLevel::Medium,
            risk: SuggestionLevel::Medium,
            evidence: None,
            confidence: None,
            source: Some(MANUAL_SOURCE.to_string()),
            responsible: Some(MANUAL_RESPONSIBLE.to_string()),
        };
        Ok((self.workspace, input))
    }
}

fn project_files(paths: &[String]) -> Result<Vec<String>, ContractError> {
    let refused = || ContractError::invalid("affectedFiles");
    if paths.len() > MAXIMUM_AFFECTED_FILES {
        return Err(refused());
    }
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let path = project_file(path).ok_or_else(refused)?;
        if !files.contains(&path) {
            files.push(path);
        }
    }
    Ok(files)
}

fn page_limit(limit: usize, most: usize) -> Result<(), ContractError> {
    if (1..=most).contains(&limit) {
        Ok(())
    } else {
        Err(ContractError::invalid("limit"))
    }
}
