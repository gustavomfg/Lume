//! The provider groups of the settings area: the OpenRouter key and the default model of the current project (the group
//! Modelo), and the projects whose permission to send was granted (the group Projetos com permissão de envio). The logic
//! is in `provider.rs`; this module draws it and calls the shell's commands.
//!
//! The key field is write-only. It holds the key only until a save is sent, and the draft is emptied before the call, so
//! the field is empty whatever the reply is. The area never shows a key, only whether one is configured.
//!
//! The group also shows the vault: where its master key lives (the line Cofre), the warning of the key field when that
//! is a local file, and the card of a vault whose secrets can no longer be opened. A reset is confirmed in place first.

use std::rc::Rc;

use leptos::prelude::*;

use crate::chat::{self, ChatStatus};
use crate::ipc;
use crate::model_picker::{self, CatalogView};
use crate::provider::{
    self, ConsentStatus, KeyStatus, ModelBindingsView, ProviderView, VaultStatus,
};
use crate::sidebar::{self, Shared};
use crate::workspaces::WorkspacesView;

/// The identifier of the saved default model, or empty when none is saved.
fn saved_model_id(bindings: Option<&ModelBindingsView>) -> String {
    bindings
        .and_then(|bindings| bindings.default_binding.as_ref())
        .map(|model| model.choice())
        .unwrap_or_default()
}

/// What the group shows under the default model: nothing, the picker, or the typed id with the reason the list is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Chooser {
    Hidden,
    Picker,
    Fallback(String),
}

/// The model saved for the current project as the person reads it, or empty.
fn model_picker_saved(shared: Shared) -> String {
    shared.bindings.with(|view| match view {
        Some(ProviderView::Ready(Some(bindings))) => bindings
            .default_binding
            .as_ref()
            .map(|model| model.label())
            .unwrap_or_default(),
        _ => String::new(),
    })
}

/// Whether the current project has a default model saved, as the shell last reported it.
fn has_saved_model(shared: Shared) -> bool {
    shared.bindings.with(|view| {
        matches!(
            view,
            Some(ProviderView::Ready(Some(bindings))) if bindings.default_binding.is_some()
        )
    })
}

/// The badge of the key: whether one is configured, or the state of the read.
fn key_badge(view: ProviderView<KeyStatus>) -> AnyView {
    match view {
        ProviderView::Loading => view! {
            <span class="badge" data-testid="key-state">"Verificando…"</span>
        }
        .into_any(),
        ProviderView::Failed(_) => view! {
            <span class="badge" data-testid="key-state">"Não foi possível ler"</span>
        }
        .into_any(),
        ProviderView::Ready(status) if status.configured => view! {
            <span class="badge" data-testid="key-state"><span class="dot" aria-hidden="true"></span>"Configurada"</span>
        }
        .into_any(),
        ProviderView::Ready(_) => view! {
            <span class="badge" data-testid="key-state"><span class="dot dot--off" aria-hidden="true"></span>"Sem chave"</span>
        }
        .into_any(),
    }
}

fn key_configured(view: &ProviderView<KeyStatus>) -> bool {
    matches!(view, ProviderView::Ready(status) if status.configured)
}

