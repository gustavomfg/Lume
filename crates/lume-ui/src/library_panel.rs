//! The project's library: which of its areas is open, the entries of the sidebar that open them, and the parts they share.
//! `conversations_panel.rs` draws the saved conversations and `memory_panel.rs` the memories. A delete is never one click:
//! it opens [`confirmation`] in place, which says what is lost.

use leptos::prelude::*;
use lume_core::contracts::Workspace;
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::dom;
use crate::ipc;
use crate::sidebar::Shared;

const SET_FAVORITE: &str = "workspace_set_favorite";
const REMOVE: &str = "workspace_remove";

/// What removing a project does, as `workspace_remove` does it.
const REMOVE_WORDS: &str = "O projeto sai desta lista. Os arquivos no disco não são tocados. As conversas e as sugestões ficam guardadas e voltam se você adicionar a pasta de novo. As memórias, o modelo escolhido e a permissão de envio são apagados.";

/// One area of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Conversations,
    Memory,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Self::Conversations => "Conversas",
            Self::Memory => "Memória",
        }
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = Date)]
    type JsDate;

    #[wasm_bindgen(constructor, js_class = "Date")]
    fn new(text: &str) -> JsDate;

    #[wasm_bindgen(method, js_name = toLocaleString)]
    fn to_locale_string(this: &JsDate, locale: &str) -> String;
}

/// A stored date, in the person's own time.
pub fn date_words(stored: &str) -> String {
    JsDate::new(stored).to_locale_string("pt-BR")
}

/// The sidebar entries that open the areas.
pub fn entries(shared: Shared) -> impl IntoView {
    [Area::Conversations, Area::Memory].map(|area| {
        view! {
            <button
                type="button"
                class="nav__item"
                aria-current=move || (shared.library.get() == Some(area)).then_some("page")
                on:click=move |_| shared.open_library(area)
            >
                {icon(area)}
                {area.label()}
            </button>
        }
    })
}

/// The confirmation of a delete, in place: what is lost, the delete and the way back. The focus starts on the way back, and
/// Esc takes it.
pub fn confirmation(
    id: String,
    words: &'static str,
    action: &'static str,
    busy: Signal<bool>,
    confirm: impl Fn() + 'static,
    cancel: impl Fn() + Copy + 'static,
) -> impl IntoView {
    let back = format!("{id}-back");
    let focused = back.clone();
    dom::next_frame(move || dom::focus(&focused));
    view! {
        <div
            class="confirm"
            role="group"
            aria-label=action
            data-testid="confirm"
            on:keydown=move |event: leptos::ev::KeyboardEvent| {
                if event.key() == "Escape" {
                    event.prevent_default();
                    cancel();
                }
            }
        >
            <p class="note">{words}</p>
            <div class="actions actions--start">
                <button class="btn btn--sm btn--danger" type="button" data-testid="confirm-yes" disabled=move || busy.get() on:click=move |_| confirm()>
                    {action}
                </button>
                <button class="btn btn--sm btn--ghost" type="button" id=back disabled=move || busy.get() on:click=move |_| cancel()>
                    "Cancelar"
                </button>
            </div>
        </div>
    }
}

/// The controls of one project in the sidebar: the favourite and the removal, with its confirmation under the project.
pub fn project_controls(shared: Shared, workspace: &Workspace) -> impl IntoView {
    let favorite = workspace.favorite;
    let name = workspace.name.clone();
    let path = StoredValue::new(workspace.path.clone());
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // Both commands change the list, so the list is read again: the order and the current project follow it.
    let run = move |command: &'static str, input: serde_json::Value| {
        busy.set(true);
        error.set(None);
        ipc::call_with(
            command,
            &json!({ "input": input }).to_string(),
            move |outcome| match ipc::reply(outcome) {
                Ok(_) => shared.reload_projects(),
                Err(failure) => {
                    let _ = busy.try_set(false);
                    let _ = error.try_set(Some(failure.message));
                }
            },
        );
    };
    let (favorite_label, star) = if favorite {
        (format!("Tirar {name} dos favoritos"), "currentColor")
    } else {
        (format!("Marcar {name} como favorito"), "none")
    };
    let remove_label = format!("Remover {name} da lista");
    let remove_id = StoredValue::new(format!("remove-{}", workspace.path));
    view! {
        <div class="project__controls">
            <button
                class="icon-btn"
                type="button"
                aria-label=favorite_label.clone()
                title=favorite_label
                aria-pressed=favorite.to_string()
                data-testid="project-favorite"
                disabled=move || busy.get()
                on:click=move |_| run(SET_FAVORITE, json!({ "workspace": path.get_value(), "favorite": !favorite }))
            >
                <svg width="16" height="16" viewBox="0 0 24 24" fill=star stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true">
                    <path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 9.6l6.2-.9z" />
                </svg>
            </button>
            <button
                class="icon-btn"
                type="button"
                id=remove_id.get_value()
                aria-label=remove_label.clone()
                title=remove_label
                aria-expanded=move || confirming.get().to_string()
                data-testid="project-remove"
                disabled=move || busy.get()
                on:click=move |_| confirming.update(|open| *open = !*open)
            >
                {trash_icon()}
            </button>
        </div>
        {move || confirming.get().then(|| confirmation(
            remove_id.get_value(),
            REMOVE_WORDS,
            "Remover da lista",
            busy.into(),
            move || run(REMOVE, json!(path.get_value())),
            move || {
                confirming.set(false);
                dom::focus(&remove_id.get_value());
            },
        ))}
        {move || error.get().map(|message| view! { <p class="note note--error project__state" role="alert">{message}</p> })}
    }
}

/// The area without a project: there is nothing to read.
pub fn no_project() -> impl IntoView {
    view! {
        <div class="empty">
            <h2 class="empty__title">"Nenhum projeto escolhido"</h2>
            <p class="empty__lead">"Escolha um projeto na barra lateral."</p>
        </div>
    }
}

/// A read that failed, with the way to try again.
pub fn failed(message: String, retry: impl Fn() + 'static) -> impl IntoView {
    view! {
        <div class="sugg__error">
            <p class="note note--error" role="alert">{message}</p>
            <button class="btn btn--sm" type="button" on:click=move |_| retry()>"Tentar de novo"</button>
        </div>
    }
}

fn icon(area: Area) -> impl IntoView {
    let path = match area {
        Area::Conversations => "M4 5h16v11H9l-5 4z M8 9h8 M8 12h5",
        Area::Memory => "M6 3h12v18l-6-4-6 4z",
    };
    view! {
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d=path />
        </svg>
    }
}

fn trash_icon() -> impl IntoView {
    view! {
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M4 7h16 M9 7V4h6v3 M6 7l1 13h10l1-13" />
        </svg>
    }
}
