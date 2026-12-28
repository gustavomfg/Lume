//! The protected undo with the real rollback worker on a real folder: the file comes back, an edit made meanwhile is kept,
//! and a worker that is missing, ends, hangs or loses its folder is never a success. The programs around the worker are
//! given through `RollbackService::for_tests`; the application has no way to name one.

#![cfg(target_os = "linux")]

mod common;

use std::ffi::OsString;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::context_files;
use lume_app::error::CommandError;
use lume_app::file_changes;
use lume_app::protected_undo::{self, JOURNALS_FOLDER};
use lume_app::rollback_worker::{RollbackService, worker_beside};
use lume_core::file_change::{FileChange, FileChangeProposal, FileChangeStatus};
use lume_core::undo::{UndoAttempt, UndoMoved, UndoOutcome};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindowBuilder};

const BEFORE: &str = "antes\n";
const AFTER: &str = "depois\n";
const EDITED: &str = "editado à mão\n";
const DEADLINE: Duration = Duration::from_secs(10);

/// The real worker, built from this workspace into the target folder of this test, so it is never an old one.
fn worker() -> PathBuf {
    static WORKER: OnceLock<PathBuf> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let test = std::env::current_exe().expect("the test has a path");
            let target = test.ancestors().nth(3).expect("the test is in target");
            let built = Command::new(env!("CARGO"))
                .args(["build", "--offline", "-p", "lume-native", "--target-dir"])
                .arg(target)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .status()
                .expect("cargo runs");
            assert!(built.success(), "the worker builds");
            target.join("debug").join("rollback-boundary")
        })
        .clone()
}

fn real_service() -> RollbackService {
    RollbackService::for_tests(Some((worker(), Vec::new())), DEADLINE)
}

/// A shell script in the place of the worker. `$1` is the real worker and `$2` a path of the test.
fn scripted(script: &str, path: &Path, deadline: Duration) -> RollbackService {
    let arguments = ["-c", script, "worker"]
        .map(OsString::from)
        .into_iter()
        .chain([worker().into(), path.into()])
        .collect();
    RollbackService::for_tests(Some(("/bin/sh".into(), arguments)), deadline)
}

struct Fixture {
    scratch: Scratch,
    persistence: Persistence,
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
        let root = scratch.path().join("project");
        std::fs::create_dir_all(root.join("src")).unwrap();
        let store = persistence.store.lock().unwrap();
        store.workspaces().touch(root.to_str().unwrap()).unwrap();
        drop(store);
        Self {
            scratch,
            persistence,
            root,
        }
    }

    fn workspace(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    fn file(&self) -> PathBuf {
        self.root.join("src/main.rs")
    }

    /// Writes `base`, then proposes and approves the change to it.
    fn applied(&self, base: Option<&str>) -> FileChange {
        if let Some(base) = base {
            std::fs::write(self.file(), base).unwrap();
        }
        let proposal = FileChangeProposal {
            workspace: self.workspace(),
            path: "src/main.rs".to_string(),
            content: AFTER.to_string(),
        };
        let change = file_changes::propose_by(&self.persistence, &[], proposal, None).unwrap();
        file_changes::approve(&self.persistence, &[], &change.id).unwrap()
    }

    fn undo(&self, service: &RollbackService, id: &str) -> Result<FileChange, CommandError> {
        protected_undo::undo(&self.persistence, &[], service, service.ticket(), id)
    }

    fn unprotected(&self, id: &str) -> Result<FileChange, CommandError> {
        file_changes::undo_unprotected(&self.persistence, &[], id)
    }

    /// The change as the journal of the data folder holds it now.
    fn saved(&self) -> FileChange {
        let listed = file_changes::list(&self.persistence, &[], &self.workspace()).unwrap();
        listed.into_iter().next().unwrap()
    }

    fn retained_files(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.root.join("src"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path != &self.file())
            .collect()
    }
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the file is readable")
}

fn attempt(outcome: UndoOutcome, moved: UndoMoved) -> Option<UndoAttempt> {
    Some(UndoAttempt { outcome, moved })
}

#[test]
fn an_undo_restores_the_file_and_keeps_what_it_replaced() {
    let fixture = Fixture::new("undo-normal");
    std::fs::write(fixture.file(), BEFORE).unwrap();
    std::fs::set_permissions(fixture.file(), std::fs::Permissions::from_mode(0o640)).unwrap();
    let change = fixture.applied(Some(BEFORE));

    let undone = fixture.undo(&real_service(), &change.id).unwrap();
    assert_eq!(undone.status, FileChangeStatus::Undone);
    assert_eq!(undone.undo, None);
    assert_eq!(undone, fixture.saved(), "the end is recorded");
    assert_eq!(text(&fixture.file()), BEFORE);
    let mode = std::fs::metadata(fixture.file()).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o640);

    assert_eq!(undone.retained.len(), 1);
    let retained = fixture.root.join(&undone.retained[0]);
    assert_eq!(fixture.retained_files(), std::slice::from_ref(&retained));
    assert_eq!(text(&retained), AFTER);
    assert_eq!(
        fixture.undo(&real_service(), &change.id),
        Err(CommandError::InvalidChangeTransition)
    );
}

