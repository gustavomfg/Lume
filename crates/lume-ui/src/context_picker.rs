//! What a provider call carries, and "Escolher arquivos".
//!
//! The shell sends the project tree (names and sizes, no content) and the text of the files of its plan: by default every
//! file that may be sent, in its automatic order, until the budget of the agents' model is spent; or the files the person
//! chose, which stay the project's context until "Automático". The shell keeps the choice per project and computes the
//! plan (`context_tree`, `context_selection_set`); the window only shows it. The line over the composer and the head of
//! Sugestões say what goes, in files and tokens, before anything is sent, and "Ver lista" shows what went in and what
//! stayed out, with the reason. The dialog lists the tree with a search and boxes to mark; a sensitive or ignored file is
//! shown blocked, and a file over 64 KiB, or one that would pass the budget, cannot be marked.

use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use lume_core::ai::local::Destination;
use lume_core::limits::provider_context::{BYTES_PER_TOKEN, MAXIMUM_FILE_BYTES};
use serde::Deserialize;
use serde_json::json;

use crate::dom;
use crate::ipc;
use crate::local_panel;
use crate::sidebar::Shared;

const TREE: &str = "context_tree";
const SET: &str = "context_selection_set";
/// The most rows the dialog draws at once; the search narrows the rest.
const SHOWN_ROWS: usize = 300;

const SEARCH_ID: &str = "ctx-search";
const SAVE_ID: &str = "ctx-save";
/// The id of the line over the composer; the other line heads Sugestões.
pub const CHAT_SUMMARY_ID: &str = "ctx-open-chat";
const LIST_CLOSE_ID: &str = "ctx-list-close";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub blocked: bool,
}

/// A file left out of the plan, with the code of its reason.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub path: String,
    pub reason: String,
}

/// How many files each rule left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exclusions {
    pub sensitive: usize,
    pub ignored: usize,
    pub generated: usize,
    pub binary: usize,
    pub too_large: usize,
    pub over_budget: usize,
}

/// What a question of the project would carry, as the shell planned it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub included: Vec<String>,
    pub bytes: u64,
    pub tokens: u64,
    pub tree_tokens: u64,
    pub model_tokens: u64,
    pub model_known: bool,
    pub budget_tokens: u64,
    pub agents: usize,
    pub left_out: Vec<LeftOut>,
    pub left_out_total: usize,
    pub exclusions: Exclusions,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub entries: Vec<Entry>,
    pub truncated: bool,
    pub selected: Vec<String>,
    pub custom: bool,
    pub plan: Plan,
    #[serde(default)]
    pub destination: Destination,
}

/// A count of tokens in thousands, as the line shows it: `0,8`, `9,6`, `48`.
pub fn thousands(tokens: u64) -> String {
    if tokens < 10_000 {
        let tenths = (tokens + 50) / 100;
        format!("{},{}", tenths / 10, tenths % 10)
    } else {
        format!("{}", (tokens + 500) / 1_000)
    }
}

/// The line over the composer: the files, the estimate of tokens, the model's window and, with several agents, the total.
pub fn indicator_words(plan: &Plan, custom: bool) -> String {
    let count = plan.included.len();
    let mut words = format!(
        "Contexto: {count} {} · ~{} mil tokens · de {} mil do modelo{}",
        if count == 1 { "arquivo" } else { "arquivos" },
        thousands(plan.tokens),
        thousands(plan.model_tokens),
        if plan.model_known { "" } else { " (estimado)" },
    );
    if plan.agents >= 2 {
        words.push_str(&format!(
            " · {} agentes: ~{} mil tokens no total",
            plan.agents,
            thousands(plan.tokens.saturating_mul(plan.agents as u64)),
        ));
    }
    words.push_str(if custom {
        " · escolha manual"
    } else {
        " · automático"
    });
    words
}

