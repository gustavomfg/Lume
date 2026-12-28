//! "Saúde do projeto": what an evaluation stores, what it says without data and with old data, how a state that comes back
//! is kept, and who may ask for it.

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::error::CommandError;
use lume_app::project_health::{evaluate, report, resolve_insight};
use lume_app::project_index::{IndexControl, prepare};
use lume_core::engineering_intelligence::{
    EngineeringEvidenceValidity as Validity, EngineeringHealthCategory as Category,
    EngineeringSignalStatus, HealthAssessmentStatus as Status,
};
use lume_core::project_health::{
    CategoryView, HealthReport, OutdatedReason, ResolveInsightRequest, SignalView,
};
use lume_core::project_index::IndexEvent;
use lume_core::validation_run::{ValidationKind, ValidationRun, ValidationRunStatus};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const FUTURE: &str = "2199-01-01T00:00:00.000Z";
const NO_TESTS: &str = "Nenhum arquivo de teste encontrado";

struct Fixture {
    _data: Scratch,
    project: Scratch,
    persistence: Persistence,
    control: Arc<IndexControl>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let data = Scratch::new(&format!("{name}-data"));
        let project = Scratch::new(&format!("{name}-project"));
        let persistence = bootstrap::open(data.path()).expect("the shell opens");
        let fixture = Self {
            _data: data,
            project,
            persistence,
            control: Arc::default(),
        };
        let store = fixture.persistence.store.lock().unwrap();
        store.workspaces().touch(&fixture.workspace()).unwrap();
        drop(store);
        fixture
    }

    fn workspace(&self) -> String {
        self.project.path().to_string_lossy().into_owned()
    }

    fn write(&self, path: &str, content: &str) {
        let target = self.project.path().join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content).unwrap();
    }

    fn index(&self) {
        let token = self.control.begin(&self.workspace()).unwrap();
        let job = prepare(&self.persistence.store, &[], &self.workspace(), token).unwrap();
        assert!(matches!(job.run(&mut |_| {}), IndexEvent::Done { .. }));
    }

    fn try_evaluate(&self) -> Result<HealthReport, CommandError> {
        evaluate(&self.persistence.store, &[], &self.workspace())
    }

    fn evaluate(&self) -> HealthReport {
        self.try_evaluate().expect("the project is evaluated")
    }

    fn report(&self) -> HealthReport {
        report(
            &self.persistence.store.lock().unwrap(),
            &[],
            &self.workspace(),
        )
        .unwrap()
    }

    fn resolve(&self, id: &str) -> Result<HealthReport, CommandError> {
        let request = ResolveInsightRequest {
            workspace: self.workspace(),
            insight_id: id.to_string(),
        };
        resolve_insight(&self.persistence.store.lock().unwrap(), &[], &request)
    }

    fn validated(&self, id: &str, status: ValidationRunStatus, started_at: &str) {
        let run = ValidationRun {
            id: id.to_string(),
            workspace: self.workspace(),
            execution_id: None,
            kind: ValidationKind::Test,
            command: "cargo".to_string(),
            args: vec!["test".to_string()],
            status,
            exit_code: Some(1),
            duration_ms: None,
            output_summary: String::new(),
            artifacts: Vec::new(),
            started_at: started_at.to_string(),
            completed_at: None,
            error: None,
        };
        let store = self.persistence.store.lock().unwrap();
        store.validation_runs().create(&run).unwrap();
    }

    /// Stores an open, high security suggestion that names these files, and returns its id.
    fn suggested(&self, files: &[&str]) -> String {
        let input = serde_json::from_value(json!({
            "title": "Validar a entrada", "description": "d", "reasoning": "r",
            "category": "security", "severity": "high", "affectedFiles": files,
            "proposedChanges": "", "expectedBenefits": [], "complexity": "low", "risk": "low"
        }))
        .unwrap();
        let store = self.persistence.store.lock().unwrap();
        let conversation = store.create_conversation(&self.workspace()).unwrap().id;
        let added = store
            .suggestions()
            .add(&conversation, &self.workspace(), &input)
            .unwrap();
        added.id
    }
}

