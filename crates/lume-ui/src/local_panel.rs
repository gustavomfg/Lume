//! The local providers in the window: the Ajustes group "Modelo local", and the local models in every model picker.
//!
//! The window sends the shell a preset and never an address. Turning a provider on asks its server for its models at once,
//! which is also the connection test. The shell decides whether a question may go; this module only shows what it says.

use leptos::prelude::*;
use lume_core::ai::local::{
    Destination, LocalModel, LocalPreset, LocalProviderView, ModelRoute, validated_local_model_id,
};
use serde_json::json;

use crate::ipc::{self, Outcome};
use crate::model_picker;
use crate::provider::{self, ModelBindingsView, ProviderView};
use crate::sidebar::Shared;

/// The shell's commands of the local providers.
const LIST: &str = "local_providers_list";
const SET_ENABLED: &str = "local_provider_set_enabled";
const MODELS: &str = "local_provider_models";

type ModelsView = ProviderView<Vec<LocalModel>>;

/// What the window knows of the local providers.
#[derive(Clone, Copy)]
pub struct LocalState {
    /// The providers and whether each is on, as the shell last said it.
    pub providers: RwSignal<ProviderView<Vec<LocalProviderView>>>,
    /// The models of each provider that was asked, by preset.
    models: RwSignal<Vec<(LocalPreset, ModelsView)>>,
    /// Where the next question goes, as the shell planned it. `None` until it answers.
    pub destination: RwSignal<Option<Destination>>,
    /// Counts the changes that may move a question to another provider without a change of the project's model: a provider
    /// turned on or off, or an agent with a new model. The context reads its plan again each time.
    pub version: RwSignal<u64>,
}

impl LocalState {
    pub fn new() -> Self {
        Self {
            providers: RwSignal::new(ProviderView::Loading),
            models: RwSignal::new(Vec::new()),
            destination: RwSignal::new(None),
            version: RwSignal::new(0),
        }
    }

    /// Reads the providers. Nothing is connected.
    pub fn read(self) {
        self.providers.set(ProviderView::Loading);
        ipc::call(LIST, move |outcome| {
            self.providers.set(provider::settle(outcome));
        });
    }

    /// Whether a provider is on, or `None` while the shell has not said it.
    pub fn enabled(self, preset: LocalPreset) -> Option<bool> {
        self.providers.with(|view| match view {
            ProviderView::Ready(list) => Some(is_on(list, preset)),
            ProviderView::Loading | ProviderView::Failed(_) => None,
        })
    }

    fn models_of(self, preset: LocalPreset) -> Option<ModelsView> {
        self.models.with(|known| {
            known
                .iter()
                .find(|(of, _)| *of == preset)
                .map(|(_, view)| view.clone())
        })
    }

    fn keep_models(self, preset: LocalPreset, view: Option<ModelsView>) {
        self.models.update(|known| {
            known.retain(|(of, _)| *of != preset);
            known.extend(view.map(|view| (preset, view)));
        });
    }

    /// Asks a server for its models, unless it is being asked.
    fn test(self, preset: LocalPreset) {
        if untrack(move || self.models_of(preset)) == Some(ProviderView::Loading) {
            return;
        }
        self.keep_models(preset, Some(ProviderView::Loading));
        ipc::call_with(MODELS, &models_payload(preset), move |outcome| {
            self.keep_models(preset, Some(settle_models(preset, outcome)));
        });
    }

    /// Asks the servers that are on and were not asked yet.
    fn load(self) {
        for preset in LocalPreset::ALL {
            let unknown = untrack(move || self.models_of(preset).is_none());
            if self.enabled(preset) == Some(true) && unknown {
                self.test(preset);
            }
        }
    }
}

fn is_on(list: &[LocalProviderView], preset: LocalPreset) -> bool {
    list.iter()
        .any(|provider| provider.preset == preset && provider.enabled)
}

fn models_payload(preset: LocalPreset) -> String {
    json!({ "input": { "preset": preset } }).to_string()
}

fn switch_payload(preset: LocalPreset, enabled: bool) -> String {
    json!({ "input": { "preset": preset, "enabled": enabled } }).to_string()
}

/// Reads the models of a provider. A model that does not belong to it, or whose name is not its identifier, is dropped.
fn settle_models(preset: LocalPreset, outcome: Outcome) -> ModelsView {
    match provider::settle::<Vec<LocalModel>>(outcome) {
        ProviderView::Ready(models) => ProviderView::Ready(
            models
                .into_iter()
                .filter(|model| {
                    validated_local_model_id(&model.name).is_ok()
                        && ModelRoute::local(preset, &model.name)
                            .is_ok_and(|route| route.choice() == model.id)
                })
                .collect(),
        ),
        other => other,
    }
}

