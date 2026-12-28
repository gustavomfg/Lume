//! Canonical limits of the product.
//!
//! Character limits and byte limits are separate on purpose: UTF-8 characters have no fixed width, so the I/O
//! boundary is enforced in bytes first.

/// Current SQLite schema version: the number of files in `lume-db/src/migrations`.
pub const DATABASE_SCHEMA_VERSION: u64 = 1;

pub mod persistence {
    pub const ASSISTANT_CHARACTERS: u64 = 2_000_000;
    pub const METADATA_CHARACTERS: u64 = 500_000;
    /// The longest brain memory content, in UTF-16 units after trimming.
    pub const BRAIN_MEMORY_CHARACTERS: u64 = 8_000;
    /// The longest result of a suggestion decision, in UTF-16 units.
    pub const SUGGESTION_RESULT_CHARACTERS: u64 = 20_000;
}

pub mod code_intelligence {
    pub const MAX_FILES: u64 = 50_000;
    pub const MAX_QUERY_RESULTS: u64 = 100;
}

pub mod semantic_index {
    /// Units returned by a unit listing, when the caller asks for no limit or a larger one.
    pub const MAX_UNITS: u64 = 50_000;
    /// Lexical matches returned by one search, and the default when the caller gives no limit.
    pub const MAX_LEXICAL_RESULTS: u64 = 100;
    pub const DEFAULT_LEXICAL_RESULTS: u64 = 50;
    /// Rows returned by one page of a keyset listing (file units, indexed embeddings). A page
    /// request above this value is clamped to it.
    pub const PAGE_LIMIT_MAX: u64 = 500;
}

pub mod engineering_intelligence {
    pub const MAX_SIGNALS: u64 = 500;
    pub const MAX_EVIDENCE_PER_SIGNAL: u64 = 20;
    pub const MAX_SNAPSHOTS: u64 = 100;
    pub const MAX_INSIGHTS: u64 = 200;
    pub const MAX_TITLE_CHARACTERS: u64 = 200;
    pub const MAX_DESCRIPTION_CHARACTERS: u64 = 4_000;
    pub const MAX_EVIDENCE_DETAIL_CHARACTERS: u64 = 4_000;
}

pub mod collection_page {
    pub const SUGGESTIONS: u64 = 50;
    pub const BRAIN_MEMORIES: u64 = 50;
    pub const VALIDATION: u64 = 20;
}

/// Limits of provider definitions.
///
/// There is no limit for a credential here: the vault keeps secrets in an encrypted file and bounds the file instead
/// (see `lume-secrets`).
pub mod provider_configuration {
    pub const IDENTIFIER_CHARACTERS: u64 = 512;
    pub const DISPLAY_NAME_CHARACTERS: u64 = 500;
    pub const BASE_URL_CHARACTERS: u64 = 2_048;
    pub const MINIMUM_TIMEOUT_MS: u64 = 1_000;
    pub const MAXIMUM_TIMEOUT_MS: u64 = 120_000;
}

/// Limits of the provider network calls. They apply to every request, and a reply that passes them is still checked by
/// the policy in `ai::network` before its body is read.
pub mod provider_network {
    /// The longest a connection may take to open, in milliseconds.
    pub const CONNECT_TIMEOUT_MS: u64 = 10_000;
    /// The longest a whole request may take, in milliseconds, counting the reply. Slow models stream long answers, so
    /// the bound is wide.
    pub const REQUEST_TIMEOUT_MS: u64 = 300_000;
    /// The longest silence between two reads of the reply, in milliseconds. It bounds a stalled stream, so a dead
    /// connection never waits for the whole request timeout. Slow models may think for a while before the first piece.
    pub const STALL_TIMEOUT_MS: u64 = 90_000;
    /// The most bytes of a reply that the shell reads, so that a reply cannot grow without limit.
    pub const MAXIMUM_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
}