#[test]
fn the_operation_leaves_an_ordered_private_journal_without_file_content() {
    let fixture = Fixture::new("undo-journal");
    let change = fixture.applied(Some(BEFORE));
    fixture.undo(&real_service(), &change.id).unwrap();

    let journals = fixture.scratch.path().join("data").join(JOURNALS_FOLDER);
    let folders: Vec<PathBuf> = std::fs::read_dir(&journals)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(folders.len(), 1);
    for (path, mode) in [
        (journals, 0o700),
        (folders[0].clone(), 0o700),
        (folders[0].join("steps.jsonl"), 0o600),
        (folders[0].join("operation.json"), 0o600),
    ] {
        let found = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(found & 0o777, mode, "{}", path.display());
    }
    let log = text(&folders[0].join("steps.jsonl"));
    assert!(!log.contains("antes") && !log.contains("depois"));
    let entries: Vec<serde_json::Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let steps: Vec<&str> = entries
        .iter()
        .map(|entry| entry["step"].as_str().unwrap())
        .collect();
    assert_eq!(
        steps,
        ["started", "displace-intent", "publish-intent", "restored"]
    );
    assert!(entries.iter().all(|entry| entry["change"] == change.id));
}

#[test]
fn undoing_a_created_file_moves_it_aside_instead_of_deleting_it() {
    let fixture = Fixture::new("undo-created");
    let change = fixture.applied(None);

    let undone = fixture.undo(&real_service(), &change.id).unwrap();
    assert_eq!(undone.status, FileChangeStatus::Undone);
    assert!(!fixture.file().exists());
    assert_eq!(text(&fixture.root.join(&undone.retained[0])), AFTER);
}

#[test]
fn a_file_edited_after_the_approval_is_a_conflict_and_is_not_touched() {
    let fixture = Fixture::new("undo-edited");
    let change = fixture.applied(Some(BEFORE));
    std::fs::write(fixture.file(), EDITED).unwrap();

    assert_eq!(
        fixture.undo(&real_service(), &change.id),
        Err(CommandError::ChangeConflict)
    );
    assert_eq!(text(&fixture.file()), EDITED);
    assert!(fixture.retained_files().is_empty());
    assert_eq!(fixture.saved().status, FileChangeStatus::Applied);
}

/// Passes `$at - 1` commands to the real worker, does `$action`, and then goes on.
fn acting_at(at: usize, action: &str) -> String {
    format!(
        r#"mkfifo "$2.fifo"; "$1" <"$2.fifo" & pid=$!; exec 5>"$2.fifo"; n=0
        while IFS= read -r line; do n=$((n+1)); [ $n -eq {at} ] && {{ {action}; }}; printf '%s\n' "$line" >&5; done
        exec 5>&-; wait $pid"#
    )
}

