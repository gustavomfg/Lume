//! Ajustes › Dados: the backup file (export, and an import in two steps) and the local copies of the database.
//!
//! The file is always chosen in a dialog that the shell opens, so the window never sends or receives a path. An import is
//! first read and checked whole, and its parsed content stays in this process under an identifier; the confirmation names
//! that identifier, so what is imported is what the preview showed, even when the file changes in between. The document
//! comes from outside: it is bounded, its shape is strict, and it is tried on an empty database before the preview.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lume_core::data_backup::{
    BackupCounts, BackupExport, BackupPreview, DatabaseCopy, DatabaseCopyKind,
};
use lume_core::ipc::settings::from_saved;
use lume_core::limits::DATABASE_SCHEMA_VERSION;
use lume_core::limits::data_backup::MAXIMUM_FILE_BYTES;
use lume_db::persistence::atomic_file::write_atomic_file;
use lume_db::recovery::{RecoveryCandidate, list_recovery_candidates};
use lume_db::repositories::backup::{ImportData, ImportScope, check_import};
use lume_db::runtime::RECOVERY_RETENTION;
use lume_db::store::Store;
use serde::Deserialize;
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::agent_profiles;
use crate::bootstrap::Persistence;
use crate::commands::blocking;
use crate::error::CommandError;
use crate::project_index::IndexControl;
use crate::project_validation::ValidationControl;
use crate::provider_chat::ChatControl;
use crate::startup_recovery::StartupRecovery;

/// The permission of a backup, which holds the conversations of every project.
const BACKUP_MODE: u32 = 0o600;

type JsonRow = Map<String, Value>;

/// The document of a backup, exactly as `Backup::export` writes it: every collection is present, every row is an object,
/// and nothing else is accepted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    schema_version: u64,
    exported_at: String,
    conversations: Vec<JsonRow>,
    workspaces: Vec<JsonRow>,
    messages: Vec<JsonRow>,
    artifacts: Vec<JsonRow>,
    memories: Vec<JsonRow>,
    brain_memories: Vec<JsonRow>,
    brain_memory_history: Vec<JsonRow>,
    suggestions: Vec<JsonRow>,
    suggestion_decisions: Vec<JsonRow>,
    provider_configs: Vec<JsonRow>,
    model_catalog: Vec<JsonRow>,
    workspace_model_bindings: Vec<JsonRow>,
    settings: BTreeMap<String, String>,
}

/// Only the version, read first: a backup of another version may have another shape, and it gets its own message.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    schema_version: u64,
}

/// A backup that was read and checked.
#[derive(Debug)]
pub struct Prepared {
    data: ImportData,
    pub exported_at: String,
    pub counts: BackupCounts,
}

/// The one backup that waits for its confirmation. A new preview replaces it, and a cancel or an import drops it.
#[derive(Default)]
pub struct PendingImport(Mutex<Option<(String, Prepared)>>);

