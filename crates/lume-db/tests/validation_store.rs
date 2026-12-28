//! The records of a check: its start and its end over the four tables, the conversation that holds them, and what an
//! interrupted check leaves.

use lume_core::change_control::{
    ExecutionCommandStatus, ExecutionStatus, ExecutionValidationPhase,
};
use lume_core::limits::validation_run::RUNS_WITH_OUTPUT;
use lume_core::validation_run::{ValidationKind, ValidationRun, ValidationRunStatus};
use lume_db::store::Store;

mod common;
use common::scratch;

const WORK: &str = "/work/alpha";

fn open(name: &str) -> Store {
    let store = Store::open(&scratch(name)).expect("the store opens");
    store.workspaces().touch(WORK).expect("a project");
    store
}

fn new_run(id: &str, second: usize) -> ValidationRun {
    ValidationRun {
        id: id.to_string(),
        workspace: WORK.to_string(),
        execution_id: None,
        kind: ValidationKind::Test,
        command: "cargo".to_string(),
        args: vec!["test".to_string()],
        status: ValidationRunStatus::Running,
        exit_code: None,
        duration_ms: None,
        output_summary: String::new(),
        artifacts: Vec::new(),
        started_at: format!("2026-01-01T00:00:{second:02}.000Z"),
        completed_at: None,
        error: None,
    }
}

fn ended(run: ValidationRun, status: ValidationRunStatus, output: &str) -> ValidationRun {
    ValidationRun {
        status,
        exit_code: Some(101),
        duration_ms: Some(1_500),
        output_summary: output.to_string(),
        completed_at: Some("2026-01-01T00:01:00.000Z".to_string()),
        error: (status != ValidationRunStatus::Passed).then(|| "Falhou.".to_string()),
        ..run
    }
}

#[test]
fn a_run_is_recorded_in_every_table_at_its_start_and_at_its_end() {
    let store = open("validation-store-records");
    let run = store.start_validation(new_run("run-1", 1)).unwrap();
    let execution = run.execution_id.clone().expect("an execution");
    let status = || {
        let found = store.executions().get(&execution, Some(WORK)).unwrap();
        found.unwrap().execution.status
    };
    let command = || {
        store
            .execution_evidence()
            .list_commands(&execution, None)
            .unwrap()
            .remove(0)
    };
    assert_eq!(status(), ExecutionStatus::Validating);
    assert_eq!(command().status, ExecutionCommandStatus::Running);
    let links = store
        .execution_evidence()
        .list_validation_links(&execution)
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].validation_id, "run-1");
    assert_eq!(links[0].phase, ExecutionValidationPhase::AfterDecision);

    let output = format!("início{}fim", "é".repeat(3_000));
    let run = ended(run, ValidationRunStatus::Failed, &output);
    store.finish_validation(&run).unwrap();
    assert_eq!(status(), ExecutionStatus::Failed);
    assert_eq!(command().exit_code, Some(101));
    assert_eq!(command().output_summary.chars().count(), 2_000);
    assert!(command().output_summary.ends_with("fim"));
    assert_eq!(store.validation_runs().latest(WORK).unwrap(), Some(run));
    let errors = store
        .execution_evidence()
        .list_errors(&execution, None)
        .unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message, "Falhou.");
}

#[test]
fn the_checks_of_a_project_share_a_conversation_that_is_not_listed() {
    let store = open("validation-store-conversation");
    let first = store.start_validation(new_run("run-1", 1)).unwrap();
    store
        .finish_validation(&ended(first, ValidationRunStatus::Passed, ""))
        .unwrap();
    store.start_validation(new_run("run-2", 2)).unwrap();
    let spoken = store.create_conversation(WORK).unwrap();

    assert_eq!(store.conversations().list().unwrap().len(), 2);
    let listed = store.conversations().page_after(WORK, None, 10).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, spoken.id);
}

#[test]
fn only_the_latest_runs_keep_their_output() {
    let store = open("validation-store-outputs");
    for index in 0..RUNS_WITH_OUTPUT + 2 {
        let run = store
            .start_validation(new_run(&format!("run-{index:02}"), index))
            .unwrap();
        store
            .finish_validation(&ended(run, ValidationRunStatus::Passed, "texto"))
            .unwrap();
    }
    let runs = store.validation_runs().list(WORK, None).unwrap();
    let with_output = runs.iter().filter(|run| !run.output_summary.is_empty());
    assert_eq!(with_output.count(), RUNS_WITH_OUTPUT);
    assert_eq!(runs.len(), RUNS_WITH_OUTPUT + 2);
    assert!(runs.last().unwrap().output_summary.is_empty());
}

#[test]
fn a_run_of_a_removed_project_ends_without_a_record() {
    let store = open("validation-store-removed");
    let run = store.start_validation(new_run("run-1", 1)).unwrap();
    store.workspaces().remove(WORK).unwrap();
    store
        .finish_validation(&ended(run, ValidationRunStatus::Cancelled, ""))
        .unwrap();
    assert!(store.validation_runs().list(WORK, None).unwrap().is_empty());
}
