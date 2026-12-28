//! Revisar › Saúde do projeto: what the data that Lume already holds says about the project, by category.
//!
//! The person starts each evaluation (`project_health_evaluate`); nothing is sent to a provider and no command runs. The
//! panel never shows a grade, and a category without data says "Sem dados" and is not drawn as a good result. Titles and
//! paths may come from the project's files or from a model, and are drawn as text.

use leptos::prelude::*;
use lume_core::engineering_intelligence::{
    EngineeringEvidenceValidity as Validity, EngineeringHealthCategory as Category,
    EngineeringSignalSeverity as Severity, HealthAssessmentStatus as Status,
};
use lume_core::project_health::{
    CategoryView, Evaluation, EvidenceView, HealthChanges, HealthReport, HistoryEntry, InsightView,
    OutdatedReason, SignalView,
};
use serde_json::json;

use crate::index_panel::{View, date_words, settle};
use crate::ipc;
use crate::sidebar::{self, Shared};

const REPORT: &str = "project_health_report";
const EVALUATE: &str = "project_health_evaluate";
const RESOLVE: &str = "project_health_resolve_insight";

/// The panel's state. It lives with the window, so an evaluation goes on while another screen is open.
#[derive(Clone, Copy)]
pub struct HealthState {
    shared: Shared,
    report: RwSignal<View<HealthReport>>,
    /// Whether an evaluation or a resolve is waiting for its reply.
    busy: RwSignal<bool>,
    /// The refusal of the last action. The report on screen stays.
    error: RwSignal<Option<String>>,
    /// What the last action did.
    note: RwSignal<Option<&'static str>>,
    /// Counts the reads, the actions and the changes of project, so a late reply is not shown.
    number: RwSignal<u64>,
}

impl HealthState {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            report: RwSignal::new(View::Idle),
            busy: RwSignal::new(false),
            error: RwSignal::new(None),
            note: RwSignal::new(None),
            number: RwSignal::new(0),
        }
    }

    fn next(self) -> u64 {
        self.number.update(|number| *number += 1);
        self.number.get_untracked()
    }

    /// Reads the last evaluation of the current project.
    fn open(self) {
        let number = self.next();
        self.busy.set(false);
        self.error.set(None);
        self.note.set(None);
        let Some(workspace) = self.shared.current.get_untracked() else {
            self.report.set(View::Idle);
            return;
        };
        self.report.set(View::Loading);
        let payload = json!({ "input": { "workspace": workspace } }).to_string();
        ipc::call_with(REPORT, &payload, move |outcome| {
            if self.number.get_untracked() == number {
                self.report.set(settle(outcome));
            }
        });
    }

    fn evaluate(self) {
        let before = self.evaluated_at();
        self.act(EVALUATE, json!({}), move |report| {
            let at = report.evaluation.as_ref().map(|item| &item.evaluated_at);
            if before.is_some() && before.as_ref() == at {
                "Nada mudou desde a última avaliação."
            } else {
                "Avaliação concluída."
            }
        });
    }

    fn resolve(self, id: &str) {
        self.act(
            RESOLVE,
            json!({ "insightId": id }),
            |_| "Ponto marcado como resolvido.",
        );
    }

    fn evaluated_at(self) -> Option<String> {
        self.report.with_untracked(|view| match view {
            View::Ready(report) => report
                .evaluation
                .as_ref()
                .map(|item| item.evaluated_at.clone()),
            _ => None,
        })
    }

    /// Runs a command that replies with the new report. A refusal keeps the report on screen.
    fn act(
        self,
        command: &'static str,
        mut input: serde_json::Value,
        words: impl Fn(&HealthReport) -> &'static str + 'static,
    ) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let number = self.next();
        self.busy.set(true);
        self.error.set(None);
        self.note.set(None);
        input["workspace"] = json!(workspace);
        let payload = json!({ "input": input }).to_string();
        ipc::call_with(command, &payload, move |outcome| {
            if self.number.get_untracked() != number {
                return;
            }
            self.busy.set(false);
            match settle::<HealthReport>(outcome) {
                View::Ready(report) => {
                    self.note.set(Some(words(&report)));
                    self.report.set(View::Ready(report));
                }
                View::Failed(message) => self.error.set(Some(message)),
                View::Idle | View::Loading => {}
            }
        });
    }
}

