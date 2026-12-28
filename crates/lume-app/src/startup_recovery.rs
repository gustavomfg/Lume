//! The start of the shell when the database is damaged. The window opens with no persistence: the command handler refuses
//! every command but the ones in [`ALLOWED`], and the person chooses one of the checked local copies. Nothing is restored
//! without that choice, and the damaged files are kept in a quarantine folder (`lume_db::recovery`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lume_core::data_backup::RecoveryStatus;
use lume_db::diagnostics::DiagnosticSink;
use lume_db::file_log::FileLogSink;
use lume_db::recovery::{
    is_recoverable_corruption, list_recovery_candidates, restore_database_file,
};
use tauri::{AppHandle, Manager, Runtime};

use crate::bootstrap::{self, BootstrapError, Persistence};
use crate::command_names::{DATA_COPIES_LIST, RECOVERY_RESTORE, RECOVERY_STATUS};
use crate::commands::blocking;
use crate::data_backup::text_input;
use crate::error::CommandError;

/// The commands that work while the database is damaged.
pub const ALLOWED: [&str; 3] = [RECOVERY_STATUS, DATA_COPIES_LIST, RECOVERY_RESTORE];

/// The category of the log records of a start that found a damaged database.
pub const LOG_EVENT: &str = "database.recovery";

/// What the start found: an open persistence, or a damaged database that a copy may replace.
pub enum Startup {
    Ready(Persistence),
    Damaged(StartupRecovery),
}

/// The recovery that waits for the person. It holds the folders that the persistence needs once a copy is restored.
pub struct StartupRecovery {
    needed: AtomicBool,
    folders: Mutex<Folders>,
}

struct Folders {
    data: PathBuf,
    /// The folder of the local master key, when it is not inside the data folder.
    keys: Option<PathBuf>,
}

/// Opens the persistence. Only a damaged database becomes a recovery; any other failure stops the start, as before.
pub fn open_or_recover(data: &Path, keys: Option<PathBuf>) -> Result<Startup, BootstrapError> {
    match open(data, keys.as_deref()) {
        Ok(persistence) => Ok(Startup::Ready(persistence)),
        Err(BootstrapError::Database(error)) if is_recoverable_corruption(&error) => {
            log(
                data,
                "The database is damaged. The window offers the local copies.",
            );
            Ok(Startup::Damaged(StartupRecovery {
                needed: AtomicBool::new(true),
                folders: Mutex::new(Folders {
                    data: data.to_path_buf(),
                    keys,
                }),
            }))
        }
        Err(error) => Err(error),
    }
}

fn open(data: &Path, keys: Option<&Path>) -> Result<Persistence, BootstrapError> {
    let mut persistence = bootstrap::open(data)?;
    if let Some(keys) = keys {
        persistence.key_directory = keys.to_path_buf();
    }
    Ok(persistence)
}

/// Writes a warning to the log of the data folder. A log that cannot be written does not stop a recovery.
fn log(data: &Path, message: &str) {
    if let Ok(sink) = FileLogSink::open(data) {
        sink.warn(LOG_EVENT, message);
    }
}

impl StartupRecovery {
    pub fn is_needed(&self) -> bool {
        self.needed.load(Ordering::Acquire)
    }

    pub fn data_directory(&self) -> Option<PathBuf> {
        let folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        Some(folders.data.clone())
    }

    /// Replaces the damaged database with the copy named `name`, opens it and hands the persistence to `install`. The name
    /// is compared with the copies the shell lists; it is never used as a path. When the copy cannot be opened, the
    /// recovery goes on and another copy can be chosen.
    pub fn restore(
        &self,
        name: &str,
        install: impl FnOnce(Persistence),
    ) -> Result<(), CommandError> {
        // Held to the end, so two restores never run at once.
        let folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.is_needed() {
            return Err(CommandError::RecoveryNotNeeded);
        }
        let copy = list_recovery_candidates(&folders.data)
            .into_iter()
            .find(|copy| copy.path.file_name().is_some_and(|file| file == name))
            .ok_or(CommandError::UnknownCopy)?;
        restore_database_file(&folders.data, &copy.path)
            .map_err(|_| CommandError::RestoreFailed)?;
        let persistence = open(&folders.data, folders.keys.as_deref())
            .map_err(|_| CommandError::RestoreFailed)?;
        persistence
            .diagnostics
            .warn(LOG_EVENT, "A local copy replaced the damaged database.");
        install(persistence);
        self.needed.store(false, Ordering::Release);
        Ok(())
    }
}

/// Whether `command` must be refused now, because the database is damaged and the command needs it.
pub fn refuses<R: Runtime>(manager: &impl Manager<R>, command: &str) -> bool {
    !ALLOWED.contains(&command)
        && manager
            .try_state::<Arc<StartupRecovery>>()
            .is_some_and(|recovery| recovery.is_needed())
}

/// Whether the window must show the recovery instead of the application.
#[tauri::command]
pub fn recovery_status<R: Runtime>(app: AppHandle<R>) -> RecoveryStatus {
    RecoveryStatus {
        needed: app
            .try_state::<Arc<StartupRecovery>>()
            .is_some_and(|recovery| recovery.is_needed()),
    }
}

/// Restores the local copy the person chose. The argument is its name, as `data_copies_list` gave it. It is refused when the
/// database is not damaged.
#[tauri::command]
pub async fn recovery_restore<R: Runtime>(
    app: AppHandle<R>,
    input: serde_json::Value,
) -> Result<(), CommandError> {
    let name = text_input(input)?;
    let recovery = app
        .try_state::<Arc<StartupRecovery>>()
        .map(|state| state.inner().clone())
        .ok_or(CommandError::RecoveryNotNeeded)?;
    blocking(move || {
        recovery.restore(&name, |persistence| {
            app.manage(persistence);
        })
    })
    .await
}
