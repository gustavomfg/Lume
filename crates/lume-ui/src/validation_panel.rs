//! Construir › Validar: the checks the project offers, the confirmation of the exact command, and the latest runs. Also the
//! notice of what the last end of Lume interrupted.
//!
//! The window sends a project and the identifier of a check, never a command. Nothing here starts by itself: a run needs
//! the press on "Executar…" and then the one on "Executar agora". The output and the scripts come from the project; they
//! are drawn as text.

use leptos::prelude::*;
use lume_core::validation_checks::{
    CheckView, InterruptedKind, InterruptedReport, ValidationEvent, ValidationOverview,
    command_line,
};
use lume_core::validation_run::{ValidationKind, ValidationRun, ValidationRunStatus};
use serde_json::json;

use crate::dom;
use crate::ipc::{self, Failure};
use crate::library_panel::{confirmation, date_words, failed};
use crate::sidebar::Shared;

const OVERVIEW: &str = "validation_overview";
const START: &str = "validation_start";
const CANCEL: &str = "validation_cancel";
const INTERRUPTED: &str = "operations_interrupted";

/// What a run may do. It does not promise a protection that does not exist.
const RUN_WORDS: &str = "Este comando executa código do próprio projeto, com as suas permissões. Scripts de compilação e testes podem fazer tudo o que você pode: ler e apagar arquivos, usar a rede e abrir programas. O Lume não isola o comando. Execute só se você confia neste projeto.";

#[derive(Debug, Clone, PartialEq)]
enum View {
    Idle,
    Loading,
    Ready(ValidationOverview),
    Failed(String),
}

/// The run this window started and still follows.
#[derive(Debug, Clone, PartialEq)]
struct Started {
    command: String,
    workspace: String,
    cancelling: bool,
}

/// The state of the area. It lives with the window, so a run is followed while another screen is open.
#[derive(Clone, Copy)]
pub struct ValidationState {
    shared: Shared,
    view: RwSignal<View>,
    started: RwSignal<Option<Started>>,
    /// The check that waits for its confirmation.
    confirming: RwSignal<Option<CheckView>>,
    note: RwSignal<Option<&'static str>>,
    error: RwSignal<Option<String>>,
}

impl ValidationState {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            view: RwSignal::new(View::Idle),
            started: RwSignal::new(None),
            confirming: RwSignal::new(None),
            note: RwSignal::new(None),
            error: RwSignal::new(None),
        }
    }

    /// Shows the current project from the start.
    fn open(self) {
        self.confirming.set(None);
        self.note.set(None);
        self.error.set(None);
        self.view.set(View::Loading);
        self.read();
    }

    /// Reads the area again, and keeps what is on screen until the reply.
    fn read(self) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            self.view.set(View::Idle);
            return;
        };
        let payload = json!({ "input": { "workspace": workspace } }).to_string();
        ipc::call_with(OVERVIEW, &payload, move |outcome| {
            if self.shared.current.get_untracked().as_deref() != Some(workspace.as_str()) {
                return;
            }
            let reply = ipc::reply(outcome)
                .and_then(|text| serde_json::from_str(&text).map_err(|_| ipc::invalid_response()));
            self.view.set(match reply {
                Ok(overview) => View::Ready(overview),
                Err(Failure { message, .. }) => View::Failed(message),
            });
        });
    }

    /// Starts the check the person confirmed, in the project whose folder the confirmation showed.
    fn start(self, workspace: String, check: &CheckView) {
        self.confirming.set(None);
        self.note.set(None);
        self.error.set(None);
        let Some(channel) = ipc::channel(move |text: String| {
            if let Ok(event) = serde_json::from_str::<ValidationEvent>(&text) {
                self.ended(event);
            }
        }) else {
            let words = "O Lume não conseguiu acompanhar a verificação. Nada foi executado.";
            self.error.set(Some(words.to_string()));
            return;
        };
        self.started.set(Some(Started {
            command: check.command.clone(),
            workspace: workspace.clone(),
            cancelling: false,
        }));
        let payload = json!({
            "input": { "workspace": workspace, "check": check.id },
            "onEvent": channel,
        });
        ipc::call_with(START, &payload.to_string(), move |outcome| {
            if let Err(failure) = ipc::reply(outcome) {
                self.started.set(None);
                self.error.set(Some(failure.message));
                self.read();
            }
        });
    }

    fn ended(self, event: ValidationEvent) {
        self.started.set(None);
        match event {
            ValidationEvent::Finished { status } => self.note.set(Some(ended_words(status))),
            ValidationEvent::Failed { message } => self.error.set(Some(message)),
        }
        self.read();
    }

    /// Asks the run to stop. The area waits for the event that says it did.
    fn cancel(self) {
        self.started.update(|started| {
            if let Some(started) = started {
                started.cancelling = true;
            }
        });
        ipc::call(CANCEL, move |_| {});
    }

    /// Whether a run is going on, of this window or left by an earlier page.
    fn is_running(self) -> bool {
        self.started.with(Option::is_some)
            || self
                .view
                .with(|view| matches!(view, View::Ready(overview) if overview.running.is_some()))
    }
}

