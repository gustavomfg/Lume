//! Lume desktop shell (Tauri 2). The UI runs in the system webview; privileged operations are Rust
//! commands granted through `capabilities/`.
//!
//! The shell is a library so that its tests run the code the binary runs. See
//! docs/architecture.md for the boundaries.

pub mod agent_profiles;
pub mod bootstrap;
pub mod command_names;
pub mod commands;
pub mod consent;
pub mod context_files;
pub mod credentials;
pub mod data_backup;
pub mod error;
pub mod file_changes;
pub mod library;
pub mod local_provider;
pub mod logging;
pub mod model_catalog;
pub mod navigation;
pub mod project_health;
pub mod project_index;
pub mod project_validation;
pub mod protected_undo;
pub mod provider_chat;
pub mod provider_transport;
pub mod rollback_worker;
pub mod services;
pub mod startup_recovery;
pub mod suggestion_analysis;
pub mod updater;
pub mod validation_process;
pub mod window;
pub mod workspace_scope;

use tauri::{Manager, Runtime};

/// How long the end of the application waits for a check to be ended and recorded.
const SHUT_DOWN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

/// The commands of the first slice, as one handler. The same list is the one the
/// build script grants to the capabilities, in `command_names::ALL`.
fn every_command<R: Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::settings_get,
        commands::settings_set,
        commands::workspaces_list,
        commands::brain_create,
        commands::brain_extract,
        commands::brain_update,
        library::suggestions_create,
        commands::suggestions_status,
        commands::models_bindings_get,
        commands::models_set_default_model,
        commands::ai_save_assistant,
        commands::conversations_delete,
        commands::workspace_remove,
        commands::brain_delete,
        commands::conversations_create,
        commands::conversations_list,
        commands::workspace_set_favorite,
        commands::provider_key_status,
        commands::provider_key_save,
        commands::provider_key_remove,
        commands::vault_status,
        commands::vault_reset,
        commands::provider_consent_status,
        commands::provider_consent_grant,
        commands::provider_consent_revoke,
        commands::provider_chat_status,
        commands::provider_chat_send,
        commands::provider_chat_cancel,
        commands::file_changes_list,
        commands::file_change_approve,
        commands::file_change_reject,
        protected_undo::file_change_undo,
        commands::workspace_add,
        commands::provider_chat_set_enabled,
        commands::models_list,
        commands::models_list_cancel,
        commands::suggestions_list,
        commands::suggestions_analyze,
        commands::suggestion_generate_change,
        commands::provider_chat_set_findings,
        commands::context_tree,
        commands::context_selection_set,
        commands::agents_list,
        commands::agents_set,
        commands::agents_restore,
        local_provider::local_providers_list,
        local_provider::local_provider_set_enabled,
        local_provider::local_provider_models,
        data_backup::data_export,
        data_backup::data_import_open,
        data_backup::data_import_confirm,
        data_backup::data_import_cancel,
        data_backup::data_copies_list,
        data_backup::data_copy_create,
        startup_recovery::recovery_status,
        startup_recovery::recovery_restore,
        project_index::project_index_summary,
        project_index::project_index_start,
        project_index::project_index_cancel,
        project_index::project_index_search,
        library::conversation_messages,
        library::brain_list,
        protected_undo::file_change_undo_unprotected,
        project_health::project_health_report,
        project_health::project_health_evaluate,
        project_health::project_health_resolve_insight,
        project_validation::validation_overview,
        project_validation::validation_start,
        project_validation::validation_cancel,
        project_validation::operations_interrupted,
    ]
}

/// The handler of the application: every command, behind the check of a damaged database. Without a database there is no
/// persistence to hand to the commands, so only the recovery ones run.
pub fn command_handler<R: Runtime>()
-> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    let run = every_command();
    move |invoke| {
        if startup_recovery::refuses(invoke.message.webview_ref(), invoke.message.command()) {
            invoke.resolver.reject(error::CommandError::DatabaseDamaged);
            return true;
        }
        run(invoke)
    }
}

/// The context of the shell, generated from `tauri.conf.json`. Every caller takes it from here, and only this
/// function calls `generate_context!`: on macOS the macro embeds the property list under one global symbol, so a
/// test binary that links this crate and generates the context again does not link.
pub fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

/// Runs the shell: opens the persistence in the data directory, then the main window.
pub fn run() {
    let context = context();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(command_handler())
        .setup(|app| {
            let default = app.path().app_data_dir()?;
            let configured = std::env::var_os(bootstrap::DATA_DIRECTORY_VARIABLE);
            let isolated = configured.is_some();
            let directory = bootstrap::resolve_data_directory(configured, default)?;
            // With `--data-dir` the local master key stays inside that folder, apart from the real installation.
            let keys = if isolated {
                None
            } else {
                credentials::user_key_directory(
                    std::env::var_os("XDG_DATA_HOME"),
                    std::env::var_os("HOME"),
                )
            };
            let validation = project_validation::ValidationControl::starting_now();
            match startup_recovery::open_or_recover(&directory, keys)? {
                startup_recovery::Startup::Ready(persistence) => {
                    app.manage(persistence);
                }
                startup_recovery::Startup::Damaged(recovery) => {
                    app.manage(std::sync::Arc::new(recovery));
                }
            }
            app.manage(std::sync::Arc::new(data_backup::PendingImport::default()));
            app.manage(std::sync::Arc::new(provider_chat::ChatControl::default()));
            app.manage(std::sync::Arc::new(model_catalog::ModelCatalog::default()));
            app.manage(std::sync::Arc::new(project_index::IndexControl::default()));
            app.manage(std::sync::Arc::new(
                rollback_worker::RollbackService::beside_application(),
            ));
            app.manage(std::sync::Arc::new(validation));
            window::create_main_window(app)?;
            Ok(())
        });
    // The updater is registered only when its configuration is complete and safe. A configuration that is not safe
    // stops the start: it is a defect of the build, and the shipped section is checked by the tests of `updater`.
    let builder =
        updater::with_plugin(builder, context.config()).expect("the updater configuration is safe");
    builder
        .build(context)
        .expect("error while running the Lume shell")
        .run(|app, event| {
            if !matches!(event, tauri::RunEvent::Exit) {
                return;
            }
            // Neither a check of the project nor an undo outlives the window. The check is ended and recorded first.
            if let Some(validation) =
                app.try_state::<std::sync::Arc<project_validation::ValidationControl>>()
            {
                validation.shut_down(SHUT_DOWN_PATIENCE);
            }
            if let Some(undo) = app.try_state::<std::sync::Arc<rollback_worker::RollbackService>>()
            {
                undo.shutdown();
            }
        });
}