/// The words of the reason a file stayed out.
pub fn reason_words(code: &str) -> &'static str {
    match code {
        "sensitive" => "sensível, nunca vai",
        "ignored" => "ignorado",
        "generated" => "gerado ou de dependência",
        "binary" => "binário ou imagem",
        "not-text" => "não é texto",
        "too-large" => "grande demais",
        "over-budget" => "não coube no contexto",
        "outside-project" => "fora do projeto",
        _ => "fora do contexto",
    }
}

/// The exclusions the consent names, with their counts; the rules with no file are left out.
pub fn exclusion_words(exclusions: &Exclusions) -> String {
    let parts: Vec<String> = [
        (
            exclusions.sensitive,
            "sensíveis (.env, chaves, certificados)",
        ),
        (
            exclusions.ignored,
            "ignorados pelo .gitignore ou em pastas de dependência e build",
        ),
        (exclusions.generated, "gerados ou lockfiles"),
        (exclusions.binary, "binários ou imagens"),
        (exclusions.too_large, "acima de 64 KiB"),
        (exclusions.over_budget, "que não couberam no contexto"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, words)| format!("{count} {words}"))
    .collect();
    if parts.is_empty() {
        "Nenhum arquivo ficou de fora.".to_string()
    } else {
        format!("Ficam de fora: {}.", parts.join(", "))
    }
}

impl Tree {
    /// The bytes the files may take, from the plan's budget.
    fn budget_bytes(&self) -> u64 {
        self.plan.budget_tokens.saturating_mul(BYTES_PER_TOKEN)
    }

    fn bytes_of(&self, paths: &[String]) -> u64 {
        self.entries
            .iter()
            .filter(|entry| paths.contains(&entry.path))
            .map(|entry| entry.bytes)
            .sum()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum TreeView {
    None,
    Loading,
    Ready(Box<Tree>),
    Failed(String),
}

fn kib(bytes: u64) -> String {
    let value = bytes as f64 / 1024.0;
    if value < 10.0 && bytes > 0 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{}", value.round() as u64)
    }
}

/// The state of the window: the tree of the current project, and the dialog.
#[derive(Clone, Copy)]
pub struct ContextState {
    shared: Shared,
    tree: RwSignal<TreeView>,
    of: RwSignal<Option<String>>,
    open: RwSignal<bool>,
    draft: RwSignal<Vec<String>>,
    query: RwSignal<String>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    /// The button that opened the dialog, which takes the focus back when it closes.
    trigger: RwSignal<&'static str>,
    /// Whether the list of what went in and what stayed out is open.
    listing: RwSignal<bool>,
    /// The agents of the next question; their models set the budget.
    agents: RwSignal<Vec<&'static str>>,
    /// The plan of the current project, for the consent card. `None` until the shell answers.
    pub plan: RwSignal<Option<(Plan, bool)>>,
}

impl ContextState {
    pub fn new(
        shared: Shared,
        agents: RwSignal<Vec<&'static str>>,
        plan: RwSignal<Option<(Plan, bool)>>,
    ) -> Self {
        Self {
            shared,
            listing: RwSignal::new(false),
            agents,
            plan,
            tree: RwSignal::new(TreeView::None),
            of: RwSignal::new(None),
            open: RwSignal::new(false),
            draft: RwSignal::new(Vec::new()),
            query: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            trigger: RwSignal::new(""),
        }
    }

    /// Reads the tree of the current project whenever the project, the agents or the project's model change.
    pub fn watch(self) {
        Effect::new(move |_| {
            let current = self.shared.current.get();
            let agents = self.agents.get();
            // A new model of the project changes the budget, so the plan is read again when the bindings arrive.
            self.shared.bindings.track();
            // So does a local provider turned on or off, or an agent with a new model.
            self.shared.local.version.track();
            // Where the question goes is not known again until the shell answers; the old plan may name another provider.
            self.shared.local.destination.set(None);
            self.of.set(current.clone());
            self.open.set(false);
            self.listing.set(false);
            let Some(workspace) = current else {
                self.tree.set(TreeView::None);
                self.plan.set(None);
                return;
            };
            if !self
                .tree
                .with_untracked(|tree| matches!(tree, TreeView::Ready(_)))
            {
                self.tree.set(TreeView::Loading);
            }
            let payload =
                json!({ "input": { "workspace": workspace, "agents": agents } }).to_string();
            ipc::call_with(TREE, &payload, move |outcome| {
                if self.of.get_untracked().as_deref() == Some(workspace.as_str()) {
                    self.accept(settle(outcome));
                }
            });
        });
    }