/// The area, under the changes of Construir.
pub fn panel(state: ValidationState) -> impl IntoView {
    Effect::new(move |_| {
        state.shared.current.track();
        state.open();
    });
    view! {
        <section class="group validate" aria-labelledby="validate-title" data-testid="validation">
            <h2 class="group__title" id="validate-title">"Validar"</h2>
            <p class="note">
                "Rode as verificações que o projeto já tem. Nenhuma roda sozinha: você confirma o comando a cada vez."
            </p>
            {move || running_view(state)}
            {move || state.note.get().map(|words| view! { <p class="note" role="status" data-testid="validation-note">{words}</p> })}
            {move || state.error.get().map(|words| view! { <p class="note note--error" role="alert">{words}</p> })}
            {move || match state.view.get() {
                View::Idle => view! { <p class="note">"Escolha um projeto na barra lateral."</p> }.into_any(),
                View::Loading => view! { <p class="note" role="status">"Procurando verificações…"</p> }.into_any(),
                View::Failed(message) => failed(message, move || state.open()).into_any(),
                View::Ready(overview) => ready_view(state, overview).into_any(),
            }}
        </section>
    }
}

fn running_view(state: ValidationState) -> AnyView {
    let left_running = move || {
        state.view.with(|view| match view {
            View::Ready(overview) => overview.running.clone(),
            _ => None,
        })
    };
    let (words, cancelling) = match (state.started.get(), left_running()) {
        (Some(started), _) => {
            let here = state.shared.current.get().as_deref() == Some(started.workspace.as_str());
            let place = if here { "" } else { " em outro projeto" };
            let words = format!("Executando {}{place}…", started.command);
            (words, started.cancelling)
        }
        (None, Some(running)) => {
            let place = if running.this_project {
                ""
            } else {
                " em outro projeto"
            };
            let command = running.check.command_line();
            (format!("Executando {command}{place}…"), false)
        }
        (None, None) => return ().into_any(),
    };
    let followed = state.started.with(Option::is_some);
    view! {
        <div class="actions actions--start" data-testid="validation-running">
            <p class="note" role="status">{words}</p>
            <button class="btn btn--sm" type="button" disabled=cancelling on:click=move |_| state.cancel()>
                {if cancelling { "Cancelando…" } else { "Cancelar" }}
            </button>
            {(!followed).then(|| view! {
                <button class="btn btn--sm btn--ghost" type="button" on:click=move |_| state.read()>"Atualizar"</button>
            })}
        </div>
    }
    .into_any()
}

fn ready_view(state: ValidationState, overview: ValidationOverview) -> impl IntoView {
    let ValidationOverview {
        supported,
        time_limit_minutes,
        checks,
        runs,
        ..
    } = overview;
    let checks_view = if !supported {
        view! {
            <p class="note note--warn" data-testid="validation-unsupported">
                "O Lume ainda não executa verificações neste sistema, porque não consegue garantir que todos os processos sejam encerrados."
            </p>
        }
        .into_any()
    } else if checks.is_empty() {
        view! {
            <p class="note" data-testid="validation-empty">
                "Nenhuma verificação encontrada. O Lume procura Cargo.toml, os scripts test, lint, build e typecheck do package.json e a configuração do pytest na raiz do projeto."
            </p>
        }
        .into_any()
    } else {
        view! {
            <div class="list" data-testid="validation-checks">
                {checks.into_iter().map(|check| check_row(state, check, time_limit_minutes)).collect_view()}
            </div>
        }
        .into_any()
    };
    view! {
        {checks_view}
        {(!runs.is_empty()).then(|| view! {
            <h3 class="group__title">"Últimas execuções"</h3>
            <div class="list" data-testid="validation-runs">{runs.into_iter().map(run_row).collect_view()}</div>
        })}
    }
}

