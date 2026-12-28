//! The commands of the first slice. This file is shared by the application (`lib.rs`) and by the build
//! script (`build.rs`), which turns the list into the application manifest. Each name here must have a
//! Rust command with the same name in `commands.rs`, and a permission `allow-<name>` in the capability.

pub const SETTINGS_GET: &str = "settings_get";
pub const SETTINGS_SET: &str = "settings_set";
pub const WORKSPACES_LIST: &str = "workspaces_list";
pub const BRAIN_CREATE: &str = "brain_create";
pub const BRAIN_EXTRACT: &str = "brain_extract";
pub const BRAIN_UPDATE: &str = "brain_update";
pub const SUGGESTIONS_CREATE: &str = "suggestions_create";
pub const SUGGESTIONS_STATUS: &str = "suggestions_status";
pub const MODELS_BINDINGS_GET: &str = "models_bindings_get";
pub const MODELS_SET_DEFAULT_MODEL: &str = "models_set_default_model";
pub const AI_SAVE_ASSISTANT: &str = "ai_save_assistant";
pub const CONVERSATIONS_DELETE: &str = "conversations_delete";
pub const WORKSPACE_REMOVE: &str = "workspace_remove";
pub const BRAIN_DELETE: &str = "brain_delete";
pub const CONVERSATIONS_CREATE: &str = "conversations_create";
pub const CONVERSATIONS_LIST: &str = "conversations_list";
pub const WORKSPACE_SET_FAVORITE: &str = "workspace_set_favorite";
pub const PROVIDER_KEY_STATUS: &str = "provider_key_status";
pub const PROVIDER_KEY_SAVE: &str = "provider_key_save";
pub const PROVIDER_KEY_REMOVE: &str = "provider_key_remove";
pub const PROVIDER_CONSENT_STATUS: &str = "provider_consent_status";
pub const PROVIDER_CONSENT_GRANT: &str = "provider_consent_grant";
pub const PROVIDER_CONSENT_REVOKE: &str = "provider_consent_revoke";
pub const PROVIDER_CHAT_STATUS: &str = "provider_chat_status";
pub const PROVIDER_CHAT_SEND: &str = "provider_chat_send";
pub const PROVIDER_CHAT_CANCEL: &str = "provider_chat_cancel";
pub const FILE_CHANGES_LIST: &str = "file_changes_list";
pub const FILE_CHANGE_APPROVE: &str = "file_change_approve";
pub const FILE_CHANGE_REJECT: &str = "file_change_reject";
pub const FILE_CHANGE_UNDO: &str = "file_change_undo";
pub const WORKSPACE_ADD: &str = "workspace_add";
pub const PROVIDER_CHAT_SET_ENABLED: &str = "provider_chat_set_enabled";
pub const MODELS_LIST: &str = "models_list";
pub const MODELS_LIST_CANCEL: &str = "models_list_cancel";
pub const SUGGESTIONS_LIST: &str = "suggestions_list";
pub const SUGGESTIONS_ANALYZE: &str = "suggestions_analyze";
pub const SUGGESTION_GENERATE_CHANGE: &str = "suggestion_generate_change";
pub const PROVIDER_CHAT_SET_FINDINGS: &str = "provider_chat_set_findings";
pub const CONTEXT_TREE: &str = "context_tree";
pub const CONTEXT_SELECTION_SET: &str = "context_selection_set";
pub const AGENTS_LIST: &str = "agents_list";
pub const AGENTS_SET: &str = "agents_set";
pub const AGENTS_RESTORE: &str = "agents_restore";
pub const VAULT_STATUS: &str = "vault_status";
pub const VAULT_RESET: &str = "vault_reset";
pub const LOCAL_PROVIDERS_LIST: &str = "local_providers_list";
pub const LOCAL_PROVIDER_SET_ENABLED: &str = "local_provider_set_enabled";
pub const LOCAL_PROVIDER_MODELS: &str = "local_provider_models";
pub const DATA_EXPORT: &str = "data_export";
pub const DATA_IMPORT_OPEN: &str = "data_import_open";
pub const DATA_IMPORT_CONFIRM: &str = "data_import_confirm";
pub const DATA_IMPORT_CANCEL: &str = "data_import_cancel";
pub const DATA_COPIES_LIST: &str = "data_copies_list";
pub const DATA_COPY_CREATE: &str = "data_copy_create";
pub const RECOVERY_STATUS: &str = "recovery_status";
pub const RECOVERY_RESTORE: &str = "recovery_restore";
pub const PROJECT_INDEX_SUMMARY: &str = "project_index_summary";
pub const PROJECT_INDEX_START: &str = "project_index_start";
pub const PROJECT_INDEX_CANCEL: &str = "project_index_cancel";
pub const PROJECT_INDEX_SEARCH: &str = "project_index_search";
pub const CONVERSATION_MESSAGES: &str = "conversation_messages";
pub const BRAIN_LIST: &str = "brain_list";
pub const FILE_CHANGE_UNDO_UNPROTECTED: &str = "file_change_undo_unprotected";
pub const PROJECT_HEALTH_REPORT: &str = "project_health_report";
pub const PROJECT_HEALTH_EVALUATE: &str = "project_health_evaluate";
pub const PROJECT_HEALTH_RESOLVE_INSIGHT: &str = "project_health_resolve_insight";
pub const VALIDATION_OVERVIEW: &str = "validation_overview";
pub const VALIDATION_START: &str = "validation_start";
pub const VALIDATION_CANCEL: &str = "validation_cancel";
pub const OPERATIONS_INTERRUPTED: &str = "operations_interrupted";