    /// Keeps a reply of the shell, and the plan the consent card reads.
    fn accept(self, view: TreeView) {
        self.plan.set(match &view {
            TreeView::Ready(tree) => Some((tree.plan.clone(), tree.custom)),
            _ => None,
        });
        self.shared.local.destination.set(match &view {
            TreeView::Ready(tree) => Some(tree.destination.clone()),
            _ => None,
        });
        self.tree.set(view);
    }

    fn show_list(self, trigger: &'static str) {
        if !self
            .tree
            .with_untracked(|tree| matches!(tree, TreeView::Ready(_)))
        {
            return;
        }
        self.trigger.set(trigger);
        self.listing.set(true);
        dom::next_frame(|| dom::focus(LIST_CLOSE_ID));
    }

    fn close_list(self) {
        self.listing.set(false);
        let trigger = self.trigger.get_untracked();
        dom::next_frame(move || dom::focus(trigger));
    }

    fn show(self, trigger: &'static str) {
        let Some(selected) = self.tree.with_untracked(|tree| match tree {
            TreeView::Ready(tree) => Some(tree.selected.clone()),
            _ => None,
        }) else {
            return;
        };
        self.draft.set(selected);
        self.query.set(String::new());
        self.error.set(None);
        self.trigger.set(trigger);
        self.open.set(true);
        dom::next_frame(|| dom::focus(SEARCH_ID));
    }

    fn close(self) {
        self.open.set(false);
        let trigger = self.trigger.get_untracked();
        dom::next_frame(move || dom::focus(trigger));
    }

    fn toggle(self, entry: &Entry) {
        let fits = self.tree.with_untracked(|tree| match tree {
            TreeView::Ready(tree) => {
                let total = self.draft.with_untracked(|draft| tree.bytes_of(draft));
                !entry.blocked
                    && entry.bytes <= MAXIMUM_FILE_BYTES
                    && total + entry.bytes <= tree.budget_bytes()
            }
            _ => false,
        });
        self.draft.update(|draft| {
            if let Some(index) = draft.iter().position(|path| path == &entry.path) {
                draft.remove(index);
            } else if fits {
                draft.push(entry.path.clone());
            }
        });
    }