fn check_row(state: ValidationState, check: CheckView, minutes: u64) -> impl IntoView {
    let id = check.id;
    let button_id = format!("validate-{}", check.command.replace(' ', "-"));
    let label = format!("Executar {}", check.command);
    let command = check.command.clone();
    let script = check.script.clone();
    let found = check.program_found;
    let check = StoredValue::new(check);
    let confirming = move || {
        state
            .confirming
            .with(|open| open.as_ref().is_some_and(|open| open.id == id))
    };
    let back_to = button_id.clone();
    view! {
        <div class="item" data-testid="validation-check">
            <div class="item__txt">
                <div class="item__name">{kind_words(check.with_value(|check| check.kind))}</div>
                <div class="path">{command}</div>
                {script.map(|script| view! { <div class="item__desc">{format!("Script do projeto: {script}")}</div> })}
                {(!found).then(|| view! {
                    <div class="item__desc">"O programa não foi encontrado fora da pasta do projeto."</div>
                })}
            </div>
            <button
                class="btn btn--sm"
                type="button"
                id=button_id
                aria-label=label
                aria-expanded=move || confirming().to_string()
                disabled=move || !found || state.is_running()
                on:click=move |_| state.confirming.set(Some(check.get_value()))
            >
                "Executar…"
            </button>
            {move || (confirming() && !state.is_running()).then(|| {
                confirm_view(state, check.get_value(), minutes, back_to.clone())
            })}
        </div>
    }
}

/// The exact command, the folder and what a run may do, before anything runs.
fn confirm_view(
    state: ValidationState,
    check: CheckView,
    minutes: u64,
    button_id: String,
) -> impl IntoView {
    let folder = state.shared.current.get_untracked().unwrap_or_default();
    let command = check.command.clone();
    let shown_folder = folder.clone();
    let id = format!("{button_id}-confirm");
    let button_id = StoredValue::new(button_id);
    view! {
        <div class="validate__confirm" data-testid="validation-confirm">
            <dl class="validate__facts">
                <dt>"Comando"</dt>
                <dd class="path">{command}</dd>
                <dt>"Pasta"</dt>
                <dd class="path">{shown_folder}</dd>
                <dt>"Limite"</dt>
                <dd>{format!("{minutes} minutos")}</dd>
            </dl>
            {confirmation(
                id,
                RUN_WORDS,
                "Executar agora",
                Signal::derive(|| false),
                move || state.start(folder.clone(), &check),
                move || {
                    state.confirming.set(None);
                    dom::focus(&button_id.get_value());
                },
            )}
        </div>
    }
}

fn run_row(run: ValidationRun) -> impl IntoView {
    let open = RwSignal::new(false);
    let command = command_line(&run.command, &run.args);
    let label = format!("Ver a saída de {command}");
    let output = StoredValue::new(run.output_summary);
    let has_output = output.with_value(|output| !output.is_empty());
    let mut facts = vec![date_words(&run.started_at)];
    facts.extend(run.duration_ms.map(duration_words));
    facts.extend(run.exit_code.map(|code| format!("código de saída {code}")));
    let (status, tone) = status_words(run.status);
    view! {
        <div class="item" data-testid="validation-run">
            <div class="item__txt">
                <div class="path">{command}</div>
                <div class="item__desc">{facts.join(" · ")}</div>
                {run.error.map(|error| view! { <div class="item__desc">{error}</div> })}
            </div>
            <span class=format!("note {tone}")>{status}</span>
            {has_output.then(|| view! {
                <button
                    class="btn btn--sm btn--ghost"
                    type="button"
                    aria-label=label
                    aria-expanded=move || open.get().to_string()
                    on:click=move |_| open.update(|open| *open = !*open)
                >
                    {move || if open.get() { "Ocultar saída" } else { "Ver saída" }}
                </button>
            })}
            {move || open.get().then(|| view! {
                <pre class="validate__output" tabindex="0" aria-label="Saída do comando" data-testid="validation-output">{output.get_value()}</pre>
            })}
        </div>
    }
}

fn kind_words(kind: ValidationKind) -> &'static str {
    match kind {
        ValidationKind::Typecheck => "Verificar tipos",
        ValidationKind::Lint => "Analisar o código",
        ValidationKind::Test => "Rodar os testes",
        ValidationKind::Build => "Compilar",
        ValidationKind::Smoke => "Teste rápido",
    }
}