fn category(report: &HealthReport, wanted: Category) -> &CategoryView {
    let evaluation = report.evaluation.as_ref().expect("an evaluation");
    evaluation
        .categories
        .iter()
        .find(|item| item.category == wanted)
        .expect("every category is there")
}

fn signal<'a>(report: &'a HealthReport, title: &str) -> Option<&'a SignalView> {
    report.signals.iter().find(|item| item.title == title)
}

#[test]
fn a_project_without_data_is_evaluated_as_without_data() {
    let fixture = Fixture::new("health-empty");
    let before = fixture.report();
    assert!(!before.indexed && before.evaluation.is_none() && before.history.is_empty());

    let report = fixture.evaluate();
    let evaluation = report.evaluation.as_ref().unwrap();
    assert_eq!(evaluation.categories.len(), 8);
    for item in &evaluation.categories {
        assert_eq!(item.status, Status::NotAssessed, "{:?}", item.category);
        assert_eq!((item.available, item.signals), (0, 0));
        assert!(
            item.checks
                .iter()
                .all(|check| check.starts_with("Sem dados"))
        );
    }
    assert!(report.signals.is_empty() && report.changes.is_none());
    assert_eq!(report.history[0].not_assessed, 8);
}

#[test]
fn an_evaluation_keeps_its_signals_the_change_and_the_history() {
    let fixture = Fixture::new("health-change");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    fixture.index();
    let first = fixture.evaluate();
    let missing = signal(&first, NO_TESTS).expect("no test was indexed");
    assert!(missing.confirmed && !missing.evidence.is_empty());
    assert_eq!(category(&first, Category::Testing).status, Status::Partial);
    assert_eq!(first.insights.len(), 1);
    assert_eq!(fixture.report(), first, "the report is what was stored");

    let again = fixture.evaluate();
    assert_eq!(again, first, "the same state is not stored twice");

    fixture.write("tests/a.rs", "#[test]\nfn a() {}\n");
    fixture.index();
    assert_eq!(fixture.report().outdated, [OutdatedReason::Index]);
    let second = fixture.evaluate();
    assert!(signal(&second, NO_TESTS).is_none());
    let changes = second.changes.as_ref().unwrap();
    assert!(changes.comparable && changes.appeared.is_empty());
    assert_eq!(changes.resolved, [NO_TESTS]);
    assert!(second.insights.is_empty(), "its problem is gone");
    assert_eq!((second.history.len(), second.outdated.len()), (2, 0));

    // The first state again is a new evaluation, and not the old one.
    fs::remove_file(fixture.project.path().join("tests/a.rs")).unwrap();
    fixture.index();
    let third = fixture.evaluate();
    assert_eq!(third.changes.as_ref().unwrap().appeared, [NO_TESTS]);
    assert_eq!(third.history.len(), 3);
}

#[test]
fn a_state_that_returns_with_the_same_sources_is_the_last_evaluation() {
    let fixture = Fixture::new("health-return");
    let id = fixture.suggested(&[]);
    let first = fixture.evaluate();
    assert_eq!(first.signals.len(), 1);
    let set = |status| {
        let store = fixture.persistence.store.lock().unwrap();
        let changed = store.suggestions().set_status(&id, status, None);
        changed.expect("the status changes");
    };
    set(lume_core::suggestions::SuggestionStatus::Rejected);
    assert_eq!(fixture.report().outdated, [OutdatedReason::Suggestions]);
    let second = fixture.evaluate();
    assert!(second.signals.is_empty() && second.outdated.is_empty());
    assert_eq!(
        category(&second, Category::Security).status,
        Status::Partial,
        "no open suggestion does not show that the project is safe"
    );

    fixture.suggested(&[]);
    let third = fixture.evaluate();
    assert_eq!(third.signals.len(), 1);
    assert_eq!(third.history.len(), 3);
    assert!(third.evaluation.unwrap().evaluated_at > second.evaluation.unwrap().evaluated_at);
}

