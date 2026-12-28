//! Lume interface entry point. Trunk compiles this crate to WebAssembly.

mod agents_panel;
mod app;
mod browser_guard;
mod changes_panel;
mod chat;
mod chat_panel;
mod context_picker;
mod conversations_panel;
mod diff;
mod dom;
mod ipc;
mod library_panel;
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
mod workspaces;

fn main() {
    leptos::mount::mount_to_body(app::App);
}
