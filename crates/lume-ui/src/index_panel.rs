//! Revisar › Índice do projeto: the summary of the project's local index, "Indexar projeto" and the search.
//!
//! The shell reads the project and keeps the index in its own database (`project_index_start`); the window sees counts
//! while it runs, then the summary. The search (`project_index_search`) compares words, so the panel never calls it a search
//! by meaning. Paths, names and excerpts come from the project's files and are drawn as text, never as links.

use leptos::prelude::*;
use lume_core::ai::context::Exclusion;
use lume_core::code_intelligence::{ProjectIndexRunStatus, ProjectSymbolKind};
use lume_core::limits::project_index::MAXIMUM_QUERY_CHARACTERS;
use lume_core::project_index::{
    IndexEvent, IndexOverview, IndexRunSummary, IndexSearchResults, NamedCount,
};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::ipc::{self, Failure, Outcome};
use crate::sidebar::{self, Shared};

const SUMMARY: &str = "project_index_summary";
const START: &str = "project_index_start";
const CANCEL: &str = "project_index_cancel";
const SEARCH: &str = "project_index_search";

const QUERY_ID: &str = "index-query";

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum View<T> {
    /// Nothing was asked for yet.
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
enum RunView {
    Idle,
    Running {
        workspace: String,
        /// How many files were read, of how many; `None` while the project is being listed.
        progress: Option<(usize, usize)>,
        cancelling: bool,
    },
    Note(String),
    Failed(String),
}

/// The panel's state. It lives with the window, so a run goes on, and is followed, while another screen is open.
#[derive(Clone, Copy)]
pub struct IndexState {
    shared: Shared,
    overview: RwSignal<View<IndexOverview>>,
    run: RwSignal<RunView>,
    query: RwSignal<String>,
    results: RwSignal<View<IndexSearchResults>>,
    /// Counts the searches and the changes of project, so a late reply is not shown.
    search_number: RwSignal<u64>,
}

impl IndexState {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            overview: RwSignal::new(View::Idle),
            run: RwSignal::new(RunView::Idle),
            query: RwSignal::new(String::new()),
            results: RwSignal::new(View::Idle),
            search_number: RwSignal::new(0),
        }
    }

    fn is_current(self, workspace: &str) -> bool {
        self.shared.current.get_untracked().as_deref() == Some(workspace)
    }

    fn is_running(self) -> bool {
        self.run.with(|run| matches!(run, RunView::Running { .. }))
    }

    /// Reads the summary of the current project, and forgets what the panel showed of another one.
    fn open(self) {
        self.search_number.update(|number| *number += 1);
        self.results.set(View::Idle);
        if !self
            .run
            .with_untracked(|run| matches!(run, RunView::Running { .. }))
        {
            self.run.set(RunView::Idle);
        }
        let Some(workspace) = self.shared.current.get_untracked() else {
            self.overview.set(View::Idle);
            return;
        };
        self.overview.set(View::Loading);
        let payload = json!({ "input": { "workspace": workspace } }).to_string();
        ipc::call_with(SUMMARY, &payload, move |outcome| {
            if self.is_current(&workspace) {
                self.overview.set(settle(outcome));
            }
        });
    }

    fn start(self) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        if self
            .run
            .with_untracked(|run| matches!(run, RunView::Running { .. }))
        {
            return;
        }
        self.run.set(RunView::Running {
            workspace: workspace.clone(),
            progress: None,
            cancelling: false,
        });
        let project = workspace.clone();
        let Some(channel) = ipc::channel(move |text: String| {
            if let Ok(event) = serde_json::from_str::<IndexEvent>(&text) {
                self.event(&project, event);
            }
        }) else {
            self.run.set(RunView::Failed(
                "O Lume não conseguiu acompanhar a indexação.".to_string(),
            ));
            return;
        };
        let payload =
            json!({ "input": { "workspace": workspace }, "onEvent": channel }).to_string();
        ipc::call_with(START, &payload, move |outcome| {
            if let Err(failure) = ipc::reply(outcome) {
                self.run.set(RunView::Failed(failure.message));
            }
        });
    }

    fn event(self, workspace: &str, event: IndexEvent) {
        let ended = |overview: IndexOverview, words: &str| {
            if self.is_current(workspace) {
                self.run.set(RunView::Note(words.to_string()));
                self.overview.set(View::Ready(overview));
            } else {
                let words = "A indexação de outro projeto terminou.";
                self.run.set(RunView::Note(words.to_string()));
            }
        };
        match event {
            IndexEvent::Discovering => {}
            IndexEvent::Progress { processed, total } => self.run.update(|run| {
                if let RunView::Running { progress, .. } = run {
                    *progress = Some((processed, total));
                }
            }),
            IndexEvent::Done { overview } => ended(overview, "Indexação concluída."),
            IndexEvent::Cancelled { overview } => ended(
                overview,
                "Indexação cancelada. O que já foi lido ficou no índice.",
            ),
            IndexEvent::Failed { message } => {
                let what = if self.is_current(workspace) {
                    "A indexação falhou."
                } else {
                    "A indexação de outro projeto falhou."
                };
                self.run.set(RunView::Failed(format!("{what} {message}")));
            }
        }
    }

    /// Asks the run to stop. The panel waits for the event that says it did.
    fn cancel(self) {
        self.run.update(|run| {
            if let RunView::Running { cancelling, .. } = run {
                *cancelling = true;
            }
        });
        ipc::call(CANCEL, |_| {});
    }

    fn search(self) {
        let query = self.query.get_untracked().trim().to_string();
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        self.search_number.update(|number| *number += 1);
        if query.is_empty() {
            self.results.set(View::Idle);
            return;
        }
        let number = self.search_number.get_untracked();
        self.results.set(View::Loading);
        let payload = json!({ "input": { "workspace": workspace, "query": query } }).to_string();
        ipc::call_with(SEARCH, &payload, move |outcome| {
            if self.search_number.get_untracked() == number {
                self.results.set(settle(outcome));
            }
        });
    }
}