#[test]
fn a_file_changed_after_the_run_makes_the_evidence_stale() {
    let fixture = Fixture::new("health-stale");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    fixture.write("src/grande.rs", &"// x\n".repeat(25_000));
    fixture.index();
    fixture.evaluate();

    fixture.write("tests/a.rs", "#[test]\nfn a() {}\n");
    let report = fixture.evaluate();
    let outdated = signal(&report, "O índice não acompanha o projeto").unwrap();
    assert!(outdated.evidence[0].detail.contains("novos: 1"));
    let large = signal(&report, "1 arquivo de código muito grande").unwrap();
    assert_eq!(large.evidence[0].validity, Some(Validity::Stale));
    // The old index cannot show that the tests are still missing, nor that they are there.
    let missing = signal(&report, NO_TESTS).expect("it stays open");
    assert!(!missing.confirmed);

    // Evidence that was marked stale is stale, whatever the listing shows.
    fixture.index();
    assert!(signal(&fixture.evaluate(), NO_TESTS).is_none());
    let store = fixture.persistence.store.lock().unwrap();
    let evidence = store.workspace_evidence();
    evidence
        .invalidate(&fixture.workspace(), "Arquivo alterado.")
        .unwrap();
    drop(store);
    assert_eq!(fixture.report().outdated, [OutdatedReason::Index]);
    let report = fixture.evaluate();
    assert!(signal(&report, "O índice não acompanha o projeto").is_some());
    assert!(report.outdated.is_empty(), "the evaluation knows about it");
}

#[test]
fn a_validation_run_counts_until_the_project_changes() {
    let fixture = Fixture::new("health-validation");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    fixture.evaluate();
    fixture.validated(
        "v-1",
        ValidationRunStatus::Failed,
        "2020-01-01T00:00:00.000Z",
    );
    fixture.validated("v-2", ValidationRunStatus::Cancelled, FUTURE);
    assert_eq!(fixture.report().outdated, [OutdatedReason::Validation]);
    let report = fixture.evaluate();
    let failed = signal(&report, "A última execução de testes falhou").unwrap();
    assert_eq!(failed.evidence[0].validity, Some(Validity::Stale));

    fixture.validated("v-3", ValidationRunStatus::Passed, FUTURE);
    let report = fixture.evaluate();
    assert!(signal(&report, "A última execução de testes falhou").is_none());
    let checks = &category(&report, Category::Testing).checks;
    assert!(checks.contains(&"A última execução de testes passou.".to_string()));
}

#[test]
fn a_resolved_insight_stays_resolved_until_its_problem_returns() {
    let fixture = Fixture::new("health-insight");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    fixture.index();
    let id = fixture.evaluate().insights[0].id.clone();
    assert!(fixture.resolve(&id).unwrap().insights.is_empty());
    assert_eq!(fixture.resolve(&id), Err(CommandError::UnknownInsight));
    assert_eq!(fixture.resolve("outro"), Err(CommandError::UnknownInsight));

    fixture.write("src/b.rs", "pub fn b() {}\n");
    fixture.index();
    assert!(
        fixture.evaluate().insights.is_empty(),
        "the person's answer stays"
    );

    fixture.write("tests/a.rs", "#[test]\nfn a() {}\n");
    fixture.index();
    fixture.evaluate();
    fs::remove_file(fixture.project.path().join("tests/a.rs")).unwrap();
    fixture.index();
    let insights = fixture.evaluate().insights;
    assert_eq!(insights.len(), 1, "the problem came back");
    assert_eq!(insights[0].id, id);
}

/// The paths of sensitive files are kept by the index as exclusions, and a suggestion names its files freely.
#[test]
fn no_sensitive_or_outside_path_reaches_the_report() {
    let fixture = Fixture::new("health-paths");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    fixture.write("src/token_store.rs", &"// x\n".repeat(80_000));
    fixture.write(".env", "CHAVE=1");
    fixture.index();
    fixture.suggested(&["../fora/segredo.rs"]);
    fixture.suggested(&[".env"]);
    let report = fixture.evaluate();
    assert!(!report.signals.is_empty());
    let text = serde_json::to_string(&report).unwrap();
    for hidden in ["token_store", ".env", "fora/", &fixture.workspace()] {
        assert!(!text.contains(hidden), "{hidden} is not shown");
    }
}