    /// Keeps the draft, or goes back to the automatic context with `None`.
    fn save(self, paths: Option<Vec<String>>) {
        let Some(workspace) = self.of.get_untracked() else {
            return;
        };
        self.busy.set(true);
        self.error.set(None);
        let agents = self.agents.get_untracked();
        let payload =
            json!({ "input": { "workspace": workspace, "paths": paths, "agents": agents } })
                .to_string();
        ipc::call_with(SET, &payload, move |outcome| {
            self.busy.set(false);
            match settle(outcome) {
                TreeView::Ready(tree) => {
                    if self.of.get_untracked().as_deref() == Some(workspace.as_str()) {
                        self.accept(TreeView::Ready(tree));
                    }
                    self.close();
                }
                TreeView::Failed(message) => self.error.set(Some(message)),
                _ => {}
            }
        });
    }
}

fn settle(outcome: ipc::Outcome) -> TreeView {
    match ipc::reply(outcome) {
        Ok(text) => match serde_json::from_str::<Tree>(&text) {
            Ok(tree) => TreeView::Ready(Box::new(tree)),
            Err(_) => TreeView::Failed(ipc::UNEXPECTED_MESSAGE.to_string()),
        },
        Err(failure) => TreeView::Failed(failure.message),
    }
}

/// The line that says what a call carries, with the buttons of the list and of the dialog. `id` is the dialog button's id;
/// the list button's id is derived from it.
pub fn summary(state: ContextState, id: &'static str) -> impl IntoView {
    let list_id: &'static str = if id == CHAT_SUMMARY_ID {
        "ctx-list-chat"
    } else {
        "ctx-list-suggestions"
    };
    let ready = move || state.tree.with(|tree| matches!(tree, TreeView::Ready(_)));
    view! {
        <div class="ctx-line" data-testid="context-summary">
            <span class="ctx-line__words" role="status" data-testid="context-indicator">
                {move || state.tree.with(|tree| match tree {
                    TreeView::None => String::new(),
                    TreeView::Loading => "Lendo os arquivos do projeto…".to_string(),
                    TreeView::Failed(message) => format!("Não foi possível ler os arquivos. {message}"),
                    TreeView::Ready(tree) => {
                        let mut words = indicator_words(&tree.plan, tree.custom);
                        // The conversation is answered by the agents' models, and the analysis by the project's.
                        let destination = if id == CHAT_SUMMARY_ID {
                            state
                                .shared
                                .local
                                .destination
                                .with(|plan| plan.as_ref().and_then(Destination::words))
                        } else {
                            state.shared.bindings.with(|bindings| {
                                Destination::of(&local_panel::project_route(bindings)).words()
                            })
                        };
                        if let Some(destination) = destination {
                            words.push_str(&format!(" · {destination}"));
                        }
                        words
                    }
                })}
            </span>
            <button
                id=list_id
                class="btn btn--sm btn--ghost"
                type="button"
                data-testid="context-list-open"
                aria-haspopup="dialog"
                disabled=move || !ready()
                on:click=move |_| state.show_list(list_id)
            >
                "Ver lista"
            </button>
            <button
                id=id
                class="btn btn--sm btn--ghost"
                type="button"
                data-testid="context-open"
                aria-haspopup="dialog"
                disabled=move || !ready()
                on:click=move |_| state.show(id)
            >
                "Escolher arquivos"
            </button>
        </div>
    }
}

/// The list of what goes and what stays out, with the reason of each file left out.
pub fn list_dialog(state: ContextState) -> impl IntoView {
    let keys = move |event: KeyboardEvent| match event.key().as_str() {
        "Escape" => {
            event.prevent_default();
            state.close_list();
        }
        // The close button is the only control: the focus stays on it.
        "Tab" => event.prevent_default(),
        _ => {}
    };
    move || {
        if !state.listing.get() {
            return ().into_any();
        }
        let TreeView::Ready(tree) = state.tree.get() else {
            return ().into_any();
        };
        let plan = tree.plan.clone();
        let hidden = plan.left_out_total.saturating_sub(plan.left_out.len());
        view! {
            <div class="modal-backdrop" aria-hidden="true" on:click=move |_| state.close_list()></div>
            <div
                class="modal"
                role="dialog"
                aria-modal="true"
                aria-labelledby="ctx-list-title"
                data-testid="context-list"
                on:keydown=keys
            >
                <div class="modal__head">
                    <h2 id="ctx-list-title" class="h2">"O que vai no contexto"</h2>
                    <span class="note">{if tree.custom { "Escolha manual" } else { "Automático" }}</span>
                </div>
                <p class="note">{indicator_words(&plan, tree.custom)}</p>
                <ul class="ctx-list" aria-label="Arquivos do contexto">
                    <li class="ctx-list__group">{format!("Entram ({})", plan.included.len())}</li>
                    {plan
                        .included
                        .iter()
                        .map(|path| view! {
                            <li class="ctx-row ctx-row--static" data-testid="context-in">
                                <span class="ctx-row__path">{path.clone()}</span>
                            </li>
                        })
                        .collect_view()}
                    <li class="ctx-list__group">{format!("Ficam de fora ({})", plan.left_out_total)}</li>
                    {plan
                        .left_out
                        .iter()
                        .map(|left| view! {
                            <li class="ctx-row is-blocked" data-testid="context-out">
                                <span class="ctx-row__path">{left.path.clone()}</span>
                                <span class="ctx-row__size">{reason_words(&left.reason)}</span>
                            </li>
                        })
                        .collect_view()}
                    {(hidden > 0).then(|| view! {
                        <li class="note ctx-list__more">{format!("Mais {hidden} arquivos fora da lista.")}</li>
                    })}
                </ul>
                <p class="note">{exclusion_words(&plan.exclusions)}</p>
                <div class="modal__foot">
                    <span class="modal__spacer"></span>
                    <button
                        id=LIST_CLOSE_ID
                        class="btn btn--sm"
                        type="button"
                        on:click=move |_| state.close_list()
                    >
                        "Fechar"
                    </button>
                </div>
            </div>
        }
        .into_any()
    }
}