/// Limits of the OpenRouter model list (`GET /api/v1/models`). The list is larger than a chat reply, so it has its own byte
/// cap; the entries and the names it carries are bounded too.
pub mod model_catalog {
    /// The most bytes of the model list that the shell reads.
    pub const MAXIMUM_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
    /// The most entries a list may hold. A longer list is refused, not cut.
    pub const MAXIMUM_MODELS: usize = 2_000;
    /// The longest display name kept for a model, in characters.
    pub const MAXIMUM_NAME_CHARACTERS: usize = 120;
    /// How long a list read from OpenRouter is reused, in seconds.
    pub const CACHE_SECONDS: u64 = 3_600;
}

/// Limits of the project context sent with a provider call. The caps are the restrictive values of beta 1: a file larger
/// than one cap is never sent, and the total never passes the budget.
pub mod provider_context {
    /// The absolute cap of project text (files and tree) one provider request may carry, whatever the model's context.
    pub const MAXIMUM_REQUEST_CONTEXT_BYTES: u64 = 2 * 1024 * 1024;
    /// The most bytes of one project file the context may carry. A larger file is skipped and listed as too large.
    pub const MAXIMUM_FILE_BYTES: u64 = 64 * 1024;
    /// The context window assumed for a model whose window is not known.
    pub const DEFAULT_MODEL_CONTEXT_TOKENS: u64 = 32_000;
    /// The share of the model's context the files and the tree may take, in percent. The rest is left for the
    /// instructions, the question and the answer.
    pub const FILES_SHARE_PERCENT: u64 = 60;
    /// The estimate of bytes per token.
    pub const BYTES_PER_TOKEN: u64 = 4;
    /// The most entries of the project tree (names and sizes, no content) a call carries and the window lists.
    pub const MAXIMUM_TREE_ENTRIES: usize = 2_000;
    /// The most files a saved selection may name.
    pub const MAXIMUM_SELECTED_FILES: usize = 2_000;
    /// How many of the most recently modified files are raised in the automatic order.
    pub const RECENT_FILES: usize = 20;
    /// The most bytes of one `.gitignore` the shell reads; a larger one is not read.
    pub const MAXIMUM_IGNORE_FILE_BYTES: u64 = 64 * 1024;
    /// The most left-out files a plan lists for the window; the count of the rest is given.
    pub const MAXIMUM_LISTED_EXCLUSIONS: usize = 500;
}

/// Limits of a provider key typed in the settings. The key is sent as an HTTP header, so only visible ASCII is
/// accepted; the bounds are the ones the shell enforces before it stores anything.
pub mod provider_key {
    pub const MINIMUM_KEY_CHARACTERS: u64 = 8;
    pub const MAXIMUM_KEY_CHARACTERS: u64 = 512;
}

/// Limits of the chat with a provider. The stream is read line by line, so one line and one event have their own cap, and
/// the answer kept in memory has a cap too.
pub mod provider_chat {
    /// The most bytes of one line of the stream, and of the data of one event.
    pub const MAXIMUM_EVENT_BYTES: usize = 64 * 1024;
    /// The most characters of an answer the shell keeps.
    pub const MAXIMUM_ANSWER_CHARACTERS: usize = 64 * 1024;
    /// The most characters of a question.
    pub const MAXIMUM_QUESTION_CHARACTERS: usize = 8_000;
    /// The most characters of a model identifier, such as `vendor/name:free`.
    pub const MAXIMUM_MODEL_CHARACTERS: usize = 128;
}

/// Limits of the agents of the modes (Ajustes › Agentes).
pub mod agents {
    /// The most bytes of the instruction of one agent, after its line endings are normalized to `\n`. The instruction is
    /// text placed at the start of the chat's system prompt; the rules that follow it are the shell's.
    pub const MAXIMUM_INSTRUCTION_BYTES: usize = 4 * 1024;
    /// The most agents that answer one question. Each agent is one provider call, so the cost of a question multiplies by
    /// the number of its agents; the agents never call each other, so a question makes at most this many calls.
    pub const MAXIMUM_AGENTS_PER_QUESTION: usize = 3;
}