/// The result of the connection test in words, with whether it is an error.
fn status_words(view: Option<&ModelsView>) -> (String, bool) {
    match view {
        None => (String::new(), false),
        Some(ProviderView::Loading) => ("Testando a conexão…".to_string(), false),
        Some(ProviderView::Failed(failure)) => (failure.message.clone(), true),
        Some(ProviderView::Ready(models)) => (
            match models.len() {
                0 => {
                    "Conectado, mas o servidor não tem nenhum modelo que o Lume possa usar. Baixe um modelo e teste de novo."
                        .to_string()
                }
                1 => "Conectado · 1 modelo".to_string(),
                many => format!("Conectado · {many} modelos"),
            },
            false,
        ),
    }
}

/// The route of the default model of the current project, or `None` when it has none.
pub fn project_route(
    bindings: &Option<ProviderView<Option<ModelBindingsView>>>,
) -> Option<ModelRoute> {
    match bindings {
        Some(ProviderView::Ready(Some(bindings))) => bindings
            .default_binding
            .as_ref()
            .and_then(|model| model.route()),
        _ => None,
    }
}

/// Whether the agents of the next question have a provider that can answer, as the shell planned it.
pub fn is_planned(shared: Shared) -> bool {
    planned_remote(shared).is_some()
}

fn planned_remote(shared: Shared) -> Option<bool> {
    shared.local.destination.with(|destination| {
        destination
            .as_ref()
            .filter(|plan| plan.remote || !plan.local.is_empty())
            .map(|plan| plan.remote)
    })
}

/// Whether the next question leaves this machine: as the shell planned it for the agents, and by the project's model until
/// the shell answers. With no model known it counts as remote, so the key and the permission are asked for.
pub fn leaves_the_machine(shared: Shared) -> bool {
    planned_remote(shared).unwrap_or_else(|| {
        shared
            .bindings
            .with(|bindings| project_route(bindings).is_none_or(|route| route.preset().is_none()))
    })
}

/// The local models a picker offers over OpenRouter's list. Nothing is drawn while no provider is on.
pub fn choices(
    shared: Shared,
    selected: Signal<String>,
    choose: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let state = shared.local;
    Effect::new(move |_| state.load());
    move || {
        LocalPreset::ALL
            .into_iter()
            .filter(|preset| state.enabled(*preset) == Some(true))
            .map(|preset| {
                let view = state.models_of(preset);
                let (words, bad) = status_words(view.as_ref());
                view! {
                    <div class="local-choices" data-testid="local-choices">
                        <p class="note" class:note--error=bad>
                            {format!("{} neste computador. {words}", preset.name())}
                        </p>
                        {model_list(view, preset, selected, choose)}
                    </div>
                }
            })
            .collect_view()
    }
}

