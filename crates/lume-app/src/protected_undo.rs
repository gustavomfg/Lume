//! "Desfazer" in Construir and Documentar. An applied change is undone by the rollback worker (`rollback_worker`), which
//! moves the approved file aside instead of writing over it, so an edit made at the same moment is kept.
//!
//! The change journal says "unknown" before the worker starts and is corrected when its end is known, so a shell that stops
//! in between never shows a result it did not see. Anything but a verified undo leaves the change applied, with the reason.
//!
//! Where the worker cannot run, `file_change_undo_unprotected` offers the earlier undo, which checks the file and writes over
//! it. It is a separate choice of the person, accepted only after a protected undo that certainly moved nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lume_core::file_change::{FileChange, FileChangeStatus};
use lume_core::undo::{UndoAttempt, UndoOutcome, retained_name, worker_accepts};
use tauri::State;
use uuid::Uuid;

use crate::bootstrap::Persistence;
use crate::commands::{blocking, change_id};
use crate::error::CommandError;
use crate::file_changes::{self, journal_refusal, load, save};
use crate::rollback_worker::{self, Custody, RollbackService, Ticket, Undo};
use crate::workspace_scope::default_blocked_roots;

/// The folder of the operation journals, in the data folder. Each operation has its own folder in it.
pub const JOURNALS_FOLDER: &str = "rollback";

/// Undoes an applied change with the worker. The returned change says how it ended: undone, or still applied with the
/// attempt in `undo`. A file that no longer holds the approved content is refused before a worker starts.
pub fn undo(
    persistence: &Persistence,
    blocked: &[PathBuf],
    service: &RollbackService,
    ticket: Ticket,
    id: &str,
) -> Result<FileChange, CommandError> {
    let _guard = file_changes::lock(persistence)?;
    let journal = load(&persistence.data_directory)?;
    let change = file_changes::find(&journal, id)?;
    if !change.status.allows(FileChangeStatus::Undone) {
        return Err(CommandError::InvalidChangeTransition);
    }
    // The folder is held before it is authorized, so the worker binds the folder that was checked.
    let project = Custody::hold(Path::new(&change.workspace));
    file_changes::authorize(persistence, blocked, &change.workspace)?;
    file_changes::check_applied(&change)?;
    let names: Vec<String> = change.path.split('/').map(str::to_string).collect();
    let unavailable = service
        .unavailable()
        .or_else(|| (!worker_accepts(&names)).then_some(UndoOutcome::Unsupported));
    match (unavailable, project) {
        (None, Some(project)) => run(persistence, service, ticket, &change, &project),
        (reason, _) => {
            let attempt = UndoAttempt::untouched(reason.unwrap_or(UndoOutcome::Unsupported));
            record_failure(persistence, id, attempt, None)
        }
    }
}

fn run(
    persistence: &Persistence,
    service: &RollbackService,
    ticket: Ticket,
    change: &FileChange,
    project: &Custody,
) -> Result<FileChange, CommandError> {
    let operation = Uuid::new_v4().simple().to_string();
    let (folder, leaf) = match change.path.rsplit_once('/') {
        Some((folder, leaf)) => (format!("{folder}/"), leaf),
        None => (String::new(), change.path.as_str()),
    };
    let retained = retained_name(&operation, leaf);
    let retained_path = format!("{folder}{retained}");
    let recovery = journal_folder(&persistence.data_directory, &operation)?;

    let mut journal = load(&persistence.data_directory)?;
    journal
        .begin_undo(&change.id, &retained_path)
        .map_err(journal_refusal)?;
    save(&persistence.data_directory, &journal)?;
    let end = rollback_worker::run(
        service,
        ticket,
        &Undo {
            operation: &operation,
            change: &change.id,
            project,
            recovery: &recovery,
            path: &change.path,
            expected: &change.content,
            base: change.base.as_deref(),
            retained: &retained,
        },
    );
    if let Err(attempt) = end {
        return record_failure(persistence, &change.id, attempt, Some(&retained_path));
    }
    journal.finish_undo(&change.id).map_err(journal_refusal)?;
    save(&persistence.data_directory, &journal)?;
    file_changes::find(&journal, &change.id)
}

fn record_failure(
    persistence: &Persistence,
    id: &str,
    attempt: UndoAttempt,
    retained: Option<&str>,
) -> Result<FileChange, CommandError> {
    let mut journal = load(&persistence.data_directory)?;
    journal
        .fail_undo(id, attempt, retained)
        .map_err(journal_refusal)?;
    save(&persistence.data_directory, &journal)?;
    file_changes::find(&journal, id)
}

/// Creates the private folder of one operation, and holds it.
fn journal_folder(data_directory: &Path, operation: &str) -> Result<Custody, CommandError> {
    let journals = data_directory.join(JOURNALS_FOLDER);
    let folder = journals.join(operation);
    create_private(&journals)
        .and_then(|()| create_private(&folder))
        .map_err(|_| CommandError::Persistence)?;
    Custody::hold(&folder).ok_or(CommandError::Persistence)
}

fn create_private(folder: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(folder) {
        // Only the folder of all the journals can be there already: an operation's name is new.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            fs::symlink_metadata(folder)?
                .is_dir()
                .then_some(())
                .ok_or(error)
        }
        other => other,
    }
}

/// Undoes an applied change with the worker. The argument is the change id.
#[tauri::command]
pub async fn file_change_undo(
    state: State<'_, Persistence>,
    service: State<'_, Arc<RollbackService>>,
    input: serde_json::Value,
) -> Result<FileChange, CommandError> {
    let id = change_id(input)?;
    let persistence = state.inner().clone();
    let service = Arc::clone(&service);
    let ticket = service.ticket();
    blocking(move || {
        undo(
            &persistence,
            &default_blocked_roots(),
            &service,
            ticket,
            &id,
        )
    })
    .await
}

/// Undoes an applied change without the worker, after a protected undo that could not run. The argument is the change id.
#[tauri::command]
pub async fn file_change_undo_unprotected(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<FileChange, CommandError> {
    let id = change_id(input)?;
    let persistence = state.inner().clone();
    blocking(move || file_changes::undo_unprotected(&persistence, &default_blocked_roots(), &id))
        .await
}