pub(crate) fn settle<T: DeserializeOwned>(outcome: Outcome) -> View<T> {
    let reply = ipc::reply(outcome)
        .and_then(|text| serde_json::from_str(&text).map_err(|_| ipc::invalid_response()));
    match reply {
        Ok(value) => View::Ready(value),
        Err(Failure { message, .. }) => View::Failed(message),
    }
}

/// The panel. The summary is read each time it opens, and again when the project changes.
pub fn panel(state: IndexState) -> impl IntoView {
    Effect::new(move |_| {
        state.shared.current.track();
        state.open();
    });
    view! {
        <div class="sugg" data-testid="project-index">
            <div class="sugg__head">
                <div class="sugg__head-txt">
                    <h1 class="h1">"Índice do projeto"</h1>
                    <p class="lead">
                        {move || format!(
                            "Os arquivos, os símbolos e o texto de {}, para buscar aqui. O índice fica neste computador e nada é enviado.",
                            sidebar::current_name(state.shared).unwrap_or_else(|| "um projeto".to_string())
                        )}
                    </p>
                </div>
                <div class="sugg__head-actions">{move || head_action(state)}</div>
            </div>
            {move || run_note(state)}
            {move || body(state)}
        </div>
    }
}

fn head_action(state: IndexState) -> AnyView {
    if state.is_running() {
        let cancelling = move || {
            state.run.with(|run| {
                matches!(
                    run,
                    RunView::Running {
                        cancelling: true,
                        ..
                    }
                )
            })
        };
        return view! {
            <button class="btn" type="button" disabled=cancelling on:click=move |_| state.cancel()>
                {move || if cancelling() { "Cancelando…" } else { "Cancelar" }}
            </button>
        }
        .into_any();
    }
    // A project with no index has the action in its empty state.
    let indexed = state
        .overview
        .with(|view| matches!(view, View::Ready(overview) if overview.last_run.is_some()));
    indexed
        .then(|| start_button(state, "Indexar de novo"))
        .into_any()
}

fn start_button(state: IndexState, label: &'static str) -> impl IntoView {
    view! {
        <button
            class="btn btn--primary"
            type="button"
            data-testid="index-start"
            on:click=move |_| state.start()
        >
            {label}
        </button>
    }
}

fn run_note(state: IndexState) -> AnyView {
    match state.run.get() {
        RunView::Idle => ().into_any(),
        RunView::Running {
            workspace,
            progress,
            ..
        } => {
            let what = if state.shared.current.get().as_deref() == Some(workspace.as_str()) {
                "Indexando"
            } else {
                "Indexando outro projeto"
            };
            let words = match progress {
                None => format!("{what}: listando os arquivos…"),
                Some((processed, total)) => format!("{what}: {processed} de {total} arquivos."),
            };
            view! { <p class="note" role="status" data-testid="index-progress">{words}</p> }
                .into_any()
        }
        RunView::Note(words) => {
            view! { <p class="note note--ok" role="status">{words}</p> }.into_any()
        }
        RunView::Failed(words) => view! { <p class="note" role="alert">{words}</p> }.into_any(),
    }
}

