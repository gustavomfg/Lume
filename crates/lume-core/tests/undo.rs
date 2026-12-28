//! The rules of the protected undo that need no disk: when the undo without the worker is offered, the retained names, and
//! what the journal says before and after an attempt.

use lume_core::file_change::{
    FileChange, FileChangeJournal, FileChangeStatus, JournalRefusal, PathRefusal,
    check_relative_path,
};
use lume_core::undo::{
    MAXIMUM_RETAINED, UndoAttempt, UndoMoved, UndoOutcome, is_retained_name, retained_name,
};

fn journal(status: FileChangeStatus) -> FileChangeJournal {
    FileChangeJournal {
        changes: vec![FileChange {
            id: "c1".to_string(),
            workspace: "/projects/one".to_string(),
            path: "src/lib.rs".to_string(),
            status,
            base: Some("old\n".to_string()),
            content: "new\n".to_string(),
            agent: None,
            undo: None,
            retained: Vec::new(),
        }],
    }
}

#[test]
fn only_an_attempt_that_could_not_run_and_moved_nothing_allows_the_unprotected_undo() {
    use UndoOutcome::*;
    for outcome in [WorkerMissing, Unsupported, Conflict, Revoked, Unknown] {
        let allowed = matches!(outcome, WorkerMissing | Unsupported | Unknown);
        assert_eq!(
            UndoAttempt::untouched(outcome).allows_unprotected(),
            allowed
        );
        for moved in [UndoMoved::Possibly, UndoMoved::Yes] {
            assert!(!UndoAttempt { outcome, moved }.allows_unprotected());
        }
    }
    let mut journal = journal(FileChangeStatus::Applied);
    assert!(!journal.changes[0].allows_unprotected_undo(), "no attempt");
    let attempt = UndoAttempt::untouched(WorkerMissing);
    journal.fail_undo("c1", attempt, None).unwrap();
    assert!(journal.changes[0].allows_unprotected_undo());
    journal.changes[0].status = FileChangeStatus::Undone;
    assert!(!journal.changes[0].allows_unprotected_undo());
}

#[test]
fn a_started_undo_is_unknown_until_its_end_is_recorded() {
    let mut journal = journal(FileChangeStatus::Applied);
    journal.begin_undo("c1", "src/kept").unwrap();
    let change = &journal.changes[0];
    assert_eq!(change.status, FileChangeStatus::Applied);
    assert_eq!(
        change.undo,
        Some(UndoAttempt {
            outcome: UndoOutcome::Unknown,
            moved: UndoMoved::Possibly
        })
    );
    assert_eq!(change.retained, ["src/kept"]);

    let nothing_moved = UndoAttempt::untouched(UndoOutcome::Conflict);
    journal
        .fail_undo("c1", nothing_moved, Some("src/kept"))
        .unwrap();
    assert!(journal.changes[0].retained.is_empty());

    journal.begin_undo("c1", "src/kept-2").unwrap();
    journal.finish_undo("c1").unwrap();
    assert_eq!(journal.changes[0].status, FileChangeStatus::Undone);
    assert_eq!(journal.changes[0].retained, ["src/kept-2"]);
    assert_eq!(
        journal.begin_undo("c1", "x"),
        Err(JournalRefusal::InvalidTransition)
    );
    assert_eq!(
        journal.begin_undo("other", "x"),
        Err(JournalRefusal::Unknown)
    );
}

#[test]
fn the_retained_files_a_change_names_are_bounded() {
    let mut journal = journal(FileChangeStatus::Applied);
    for index in 0..=MAXIMUM_RETAINED {
        journal.begin_undo("c1", &format!("kept-{index}")).unwrap();
    }
    assert_eq!(journal.changes[0].retained.len(), MAXIMUM_RETAINED);
    assert_eq!(journal.changes[0].retained[0], "kept-1");
}

#[test]
fn a_retained_name_fits_a_file_name_and_is_never_a_change() {
    let operation = "0".repeat(32);
    let name = retained_name(&operation, "lib.rs");
    assert_eq!(name, format!(".lume-rollback-{operation}-lib.rs.after"));
    assert!(retained_name(&operation, &"é".repeat(127)).len() <= 255);
    assert!(is_retained_name(&name) && is_retained_name(".LUME-ROLLBACK-x"));
    assert!(!is_retained_name("lume-rollback.md") && !is_retained_name("é"));
    assert_eq!(
        check_relative_path(&format!("src/{name}")),
        Err(PathRefusal::Forbidden)
    );
}

#[test]
fn a_journal_of_an_earlier_version_is_still_read() {
    let text = r#"{"changes":[{"id":"c1","workspace":"/w","path":"a","status":"applied","base":null,"content":"x"}]}"#;
    let journal: FileChangeJournal = serde_json::from_str(text).unwrap();
    assert_eq!(journal.changes[0].undo, None);
    assert_eq!(serde_json::to_string(&journal).unwrap(), text);
}
