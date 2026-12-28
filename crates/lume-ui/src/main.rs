//! Lume interface entry point. Trunk compiles this crate to WebAssembly.

mod agents_panel;
mod app;
mod browser_guard;
mod changes_panel;
mod chat;
mod chat_panel;
mod context_picker;
mod conversations_panel;
mod data_panel;
mod diff;
mod dom;
mod health_panel;
mod index_panel;
mod ipc;
mod library_panel;
mod local_panel;
mod markdown;
mod memory_panel;
mod model_picker;
mod provider;
mod provider_panel;
mod select;
mod settings;
mod settings_panel;
mod sidebar;
mod suggestion_form;
mod suggestions_panel;
mod theme;
mod undo_control;
mod validation_panel;
mod workspaces;

fn main() {
    // With a damaged database the shell refuses the commands of the application, so the recovery is shown in its place.
    ipc::call(data_panel::RECOVERY_STATUS, |outcome| {
        if data_panel::recovery_needed(outcome) {
            leptos::mount::mount_to_body(data_panel::RecoveryScreen);
        } else {
            leptos::mount::mount_to_body(app::App);
        }
    });
}