/// The dialog, drawn over the window while it is open.
pub fn dialog(state: ContextState) -> impl IntoView {
    let keys = move |event: KeyboardEvent| match event.key().as_str() {
        "Escape" => {
            event.prevent_default();
            state.close();
        }
        "Tab" => {
            // The focus stays in the dialog: it wraps from the last control to the search, and back.
            let focused = dom::focused_id();
            if event.shift_key() && focused == SEARCH_ID {
                event.prevent_default();
                dom::focus(SAVE_ID);
            } else if !event.shift_key() && focused == SAVE_ID {
                event.prevent_default();
                dom::focus(SEARCH_ID);
            }
        }
        _ => {}
    };
    move || {
        if !state.open.get() {
            return ().into_any();
        }
        let TreeView::Ready(tree) = state.tree.get() else {
            return ().into_any();
        };
        let tree = StoredValue::new(tree);
        let total = move || tree.with_value(|tree| state.draft.with(|draft| tree.bytes_of(draft)));
        view! {
            <div class="modal-backdrop" aria-hidden="true" on:click=move |_| state.close()></div>
            <div
                class="modal"
                role="dialog"
                aria-modal="true"
                aria-labelledby="ctx-title"
                data-testid="context-dialog"
                on:keydown=keys
            >
                <div class="modal__head">
                    <h2 id="ctx-title" class="h2">"Escolher arquivos"</h2>
                    <span class="note" role="status">
                        {move || format!(
                            "{} KiB de {} KiB",
                            kib(total()),
                            tree.with_value(|tree| tree.budget_bytes()) / 1024
                        )}
                    </span>
                </div>
                <p class="note">
                    "Sua escolha vira o contexto deste projeto até você voltar para Automático. Vão o texto dos arquivos marcados (até 64 KiB cada) e a lista de nomes e tamanhos do projeto, sem conteúdo. Arquivos sensíveis ficam bloqueados."
                </p>
                <input
                    id=SEARCH_ID
                    class="field"
                    type="search"
                    aria-label="Buscar arquivo"
                    placeholder="Buscar arquivo"
                    prop:value=move || state.query.get()
                    on:input=move |event| state.query.set(event_target_value(&event))
                />
                <ul class="ctx-list" aria-label="Arquivos do projeto">
                    {move || {
                        let query = state.query.get().to_lowercase();
                        tree.with_value(|tree| {
                            let matching: Vec<Entry> = tree
                                .entries
                                .iter()
                                .filter(|entry| query.is_empty() || entry.path.to_lowercase().contains(&query))
                                .cloned()
                                .collect();
                            let hidden = matching.len().saturating_sub(SHOWN_ROWS);
                            let rows = matching
                                .into_iter()
                                .take(SHOWN_ROWS)
                                .map(|entry| row(state, entry))
                                .collect_view();
                            view! {
                                {rows}
                                {(hidden > 0).then(|| view! {
                                    <li class="note ctx-list__more">{format!("Mais {hidden} arquivos. Refine a busca.")}</li>
                                })}
                            }
                        })
                    }}
                </ul>
                {move || state.error.get().map(|message| view! { <p class="note" role="alert">{message}</p> })}
                <div class="modal__foot">
                    <button
                        class="btn btn--sm btn--ghost"
                        type="button"
                        disabled=move || state.busy.get()
                        data-testid="context-automatic"
                        on:click=move |_| state.save(None)
                    >
                        "Automático"
                    </button>
                    <span class="modal__spacer"></span>
                    <button class="btn btn--sm" type="button" on:click=move |_| state.close()>"Cancelar"</button>
                    <button
                        id=SAVE_ID
                        class="btn btn--sm btn--primary"
                        type="button"
                        disabled=move || state.busy.get()
                        on:click=move |_| state.save(Some(state.draft.get_untracked()))
                    >
                        "Salvar"
                    </button>
                </div>
            </div>
        }
        .into_any()
    }
}

