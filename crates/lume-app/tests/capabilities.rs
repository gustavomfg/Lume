//! Locks the capability of the main window. A change to the granted commands must change this test too,
//! so that a new command is never granted by accident.

use lume_app::command_names;
use serde_json::Value;

const MAIN_CAPABILITY: &str = include_str!("../capabilities/default.json");

fn permission_of(command: &str) -> String {
    format!("allow-{}", command.replace('_', "-"))
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

#[test]
fn the_main_window_capability_grants_exactly_the_first_slice() {
    let capability: Value = serde_json::from_str(MAIN_CAPABILITY).expect("the capability is JSON");

    assert_eq!(capability["identifier"], "main-window");
    assert_eq!(capability["windows"], serde_json::json!(["main"]));

    let granted: Vec<String> = capability["permissions"]
        .as_array()
        .expect("the permissions are a list")
        .iter()
        .map(|value| {
            value
                .as_str()
                .expect("a permission is a string")
                .to_string()
        })
        .collect();
    let mut expected = vec!["core:default".to_string()];
    expected.extend(
        command_names::ALL
            .iter()
            .map(|command| permission_of(command)),
    );

    assert_eq!(sorted(granted), sorted(expected));
}

#[test]
fn the_first_slice_is_the_commands_of_the_contract() {
    assert_eq!(
        command_names::ALL,
        &[
            "settings_get",
            "settings_set",
            "workspaces_list",
            "brain_create",
            "brain_extract",
            "brain_update",
            "suggestions_create",
            "suggestions_status",
            "models_bindings_get",
            "models_set_default_model",
            "ai_save_assistant",
            "conversations_delete",
            "workspace_remove",
            "brain_delete",
            "conversations_create",
            "conversations_list",
            "workspace_set_favorite",
            "provider_key_status",
            "provider_key_save",
            "provider_key_remove",
            "provider_consent_status",
            "provider_consent_grant",
            "provider_consent_revoke",
            "provider_chat_status",
            "provider_chat_send",
            "provider_chat_cancel",
            "file_changes_list",
            "file_change_approve",
            "file_change_reject",
            "file_change_undo",
            "workspace_add",
            "provider_chat_set_enabled",
            "models_list",
            "models_list_cancel",
            "suggestions_list",
            "suggestions_analyze",
            "suggestion_generate_change",
            "provider_chat_set_findings",
            "context_tree",
            "context_selection_set",
            "agents_list",
            "agents_set",
            "agents_restore",
            "vault_status",
            "vault_reset",
            "local_providers_list",
            "local_provider_set_enabled",
            "local_provider_models",
            "data_export",
            "data_import_open",
            "data_import_confirm",
            "data_import_cancel",
            "data_copies_list",
            "data_copy_create",
            "recovery_status",
            "recovery_restore",
            "project_index_summary",
            "project_index_start",
            "project_index_cancel",
            "project_index_search",
            "conversation_messages",
            "brain_list",
            "file_change_undo_unprotected",
            "project_health_report",
            "project_health_evaluate",
            "project_health_resolve_insight",
            "validation_overview",
            "validation_start",
            "validation_cancel",
            "operations_interrupted"
        ]
    );
}

#[test]
fn only_the_main_window_capability_exists() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let mut files: Vec<String> = std::fs::read_dir(directory)
        .expect("the capability folder exists")
        .map(|entry| {
            entry
                .expect("an entry is readable")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();

    assert_eq!(files, ["default.json"]);
}

/// The updater's commands are not reachable from the window: no permission of the updater plugin is granted.
#[test]
fn the_window_is_granted_no_updater_permission() {
    let capability: Value = serde_json::from_str(MAIN_CAPABILITY).expect("the capability is JSON");
    let granted = capability["permissions"]
        .as_array()
        .expect("the permissions are a list");

    assert!(
        granted.iter().all(|permission| !permission
            .as_str()
            .unwrap_or_default()
            .starts_with("updater")),
        "{granted:?}"
    );
}