fn body(state: IndexState) -> AnyView {
    match state.overview.get() {
        View::Idle => view! {
            <div class="empty">
                <h2 class="empty__title">"Nenhum projeto escolhido"</h2>
                <p class="empty__lead">"Escolha um projeto na barra lateral para ver o índice dele."</p>
            </div>
        }
        .into_any(),
        View::Loading => {
            view! { <p class="note" role="status">"Carregando o índice…"</p> }.into_any()
        }
        View::Failed(message) => view! {
            <div class="sugg__error">
                <p class="note" role="alert">{format!("Não foi possível carregar o índice. {message}")}</p>
                <button class="btn btn--sm" type="button" on:click=move |_| state.open()>"Tentar de novo"</button>
            </div>
        }
        .into_any(),
        View::Ready(overview) if overview.last_run.is_none() => view! {
            <div class="empty" data-testid="index-empty">
                <h2 class="empty__title">"Projeto ainda não indexado"</h2>
                <p class="empty__lead">
                    "O Lume lê os arquivos de texto do projeto e guarda um índice local. Arquivos sensíveis, ignorados pelo .gitignore e pastas de dependências ficam de fora."
                </p>
                {move || (!state.is_running()).then(|| start_button(state, "Indexar projeto"))}
            </div>
        }
        .into_any(),
        View::Ready(overview) => view! {
            {search_form(state)}
            {move || results_view(state.results.get())}
            {summary(overview)}
            <p class="foot-note">
                "Os símbolos são reconhecidos linha a linha, por aproximação: algum pode faltar ou sobrar. A busca no texto compara palavras inteiras, não o significado."
            </p>
        }
        .into_any(),
    }
}

fn search_form(state: IndexState) -> impl IntoView {
    view! {
        <form
            class="index-search"
            role="search"
            on:submit=move |event| {
                event.prevent_default();
                state.search();
            }
        >
            <label class="pick__label" for=QUERY_ID>"Buscar no índice"</label>
            <input
                id=QUERY_ID
                class="field index-search__field"
                type="search"
                autocomplete="off"
                spellcheck="false"
                maxlength=MAXIMUM_QUERY_CHARACTERS.to_string()
                placeholder="Nome de função, tipo ou palavras do texto"
                prop:value=move || state.query.get()
                on:input=move |event| state.query.set(event_target_value(&event))
            />
            <button class="btn" type="submit">"Buscar"</button>
        </form>
    }
}

fn results_view(results: View<IndexSearchResults>) -> AnyView {
    match results {
        View::Idle => ().into_any(),
        View::Loading => view! { <p class="note" role="status">"Buscando…"</p> }.into_any(),
        View::Failed(message) => {
            view! { <p class="note" role="alert">{format!("A busca falhou. {message}")}</p> }
                .into_any()
        }
        View::Ready(found) if found.symbols.is_empty() && found.texts.is_empty() => view! {
            <p class="note" role="status" data-testid="index-no-results">
                "Nada encontrado. A busca vê o projeto como ele estava na última indexação."
            </p>
        }
        .into_any(),
        View::Ready(found) => {
            let words = format!(
                "Símbolos: {}. Trechos de texto: {}.",
                counted(found.symbols.len(), found.more_symbols),
                counted(found.texts.len(), found.more_texts)
            );
            let symbols = found
                .symbols
                .into_iter()
                .map(|hit| {
                    let title = format!("{} · {}", hit.name, symbol_word(hit.kind));
                    hit_row(title, hit.path, hit.line, hit.signature)
                })
                .collect::<Vec<_>>();
            let texts = found
                .texts
                .into_iter()
                .map(|hit| hit_row(String::new(), hit.path, hit.line, hit.excerpt))
                .collect::<Vec<_>>();
            view! {
                <p class="note" role="status">{words}</p>
                {group("Símbolos", "index-symbols", symbols)}
                {group("Texto", "index-texts", texts)}
            }
            .into_any()
        }
    }
}

/// How many matches are shown, and whether there are others.
fn counted(shown: usize, more: bool) -> String {
    if more {
        format!("os primeiros {shown}")
    } else {
        shown.to_string()
    }
}

fn group(title: &'static str, test_id: &'static str, rows: Vec<AnyView>) -> AnyView {
    if rows.is_empty() {
        return ().into_any();
    }
    view! {
        <section class="index-group" aria-label=title>
            <h2 class="eyebrow index-group__title">{title}</h2>
            <div class="list" data-testid=test_id>{rows}</div>
        </section>
    }
    .into_any()
}

fn hit_row(title: String, path: String, line: i64, excerpt: String) -> AnyView {
    view! {
        <div class="item">
            <div class="item__txt">
                {(!title.is_empty()).then(|| view! { <div class="item__name">{title}</div> })}
                <div class="path index-hit__path">{format!("{path}:{line}")}</div>
                <div class="index-hit__excerpt">{excerpt}</div>
            </div>
        </div>
    }
    .into_any()
}