pub const ALL: &[&str] = &[
    SETTINGS_GET,
    SETTINGS_SET,
    WORKSPACES_LIST,
    BRAIN_CREATE,
    BRAIN_EXTRACT,
    BRAIN_UPDATE,
    SUGGESTIONS_CREATE,
    SUGGESTIONS_STATUS,
    MODELS_BINDINGS_GET,
    MODELS_SET_DEFAULT_MODEL,
    AI_SAVE_ASSISTANT,
    CONVERSATIONS_DELETE,
    WORKSPACE_REMOVE,
    BRAIN_DELETE,
    CONVERSATIONS_CREATE,
    CONVERSATIONS_LIST,
    WORKSPACE_SET_FAVORITE,
    PROVIDER_KEY_STATUS,
    PROVIDER_KEY_SAVE,
    PROVIDER_KEY_REMOVE,
    PROVIDER_CONSENT_STATUS,
    PROVIDER_CONSENT_GRANT,
    PROVIDER_CONSENT_REVOKE,
    PROVIDER_CHAT_STATUS,
    PROVIDER_CHAT_SEND,
    PROVIDER_CHAT_CANCEL,
    FILE_CHANGES_LIST,
    FILE_CHANGE_APPROVE,
    FILE_CHANGE_REJECT,
    FILE_CHANGE_UNDO,
    WORKSPACE_ADD,
    PROVIDER_CHAT_SET_ENABLED,
    MODELS_LIST,
    MODELS_LIST_CANCEL,
    SUGGESTIONS_LIST,
    SUGGESTIONS_ANALYZE,
    SUGGESTION_GENERATE_CHANGE,
    PROVIDER_CHAT_SET_FINDINGS,
    CONTEXT_TREE,
    CONTEXT_SELECTION_SET,
    AGENTS_LIST,
    AGENTS_SET,
    AGENTS_RESTORE,
    VAULT_STATUS,
    VAULT_RESET,
    LOCAL_PROVIDERS_LIST,
    LOCAL_PROVIDER_SET_ENABLED,
    LOCAL_PROVIDER_MODELS,
    DATA_EXPORT,
    DATA_IMPORT_OPEN,
    DATA_IMPORT_CONFIRM,
    DATA_IMPORT_CANCEL,
    DATA_COPIES_LIST,
    DATA_COPY_CREATE,
    RECOVERY_STATUS,
    RECOVERY_RESTORE,
    PROJECT_INDEX_SUMMARY,
    PROJECT_INDEX_START,
    PROJECT_INDEX_CANCEL,
    PROJECT_INDEX_SEARCH,
    CONVERSATION_MESSAGES,
    BRAIN_LIST,
    FILE_CHANGE_UNDO_UNPROTECTED,
    PROJECT_HEALTH_REPORT,
    PROJECT_HEALTH_EVALUATE,
    PROJECT_HEALTH_RESOLVE_INSIGHT,
    VALIDATION_OVERVIEW,
    VALIDATION_START,
    VALIDATION_CANCEL,
    OPERATIONS_INTERRUPTED,
];