fn row(state: ContextState, entry: Entry) -> impl IntoView {
    let path = entry.path.clone();
    let checked = {
        let path = path.clone();
        move || state.draft.with(|draft| draft.contains(&path))
    };
    let reason = if entry.blocked {
        Some("bloqueado")
    } else if entry.bytes > MAXIMUM_FILE_BYTES {
        Some("maior que 64 KiB")
    } else {
        None
    };
    let bytes = entry.bytes;
    let disabled = {
        let checked = checked.clone();
        let blocked = reason.is_some();
        move || {
            blocked
                || (!checked()
                    && state.tree.with(|tree| match tree {
                        TreeView::Ready(tree) => {
                            state.draft.with(|draft| tree.bytes_of(draft)) + bytes
                                > tree.budget_bytes()
                        }
                        _ => true,
                    }))
        }
    };
    let entry = StoredValue::new(entry);
    view! {
        <li>
            <label class=move || if reason.is_some() { "ctx-row is-blocked" } else { "ctx-row" }>
                <input
                    type="checkbox"
                    prop:checked=checked
                    disabled=disabled
                    on:change=move |_| entry.with_value(|entry| state.toggle(entry))
                />
                <span class="ctx-row__path">{path}</span>
                <span class="ctx-row__size">{reason.map_or_else(|| format!("{} KiB", kib(bytes)), str::to_string)}</span>
            </label>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(tokens: u64, model_tokens: u64, known: bool, agents: usize) -> Plan {
        Plan {
            included: vec!["README.md".to_string(), "src/main.rs".to_string()],
            bytes: tokens * 4,
            tokens,
            tree_tokens: 10,
            model_tokens,
            model_known: known,
            budget_tokens: model_tokens * 6 / 10,
            agents,
            left_out: Vec::new(),
            left_out_total: 0,
            exclusions: Exclusions::default(),
        }
    }

    #[test]
    fn the_indicator_names_files_tokens_and_the_model_window() {
        assert_eq!(
            indicator_words(&plan(48_200, 128_000, true, 1), false),
            "Contexto: 2 arquivos · ~48 mil tokens · de 128 mil do modelo · automático"
        );
        assert_eq!(
            indicator_words(&plan(800, 32_000, false, 1), true),
            "Contexto: 2 arquivos · ~0,8 mil tokens · de 32 mil do modelo (estimado) · escolha manual"
        );
    }

    #[test]
    fn several_agents_multiply_the_estimate() {
        assert_eq!(
            indicator_words(&plan(20_000, 128_000, true, 3), false),
            "Contexto: 2 arquivos · ~20 mil tokens · de 128 mil do modelo · 3 agentes: ~60 mil tokens no total · automático"
        );
    }

    #[test]
    fn exclusions_and_reasons_are_worded() {
        assert_eq!(
            exclusion_words(&Exclusions::default()),
            "Nenhum arquivo ficou de fora."
        );
        let words = exclusion_words(&Exclusions {
            sensitive: 2,
            ignored: 5,
            over_budget: 1,
            ..Exclusions::default()
        });
        assert_eq!(
            words,
            "Ficam de fora: 2 sensíveis (.env, chaves, certificados), 5 ignorados pelo .gitignore ou em pastas de dependência e build, 1 que não couberam no contexto."
        );
        assert_eq!(reason_words("too-large"), "grande demais");
        assert_eq!(reason_words("over-budget"), "não coube no contexto");
        assert_eq!(thousands(9_960), "10,0");
        assert_eq!(thousands(10_499), "10");
    }
}