/// The group Modelo: the key, with its state and a field that opens on "Trocar", and the default model of the current
/// project. The key and the model are the ones the sidebar shows, and every save updates them.
pub fn model_group(shared: Shared) -> impl IntoView {
    let reveal = RwSignal::new(false);
    let key_draft = RwSignal::new(String::new());
    let key_busy = RwSignal::new(false);
    let key_error = RwSignal::new(None::<String>);
    let model_draft = RwSignal::new(String::new());
    let model_busy = RwSignal::new(false);
    let model_error = RwSignal::new(None::<String>);
    let model_saved = RwSignal::new(false);
    // The picker opens on "Trocar", and stays open while the project has no model. The typed id is the alternative when the
    // list could not be read.
    let choosing = RwSignal::new(false);
    let chooser = Memo::new(move |_| {
        let ready = matches!(shared.bindings.get(), Some(ProviderView::Ready(_)));
        if shared.current.get().is_none() || !ready || !(choosing.get() || !has_saved_model(shared))
        {
            return Chooser::Hidden;
        }
        match shared.catalog.get() {
            CatalogView::Failed(failure) => Chooser::Fallback(failure.message),
            _ => Chooser::Picker,
        }
    });
    let chat_busy = RwSignal::new(false);
    let chat_error = RwSignal::new(None::<String>);
    let chat_on = move || {
        shared
            .chat
            .with(|view| matches!(view, ProviderView::Ready(status) if status.enabled))
    };
    let findings_busy = RwSignal::new(false);
    let findings_on = move || {
        shared
            .chat
            .with(|view| matches!(view, ProviderView::Ready(status) if status.findings))
    };
    let toggle_findings = move || {
        let next = !findings_on();
        findings_busy.set(true);
        chat_error.set(None);
        ipc::call_with(
            chat::SET_FINDINGS,
            &chat::switch_payload(next),
            move |outcome| {
                findings_busy.set(false);
                match provider::settle::<ChatStatus>(outcome) {
                    ProviderView::Ready(status) => shared.chat.set(ProviderView::Ready(status)),
                    ProviderView::Failed(failure) => chat_error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };
    let toggle_chat = move || {
        let next = !chat_on();
        chat_busy.set(true);
        chat_error.set(None);
        ipc::call_with(
            chat::SET_ENABLED,
            &chat::switch_payload(next),
            move |outcome| {
                chat_busy.set(false);
                match provider::settle::<ChatStatus>(outcome) {
                    ProviderView::Ready(status) => shared.chat.set(ProviderView::Ready(status)),
                    ProviderView::Failed(failure) => chat_error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };

    // The draft of the default model follows the saved one whenever the shell reports it, so a change of project shows
    // the model of that project.
    Effect::new(move |_| {
        let saved = shared.bindings.with(|view| match view {
            Some(ProviderView::Ready(bindings)) => Some(saved_model_id(bindings.as_ref())),
            Some(ProviderView::Loading | ProviderView::Failed(_)) | None => None,
        });
        if let Some(saved) = saved {
            model_draft.set(saved);
        }
    });

    // Reads the key again, when the first read failed. The shell's message is shown in the group.
    let read_key = move || {
        shared.key.set(ProviderView::Loading);
        ipc::call(provider::KEY_STATUS, move |outcome| {
            shared.key.set(provider::settle(outcome));
        });
    };

    let vault_busy = RwSignal::new(false);
    let vault_error = RwSignal::new(None::<String>);
    let confirming_reset = RwSignal::new(false);
    let unrecoverable = move || {
        shared
            .vault
            .with(|view| matches!(view, ProviderView::Ready(status) if status.unrecoverable))
    };
    let local_file = move || {
        shared
            .vault
            .with(|view| matches!(view, ProviderView::Ready(status) if status.local_file()))
    };
    let read_vault = move || {
        ipc::call(provider::VAULT_STATUS, move |outcome| {
            shared.vault.set(provider::settle(outcome));
        });
    };
    let reset_vault = move || {
        vault_busy.set(true);
        vault_error.set(None);
        ipc::call(provider::VAULT_RESET, move |outcome| {
            vault_busy.set(false);
            match provider::settle::<VaultStatus>(outcome) {
                ProviderView::Ready(status) => {
                    shared.vault.set(ProviderView::Ready(status));
                    confirming_reset.set(false);
                    key_error.set(None);
                    read_key();
                }
                ProviderView::Failed(failure) => vault_error.set(Some(failure.message)),
                ProviderView::Loading => {}
            }
        });
    };

    let save_key = move || {
        let key = key_draft.get_untracked();
        key_draft.set(String::new());
        key_busy.set(true);
        key_error.set(None);
        ipc::call_with(
            provider::KEY_SAVE,
            &provider::key_save_payload(&key),
            move |outcome| {
                key_busy.set(false);
                match provider::settle::<KeyStatus>(outcome) {
                    ProviderView::Ready(status) => {
                        shared.key.set(ProviderView::Ready(status));
                        reveal.set(false);
                        read_vault();
                    }
                    ProviderView::Failed(failure) => key_error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };

    let remove_key = move || {
        key_busy.set(true);
        key_error.set(None);
        ipc::call(provider::KEY_REMOVE, move |outcome| {
            key_busy.set(false);
            match provider::settle::<KeyStatus>(outcome) {
                ProviderView::Ready(status) => shared.key.set(ProviderView::Ready(status)),
                ProviderView::Failed(failure) => key_error.set(Some(failure.message)),
                ProviderView::Loading => {}
            }
        });
    };

    // Saves the default model of the current project, or clears it with `None`. The reply is what the sidebar shows.
    let write_model = move |model: Option<String>| {
        let Some(path) = shared.current.get_untracked() else {
            return;
        };
        model_busy.set(true);
        model_error.set(None);
        model_saved.set(false);
        ipc::call_with(
            provider::MODEL_SET,
            &provider::model_set_payload(&path, model.as_deref()),
            move |outcome| {
                model_busy.set(false);
                match provider::settle::<ModelBindingsView>(outcome) {
                    ProviderView::Ready(bindings) => {
                        if shared.current.get_untracked().as_deref() == Some(path.as_str()) {
                            shared
                                .bindings
                                .set(Some(ProviderView::Ready(Some(bindings))));
                            model_saved.set(true);
                        }
                    }
                    ProviderView::Failed(failure) => model_error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };

    view! {
        <div class="group" data-testid="provider">
            <div class="group__title">"Modelo"</div>
            <div class="list">
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Chave do OpenRouter"</div>
                        <div class="item__desc">{move || provider::key_place_words(&shared.vault.get())}</div>
                    </div>
                    {move || key_badge(shared.key.get())}
                    <button
                        class="btn"
                        type="button"
                        data-testid="key-change"
                        aria-expanded=move || reveal.get().to_string()
                        disabled=move || key_busy.get()
                        on:click=move |_| reveal.update(|open| *open = !*open)
                    >
                        "Trocar"
                    </button>
                    {move || {
                        key_configured(&shared.key.get()).then(|| {
                            view! {
                                <button
                                    class="btn btn--ghost"
                                    type="button"
                                    data-testid="key-remove"
                                    disabled=move || key_busy.get()
                                    on:click=move |_| remove_key()
                                >
                                    "Remover"
                                </button>
                            }
                        })
                    }}
                </div>
                {move || {
                    unrecoverable().then(|| {
                        view! {
                            <div class="item error-card" role="alert" data-testid="vault-unrecoverable">
                                <div>
                                    <strong>{provider::UNRECOVERABLE_WORDS}</strong>
                                    <p>"Redefina o cofre para cadastrar a chave de novo. Projetos, histórico e ajustes ficam."</p>
                                </div>
                                <button
                                    class="btn"
                                    type="button"
                                    data-testid="vault-card-reset"
                                    aria-expanded=move || confirming_reset.get().to_string()
                                    disabled=move || vault_busy.get()
                                    on:click=move |_| confirming_reset.set(true)
                                >
                                    "Redefinir cofre"
                                </button>
                            </div>
                        }
                    })
                }}
                {move || match shared.key.get() {
                    // A vault that cannot be opened has its own card above; the key error would repeat it.
                    ProviderView::Failed(_) if unrecoverable() => ().into_any(),
                    ProviderView::Failed(failure) => view! {
                        <div class="item error-card" role="alert" data-testid="key-error">
                            <div>
                                <strong>"Não foi possível ler o estado da chave."</strong>
                                <p>{failure.message}</p>
                            </div>
                            <button class="btn" type="button" data-testid="key-retry" on:click=move |_| read_key()>
                                "Tentar novamente"
                            </button>
                        </div>
                    }
                    .into_any(),
                    ProviderView::Loading | ProviderView::Ready(_) => ().into_any(),
                }}
                {move || {
                    (reveal.get() && local_file()).then(|| {
                        view! {
                            <div class="item item--stack" data-testid="vault-local-warning">
                                <p class="note note--warn">{provider::LOCAL_FILE_WARNING}</p>
                                <p class="note">{provider::SPEND_LIMIT_TIP}</p>
                            </div>
                        }
                    })
                }}
                {move || {
                    reveal.get().then(|| {
                        view! {
                            <div class="item">
                                <label class="sr-only" for="provider-key">"Nova chave do OpenRouter"</label>
                                <input
                                    id="provider-key"
                                    class="field field--wide"
                                    type="password"
                                    autocomplete="off"
                                    autocapitalize="off"
                                    spellcheck="false"
                                    placeholder="sk-or-v1-…"
                                    disabled=move || key_busy.get()
                                    prop:value=move || key_draft.get()
                                    on:input=move |event| key_draft.set(event_target_value(&event))
                                />
                                <button
                                    class="btn btn--primary"
                                    type="button"
                                    data-testid="key-save"
                                    disabled=move || key_busy.get() || key_draft.get().is_empty()
                                    on:click=move |_| save_key()
                                >
                                    "Salvar"
                                </button>
                                <button
                                    class="btn btn--ghost"
                                    type="button"
                                    disabled=move || key_busy.get()
                                    on:click=move |_| {
                                        key_draft.set(String::new());
                                        reveal.set(false);
                                    }
                                >
                                    "Cancelar"
                                </button>
                            </div>
                        }
                    })
                }}
                {move || {
                    key_error.get().map(|message| {
                        view! { <p class="note note--error" role="alert" data-testid="key-save-error">{message}</p> }
                    })
                }}
                <div class="item" data-testid="vault">
                    <div class="item__txt">
                        <div class="item__name">"Cofre"</div>
                        <div class="item__desc" data-testid="vault-method">
                            {move || match shared.vault.get() {
                                ProviderView::Loading => "Verificando…".to_string(),
                                ProviderView::Ready(status) => provider::method_words(&status.method).to_string(),
                                ProviderView::Failed(failure) => failure.message,
                            }}
                        </div>
                    </div>
                    <button
                        class="btn btn--ghost"
                        type="button"
                        data-testid="vault-reset-open"
                        aria-expanded=move || confirming_reset.get().to_string()
                        disabled=move || vault_busy.get()
                        on:click=move |_| confirming_reset.update(|open| *open = !*open)
                    >
                        "Redefinir"
                    </button>
                </div>
                {move || {
                    confirming_reset.get().then(|| {
                        view! {
                            <div class="item item--stack" role="group" aria-label="Redefinir o cofre" data-testid="vault-reset-confirm">
                                <p class="note">{provider::RESET_WORDS}</p>
                                <div class="actions actions--start">
                                    <button
                                        class="btn btn--primary"
                                        type="button"
                                        data-testid="vault-reset"
                                        disabled=move || vault_busy.get()
                                        on:click=move |_| reset_vault()
                                    >
                                        "Redefinir cofre"
                                    </button>
                                    <button
                                        class="btn btn--ghost"
                                        type="button"
                                        disabled=move || vault_busy.get()
                                        on:click=move |_| confirming_reset.set(false)
                                    >
                                        "Cancelar"
                                    </button>
                                </div>
                            </div>
                        }
                    })
                }}
                {move || {
                    vault_error.get().map(|message| {
                        view! { <p class="note note--error" role="alert" data-testid="vault-error">{message}</p> }
                    })
                }}
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Modelo padrão"</div>
                        <div class="item__desc">
                            {move || match sidebar::current_name(shared) {
                                Some(name) => format!("De {name}. Gratuitos terminam em :free."),
                                None => "Adicione um projeto: o modelo é guardado por projeto.".to_string(),
                            }}
                        </div>
                    </div>
                    {move || {
                        shared.current.get().is_some().then(|| {
                            view! {
                                <span class="model-current mono" data-testid="model-current">
                                    {move || {
                                        let saved = model_picker_saved(shared);
                                        if saved.is_empty() { "Nenhum".to_string() } else { saved }
                                    }}
                                </span>
                            }
                        })
                    }}
                    {move || {
                        has_saved_model(shared).then(|| {
                            view! {
                                <button
                                    class="btn"
                                    type="button"
                                    data-testid="model-choose"
                                    aria-expanded=move || choosing.get().to_string()
                                    on:click=move |_| {
                                        model_saved.set(false);
                                        choosing.update(|open| *open = !*open);
                                    }
                                >
                                    "Trocar"
                                </button>
                            }
                        })
                    }}
                    {move || {
                        has_saved_model(shared).then(|| {
                            view! {
                                <button
                                    class="btn btn--ghost"
                                    type="button"
                                    data-testid="model-clear"
                                    disabled=move || model_busy.get()
                                    on:click=move |_| write_model(None)
                                >
                                    "Limpar"
                                </button>
                            }
                        })
                    }}
                </div>
                {move || match chooser.get() {
                    Chooser::Hidden => ().into_any(),
                    Chooser::Picker => view! {
                        <div class="item item--stack">
                            {model_picker::picker(shared, "settings-models", move |chosen| {
                                if chosen {
                                    model_saved.set(true);
                                }
                                choosing.set(false);
                            })}
                        </div>
                    }
                    .into_any(),
                    Chooser::Fallback(reason) => view! {
                        <div class="item item--stack" data-testid="models-fallback">
                            <p class="note">
                                {format!("A lista de modelos não pôde ser carregada ({}). Digite o id do modelo.", reason.trim_end_matches('.'))}
                            </p>
                            <div class="fallback">
                            <label class="sr-only" for="provider-model">"Id do modelo padrão"</label>
                            <input
                                id="provider-model"
                                class="field field--wide mono"
                                type="text"
                                autocomplete="off"
                                autocapitalize="off"
                                spellcheck="false"
                                placeholder="deepseek/deepseek-chat-v3:free"
                                disabled=move || model_busy.get() || shared.current.get().is_none()
                                prop:value=move || model_draft.get()
                                on:input=move |event| {
                                    model_saved.set(false);
                                    model_draft.set(event_target_value(&event));
                                }
                                on:keydown=move |event: leptos::web_sys::KeyboardEvent| {
                                    if event.key() == "Enter" && !model_draft.get_untracked().trim().is_empty() {
                                        write_model(Some(model_draft.get_untracked().trim().to_string()));
                                    }
                                }
                            />
                            {move || {
                                let draft = model_draft.get();
                                let draft = draft.trim();
                                let saved = shared.bindings.with(|view| match view {
                                    Some(ProviderView::Ready(bindings)) => saved_model_id(bindings.as_ref()),
                                    _ => String::new(),
                                });
                                (!draft.is_empty() && draft != saved).then(|| {
                                    view! {
                                        <button
                                            class="btn btn--primary"
                                            type="button"
                                            data-testid="model-save"
                                            disabled=move || model_busy.get()
                                            on:click=move |_| write_model(Some(model_draft.get_untracked().trim().to_string()))
                                        >
                                            "Salvar"
                                        </button>
                                    }
                                })
                            }}
                                <button class="btn btn--ghost" type="button" on:click=move |_| model_picker::reload(shared)>
                                    "Tentar a lista de novo"
                                </button>
                            </div>
                        </div>
                    }
                    .into_any(),
                }}
                {move || {
                    model_error.get().map(|message| {
                        view! { <p class="note note--error" role="alert" data-testid="model-error">{message}</p> }
                    })
                }}
                {move || {
                    model_saved.get().then(|| {
                        view! { <p class="note note--ok" role="status" data-testid="model-saved">"Modelo salvo."</p> }
                    })
                }}
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Chat com o modelo"</div>
                        <div class="item__desc">{move || chat::switch_words(chat_on())}</div>
                    </div>
                    <button
                        class="switch"
                        type="button"
                        role="switch"
                        aria-label="Chat com o modelo"
                        data-testid="chat-switch"
                        aria-checked=move || chat_on().to_string()
                        disabled=move || chat_busy.get() || !matches!(shared.chat.get(), ProviderView::Ready(_))
                        on:click=move |_| toggle_chat()
                    ></button>
                </div>
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Salvar achados do chat em Sugestões"</div>
                        <div class="item__desc">
                            {move || if findings_on() {
                                "Ligado. Erros, riscos e bugs que o chat encontrar viram sugestões novas do projeto."
                            } else {
                                "Desligado. O chat não grava achados."
                            }}
                        </div>
                    </div>
                    <button
                        class="switch"
                        type="button"
                        role="switch"
                        aria-label="Salvar achados do chat em Sugestões"
                        data-testid="findings-switch"
                        aria-checked=move || findings_on().to_string()
                        disabled=move || findings_busy.get() || !matches!(shared.chat.get(), ProviderView::Ready(_))
                        on:click=move |_| toggle_findings()
                    ></button>
                </div>
                {move || {
                    chat_error.get().map(|message| {
                        view! { <p class="note note--error" role="alert" data-testid="chat-switch-error">{message}</p> }
                    })
                }}
            </div>
        </div>
    }
}

/// What the list of permissions says while it is read, or when it has nothing to show. `None` when the list is complete
/// and has projects in it.
fn permissions_status(
    projects: &WorkspacesView,
    progress: Option<(usize, usize)>,
    shown: usize,
) -> Option<String> {
    match projects {
        WorkspacesView::Loading => Some("Carregando projetos…".to_string()),
        WorkspacesView::Failed(failure) => Some(failure.message.clone()),
        WorkspacesView::Ready(page) if page.items.is_empty() => {
            Some("Nenhum projeto registrado ainda.".to_string())
        }
        WorkspacesView::Ready(_) => match progress {
            Some((done, total)) => Some(format!("Verificando {} de {}…", done + 1, total)),
            None if shown == 0 => Some("Nenhum projeto com permissão ainda.".to_string()),
            None => None,
        },
    }
}

/// Asks the shell for the permission of the project at `index`, then of the next one. The reads run one at a time, so a
/// long list does not send many calls at once.
fn read_grants(
    projects: Rc<Vec<(String, String)>>,
    index: usize,
    granted: RwSignal<Vec<(String, String)>>,
    progress: RwSignal<Option<(usize, usize)>>,
    error: RwSignal<Option<String>>,
) {
    if index >= projects.len() {
        progress.set(None);
        return;
    }
    progress.set(Some((index, projects.len())));
    let (name, path) = projects[index].clone();
    let next = Rc::clone(&projects);
    ipc::call_with(
        provider::CONSENT_STATUS,
        &provider::consent_payload(&path),
        move |outcome| {
            match provider::settle::<ConsentStatus>(outcome) {
                ProviderView::Ready(status) if status.granted => {
                    granted.update(|list| list.push((name, path)));
                }
                ProviderView::Ready(_) | ProviderView::Loading => {}
                ProviderView::Failed(failure) => error.set(Some(failure.message)),
            }
            read_grants(next, index + 1, granted, progress, error);
        },
    );
}

/// The group Projetos com permissão de envio: the projects of the sidebar that were granted permission. The permissions
/// are read when the group opens, one project after another; a granted project can be revoked from here.
pub fn permissions_group(shared: Shared) -> impl IntoView {
    let granted = RwSignal::new(Vec::<(String, String)>::new());
    let progress = RwSignal::new(None::<(usize, usize)>);
    let started = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let revoke_busy = RwSignal::new(false);

    // The reads start once the list of projects has arrived.
    Effect::new(move |_| {
        if started.get_untracked() {
            return;
        }
        if let WorkspacesView::Ready(page) = shared.projects.get() {
            started.set(true);
            let projects: Vec<(String, String)> = page
                .items
                .iter()
                .map(|workspace| (workspace.name.clone(), workspace.path.clone()))
                .collect();
            read_grants(Rc::new(projects), 0, granted, progress, error);
        }
    });

    let revoke = move |path: String| {
        revoke_busy.set(true);
        error.set(None);
        let asked = path.clone();
        ipc::call_with(
            provider::CONSENT_REVOKE,
            &provider::consent_payload(&path),
            move |outcome| {
                revoke_busy.set(false);
                match provider::settle::<ConsentStatus>(outcome) {
                    ProviderView::Ready(status) => {
                        if !status.granted {
                            granted.update(|list| list.retain(|(_, known)| *known != asked));
                        }
                    }
                    ProviderView::Failed(failure) => error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };

    view! {
        <div class="group" data-testid="permissions">
            <div class="group__title">"Projetos com permissão de envio"</div>
            <div class="list" hidden=move || granted.with(Vec::is_empty)>
                {move || {
                    granted
                        .get()
                        .into_iter()
                        .map(|(name, path)| {
                            let revoke_path = path.clone();
                            view! {
                                <div class="item">
                                    <div class="item__txt">
                                        <div class="item__name">{name}</div>
                                        <div class="item__desc path">{path}</div>
                                    </div>
                                    <button
                                        class="btn btn--ghost"
                                        type="button"
                                        disabled=move || revoke_busy.get()
                                        on:click=move |_| revoke(revoke_path.clone())
                                    >
                                        "Revogar"
                                    </button>
                                </div>
                            }
                        })
                        .collect_view()
                }}
            </div>
            {move || {
                permissions_status(
                    &shared.projects.get(),
                    progress.get(),
                    granted.with(Vec::len),
                )
                .map(|words| view! { <p class="note" role="status" data-testid="permissions-status">{words}</p> })
            }}
            {move || {
                error.get().map(|message| {
                    view! { <p class="note note--error" role="alert" data-testid="permissions-error">{message}</p> }
                })
            }}
            <div class="foot-note">"A permissão é pedida na primeira pergunta de cada projeto."</div>
        </div>
    }
}