/// Limits of one project analysis (Revisar › Sugestões). The model's reply is untrusted: these bounds are tighter than the
/// stored suggestion schema, and a suggestion over any of them is discarded, not cut.
pub mod suggestion_analysis {
    /// The most suggestions one analysis stores. Those after it are discarded.
    pub const MAXIMUM_SUGGESTIONS: usize = 10;
    /// The most findings one chat answer stores in Sugestões. Those after it are discarded.
    pub const MAXIMUM_CHAT_FINDINGS: usize = 5;
    /// The most characters of the description and of the reasoning.
    pub const MAXIMUM_TEXT_CHARACTERS: usize = 4_000;
    /// The most characters of the proposed changes.
    pub const MAXIMUM_PROPOSED_CHANGES_CHARACTERS: usize = 16_000;
    /// The most expected benefits, and the most characters of each.
    pub const MAXIMUM_BENEFITS: usize = 10;
    pub const MAXIMUM_BENEFIT_CHARACTERS: usize = 500;
    /// The most affected files a suggestion may name.
    pub const MAXIMUM_AFFECTED_FILES: usize = 20;
    /// The most evidence items of a suggestion.
    pub const MAXIMUM_EVIDENCE: usize = 10;
    /// The most affected files whose text a generated change carries, as a chat answer proposes at most this many.
    pub const MAXIMUM_CHANGE_FILES: usize = 5;
    /// The most lines of one evidence excerpt read from the disk.
    pub const MAXIMUM_EVIDENCE_LINES: usize = 12;
    /// The most earlier suggestions an analysis carries, and the most bytes of their list.
    pub const MAXIMUM_PREVIOUS_SUGGESTIONS: usize = 30;
    pub const MAXIMUM_PREVIOUS_BYTES: usize = 3 * 1024;
}

/// Limits of model descriptors.
pub mod model {
    pub const IDENTIFIER_CHARACTERS: u64 = 512;
    pub const DISPLAY_NAME_CHARACTERS: u64 = 500;
    pub const FAMILY_CHARACTERS: u64 = 500;
    pub const VERSION_CHARACTERS: u64 = 200;
    pub const PRICING_EFFECTIVE_AT_CHARACTERS: u64 = 100;
}

/// Limits of a proposed change to a project file. A change keeps the whole text of the file before and after it, so both
/// are capped, and the journal that keeps the changes is capped too.
pub mod file_change {
    /// The most bytes of a file a change reads as its base, or writes as its content.
    pub const MAXIMUM_FILE_BYTES: u64 = 32 * 1024;
    /// The most bytes of the relative path of a change.
    pub const MAXIMUM_PATH_BYTES: usize = 512;
    /// The most changes that may be pending or applied at one time, across all projects.
    pub const MAXIMUM_OPEN_CHANGES: usize = 50;
    /// The most closed changes (rejected or undone) the journal keeps; the oldest are dropped first.
    pub const MAXIMUM_CLOSED_CHANGES: usize = 50;
    /// The most changes one answer of the assistant may propose. Blocks past it are refused.
    pub const MAXIMUM_PROPOSALS: usize = 5;
}

/// Limits of the model list of a local provider (`GET /v1/models` on this machine). The chat keeps the limits of
/// `provider_network`.
pub mod local_provider {
    /// The longest a read of the list may take, in milliseconds. It is the timeout kept in the configuration.
    pub const LIST_TIMEOUT_MS: u64 = 10_000;
    /// The most bytes of the list that the shell reads.
    pub const MAXIMUM_RESPONSE_BYTES: u64 = 1024 * 1024;
    /// The most entries a list may hold. A longer list is refused, not cut.
    pub const MAXIMUM_MODELS: usize = 500;
}

/// Limits of the backup file (Ajustes › Dados). The file is read whole and checked in memory, so one cap covers the export
/// and the import: an export over it is refused, since it could not be imported again.
pub mod data_backup {
    pub const MAXIMUM_FILE_BYTES: u64 = 64 * 1024 * 1024;
}