fn symbol_word(kind: ProjectSymbolKind) -> &'static str {
    match kind {
        ProjectSymbolKind::Function => "função",
        ProjectSymbolKind::Class => "classe",
        ProjectSymbolKind::Interface => "interface",
        ProjectSymbolKind::Type => "tipo",
        ProjectSymbolKind::Enum => "enumeração",
        ProjectSymbolKind::Component => "componente",
        ProjectSymbolKind::Method => "método",
        ProjectSymbolKind::Variable => "variável",
        ProjectSymbolKind::Namespace => "módulo",
        ProjectSymbolKind::Unknown => "símbolo",
    }
}

fn summary(overview: IndexOverview) -> impl IntoView {
    let row = |name: &'static str, words: String| {
        view! {
            <div class="item">
                <div class="item__txt">
                    <div class="item__name">{name}</div>
                    <div class="item__desc">{words}</div>
                </div>
            </div>
        }
        .into_any()
    };
    let mut rows = Vec::new();
    let note = overview.last_run.as_ref().and_then(|run| run.note.clone());
    if let Some(run) = &overview.last_run {
        rows.push(row("Última indexação", run_words(run, overview.running)));
    }
    rows.push(row(
        "Conteúdo",
        format!(
            "Arquivos: {} · símbolos: {}",
            overview.files, overview.symbols
        ),
    ));
    if !overview.languages.is_empty() {
        rows.push(row(
            "Linguagens",
            counts(&overview.languages, str::to_string),
        ));
    }
    if !overview.stack.is_empty() {
        rows.push(row("Tecnologias nos manifestos", overview.stack.join(", ")));
    }
    if !overview.excluded.is_empty() {
        let words = counts(&overview.excluded, |code| exclusion_word(code).to_string());
        rows.push(row("Ficaram de fora", words));
    }
    let failures = overview.failures;
    let hidden = overview.failed_files - failures.len() as i64;
    view! {
        <section class="index-group" aria-label="Resumo do índice" data-testid="index-summary">
            <h2 class="eyebrow index-group__title">"Resumo"</h2>
            {note.map(|note| view! { <p class="note note--warn">{note}</p> })}
            <div class="list">{rows}</div>
        </section>
        {(!failures.is_empty()).then(|| view! {
            <section class="index-group" aria-label="Falhas da indexação" data-testid="index-failures">
                <h2 class="eyebrow index-group__title">"Falhas"</h2>
                <div class="list">
                    {failures.into_iter().map(|failure| view! {
                        <div class="item">
                            <div class="item__txt">
                                <div class="path index-hit__path">{failure.path}</div>
                                <div class="item__desc">{failure.message}</div>
                            </div>
                        </div>
                    }).collect_view()}
                </div>
                {(hidden > 0).then(|| view! { <p class="note">{format!("E mais {hidden}.")}</p> })}
            </section>
        })}
    }
}

fn counts(items: &[NamedCount], name: impl Fn(&str) -> String) -> String {
    items
        .iter()
        .map(|item| format!("{} ({})", name(&item.name), item.files))
        .collect::<Vec<_>>()
        .join(", ")
}

fn exclusion_word(code: &str) -> &'static str {
    let words = [
        (Exclusion::Sensitive, "sensíveis"),
        (Exclusion::Ignored, "ignorados"),
        (Exclusion::Generated, "gerados"),
        (Exclusion::Binary, "binários"),
        (Exclusion::NotText, "não são texto"),
        (Exclusion::TooLarge, "grandes demais"),
        (Exclusion::OverBudget, "além do limite total"),
    ];
    words
        .into_iter()
        .find(|(reason, _)| reason.code() == code)
        .map_or("outros", |(_, word)| word)
}

fn run_words(run: &IndexRunSummary, running: bool) -> String {
    let status = match run.status {
        ProjectIndexRunStatus::Completed => "Concluída",
        ProjectIndexRunStatus::Cancelled => "Cancelada",
        ProjectIndexRunStatus::Failed => "Falhou",
        ProjectIndexRunStatus::Queued | ProjectIndexRunStatus::Running if running => "Em andamento",
        ProjectIndexRunStatus::Queued | ProjectIndexRunStatus::Running => "Interrompida",
    };
    let at = run.completed_at.as_deref().unwrap_or(&run.started_at);
    match date_words(at) {
        Some(when) => format!("{status} em {when}"),
        None => status.to_string(),
    }
}

/// `2026-12-28T14:03:09.000Z` as `28/12/2026, 14:03 (UTC)`.
pub(crate) fn date_words(iso: &str) -> Option<String> {
    let (date, time) = iso.split_once('T')?;
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    Some(format!("{day}/{month}/{year}, {} (UTC)", time.get(..5)?))
}