fn model_list(
    view: Option<ModelsView>,
    preset: LocalPreset,
    selected: Signal<String>,
    choose: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let Some(ProviderView::Ready(models)) = view else {
        return ().into_any();
    };
    let label = format!("Modelos do {}", preset.name());
    view! {
        <ul class="picker__list local-list" aria-label=label>
            {models
                .into_iter()
                .map(|model| {
                    let id = model.id.clone();
                    let chosen = model.id;
                    view! {
                        <li>
                            <button
                                class="local-option mono"
                                type="button"
                                data-testid="local-model"
                                aria-pressed=move || (selected.get() == id).to_string()
                                on:click=move |_| choose(chosen.clone())
                            >
                                {model.name}
                            </button>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
    .into_any()
}

/// The Ajustes group: each preset with its switch and, while it is on, the connection test and its models. A model that is
/// pressed becomes the default of the current project.
pub fn local_group(shared: Shared) -> impl IntoView {
    let state = shared.local;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let saved = RwSignal::new(false);
    let selected = Signal::derive(move || {
        shared.bindings.with(|bindings| {
            project_route(bindings).map_or_else(String::new, |route| route.choice())
        })
    });
    Effect::new(move |_| state.load());

    let toggle = move |preset: LocalPreset, enabled: bool| {
        busy.set(true);
        error.set(None);
        saved.set(false);
        ipc::call_with(
            SET_ENABLED,
            &switch_payload(preset, enabled),
            move |outcome| {
                busy.set(false);
                match provider::settle::<Vec<LocalProviderView>>(outcome) {
                    ProviderView::Ready(list) => {
                        // What was known of the server is dropped, so turning it on tests the connection again.
                        state.keep_models(preset, None);
                        state.providers.set(ProviderView::Ready(list));
                        state.version.update(|count| *count += 1);
                    }
                    ProviderView::Failed(failure) => error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    };
    let choose = move |model: String| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        saved.set(false);
        model_picker::save_default_model(shared, Some(model), move |result| {
            busy.set(false);
            match result {
                Ok(()) => saved.set(true),
                Err(message) => error.set(Some(message)),
            }
        });
    };

    view! {
        <div class="group" data-testid="local-group">
            <div class="group__title">"Modelo local"</div>
            <div class="list">
                {move || match state.providers.get() {
                    ProviderView::Loading => view! {
                        <div class="item" role="status" data-testid="local-loading">
                            <div class="item__desc">"Carregando os provedores locais…"</div>
                        </div>
                    }
                    .into_any(),
                    ProviderView::Failed(failure) => view! {
                        <div class="item error-card" role="alert" data-testid="local-error">
                            <div>
                                <strong>"Não foi possível ler os provedores locais."</strong>
                                <p>{failure.message}</p>
                            </div>
                            <button class="btn" type="button" on:click=move |_| state.read()>
                                "Tentar novamente"
                            </button>
                        </div>
                    }
                    .into_any(),
                    ProviderView::Ready(list) => list
                        .into_iter()
                        .map(|item| provider_view(state, item, busy, selected, toggle, choose))
                        .collect_view()
                        .into_any(),
                }}
            </div>
            {move || {
                error.get().map(|message| {
                    view! { <p class="note note--error" role="alert" data-testid="local-save-error">{message}</p> }
                })
            }}
            {move || {
                saved.get().then(|| {
                    view! { <p class="note note--ok" role="status" data-testid="local-saved">"Modelo salvo neste projeto."</p> }
                })
            }}
            <div class="foot-note">
                "As perguntas vão só para o servidor deste computador, sem chave e sem pedir permissão. Modelos em nuvem do Ollama ficam de fora. O Lume conta com 32 mil tokens de contexto: configure o servidor para isso, ou ele pode cortar os arquivos."
            </div>
        </div>
    }
}

fn provider_view(
    state: LocalState,
    item: LocalProviderView,
    busy: RwSignal<bool>,
    selected: Signal<String>,
    toggle: impl Fn(LocalPreset, bool) + Copy + Send + Sync + 'static,
    choose: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let LocalProviderView {
        preset,
        name,
        address,
        enabled,
    } = item;
    let switch_id = format!("local-switch-{}", preset.id());
    view! {
        <div class="item">
            <div class="item__txt">
                <div class="item__name">{name.clone()}</div>
                <div class="item__desc">
                    {if enabled { "Ligado em " } else { "Desligado. Usa " }}
                    <span class="mono">{address}</span>
                </div>
            </div>
            <button
                class="switch"
                type="button"
                role="switch"
                aria-label=name
                data-testid=switch_id
                aria-checked=enabled.to_string()
                disabled=move || busy.get()
                on:click=move |_| toggle(preset, !enabled)
            ></button>
        </div>
        {enabled.then(|| view! {
            <div class="item item--stack">
                <div class="local-status">
                    {move || {
                        let (words, bad) = status_words(state.models_of(preset).as_ref());
                        view! {
                            <p
                                class="note"
                                class:note--error=bad
                                role=if bad { "alert" } else { "status" }
                                data-testid="local-status"
                            >
                                {words}
                            </p>
                        }
                    }}
                    <button
                        class="btn btn--sm"
                        type="button"
                        data-testid="local-test"
                        disabled=move || state.models_of(preset) == Some(ProviderView::Loading)
                        on:click=move |_| state.test(preset)
                    >
                        "Testar conexão"
                    </button>
                </div>
                {move || model_list(state.models_of(preset), preset, selected, choose)}
            </div>
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(text: &str) -> ModelsView {
        settle_models(LocalPreset::Ollama, Outcome::Resolved(text.to_string()))
    }

    #[test]
    fn the_payloads_carry_the_preset_and_no_address() {
        assert_eq!(
            models_payload(LocalPreset::LmStudio),
            r#"{"input":{"preset":"lm-studio"}}"#
        );
        let switch: serde_json::Value =
            serde_json::from_str(&switch_payload(LocalPreset::Ollama, true)).expect("JSON");
        assert_eq!(
            switch,
            json!({ "input": { "preset": "ollama", "enabled": true } })
        );
    }

    #[test]
    fn a_model_of_another_provider_is_dropped_and_an_unknown_field_is_refused() {
        let ProviderView::Ready(models) = settle(
            r#"[{"id":"ollama@llama3.2","name":"llama3.2"},{"id":"openai/gpt-4o","name":"openai/gpt-4o"},
                {"id":"lm-studio@x","name":"x"}]"#,
        ) else {
            panic!("the list is read");
        };
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "ollama@llama3.2");
        assert!(matches!(
            settle(r#"[{"id":"ollama@a","name":"a","html":"<b>"}]"#),
            ProviderView::Failed(_)
        ));
    }

    #[test]
    fn the_connection_test_says_what_happened() {
        assert!(
            status_words(Some(&settle("[]")))
                .0
                .contains("nenhum modelo")
        );
        let one = settle(r#"[{"id":"ollama@a","name":"a"}]"#);
        assert_eq!(
            status_words(Some(&one)),
            ("Conectado · 1 modelo".to_string(), false)
        );
        let failed = settle_models(
            LocalPreset::Ollama,
            Outcome::Rejected(r#"{"code":"local-unreachable","message":"Não respondeu."}"#.into()),
        );
        assert_eq!(
            status_words(Some(&failed)),
            ("Não respondeu.".to_string(), true)
        );
    }
}
