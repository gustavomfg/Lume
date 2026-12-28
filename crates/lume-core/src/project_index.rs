//! The contracts of "Índice do projeto" between the window and the shell: the requests, the summary, the search results
//! and the events of a run. The stored shapes are in `code_intelligence` and `semantic_index`.
//!
//! The search is lexical: it compares words. Nothing here ranks by meaning, and nothing is sent to a provider.

use serde::{Deserialize, Serialize};

use crate::code_intelligence::{ProjectIndexRunStatus, ProjectSymbolKind};
use crate::limits::project_index::MAXIMUM_QUERY_CHARACTERS;

/// A request about one project: its summary, or a new run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IndexRequest {
    pub workspace: String,
}

/// A search in the index of one project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IndexSearchRequest {
    pub workspace: String,
    pub query: String,
}

impl IndexSearchRequest {
    /// The search text without the spaces around it, or `None` when it is empty, too long or has a control character.
    pub fn checked_query(&self) -> Option<&str> {
        let query = self.query.trim();
        let valid = !query.is_empty()
            && query.chars().count() <= MAXIMUM_QUERY_CHARACTERS
            && !query.chars().any(char::is_control);
        valid.then_some(query)
    }
}

/// A name and how many files it counts: a language, or the reason files were left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedCount {
    pub name: String,
    pub files: i64,
}

/// A file the last runs could not read. The message is fixed and names no cause.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexFailure {
    pub path: String,
    pub message: String,
}

/// The last run of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexRunSummary {
    pub status: ProjectIndexRunStatus,
    pub started_at: String,
    pub completed_at: Option<String>,
    /// Why the run failed, or what a completed run did not reach.
    pub note: Option<String>,
}

/// What the index of a project holds now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexOverview {
    /// Whether a run of this project is going on.
    pub running: bool,
    pub last_run: Option<IndexRunSummary>,
    /// The files that can be searched.
    pub files: i64,
    pub symbols: i64,
    pub languages: Vec<NamedCount>,
    /// The tools and libraries the manifests name.
    pub stack: Vec<String>,
    /// The files and folders left out, by reason: the codes of `ai::context::Exclusion`.
    pub excluded: Vec<NamedCount>,
    pub failed_files: i64,
    /// Some of the failed files, at most `MAXIMUM_LISTED_FAILURES`.
    pub failures: Vec<IndexFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolHit {
    pub path: String,
    pub line: i64,
    pub kind: ProjectSymbolKind,
    /// The name, with the type it belongs to when there is one.
    pub name: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextHit {
    pub path: String,
    pub line: i64,
    pub excerpt: String,
}

/// The matches of one search. `more_*` say that the index has matches past the limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSearchResults {
    pub symbols: Vec<SymbolHit>,
    pub more_symbols: bool,
    pub texts: Vec<TextHit>,
    pub more_texts: bool,
}

/// One event of a run. `Done`, `Cancelled` and `Failed` end it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum IndexEvent {
    /// The project is being listed; the number of files is not known yet.
    Discovering,
    Progress {
        processed: usize,
        total: usize,
    },
    Done {
        overview: IndexOverview,
    },
    Cancelled {
        overview: IndexOverview,
    },
    Failed {
        message: String,
    },
}