fn status_words(status: ValidationRunStatus) -> (&'static str, &'static str) {
    match status {
        ValidationRunStatus::Queued | ValidationRunStatus::Running => ("Em andamento", ""),
        ValidationRunStatus::Passed => ("Passou", "note--ok"),
        ValidationRunStatus::Failed => ("Falhou", "note--error"),
        ValidationRunStatus::Cancelled => ("Cancelada", ""),
        ValidationRunStatus::Blocked => ("Não executou", "note--error"),
    }
}

fn ended_words(status: ValidationRunStatus) -> &'static str {
    match status {
        ValidationRunStatus::Passed => "A verificação passou.",
        ValidationRunStatus::Cancelled => "Verificação cancelada. Os processos foram encerrados.",
        ValidationRunStatus::Blocked => "A verificação não foi executada.",
        _ => "A verificação falhou. Veja a saída abaixo.",
    }
}

fn duration_words(milliseconds: i64) -> String {
    let seconds = milliseconds / 1_000;
    match seconds / 60 {
        0 => format!("{seconds},{} s", milliseconds % 1_000 / 100),
        minutes => format!("{minutes} min {} s", seconds % 60),
    }
}

/// What the last end of Lume interrupted. It is read once, stays closed until the person opens it, and says nothing when
/// there is nothing to say. A failed read is silent, since the notice only informs.
pub fn interrupted_notice(shared: Shared) -> impl IntoView {
    let report = RwSignal::new(None::<InterruptedReport>);
    ipc::call(INTERRUPTED, move |outcome| {
        let read = ipc::reply(outcome).ok();
        report.set(read.and_then(|text| serde_json::from_str(&text).ok()));
    });
    move || {
        report
            .get()
            .filter(|found| !found.operations.is_empty())
            .map(|found| {
                let count = found.operations.len();
                let title = if count == 1 {
                    "1 operação foi interrompida quando o Lume fechou".to_string()
                } else {
                    format!("{count} operações foram interrompidas quando o Lume fechou")
                };
                let pending = found.pending_decisions;
                let rows = found
                    .operations
                    .into_iter()
                    .map(|item| {
                        let project = project_name(shared, &item.workspace);
                        let what = interrupted_words(item.kind);
                        view! { <li>{format!("{what} · {project}")}</li> }
                    })
                    .collect_view();
                view! {
                    <div class="card error-card" data-testid="interrupted-notice">
                        <details>
                            <summary>{title}</summary>
                            <p>
                                "Elas foram marcadas como interrompidas. Nada foi repetido nem desfeito. Rode de novo o que ainda precisar."
                            </p>
                            <ul>{rows}</ul>
                            {(pending > 0).then(|| view! {
                                <p>{format!("Alterações que ainda esperam uma decisão: {pending}.")}</p>
                            })}
                        </details>
                        <button class="btn btn--ghost" type="button" on:click=move |_| report.set(None)>"Fechar"</button>
                    </div>
                }
            })
    }
}

fn interrupted_words(kind: InterruptedKind) -> &'static str {
    match kind {
        InterruptedKind::Validation => "Verificação do projeto",
        InterruptedKind::Index => "Indexação do projeto",
        InterruptedKind::Other => "Outra operação",
    }
}

/// The name of a project of the sidebar, or the last part of its path.
fn project_name(shared: Shared, path: &str) -> String {
    let known = shared.projects.with(|projects| match projects {
        crate::workspaces::WorkspacesView::Ready(page) => page
            .items
            .iter()
            .find(|project| project.path == path)
            .map(|project| project.name.clone()),
        _ => None,
    });
    known.unwrap_or_else(|| path.rsplit(['/', '\\']).next().unwrap_or(path).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_is_told_in_seconds_or_in_minutes() {
        assert_eq!(duration_words(0), "0,0 s");
        assert_eq!(duration_words(1_549), "1,5 s");
        assert_eq!(duration_words(61_000), "1 min 1 s");
    }

    /// The confirmation never promises an isolation that does not exist.
    #[test]
    fn the_confirmation_says_what_a_run_may_do() {
        for words in [
            "com as suas permissões",
            "não isola o comando",
            "código do próprio projeto",
        ] {
            assert!(RUN_WORDS.contains(words), "{words}");
        }
    }
}