/// Limits of "Índice do projeto": how much of a project one run reads, and how much one search returns.
pub mod project_index {
    /// The most files a walk lists. The files after it, in name order, are not indexed.
    pub const MAXIMUM_FILES: usize = 20_000;
    /// The most bytes of one file. A larger file is left out.
    pub const MAXIMUM_FILE_BYTES: u64 = 256 * 1024;
    /// The most bytes of all the files of one project. The files that do not fit are left out.
    pub const MAXIMUM_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
    /// The most symbols kept of one file.
    pub const MAXIMUM_SYMBOLS_PER_FILE: usize = 1_000;
    /// The most characters of a symbol's name and of the line that declares it.
    pub const MAXIMUM_NAME_CHARACTERS: usize = 200;
    pub const MAXIMUM_SIGNATURE_CHARACTERS: usize = 200;
    /// The longest line the symbol scanner reads, in bytes. A longer one is generated or data.
    pub const MAXIMUM_SCANNED_LINE_BYTES: usize = 2_000;
    /// The most lines and characters of one text unit.
    pub const UNIT_LINES: usize = 40;
    pub const MAXIMUM_UNIT_CHARACTERS: usize = 8_000;
    /// The most manifests read for the stack of one project.
    pub const MAXIMUM_MANIFESTS: usize = 50;
    /// How many files are saved at one time, and the bytes that end a batch earlier. The store is locked for one batch.
    pub const BATCH_FILES: usize = 32;
    pub const BATCH_BYTES: u64 = 1024 * 1024;
    /// The longest search text.
    pub const MAXIMUM_QUERY_CHARACTERS: usize = 200;
    /// The most symbols and the most text matches of one search.
    pub const MAXIMUM_RESULTS: usize = 50;
    /// The longest excerpt of a text match.
    pub const MAXIMUM_EXCERPT_CHARACTERS: usize = 200;
    /// The most failed files the summary names.
    pub const MAXIMUM_LISTED_FAILURES: usize = 20;
}

/// Limits of the pages of the project's library.
pub mod library {
    /// The most messages one page of a conversation carries. A message holds every answer of its question, so a page is short.
    pub const MESSAGE_PAGE: usize = 20;
    /// The longest title of a suggestion the person writes, in characters.
    pub const MANUAL_TITLE_CHARACTERS: usize = 200;
}

/// Limits of the client of the rollback worker (docs/native-rollback-v1.md).
pub mod rollback_worker {
    /// The longest one command may take. A later answer is not read, and the result is unknown.
    pub const COMMAND_DEADLINE_MS: u64 = 15_000;
    /// How long a worker may take to end, on its own and when the application closes, before it is killed.
    pub const SHUTDOWN_GRACE_MS: u64 = 1_000;
}

/// Limits of "Saúde do projeto".
pub mod project_health {
    /// The size over which a source file is reported as very large, in bytes.
    pub const LARGE_SOURCE_BYTES: i64 = 100 * 1024;
    /// The most characters a signal keeps of the title of a suggestion.
    pub const MAXIMUM_SUBJECT_CHARACTERS: usize = 200;
    /// How many evaluations the window lists.
    pub const HISTORY: usize = 10;
    /// The longest identifier of an insight a request may name.
    pub const MAXIMUM_IDENTIFIER_CHARACTERS: usize = 512;
}

/// Limits of "Validar": how long a check of the project runs, and how much of its output is kept.
pub mod validation_run {
    /// The longest a check runs, in minutes. Its whole process group is ended after it.
    pub const TIME_LIMIT_MINUTES: u64 = 15;
    /// The most bytes of a manifest the shell reads to offer the checks.
    pub const MAXIMUM_MANIFEST_BYTES: u64 = 256 * 1024;
    /// The most characters shown of a script of `package.json`.
    pub const MAXIMUM_SCRIPT_CHARACTERS: usize = 300;
    /// The most bytes of one line of the output; the rest of the line is dropped.
    pub const MAXIMUM_LINE_BYTES: usize = 8 * 1024;
    /// The most bytes kept of the start and of the end of the output.
    pub const MAXIMUM_HEAD_BYTES: usize = 12 * 1024;
    pub const MAXIMUM_TAIL_BYTES: usize = 36 * 1024;
    /// The most runs the window lists.
    pub const LISTED_RUNS: usize = 10;
    /// How many runs of a project keep their output; an older run keeps only how it ended.
    pub const RUNS_WITH_OUTPUT: usize = 20;
}