/// The panel. The last evaluation is read each time it opens, and again when the project changes. `open_index` shows the
/// project's index.
pub fn panel(state: HealthState, open_index: impl Fn() + Copy + Send + 'static) -> impl IntoView {
    Effect::new(move |_| {
        state.shared.current.track();
        state.open();
    });
    view! {
        <div class="sugg" data-testid="project-health">
            <div class="sugg__head">
                <div class="sugg__head-txt">
                    <h1 class="h1">"Saúde do projeto"</h1>
                    <p class="lead">
                        {move || format!(
                            "O que os dados guardados neste computador mostram sobre {}: o índice, as sugestões e as validações. Nada é enviado e nenhum comando é executado.",
                            sidebar::current_name(state.shared).unwrap_or_else(|| "um projeto".to_string())
                        )}
                    </p>
                </div>
                <div class="sugg__head-actions">
                    {move || is_evaluated(state).then(|| evaluate_button(state, "Avaliar de novo", true))}
                </div>
            </div>
            {move || state.busy.get().then(|| view! { <p class="note" role="status">"Aguarde…"</p> })}
            {move || state.error.get().map(|message| view! {
                <p class="note" role="alert" data-testid="health-action-error">{message}</p>
            })}
            {move || state.note.get().map(|words| view! { <p class="note note--ok" role="status">{words}</p> })}
            {move || body(state, open_index)}
        </div>
    }
}

fn is_evaluated(state: HealthState) -> bool {
    state
        .report
        .with(|view| matches!(view, View::Ready(report) if report.evaluation.is_some()))
}

fn evaluate_button(state: HealthState, label: &'static str, primary: bool) -> impl IntoView {
    view! {
        <button
            class=if primary { "btn btn--primary" } else { "btn" }
            type="button"
            data-testid="health-evaluate"
            disabled=move || state.busy.get()
            on:click=move |_| state.evaluate()
        >
            {label}
        </button>
    }
}

fn body(state: HealthState, open_index: impl Fn() + Copy + Send + 'static) -> AnyView {
    let index_button = move |class: &'static str| {
        view! {
            <button class=class type="button" data-testid="health-open-index" on:click=move |_| open_index()>
                "Abrir o índice"
            </button>
        }
    };
    match state.report.get() {
        View::Idle => view! {
            <div class="empty">
                <h2 class="empty__title">"Nenhum projeto escolhido"</h2>
                <p class="empty__lead">"Escolha um projeto na barra lateral para ver a saúde dele."</p>
            </div>
        }
        .into_any(),
        View::Loading => {
            view! { <p class="note" role="status">"Carregando a última avaliação…"</p> }.into_any()
        }
        View::Failed(message) => view! {
            <div class="sugg__error">
                <p class="note" role="alert">{format!("Não foi possível carregar a avaliação. {message}")}</p>
                <button class="btn btn--sm" type="button" on:click=move |_| state.open()>"Tentar de novo"</button>
            </div>
        }
        .into_any(),
        View::Ready(HealthReport { evaluation: None, indexed: false, .. }) => view! {
            <div class="empty" data-testid="health-empty">
                <h2 class="empty__title">"Projeto ainda não indexado"</h2>
                <p class="empty__lead">
                    "A maior parte das verificações usa o índice do projeto. Indexe primeiro; sem ele, quase tudo aparece como sem dados."
                </p>
                <div class="actions">
                    {index_button("btn btn--primary")}
                    {evaluate_button(state, "Avaliar mesmo assim", false)}
                </div>
            </div>
        }
        .into_any(),
        View::Ready(HealthReport { evaluation: None, .. }) => view! {
            <div class="empty" data-testid="health-empty">
                <h2 class="empty__title">"Projeto ainda não avaliado"</h2>
                <p class="empty__lead">
                    "A avaliação aplica regras fixas ao que o Lume já guarda e mostra como cada resultado foi decidido. Ela não dá nota."
                </p>
                {evaluate_button(state, "Avaliar projeto", true)}
            </div>
        }
        .into_any(),
        View::Ready(report) => {
            let HealthReport { indexed, evaluation, signals, insights, changes, outdated, history } = report;
            let outdated = outdated_words(&outdated);
            view! {
                {(!indexed).then(|| view! {
                    <div class="sugg__error">
                        <p class="note note--warn">"O projeto não foi indexado, então quase tudo está sem dados."</p>
                        {index_button("btn btn--sm")}
                    </div>
                })}
                {outdated.map(|words| view! { <p class="note note--warn" data-testid="health-outdated">{words}</p> })}
                {evaluation.map(categories)}
                {insights_view(state, insights)}
                {signals_view(signals)}
                {changes.map(changes_view)}
                {history_view(history)}
                <p class="foot-note">
                    "\"Sem dados\" não quer dizer que está tudo bem: quer dizer que o Lume não tem como saber. A confiança mede a qualidade da evidência, não a chance de haver um problema."
                </p>
            }
            .into_any()
        }
    }
}

fn section(title: &'static str, test_id: &'static str, content: impl IntoView) -> impl IntoView {
    view! {
        <section class="index-group" aria-label=title data-testid=test_id>
            <h2 class="eyebrow index-group__title">{title}</h2>
            {content}
        </section>
    }
}