#[test]
fn an_unauthorized_or_unknown_project_is_refused_and_a_running_index_waits() {
    let fixture = Fixture::new("health-refused");
    fixture.write("src/lib.rs", "pub fn a() {}\n");
    let workspace = fixture.workspace();
    let token = fixture.control.begin(&workspace).unwrap();
    let job = prepare(&fixture.persistence.store, &[], &workspace, token).unwrap();
    assert_eq!(fixture.try_evaluate(), Err(CommandError::IndexBusy));
    job.run(&mut |_| {});
    let id = fixture.evaluate().insights[0].id.clone();

    let blocked = [PathBuf::from(&workspace)];
    let store = &fixture.persistence.store;
    let refused = Err(CommandError::UnknownWorkspace);
    assert_eq!(evaluate(store, &[], "/work/desconhecido"), refused);
    assert_eq!(evaluate(store, &blocked, &workspace), refused);
    store
        .lock()
        .unwrap()
        .connection()
        .execute("UPDATE workspaces SET authorized=0", [])
        .unwrap();
    assert_eq!(fixture.try_evaluate(), refused);
    assert_eq!(fixture.resolve(&id), refused);
    let guard = store.lock().unwrap();
    assert_eq!(report(&guard, &[], &workspace), refused);
    let open = guard
        .engineering_intelligence()
        .list_insights(&workspace, Some(EngineeringSignalStatus::Active), None)
        .unwrap();
    assert_eq!(open.len(), 1, "a refusal writes nothing");
}

#[test]
fn the_history_is_bounded() {
    let fixture = Fixture::new("health-history");
    for number in 0..12 {
        let id = format!("v-{number:02}");
        let at = format!("2199-01-01T00:00:{number:02}.000Z");
        fixture.validated(&id, ValidationRunStatus::Passed, &at);
        fixture.evaluate();
    }
    let report = fixture.report();
    assert_eq!(report.history.len(), 10);
    let times: Vec<_> = report
        .history
        .iter()
        .map(|item| &item.evaluated_at)
        .collect();
    assert!(
        times.windows(2).all(|pair| pair[0] > pair[1]),
        "the newest first"
    );
}

fn request(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> InvokeRequest {
    InvokeRequest {
        cmd: command.to_string(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: window.url().expect("the window has the URL of its page"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    }
}

#[test]
fn the_commands_are_granted_to_the_main_window_and_check_their_requests() {
    let fixture = Fixture::new("health-acl");
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = |label: &str| {
        WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into()))
            .build()
            .expect("the window is created")
    };
    let (main, other) = (window("main"), window("other"));
    let call = |window: &WebviewWindow<MockRuntime>, command: &str, input: Value| {
        let body = json!({ "input": input });
        get_ipc_response(window, request(window, command, body))
            .map(|reply| reply.deserialize::<Value>().unwrap())
    };
    let workspace = fixture.workspace();
    let input = json!({ "workspace": workspace });

    let empty = call(&main, "project_health_report", input.clone()).unwrap();
    assert_eq!(empty["evaluation"], Value::Null);
    let evaluated = call(&main, "project_health_evaluate", input.clone()).unwrap();
    assert_eq!(
        evaluated["evaluation"]["categories"][0]["status"],
        "not-assessed"
    );
    let unknown = json!({ "workspace": workspace, "insightId": "x" });
    let error = call(&main, "project_health_resolve_insight", unknown.clone()).unwrap_err();
    assert_eq!(error["code"], "unknown-insight");

    for (command, bad) in [
        ("project_health_report", json!({})),
        (
            "project_health_evaluate",
            json!({ "workspace": workspace, "force": true }),
        ),
        ("project_health_resolve_insight", input.clone()),
        (
            "project_health_resolve_insight",
            json!({ "workspace": workspace, "insightId": "" }),
        ),
        (
            "project_health_resolve_insight",
            json!({ "workspace": workspace, "insightId": "a".repeat(513) }),
        ),
    ] {
        let error = call(&main, command, bad.clone()).expect_err("the request is refused");
        assert_eq!(error["code"], "invalid-input", "{command} {bad}");
    }
    for command in [
        "project_health_report",
        "project_health_evaluate",
        "project_health_resolve_insight",
    ] {
        assert!(
            call(&other, command, unknown.clone()).is_err(),
            "{command} is not granted to another window"
        );
    }
}