impl PendingImport {
    /// Keeps a checked backup and returns the identifier of its preview.
    pub fn hold(&self, prepared: Prepared) -> String {
        let id = Uuid::new_v4().to_string();
        *self.lock() = Some((id.clone(), prepared));
        id
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    /// Takes the backup of the preview `id`. Another identifier takes nothing.
    fn take(&self, id: &str) -> Result<Prepared, CommandError> {
        let mut pending = self.lock();
        if pending.as_ref().is_some_and(|(held, _)| held == id) {
            pending
                .take()
                .map(|(_, prepared)| prepared)
                .ok_or(CommandError::BackupPreviewGone)
        } else {
            Err(CommandError::BackupPreviewGone)
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<(String, Prepared)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The database as the bytes of a backup, with its counts. Data over the limit is refused before it is read, since the
/// file could not be imported again.
pub fn export_document(store: &Mutex<Store>) -> Result<(Vec<u8>, BackupCounts), CommandError> {
    let document = {
        let guard = store.lock().map_err(|_| CommandError::Internal)?;
        let backup = guard.backup();
        let metrics = backup
            .export_metrics()
            .map_err(|_| CommandError::Persistence)?;
        if u64::try_from(metrics.estimated_bytes).unwrap_or(u64::MAX) > MAXIMUM_FILE_BYTES {
            return Err(CommandError::BackupTooLarge);
        }
        backup.export().map_err(|_| CommandError::Persistence)?
    };
    let bytes = serde_json::to_vec(&document).map_err(|_| CommandError::Internal)?;
    if bytes.len() as u64 > MAXIMUM_FILE_BYTES {
        return Err(CommandError::BackupTooLarge);
    }
    Ok((bytes, document_counts(&document)))
}

/// Writes a backup to the file the person chose. The data folder of the application is refused, so a backup never takes the
/// place of the database or of the vault.
pub fn write_backup(
    data_directory: &Path,
    destination: &Path,
    bytes: &[u8],
) -> Result<(), CommandError> {
    let parent = destination.parent().ok_or(CommandError::BackupFile)?;
    let parent = fs::canonicalize(parent).map_err(|_| CommandError::BackupFile)?;
    let data = fs::canonicalize(data_directory).map_err(|_| CommandError::Persistence)?;
    if parent.starts_with(data) {
        return Err(CommandError::BackupDestination);
    }
    write_atomic_file(destination, bytes, BACKUP_MODE).map_err(|_| CommandError::BackupFile)
}

/// Reads the file the person chose. It must be a regular file within the limit; the read itself is bounded too, since the
/// file may grow after its size was read.
pub fn read_backup(path: &Path) -> Result<Vec<u8>, CommandError> {
    let metadata = fs::metadata(path).map_err(|_| CommandError::BackupFile)?;
    if !metadata.is_file() {
        return Err(CommandError::BackupFile);
    }
    if metadata.len() > MAXIMUM_FILE_BYTES {
        return Err(CommandError::BackupTooLarge);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAXIMUM_FILE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| CommandError::BackupFile)?;
    if bytes.len() as u64 > MAXIMUM_FILE_BYTES {
        return Err(CommandError::BackupTooLarge);
    }
    Ok(bytes)
}

/// Checks a backup whole: its version, its shape, its date, and every row against the schema, in an empty database in memory.
pub fn prepare_import(bytes: &[u8]) -> Result<Prepared, CommandError> {
    let version: Version =
        serde_json::from_slice(bytes).map_err(|_| CommandError::BackupInvalid)?;
    if version.schema_version != DATABASE_SCHEMA_VERSION {
        return Err(CommandError::BackupVersion);
    }
    let document: Document =
        serde_json::from_slice(bytes).map_err(|_| CommandError::BackupInvalid)?;
    if document.schema_version != version.schema_version
        || OffsetDateTime::parse(&document.exported_at, &Rfc3339).is_err()
    {
        return Err(CommandError::BackupInvalid);
    }
    let counts = counts_of(&document);
    let exported_at = document.exported_at.clone();
    let data = import_data(document);
    check_import(&data, ImportScope::Full).map_err(|_| CommandError::BackupInvalid)?;
    Ok(Prepared {
        data,
        exported_at,
        counts,
    })
}

/// Imports the backup of the preview `id` over the data of the application. A recovery copy is made first; without it
/// nothing is written. The import is one transaction, and it leaves every project unauthorized and without consent. The
/// diagnostic mode follows the imported settings.
pub fn confirm_import(
    persistence: &Persistence,
    pending: &PendingImport,
    id: &str,
) -> Result<BackupCounts, CommandError> {
    let prepared = pending.take(id)?;
    let store = persistence
        .store
        .lock()
        .map_err(|_| CommandError::Internal)?;
    store
        .create_recovery_snapshot(RECOVERY_RETENTION)
        .map_err(|_| CommandError::Persistence)?;
    store
        .backup()
        .import(&prepared.data, ImportScope::Full)
        .map_err(|_| CommandError::Persistence)?;
    agent_profiles::ensure(&store).map_err(|_| CommandError::Persistence)?;
    let saved = store
        .settings()
        .get()
        .map_err(|_| CommandError::Persistence)?;
    persistence
        .diagnostics
        .set_enabled(from_saved(&saved).diagnostic_mode == Some(true));
    Ok(prepared.counts)
}

/// The checked local copies, newest first, by name.
pub fn list_copies(data_directory: &Path) -> Vec<DatabaseCopy> {
    list_recovery_candidates(data_directory)
        .iter()
        .filter_map(copy_of)
        .collect()
}

/// Copies the database now, and returns the copies.
pub fn create_copy(persistence: &Persistence) -> Result<Vec<DatabaseCopy>, CommandError> {
    persistence
        .store
        .lock()
        .map_err(|_| CommandError::Internal)?
        .create_recovery_snapshot(RECOVERY_RETENTION)
        .map_err(|_| CommandError::Persistence)?;
    Ok(list_copies(&persistence.data_directory))
}

fn copy_of(candidate: &RecoveryCandidate) -> Option<DatabaseCopy> {
    let name = candidate.path.file_name()?.to_str()?.to_string();
    let kind = if name.starts_with("lume.db.backup-") {
        DatabaseCopyKind::Upgrade
    } else if name.starts_with("lume.db.recovery-") {
        DatabaseCopyKind::Interrupted
    } else {
        DatabaseCopyKind::Recovery
    };
    Some(DatabaseCopy {
        name,
        kind,
        bytes: candidate.bytes,
        modified_at: candidate.modified_at.clone(),
    })
}

fn counts_of(document: &Document) -> BackupCounts {
    BackupCounts {
        projects: document.workspaces.len() as u64,
        conversations: document.conversations.len() as u64,
        messages: document.messages.len() as u64,
        artifacts: document.artifacts.len() as u64,
        memories: (document.memories.len() + document.brain_memories.len()) as u64,
        suggestions: document.suggestions.len() as u64,
        settings: document.settings.len() as u64,
    }
}

fn document_counts(document: &Value) -> BackupCounts {
    let rows = |name: &str| document[name].as_array().map_or(0, Vec::len) as u64;
    BackupCounts {
        projects: rows("workspaces"),
        conversations: rows("conversations"),
        messages: rows("messages"),
        artifacts: rows("artifacts"),
        memories: rows("memories") + rows("brainMemories"),
        suggestions: rows("suggestions"),
        settings: document["settings"].as_object().map_or(0, Map::len) as u64,
    }
}

fn import_data(document: Document) -> ImportData {
    let rows = |rows: Vec<JsonRow>| rows.into_iter().map(Value::Object).collect();
    ImportData {
        conversations: rows(document.conversations),
        workspaces: rows(document.workspaces),
        messages: rows(document.messages),
        artifacts: rows(document.artifacts),
        memories: rows(document.memories),
        brain_memories: rows(document.brain_memories),
        brain_memory_history: rows(document.brain_memory_history),
        suggestions: rows(document.suggestions),
        suggestion_decisions: rows(document.suggestion_decisions),
        provider_configs: rows(document.provider_configs),
        model_catalog: rows(document.model_catalog),
        workspace_model_bindings: rows(document.workspace_model_bindings),
        settings: Some(document.settings),
    }
}

/// The name of a file, to show. The folder is never sent to the window.
fn shown_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Writes a backup to the file the person chooses in the system dialog. A closed dialog replies with nothing.
#[tauri::command]
pub async fn data_export<R: Runtime>(
    window: WebviewWindow<R>,
    state: State<'_, Persistence>,
) -> Result<Option<BackupExport>, CommandError> {
    let dialog = window
        .dialog()
        .file()
        .set_title("Exportar backup do Lume")
        .set_file_name(format!(
            "lume-backup-{}.json",
            OffsetDateTime::now_utc().date()
        ))
        .add_filter("Backup do Lume (JSON)", &["json"])
        .set_parent(&window);
    let Some(chosen) = blocking(move || Ok(dialog.blocking_save_file())).await? else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|_| CommandError::BackupFile)?;
    let store = state.store.clone();
    let data_directory = state.data_directory.clone();
    blocking(move || {
        let (bytes, counts) = export_document(&store)?;
        write_backup(&data_directory, &path, &bytes)?;
        Ok(Some(BackupExport {
            file_name: shown_name(&path),
            bytes: bytes.len() as u64,
            counts,
        }))
    })
    .await
}

/// Reads and checks the backup the person chooses in the system dialog, and replies with what it holds. Nothing is
/// written. The backup waits in this process for `data_import_confirm`; a closed dialog replies with nothing.
#[tauri::command]
pub async fn data_import_open<R: Runtime>(
    window: WebviewWindow<R>,
    pending: State<'_, Arc<PendingImport>>,
) -> Result<Option<BackupPreview>, CommandError> {
    pending.clear();
    let dialog = window
        .dialog()
        .file()
        .set_title("Importar backup do Lume")
        .add_filter("Backup do Lume (JSON)", &["json"])
        .set_parent(&window);
    let Some(chosen) = blocking(move || Ok(dialog.blocking_pick_file())).await? else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|_| CommandError::BackupFile)?;
    let pending = pending.inner().clone();
    blocking(move || {
        let bytes = read_backup(&path)?;
        let prepared = prepare_import(&bytes)?;
        let (exported_at, counts) = (prepared.exported_at.clone(), prepared.counts);
        Ok(Some(BackupPreview {
            id: pending.hold(prepared),
            file_name: shown_name(&path),
            bytes: bytes.len() as u64,
            exported_at,
            counts,
        }))
    })
    .await
}

/// Imports the backup whose preview the person confirmed. The argument is the identifier of the preview. It is refused
/// while a provider answers, a project is indexed or a check runs, since all belong to the data that would be replaced.
#[tauri::command]
pub async fn data_import_confirm<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Persistence>,
    pending: State<'_, Arc<PendingImport>>,
    input: Value,
) -> Result<BackupCounts, CommandError> {
    let id = text_input(input)?;
    if app
        .try_state::<Arc<ChatControl>>()
        .is_some_and(|chat| chat.is_running())
    {
        return Err(CommandError::ChatBusy);
    }
    if app
        .try_state::<Arc<IndexControl>>()
        .is_some_and(|index| index.is_busy())
    {
        return Err(CommandError::IndexBusy);
    }
    if app
        .try_state::<Arc<ValidationControl>>()
        .is_some_and(|validation| validation.is_busy())
    {
        return Err(CommandError::ValidationBusy);
    }
    let persistence = state.inner().clone();
    let pending = pending.inner().clone();
    blocking(move || confirm_import(&persistence, &pending, &id)).await
}

/// Drops the backup that waits for a confirmation.
#[tauri::command]
pub fn data_import_cancel(pending: State<'_, Arc<PendingImport>>) {
    pending.clear();
}

/// The local copies of the database, newest first. It also answers while the database is damaged.
#[tauri::command]
pub async fn data_copies_list<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<DatabaseCopy>, CommandError> {
    let open = app
        .try_state::<Persistence>()
        .map(|state| state.data_directory.clone());
    let directory = open
        .or_else(|| {
            app.try_state::<Arc<StartupRecovery>>()
                .and_then(|recovery| recovery.data_directory())
        })
        .ok_or(CommandError::Internal)?;
    blocking(move || Ok(list_copies(&directory))).await
}

/// Copies the database now. The newest copies are kept, and the reply lists them.
#[tauri::command]
pub async fn data_copy_create(
    state: State<'_, Persistence>,
) -> Result<Vec<DatabaseCopy>, CommandError> {
    let persistence = state.inner().clone();
    blocking(move || create_copy(&persistence)).await
}

/// A command argument that is one text that is not empty.
pub(crate) fn text_input(input: Value) -> Result<String, CommandError> {
    match input {
        Value::String(text) if !text.is_empty() => Ok(text),
        _ => Err(CommandError::InvalidInput),
    }
}