fn categories(evaluation: Evaluation) -> impl IntoView {
    let when = date_words(&evaluation.evaluated_at).unwrap_or_default();
    let rows = evaluation
        .categories
        .into_iter()
        .map(category_row)
        .collect_view();
    section(
        "Categorias",
        "health-categories",
        view! {
            <p class="note">{format!("Última avaliação: {when}.")}</p>
            <div class="list">{rows}</div>
        },
    )
}

fn category_row(item: CategoryView) -> impl IntoView {
    let words = category_words(&item);
    view! {
        <div class="item" data-testid="health-category">
            <div class="item__txt">
                <div class="item__name">{category_name(item.category)}</div>
                <div class="item__desc">{words}</div>
            </div>
            <span class="tag tag--neutral">{status_word(item.status)}</span>
            <details class="health-why">
                <summary>"Como foi decidido"</summary>
                <ul>{item.checks.into_iter().map(|check| view! { <li>{check}</li> }).collect_view()}</ul>
            </details>
        </div>
    }
}

/// How much data a category had, and what it found. Without data it does not speak of signals.
fn category_words(item: &CategoryView) -> String {
    if item.status == Status::NotAssessed && item.signals == 0 {
        return "O Lume não tem dados para avaliar esta categoria.".to_string();
    }
    let signals = match item.signals {
        0 => "nenhum sinal nelas".to_string(),
        1 => "1 sinal".to_string(),
        many => format!("{many} sinais"),
    };
    format!(
        "Verificações com dados: {} de {} · {signals}",
        item.available, item.expected
    )
}

fn insights_view(state: HealthState, insights: Vec<InsightView>) -> Option<impl IntoView> {
    let rows = insights
        .into_iter()
        .map(|insight| {
            let id = insight.id;
            let label = format!("Marcar como resolvido: {}", insight.title);
            view! {
                <div class="item" data-testid="health-insight">
                    <div class="item__txt">
                        <div class="item__name">{insight.title}</div>
                        <div class="item__desc">{insight.explanation}</div>
                        {insight.action.map(|action| view! { <div class="item__desc">{action}</div> })}
                    </div>
                    <button
                        class="btn btn--sm"
                        type="button"
                        aria-label=label
                        disabled=move || state.busy.get()
                        on:click=move |_| state.resolve(&id)
                    >
                        "Marcar como resolvido"
                    </button>
                </div>
            }
        })
        .collect::<Vec<_>>();
    (!rows.is_empty()).then(|| {
        section(
            "Pontos em aberto",
            "health-insights",
            view! { <div class="list">{rows}</div> },
        )
    })
}

fn signals_view(signals: Vec<SignalView>) -> impl IntoView {
    let content = if signals.is_empty() {
        view! {
            <p class="note">"Nenhum sinal nas verificações que tinham dados."</p>
        }
        .into_any()
    } else {
        let rows = signals.into_iter().map(signal_row).collect_view();
        view! { <div class="list">{rows}</div> }.into_any()
    };
    section("Sinais", "health-signals", content)
}

fn signal_row(signal: SignalView) -> impl IntoView {
    let (class, severity) = severity_of(signal.severity);
    let since = date_words(&signal.first_seen_at).unwrap_or_default();
    let meta = format!(
        "{} · confiança da evidência: {}% · visto desde {since}",
        category_name(signal.category),
        signal.confidence
    );
    view! {
        <div class="item" data-testid="health-signal">
            <div class="item__txt">
                <div class="item__name">{signal.title}</div>
                <div class="item__desc">{signal.description}</div>
                <div class="item__desc">{meta}</div>
                {(!signal.confirmed).then(|| view! {
                    <div class="item__desc">
                        "De uma avaliação anterior: os dados de agora não mostram se continua."
                    </div>
                })}
            </div>
            <span class=class>{severity}</span>
            <details class="health-why">
                <summary>"Evidências"</summary>
                <ul>
                    {signal.evidence.into_iter().map(evidence_line).collect_view()}
                    {(signal.hidden > 0).then(|| view! { <li>{format!("E mais {}.", signal.hidden)}</li> })}
                </ul>
            </details>
        </div>
    }
}

fn evidence_line(item: EvidenceView) -> impl IntoView {
    let stale = item.validity == Some(Validity::Stale);
    view! {
        <li>
            {item.path.map(|path| view! { <span class="path">{path}</span> " " })}
            {item.detail}
            {stale.then_some(" (evidência desatualizada)")}
        </li>
    }
}