#[test]
fn a_file_edited_while_the_undo_runs_is_a_conflict_and_its_bytes_stay() {
    let fixture = Fixture::new("undo-race");
    let change = fixture.applied(Some(BEFORE));
    // The sixth command is DISPLACE: the file was already read and accepted.
    let edit = format!(r#"printf '%s' "{EDITED}" >"$2""#);
    let service = scripted(&acting_at(6, &edit), &fixture.file(), DEADLINE);

    let left = fixture.undo(&service, &change.id).unwrap();
    assert_eq!(left.status, FileChangeStatus::Applied);
    assert_eq!(left.undo.unwrap().outcome, UndoOutcome::Conflict);
    assert_eq!(text(&fixture.file()), EDITED);
    assert_eq!(
        fixture.unprotected(&change.id),
        Err(CommandError::InvalidChangeTransition),
        "a conflict never opens the unprotected undo"
    );
    assert_eq!(text(&fixture.file()), EDITED);
}

#[test]
fn a_worker_killed_after_the_move_is_unknown_and_the_moved_file_is_named() {
    let fixture = Fixture::new("undo-killed");
    let change = fixture.applied(Some(BEFORE));
    // The eighth command is PUBLISH: the approved file was moved and nothing took its place.
    let service = scripted(
        &acting_at(8, "kill -9 $pid; exit"),
        &fixture.scratch.path().join("worker"),
        DEADLINE,
    );

    let left = fixture.undo(&service, &change.id).unwrap();
    assert_eq!(left.status, FileChangeStatus::Applied);
    assert_eq!(left.undo, attempt(UndoOutcome::Unknown, UndoMoved::Yes));
    assert_eq!(left, fixture.saved());
    assert!(!fixture.file().exists());
    assert_eq!(text(&fixture.root.join(&left.retained[0])), AFTER);
    assert_eq!(
        fixture.unprotected(&change.id),
        Err(CommandError::InvalidChangeTransition)
    );

    // The person puts the file back; a new operation undoes the change and both retained files stay named.
    std::fs::copy(fixture.root.join(&left.retained[0]), fixture.file()).unwrap();
    let undone = fixture.undo(&real_service(), &change.id).unwrap();
    assert_eq!(undone.status, FileChangeStatus::Undone);
    assert_eq!(undone.retained.len(), 2);
    assert_eq!(text(&fixture.file()), BEFORE);
}

#[test]
fn a_worker_that_hangs_is_ended_at_the_deadline_and_the_result_is_unknown() {
    let fixture = Fixture::new("undo-hangs");
    let change = fixture.applied(Some(BEFORE));
    let service = scripted(
        "exec sleep 60",
        fixture.scratch.path(),
        Duration::from_millis(200),
    );

    let started = Instant::now();
    let left = fixture.undo(&service, &change.id).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(left.status, FileChangeStatus::Applied);
    assert_eq!(left.undo, attempt(UndoOutcome::Unknown, UndoMoved::No));
    assert_eq!(text(&fixture.file()), AFTER);
}

#[test]
fn an_answer_out_of_the_protocol_or_too_long_is_unknown() {
    for script in [
        "echo HELLO; exec sleep 60",
        "exec tr '\\0' 'A' </dev/zero",
        "exit 0",
    ] {
        let fixture = Fixture::new("undo-answer");
        let change = fixture.applied(Some(BEFORE));
        let service = scripted(script, fixture.scratch.path(), DEADLINE);
        let left = fixture.undo(&service, &change.id).unwrap();
        let expected = attempt(UndoOutcome::Unknown, UndoMoved::No);
        assert_eq!(left.undo, expected, "{script}");
        assert_eq!(text(&fixture.file()), AFTER);
    }
}

#[test]
fn a_missing_worker_is_said_and_the_unprotected_undo_is_a_second_choice() {
    let fixture = Fixture::new("undo-missing");
    let change = fixture.applied(Some(BEFORE));
    assert_eq!(
        fixture.unprotected(&change.id),
        Err(CommandError::InvalidChangeTransition),
        "it is not accepted before a protected undo was tried"
    );

    for service in [
        RollbackService::for_tests(None, DEADLINE),
        RollbackService::for_tests(Some(("/nonexistent/worker".into(), Vec::new())), DEADLINE),
    ] {
        let left = fixture.undo(&service, &change.id).unwrap();
        assert_eq!(left.status, FileChangeStatus::Applied);
        assert_eq!(
            left.undo,
            attempt(UndoOutcome::WorkerMissing, UndoMoved::No)
        );
        assert!(left.retained.is_empty());
        assert_eq!(text(&fixture.file()), AFTER, "nothing fell back by itself");
    }
    let undone = fixture.unprotected(&change.id).unwrap();
    assert_eq!(undone.status, FileChangeStatus::Undone);
    assert_eq!(text(&fixture.file()), BEFORE);
}

#[test]
fn what_the_worker_does_not_support_is_said_before_anything_moves() {
    let fixture = Fixture::new("undo-unsupported");
    let change = fixture.applied(Some(BEFORE));
    std::fs::set_permissions(fixture.file(), std::fs::Permissions::from_mode(0o4755)).unwrap();

    let left = fixture.undo(&real_service(), &change.id).unwrap();
    assert_eq!(left.undo, attempt(UndoOutcome::Unsupported, UndoMoved::No));
    assert!(left.allows_unprotected_undo());
    assert_eq!(text(&fixture.file()), AFTER);
    assert!(fixture.retained_files().is_empty());
}

#[test]
fn a_folder_replaced_by_a_link_is_refused_before_and_during_the_undo() {
    let fixture = Fixture::new("undo-link");
    let change = fixture.applied(Some(BEFORE));
    let moved = fixture.scratch.path().join("moved");
    let source = fixture.root.join("src");
    std::fs::rename(&source, &moved).unwrap();
    symlink(&moved, &source).unwrap();
    assert_eq!(
        fixture.undo(&real_service(), &change.id),
        Err(CommandError::PathNotAllowed)
    );
    assert_eq!(text(&moved.join("main.rs")), AFTER);

    // The same swap once the worker holds the folder: it loses its authority and moves nothing.
    std::fs::remove_file(&source).unwrap();
    std::fs::rename(&moved, &source).unwrap();
    let swap = r#"mv "$2" "$2-moved"; ln -s "$2-moved" "$2""#;
    let service = scripted(&acting_at(6, swap), &source, DEADLINE);
    let left = fixture.undo(&service, &change.id).unwrap();
    assert_eq!(left.status, FileChangeStatus::Applied);
    assert_eq!(left.undo, attempt(UndoOutcome::Revoked, UndoMoved::No));
    assert_eq!(text(&fixture.root.join("src-moved/main.rs")), AFTER);
}

#[test]
fn no_worker_starts_after_the_shutdown_began() {
    let fixture = Fixture::new("undo-shutdown");
    let change = fixture.applied(Some(BEFORE));
    let service = real_service();
    let queued = service.ticket();
    service.shutdown();

    for ticket in [queued, service.ticket()] {
        let left =
            protected_undo::undo(&fixture.persistence, &[], &service, ticket, &change.id).unwrap();
        assert_eq!(left.undo, attempt(UndoOutcome::Revoked, UndoMoved::No));
    }
    assert_eq!(text(&fixture.file()), AFTER);
}

#[test]
fn the_shutdown_ends_a_worker_that_does_not_finish_within_its_grace() {
    let fixture = Fixture::new("undo-shutdown-running");
    let change = fixture.applied(Some(BEFORE));
    let marker = fixture.scratch.path().join("running");
    let service = scripted(
        r#": >"$2"; exec sleep 60"#,
        &marker,
        Duration::from_secs(30),
    );
    let started = Instant::now();
    let left = std::thread::scope(|scope| {
        let undo = scope.spawn(|| fixture.undo(&service, &change.id));
        while !marker.exists() {
            assert!(started.elapsed() < DEADLINE, "the worker starts");
            std::thread::sleep(Duration::from_millis(5));
        }
        service.shutdown();
        undo.join().unwrap().unwrap()
    });
    assert!(started.elapsed() < DEADLINE, "the worker was killed");
    assert_eq!(left.undo, attempt(UndoOutcome::Unknown, UndoMoved::No));
}

#[test]
fn the_worker_runs_with_an_empty_environment() {
    let fixture = Fixture::new("undo-environment");
    let change = fixture.applied(Some(BEFORE));
    let written = fixture.scratch.path().join("environment");
    let service = scripted(
        r#"tr '\0' '\n' </proc/$$/environ >"$2""#,
        &written,
        DEADLINE,
    );
    fixture.undo(&service, &change.id).unwrap();
    assert_eq!(text(&written), "");
}

#[test]
fn the_worker_is_taken_only_from_the_folder_of_the_application() {
    let scratch = Scratch::new("undo-beside");
    let application = scratch.path().join("lume-app");
    let beside = scratch.path().join("rollback-boundary");
    assert_eq!(worker_beside(&application), None);
    symlink("/bin/sh", &beside).unwrap();
    assert_eq!(worker_beside(&application), None, "a link is not used");
    std::fs::remove_file(&beside).unwrap();
    std::fs::write(&beside, "").unwrap();
    assert_eq!(worker_beside(&application), Some(beside));
}

#[test]
fn retained_files_stay_out_of_the_tree_and_the_context() {
    let fixture = Fixture::new("undo-tree");
    let change = fixture.applied(Some(BEFORE));
    let undone = fixture.undo(&real_service(), &change.id).unwrap();

    // The index and the chat list the project with this same walk.
    let walk = context_files::walk(&fixture.root).unwrap();
    let paths: Vec<&str> = walk
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(paths, ["src/main.rs"]);
    assert!(walk.ignored_paths.is_empty());
    assert_eq!(
        context_files::read_context_text(&fixture.root, &undone.retained[0]),
        None
    );
}

/// The window sends a change id and nothing else: a program, a path or an option is refused.
#[test]
fn the_window_undoes_by_change_id_and_cannot_name_a_program() {
    let fixture = Fixture::new("undo-window");
    let change = fixture.applied(Some(BEFORE));
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .manage(Arc::new(real_service()))
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let main = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
        .build()
        .expect("the window is created");
    let call = |command: &str, input: Value| {
        let request = InvokeRequest {
            cmd: command.to_string(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: main.url().unwrap(),
            body: InvokeBody::Json(json!({ "input": input })),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        };
        get_ipc_response(&main, request).map(|body| body.deserialize::<Value>().unwrap())
    };

    for command in ["file_change_undo", "file_change_undo_unprotected"] {
        for input in [
            json!({ "id": change.id, "worker": "/bin/sh" }),
            json!([change.id]),
            json!(""),
            Value::Null,
        ] {
            assert_eq!(
                call(command, input).unwrap_err()["code"],
                "invalid-input",
                "{command}"
            );
        }
    }
    let refused = call("file_change_undo_unprotected", json!(change.id)).unwrap_err();
    assert_eq!(refused["code"], "invalid-change-transition");
    let reply = call("file_change_undo", json!(change.id)).expect("the undo is granted");
    assert_eq!(reply["status"], "undone");
}