fn changes_view(changes: HealthChanges) -> impl IntoView {
    let lines = change_lines(&changes);
    section(
        "Desde a avaliação anterior",
        "health-changes",
        view! {
            <div class="list">
                {lines.into_iter().map(|(name, words)| view! {
                    <div class="item">
                        <div class="item__txt">
                            <div class="item__name">{name}</div>
                            <div class="item__desc">{words}</div>
                        </div>
                    </div>
                }).collect_view()}
            </div>
        },
    )
}

fn change_lines(changes: &HealthChanges) -> Vec<(String, String)> {
    if !changes.comparable {
        let words = "As regras mudaram entre as duas avaliações, então elas não são comparadas.";
        return vec![("Sem comparação".to_string(), words.to_string())];
    }
    let mut lines = Vec::new();
    for (name, titles) in [
        ("Sinais novos", &changes.appeared),
        ("Sinais resolvidos", &changes.resolved),
        ("Gravidade alterada", &changes.severity_changed),
    ] {
        if !titles.is_empty() {
            lines.push((name.to_string(), titles.join(" · ")));
        }
    }
    for change in &changes.categories {
        lines.push((
            category_name(change.category).to_string(),
            format!("{} → {}", status_word(change.from), status_word(change.to)),
        ));
    }
    if lines.is_empty() {
        let words = "Os mesmos sinais e a mesma cobertura de dados.";
        lines.push(("Nenhuma mudança".to_string(), words.to_string()));
    }
    lines
}

fn history_view(history: Vec<HistoryEntry>) -> impl IntoView {
    let rows = history
        .into_iter()
        .map(|entry| {
            let words = format!(
                "Sinais: {} · altos ou críticos: {} · categorias sem dados: {}",
                entry.signals, entry.severe, entry.not_assessed
            );
            view! {
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">{date_words(&entry.evaluated_at).unwrap_or_default()}</div>
                        <div class="item__desc">{words}</div>
                    </div>
                </div>
            }
        })
        .collect_view();
    section(
        "Últimas avaliações",
        "health-history",
        view! { <div class="list">{rows}</div> },
    )
}

fn outdated_words(reasons: &[OutdatedReason]) -> Option<String> {
    let words: Vec<&str> = reasons
        .iter()
        .map(|reason| match reason {
            OutdatedReason::Index => "o índice",
            OutdatedReason::Validation => "as validações",
            OutdatedReason::Suggestions => "as sugestões",
        })
        .collect();
    (!words.is_empty()).then(|| {
        format!(
            "Desde esta avaliação mudaram: {}. Avalie de novo para ver o estado atual.",
            words.join(", ")
        )
    })
}

fn category_name(category: Category) -> &'static str {
    match category {
        Category::Architecture => "Arquitetura",
        Category::Testing => "Testes",
        Category::Security => "Segurança",
        Category::Documentation => "Documentação",
        Category::Dependencies => "Dependências",
        Category::Performance => "Desempenho",
        Category::DeveloperExperience => "Experiência de desenvolvimento",
        Category::Release => "Entrega",
    }
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::Assessed => "Verificada",
        Status::Partial => "Dados parciais",
        Status::NotAssessed => "Sem dados",
    }
}

fn severity_of(severity: Severity) -> (&'static str, &'static str) {
    match severity {
        Severity::Critical => ("sev sev--high", "Crítica"),
        Severity::High => ("sev sev--high", "Alta"),
        Severity::Medium => ("sev sev--mid", "Média"),
        Severity::Low => ("sev sev--low", "Baixa"),
        Severity::Info => ("sev sev--low", "Informativa"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(status: Status, available: i64, signals: usize) -> CategoryView {
        CategoryView {
            category: Category::Security,
            status,
            available,
            expected: 3,
            signals,
            checks: Vec::new(),
        }
    }

    #[test]
    fn a_category_without_data_never_reads_as_a_good_result() {
        let words = category_words(&category(Status::NotAssessed, 0, 0));
        assert_eq!(words, "O Lume não tem dados para avaliar esta categoria.");
        assert_eq!(status_word(Status::NotAssessed), "Sem dados");
        assert_eq!(
            category_words(&category(Status::Partial, 1, 0)),
            "Verificações com dados: 1 de 3 · nenhum sinal nelas"
        );
    }

    #[test]
    fn a_change_of_rules_is_not_compared() {
        assert_eq!(
            change_lines(&HealthChanges::default())[0].0,
            "Sem comparação"
        );
        let same = HealthChanges {
            comparable: true,
            ..HealthChanges::default()
        };
        assert_eq!(change_lines(&same)[0].0, "Nenhuma mudança");
    }

    #[test]
    fn what_is_newer_than_the_evaluation_is_named() {
        assert_eq!(outdated_words(&[]), None);
        let words = outdated_words(&[OutdatedReason::Index, OutdatedReason::Suggestions]);
        assert!(words.unwrap().contains("o índice, as sugestões"));
    }
}
