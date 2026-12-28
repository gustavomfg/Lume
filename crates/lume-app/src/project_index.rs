//! "Índice do projeto": the files, the symbols, the stack and the text of an authorized project, kept in the local database
//! for the search of the window. Nothing here reaches a provider.
//!
//! A run lists the project with the rules of the chat's context (`context_files::walk_within`), so a sensitive, ignored,
//! generated or binary file is never read, and what an earlier run kept of it is removed. The files are read outside the
//! store's lock, which is taken for one batch at a time. A file with the size and the times of the last run is not read
//! again, and one with the same hash is not analysed again.
//!
//! One run goes on at a time. It ends completed, cancelled or failed, and is recorded as such; the batches saved before a
//! cancel stay, because each of them is right on its own. A run that the end of the application interrupts is recorded
//! when the store opens again (`operation_recovery`).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use lume_core::ai::context::{self, Exclusion, is_sendable_path};
use lume_core::code_intelligence::{
    DiscoveryExclusion, DiscoveryFileClassification, INDEX_VERSION, ProjectIndexFile,
    ProjectIndexFileState, ProjectIndexPhase, ProjectIndexRun, ProjectIndexRunKind,
    ProjectIndexRunStatus, ProjectSymbol, StackEvidence, StackEvidenceCategory, SymbolLocation,
};
use lume_core::file_change::check_relative_path;
use lume_core::limits::code_intelligence::MAX_QUERY_RESULTS;
use lume_core::limits::project_index::{
    BATCH_BYTES, BATCH_FILES, MAXIMUM_FILE_BYTES, MAXIMUM_FILES, MAXIMUM_LISTED_FAILURES,
    MAXIMUM_MANIFESTS, MAXIMUM_RESULTS, MAXIMUM_TOTAL_BYTES,
};
use lume_core::project_index::{
    IndexEvent, IndexFailure, IndexOverview, IndexRequest, IndexRunSummary, IndexSearchRequest,
    IndexSearchResults, NamedCount, SymbolHit, TextHit,
};
use lume_core::project_scan::{self, file_kind};
use lume_core::semantic_index::{
    SemanticIndexRun, SemanticRunKind, SemanticRunStatus, SemanticSearchFilters, SemanticUnit,
    SemanticUnitKind, SemanticUnitLocation, SemanticUnitStatus,
};
use lume_core::symbol_scan::{self, SCANNER_ID, SCANNER_VERSION};
use lume_db::index_store::IndexedFile;
use lume_db::repositories::project_index::PersistedFileAnalysis;
use lume_db::repositories::semantic_index::PersistedSemanticUnit;
use lume_db::store::Store;
use tauri::State;
use tauri::ipc::Channel;
use uuid::Uuid;

use crate::bootstrap::Persistence;
use crate::context_files::{Walk, WindowEntry, walk_within};
use crate::error::CommandError;
use crate::file_changes::resolve_target;
use crate::services;
use crate::workspace_scope::default_blocked_roots;

const UNREADABLE_FILE: &str = "Não foi possível ler o arquivo.";
/// The confidence of what a manifest or an extension names. It is read from a text, not from the running project.
const EVIDENCE_CONFIDENCE: i64 = 90;

/// The run that is going on, if any.
#[derive(Default)]
pub struct IndexControl {
    running: Mutex<Option<Running>>,
}

struct Running {
    workspace: String,
    cancelled: Arc<AtomicBool>,
}

/// The right to run. The next run may start once it is dropped.
pub struct RunToken {
    control: Arc<IndexControl>,
    cancelled: Arc<AtomicBool>,
}

impl RunToken {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl Drop for RunToken {
    fn drop(&mut self) {
        *self.control.lock() = None;
    }
}

impl IndexControl {
    /// Takes the right to run, unless a run of any project is going on.
    pub fn begin(self: &Arc<Self>, workspace: &str) -> Result<RunToken, CommandError> {
        let mut running = self.lock();
        if running.is_some() {
            return Err(CommandError::IndexBusy);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        *running = Some(Running {
            workspace: workspace.to_string(),
            cancelled: Arc::clone(&cancelled),
        });
        Ok(RunToken {
            control: Arc::clone(self),
            cancelled,
        })
    }

    /// Asks the run to stop. It stops before its next file, and only then is it recorded as cancelled.
    pub fn cancel(&self) {
        if let Some(running) = self.lock().as_ref() {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Whether a run of any project is going on.
    pub fn is_busy(&self) -> bool {
        self.lock().is_some()
    }

    pub fn is_running(&self, workspace: &str) -> bool {
        self.lock()
            .as_ref()
            .is_some_and(|running| running.workspace == workspace)
    }

    fn lock(&self) -> MutexGuard<'_, Option<Running>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The two records of one run: the one of the files and symbols, and the one of the text.
struct Runs {
    index: ProjectIndexRun,
    text: SemanticIndexRun,
}

impl Runs {
    fn new(workspace: &str, first: bool) -> Self {
        let now = now_iso();
        Self {
            index: ProjectIndexRun {
                id: Uuid::new_v4().to_string(),
                workspace: workspace.to_string(),
                index_version: INDEX_VERSION,
                kind: if first {
                    ProjectIndexRunKind::Initial
                } else {
                    ProjectIndexRunKind::Incremental
                },
                status: ProjectIndexRunStatus::Running,
                phase: ProjectIndexPhase::Discovering,
                total_files: 0,
                processed_files: 0,
                failed_files: 0,
                unsupported_files: 0,
                pending_files: 0,
                started_at: now.clone(),
                updated_at: now.clone(),
                completed_at: None,
                error: None,
            },
            text: SemanticIndexRun {
                id: Uuid::new_v4().to_string(),
                workspace: workspace.to_string(),
                kind: if first {
                    SemanticRunKind::Initial
                } else {
                    SemanticRunKind::Incremental
                },
                status: SemanticRunStatus::Running,
                total_files: 0,
                processed_files: 0,
                indexed_units: 0,
                lexical_only_units: 0,
                failed_files: 0,
                excluded_files: 0,
                started_at: now.clone(),
                completed_at: None,
                updated_at: now,
                error: None,
            },
        }
    }

    fn found(&mut self, total: usize, excluded: usize) {
        self.index.phase = ProjectIndexPhase::Parsing;
        self.index.total_files = total as i64;
        self.index.pending_files = total as i64;
        self.text.total_files = total as i64;
        self.text.excluded_files = excluded as i64;
    }

    fn processed_one(&mut self) {
        self.index.processed_files += 1;
        self.index.pending_files -= 1;
        self.text.processed_files += 1;
    }

    fn end(
        &mut self,
        status: (ProjectIndexRunStatus, SemanticRunStatus),
        phase: Option<ProjectIndexPhase>,
        note: Option<String>,
    ) {
        let now = now_iso();
        self.index.status = status.0;
        self.index.phase = phase.unwrap_or(self.index.phase);
        self.index.error = note.clone();
        self.index.completed_at = Some(now.clone());
        self.text.status = status.1;
        self.text.error = note;
        self.text.completed_at = Some(now);
    }

    fn save(&mut self, store: &Store) -> Result<(), CommandError> {
        let now = now_iso();
        self.index.updated_at = now.clone();
        self.text.updated_at = now;
        store
            .update_index_runs(&self.index, &self.text)
            .map_err(persistence)
    }
}

/// One run, once it is recorded as started.
pub struct IndexJob {
    store: Arc<Mutex<Store>>,
    workspace: String,
    token: RunToken,
    runs: Runs,
    previous: HashMap<String, ProjectIndexFile>,
    /// The first file of each language, by path and hash.
    languages: BTreeMap<&'static str, (String, String)>,
    /// The files found not to be text when they were read.
    not_text: Vec<DiscoveryExclusion>,
}

/// How a run stops before its end.
enum Stop {
    Cancelled,
    Failed(CommandError),
}

impl From<CommandError> for Stop {
    fn from(error: CommandError) -> Self {
        Self::Failed(error)
    }
}

/// Checks the project and records the start of a run. Nothing of the project is read yet.
pub fn prepare(
    store: &Arc<Mutex<Store>>,
    blocked: &[PathBuf],
    workspace: &str,
    token: RunToken,
) -> Result<IndexJob, CommandError> {
    let guard = lock(store)?;
    services::authorized_workspace(&guard, blocked, workspace)?;
    let index = guard.project_index();
    let first = index.latest_run(workspace).map_err(persistence)?.is_none();
    let previous = index.list_files(workspace, None).map_err(persistence)?;
    let runs = Runs::new(workspace, first);
    guard
        .start_index_runs(&runs.index, &runs.text)
        .map_err(persistence)?;
    Ok(IndexJob {
        store: Arc::clone(store),
        workspace: workspace.to_string(),
        token,
        runs,
        previous: previous
            .into_iter()
            .map(|file| (file.relative_path.clone(), file))
            .collect(),
        languages: BTreeMap::new(),
        not_text: Vec::new(),
    })
}

impl IndexJob {
    /// Runs to the end, records how it ended, and returns the last event of the run. The next run may start when it
    /// returns.
    pub fn run(mut self, emit: &mut dyn FnMut(IndexEvent)) -> IndexEvent {
        let outcome = self.index(emit);
        match self.finish(outcome) {
            Ok((cancelled, overview)) if cancelled => IndexEvent::Cancelled { overview },
            Ok((_, overview)) => IndexEvent::Done { overview },
            Err(error) => IndexEvent::Failed {
                message: error.message().to_string(),
            },
        }
    }

    /// Records the end of the run. Returns whether it was cancelled, and the summary; a failure of the run is recorded
    /// and returned.
    fn finish(
        &mut self,
        outcome: Result<Option<String>, Stop>,
    ) -> Result<(bool, IndexOverview), CommandError> {
        let cancelled = matches!(outcome, Err(Stop::Cancelled));
        let failure = match outcome {
            Ok(note) => {
                self.runs.end(
                    (
                        ProjectIndexRunStatus::Completed,
                        SemanticRunStatus::Completed,
                    ),
                    Some(ProjectIndexPhase::Completed),
                    note,
                );
                None
            }
            Err(Stop::Cancelled) => {
                self.runs.end(
                    (
                        ProjectIndexRunStatus::Cancelled,
                        SemanticRunStatus::Cancelled,
                    ),
                    Some(ProjectIndexPhase::Cancelled),
                    None,
                );
                None
            }
            Err(Stop::Failed(error)) => {
                self.runs.end(
                    (ProjectIndexRunStatus::Failed, SemanticRunStatus::Failed),
                    None,
                    Some(error.message().to_string()),
                );
                Some(error)
            }
        };
        let guard = lock(&self.store)?;
        self.runs.save(&guard)?;
        match failure {
            Some(error) => Err(error),
            None => Ok((cancelled, overview_of(&guard, &self.workspace, false)?)),
        }
    }

    /// Lists, reads and saves the project. Returns a note for the person when the project did not fit the limits.
    fn index(&mut self, emit: &mut dyn FnMut(IndexEvent)) -> Result<Option<String>, Stop> {
        emit(IndexEvent::Discovering);
        let root = PathBuf::from(&self.workspace);
        let walk = walk_within(&root, MAXIMUM_FILES, &|| self.token.is_cancelled())?
            .ok_or(Stop::Cancelled)?;
        let truncated = walk.truncated;
        let (files, exclusions) = candidates(walk);
        self.runs.found(files.len(), exclusions.len());
        self.save_listing(&files, &exclusions)?;
        self.analyse(&root, &files, emit)?;
        self.save_stack(&root, &files)?;
        Ok(truncated.then(|| {
            format!("O projeto tem arquivos demais. Só os primeiros {MAXIMUM_FILES} foram lidos.")
        }))
    }

    /// Saves what the walk found: the files that are gone or left out leave the index before anything is read.
    fn save_listing(
        &mut self,
        files: &[WindowEntry],
        exclusions: &[DiscoveryExclusion],
    ) -> Result<(), CommandError> {
        let present: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let guard = lock(&self.store)?;
        let index = guard.project_index();
        index
            .remove_missing_files(&self.workspace, &present)
            .and_then(|()| index.replace_exclusions(&self.workspace, exclusions, None))
            .map_err(persistence)?;
        self.runs.save(&guard)
    }

    fn analyse(
        &mut self,
        root: &Path,
        files: &[WindowEntry],
        emit: &mut dyn FnMut(IndexEvent),
    ) -> Result<(), Stop> {
        let total = files.len();
        let mut batch = Vec::new();
        let mut bytes = 0;
        emit(IndexEvent::Progress {
            processed: 0,
            total,
        });
        for (index, entry) in files.iter().enumerate() {
            if self.token.is_cancelled() {
                self.save_batch(&mut batch)?;
                return Err(Stop::Cancelled);
            }
            if let Some(file) = self.analyse_file(root, &entry.path) {
                batch.push(file);
                bytes += entry.bytes;
            }
            self.runs.processed_one();
            if batch.len() >= BATCH_FILES || bytes >= BATCH_BYTES {
                self.save_batch(&mut batch)?;
                bytes = 0;
                emit(IndexEvent::Progress {
                    processed: index + 1,
                    total,
                });
            }
        }
        self.save_batch(&mut batch)?;
        Ok(())
    }

    fn save_batch(&mut self, batch: &mut Vec<IndexedFile>) -> Result<(), CommandError> {
        let guard = lock(&self.store)?;
        guard.save_indexed_files(batch).map_err(persistence)?;
        batch.clear();
        let excluded = std::mem::take(&mut self.not_text);
        guard
            .project_index()
            .upsert_exclusions(&self.workspace, &excluded, None)
            .map_err(persistence)?;
        self.runs.save(&guard)
    }

    /// Analyses one file. Returns what to save, or nothing for a file that did not change.
    fn analyse_file(&mut self, root: &Path, path: &str) -> Option<IndexedFile> {
        let previous = self.previous.remove(path);
        let current = previous.filter(|file| {
            file.parser_version.as_deref() == Some(SCANNER_VERSION)
                && file.state != ProjectIndexFileState::Failed
        });
        let content = match read_file(root, path) {
            Some(opened) => match &current {
                Some(file) if opened.stamp.matches(file) => {
                    self.count(file);
                    return None;
                }
                _ => opened.read(),
            },
            None => Content::Unreadable,
        };
        let mut file = self.file_of(path, &content);
        if let Some(known) = current.filter(|known| {
            known.analyzed_hash.is_some() && known.analyzed_hash == file.analyzed_hash
        }) {
            file.state = known.state;
            file.excluded = known.excluded;
            file.exclusion_reason = known.exclusion_reason;
            file.discovered_at = known.discovered_at;
            file.analyzed_at = known.analyzed_at;
            self.count(&file);
            return Some(IndexedFile::Touched(file));
        }
        self.count(&file);
        let text = match &content {
            Content::Text { text, .. } => text.as_str(),
            _ => "",
        };
        let (symbols, units) = analysis_of(&file, text);
        self.runs.text.lexical_only_units += units.len() as i64;
        Some(IndexedFile::Analysed {
            analysis: PersistedFileAnalysis {
                file,
                symbols,
                imports: Vec::new(),
                exports: Vec::new(),
            },
            units,
        })
    }

    /// Counts a file in the run, and remembers it as the evidence of its language when it is the first one.
    fn count(&mut self, file: &ProjectIndexFile) {
        match file.state {
            ProjectIndexFileState::Failed => {
                self.runs.index.failed_files += 1;
                self.runs.text.failed_files += 1;
            }
            ProjectIndexFileState::Unsupported => self.runs.index.unsupported_files += 1,
            ProjectIndexFileState::Excluded => {
                self.runs.text.excluded_files += 1;
                self.not_text
                    .push(exclusion(file.relative_path.clone(), Exclusion::NotText));
            }
            _ => {}
        }
        if file.classification == DiscoveryFileClassification::Source
            && !file.excluded
            && let Some(hash) = &file.analyzed_hash
        {
            self.languages
                .entry(file_kind(&file.relative_path).language)
                .or_insert_with(|| (file.relative_path.clone(), hash.clone()));
        }
    }

    fn file_of(&self, path: &str, content: &Content) -> ProjectIndexFile {
        let kind = file_kind(path);
        let now = now_iso();
        let (stamp, hash) = match content {
            Content::Text { stamp, hash, .. } | Content::NotText { stamp, hash } => {
                (*stamp, Some(hash.clone()))
            }
            Content::Unreadable => (Stamp::default(), None),
        };
        let state = match content {
            Content::Text { .. } if kind.scan.is_some() => ProjectIndexFileState::Indexed,
            Content::Text { .. } => ProjectIndexFileState::Unsupported,
            Content::NotText { .. } => ProjectIndexFileState::Excluded,
            Content::Unreadable => ProjectIndexFileState::Failed,
        };
        let excluded = state == ProjectIndexFileState::Excluded;
        ProjectIndexFile {
            workspace: self.workspace.clone(),
            relative_path: path.to_string(),
            classification: kind.classification,
            language: kind.language.to_string(),
            extension: kind.extension,
            size: stamp.size,
            mtime_ms: stamp.mtime_ms,
            ctime_ms: stamp.ctime_ms,
            mode: stamp.mode,
            observed_hash: hash.clone(),
            analyzed_hash: hash,
            state,
            excluded,
            exclusion_reason: excluded.then(|| Exclusion::NotText.code().to_string()),
            parser_id: Some(SCANNER_ID.to_string()),
            parser_version: Some(SCANNER_VERSION.to_string()),
            error: (state == ProjectIndexFileState::Failed).then(|| UNREADABLE_FILE.to_string()),
            discovered_at: now.clone(),
            analyzed_at: Some(now),
        }
    }

    /// Replaces the stack: the languages of the files, and what the first manifests name.
    fn save_stack(&mut self, root: &Path, files: &[WindowEntry]) -> Result<(), Stop> {
        let now = now_iso();
        let evidence =
            |category, value: &str, path: &str, hash: &str, line, reason: &str| StackEvidence {
                id: Uuid::new_v4().to_string(),
                workspace: self.workspace.clone(),
                category,
                value: value.to_string(),
                confidence: EVIDENCE_CONFIDENCE,
                source_path: path.to_string(),
                source_hash: hash.to_string(),
                source_line: line,
                reason: reason.to_string(),
                detected_at: now.clone(),
            };
        let mut found: Vec<StackEvidence> = self
            .languages
            .iter()
            .map(|(language, (path, hash))| {
                let category = StackEvidenceCategory::Language;
                evidence(category, language, path, hash, None, "Extensão do arquivo.")
            })
            .collect();
        let manifests = files
            .iter()
            .filter(|file| project_scan::is_manifest(&file.path))
            .take(MAXIMUM_MANIFESTS);
        for manifest in manifests {
            if self.token.is_cancelled() {
                return Err(Stop::Cancelled);
            }
            let Some(Content::Text { text, hash, .. }) =
                read_file(root, &manifest.path).map(Opened::read)
            else {
                continue;
            };
            for item in project_scan::manifest_stack(&manifest.path, &text) {
                let (path, line) = (&manifest.path, Some(item.line));
                let reason = "Citado no manifesto.";
                found.push(evidence(
                    item.category,
                    item.value,
                    path,
                    &hash,
                    line,
                    reason,
                ));
            }
        }
        lock(&self.store)?
            .project_index()
            .replace_stack_evidence(&self.workspace, &found)
            .map_err(persistence)?;
        Ok(())
    }
}

/// The files of a walk to read, and the ones left out with the reason of each. The rules are the chat context's, with the
/// index's own sizes.
pub(crate) fn candidates(walk: Walk) -> (Vec<WindowEntry>, Vec<DiscoveryExclusion>) {
    let mut files = Vec::new();
    let mut exclusions: Vec<DiscoveryExclusion> = walk
        .ignored_paths
        .into_iter()
        .map(|path| exclusion(path, Exclusion::Ignored))
        .collect();
    let mut total = 0;
    for entry in walk.entries {
        let reason = if entry.blocked && context::is_potentially_sensitive_path(&entry.path) {
            Some(Exclusion::Sensitive)
        } else if entry.blocked {
            Some(Exclusion::Ignored)
        } else if let Some(kind) = context::skipped_kind(&entry.path) {
            Some(kind)
        } else if entry.bytes > MAXIMUM_FILE_BYTES {
            Some(Exclusion::TooLarge)
        } else if total + entry.bytes > MAXIMUM_TOTAL_BYTES {
            Some(Exclusion::OverBudget)
        } else {
            None
        };
        match reason {
            Some(reason) => exclusions.push(exclusion(entry.path, reason)),
            None => {
                total += entry.bytes;
                files.push(entry);
            }
        }
    }
    (files, exclusions)
}

fn exclusion(relative_path: String, reason: Exclusion) -> DiscoveryExclusion {
    DiscoveryExclusion {
        relative_path,
        reason: reason.code().to_string(),
    }
}

/// The size, the times and the mode of a file, which say whether it may have changed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Stamp {
    size: i64,
    mtime_ms: f64,
    ctime_ms: f64,
    mode: i64,
}

impl Stamp {
    fn of(metadata: &fs::Metadata) -> Self {
        let mtime_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0.0, |duration| duration.as_secs_f64() * 1000.0);
        let (ctime_ms, mode) = change_time_and_mode(metadata);
        Self {
            size: metadata.len() as i64,
            mtime_ms,
            ctime_ms,
            mode,
        }
    }

    fn matches(&self, file: &ProjectIndexFile) -> bool {
        self.size == file.size
            && self.mtime_ms == file.mtime_ms
            && self.ctime_ms == file.ctime_ms
            && self.mode == file.mode
    }
}

#[cfg(unix)]
fn change_time_and_mode(metadata: &fs::Metadata) -> (f64, i64) {
    use std::os::unix::fs::MetadataExt;
    let milliseconds = metadata.ctime() as f64 * 1000.0 + metadata.ctime_nsec() as f64 / 1e6;
    (milliseconds.max(0.0), i64::from(metadata.mode()))
}

#[cfg(not(unix))]
fn change_time_and_mode(_: &fs::Metadata) -> (f64, i64) {
    (0.0, 0)
}

/// A project file that passed the path rules and is open, but not read.
struct Opened {
    file: fs::File,
    stamp: Stamp,
}

enum Content {
    Text {
        stamp: Stamp,
        hash: String,
        text: String,
    },
    NotText {
        stamp: Stamp,
        hash: String,
    },
    Unreadable,
}

/// Opens a project file with the rules of the chat's context: a path that may be sent, no link on the way, nothing outside
/// the project, a regular file.
fn read_file(root: &Path, path: &str) -> Option<Opened> {
    if !is_sendable_path(path) {
        return None;
    }
    let names = check_relative_path(path).ok()?;
    let target = resolve_target(root, &names).ok()?;
    if !fs::symlink_metadata(&target).ok()?.is_file() {
        return None;
    }
    let file = fs::File::open(&target).ok()?;
    let stamp = Stamp::of(&file.metadata().ok()?);
    Some(Opened { file, stamp })
}

impl Opened {
    /// Reads the file within its cap. A file that grew past it since the walk is not read whole, so it is not used.
    fn read(self) -> Content {
        let mut bytes = Vec::new();
        let read = self
            .file
            .take(MAXIMUM_FILE_BYTES + 1)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 > MAXIMUM_FILE_BYTES {
            return Content::Unreadable;
        }
        let hash = sha256_hex(&bytes);
        let stamp = self.stamp;
        match String::from_utf8(bytes) {
            Ok(text) if !text.contains('\0') => Content::Text { stamp, hash, text },
            _ => Content::NotText { stamp, hash },
        }
    }
}

/// The symbols and the text units of a file.
fn analysis_of(
    file: &ProjectIndexFile,
    text: &str,
) -> (Vec<ProjectSymbol>, Vec<PersistedSemanticUnit>) {
    let Some(hash) = file.analyzed_hash.as_deref() else {
        return (Vec::new(), Vec::new());
    };
    let symbols = file_kind(&file.relative_path)
        .scan
        .map(|language| symbol_scan::scan(language, text))
        .unwrap_or_default()
        .into_iter()
        .map(|symbol| ProjectSymbol {
            id: Uuid::new_v4().to_string(),
            workspace: file.workspace.clone(),
            relative_path: file.relative_path.clone(),
            analyzed_hash: hash.to_string(),
            kind: symbol.kind,
            qualified_name: symbol
                .scope
                .as_ref()
                .map(|scope| format!("{scope}.{}", symbol.name)),
            name: symbol.name,
            scope: symbol.scope,
            signature: Some(symbol.signature),
            location: SymbolLocation {
                start_line: symbol.line,
                start_column: symbol.start_column,
                end_line: symbol.line,
                end_column: symbol.end_column,
            },
            exported: symbol.exported,
            parser_id: SCANNER_ID.to_string(),
            parser_version: SCANNER_VERSION.to_string(),
        })
        .collect();
    let units = project_scan::text_units(text)
        .into_iter()
        .map(|unit| unit_of(file, hash, unit))
        .collect();
    (symbols, units)
}

/// A text unit as it is stored: for the lexical search only, so it has no embedding.
fn unit_of(
    file: &ProjectIndexFile,
    source_hash: &str,
    unit: project_scan::TextUnit,
) -> PersistedSemanticUnit {
    let kind = if file.classification == DiscoveryFileClassification::Configuration {
        SemanticUnitKind::Configuration
    } else {
        SemanticUnitKind::Text
    };
    PersistedSemanticUnit {
        unit: SemanticUnit {
            id: Uuid::new_v4().to_string(),
            workspace: file.workspace.clone(),
            relative_path: file.relative_path.clone(),
            kind,
            language: Some(file.language.clone()),
            symbol_id: None,
            symbol_name: None,
            location: SemanticUnitLocation {
                start_line: unit.start_line,
                start_column: 1,
                end_line: unit.end_line,
                end_column: unit.end_column,
                start_offset: None,
                end_offset: None,
            },
            source_hash: source_hash.to_string(),
            chunk_hash: sha256_hex(unit.text.as_bytes()),
            normalized_text: unit.text,
            chunk_strategy_version: SCANNER_VERSION.to_string(),
            embedding_space: None,
            status: SemanticUnitStatus::LexicalOnly,
            error: None,
            created_at: file.discovered_at.clone(),
            updated_at: file.discovered_at.clone(),
            indexed_at: None,
        },
        embedding: None,
    }
}

/// The SHA-256 of some bytes, in lower-case hexadecimal, from the ring provider that already serves the TLS client.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256;
    let rustls::SupportedCipherSuite::Tls13(suite) = TLS13_AES_128_GCM_SHA256 else {
        unreachable!("the suite is a TLS 1.3 one");
    };
    let digest = suite.common.hash_provider.hash(bytes);
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The summary of the index of an authorized project.
pub fn overview(
    store: &Store,
    blocked: &[PathBuf],
    workspace: &str,
    running: bool,
) -> Result<IndexOverview, CommandError> {
    services::authorized_workspace(store, blocked, workspace)?;
    overview_of(store, workspace, running)
}

fn overview_of(
    store: &Store,
    workspace: &str,
    running: bool,
) -> Result<IndexOverview, CommandError> {
    let index = store.project_index();
    let summary = index.summary(workspace).map_err(persistence)?;
    let counts = |rows: Vec<(String, i64)>| {
        rows.into_iter()
            .map(|(name, files)| NamedCount { name, files })
            .collect()
    };
    let failures = index
        .failed_files(workspace, MAXIMUM_LISTED_FAILURES)
        .map_err(persistence)?
        .into_iter()
        .map(|file| IndexFailure {
            path: file.relative_path,
            message: file.error.unwrap_or_else(|| UNREADABLE_FILE.to_string()),
        })
        .collect();
    Ok(IndexOverview {
        running,
        last_run: summary.latest_run.map(|run| IndexRunSummary {
            status: run.status,
            started_at: run.started_at,
            completed_at: run.completed_at,
            note: run.error,
        }),
        files: summary.indexed_files + summary.unsupported_files,
        symbols: summary.symbols,
        languages: counts(index.language_counts(workspace).map_err(persistence)?),
        stack: summary.stack.map(|stack| stack.stack).unwrap_or_default(),
        excluded: counts(index.exclusion_counts(workspace).map_err(persistence)?),
        failed_files: summary.failed_files,
        failures,
    })
}

/// Searches the index of an authorized project: symbols whose name has the text, and lines whose words match it. A path the
/// rules refuse today is never returned, whatever an older index holds.
pub fn search(
    store: &Store,
    blocked: &[PathBuf],
    request: &IndexSearchRequest,
) -> Result<IndexSearchResults, CommandError> {
    let query = request.checked_query().ok_or(CommandError::InvalidInput)?;
    let workspace = request.workspace.as_str();
    services::authorized_workspace(store, blocked, workspace)?;
    let mut symbols = store
        .project_index()
        .list_symbols(workspace, query, Some(MAX_QUERY_RESULTS as usize))
        .map_err(persistence)?;
    symbols.retain(|symbol| is_allowed(&symbol.relative_path));
    // The whole name first, then the names that start with the text. The order by path stays within each group.
    let lower = query.to_lowercase();
    symbols.sort_by_key(|symbol| {
        let name = symbol.name.to_lowercase();
        (name != lower, !name.starts_with(&lower))
    });
    let mut texts = store
        .semantic_index()
        .search_lexical(
            workspace,
            query,
            &SemanticSearchFilters::default(),
            Some(MAXIMUM_RESULTS + 1),
        )
        .map_err(persistence)?;
    texts.retain(|item| is_allowed(&item.unit.relative_path));
    Ok(IndexSearchResults {
        more_symbols: symbols.len() > MAXIMUM_RESULTS,
        symbols: symbols
            .into_iter()
            .take(MAXIMUM_RESULTS)
            .map(|symbol| SymbolHit {
                path: symbol.relative_path,
                line: symbol.location.start_line,
                kind: symbol.kind,
                name: symbol.qualified_name.unwrap_or(symbol.name),
                signature: symbol.signature.unwrap_or_default(),
            })
            .collect(),
        more_texts: texts.len() > MAXIMUM_RESULTS,
        texts: texts
            .into_iter()
            .take(MAXIMUM_RESULTS)
            .map(|item| {
                let (offset, excerpt) = project_scan::locate(&item.unit.normalized_text, query);
                TextHit {
                    path: item.unit.relative_path,
                    line: item.unit.location.start_line + offset,
                    excerpt,
                }
            })
            .collect(),
    })
}

pub(crate) fn is_allowed(path: &str) -> bool {
    is_sendable_path(path) && check_relative_path(path).is_ok()
}

pub(crate) fn persistence(_: lume_db::Error) -> CommandError {
    CommandError::Persistence
}

pub(crate) fn lock(store: &Mutex<Store>) -> Result<MutexGuard<'_, Store>, CommandError> {
    store.lock().map_err(|_| CommandError::Internal)
}

/// Now, in the form the store keeps: UTC with milliseconds.
pub(crate) fn now_iso() -> String {
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
    );
    time::OffsetDateTime::now_utc()
        .format(format)
        .unwrap_or_default()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or(Err(CommandError::Internal))
}

/// The summary of a project's index. The argument is `{ workspace }`.
#[tauri::command]
pub async fn project_index_summary(
    state: State<'_, Persistence>,
    control: State<'_, Arc<IndexControl>>,
    input: serde_json::Value,
) -> Result<IndexOverview, CommandError> {
    let request: IndexRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    let running = control.is_running(&request.workspace);
    blocking(move || {
        overview(
            &*lock(&store)?,
            &default_blocked_roots(),
            &request.workspace,
            running,
        )
    })
    .await
}

/// Starts a run. The argument is `{ input: { workspace }, onEvent }`. The command replies when the run is recorded as
/// started, or refuses before anything of the project is read; the channel then carries the progress and one last event.
#[tauri::command]
pub async fn project_index_start(
    state: State<'_, Persistence>,
    control: State<'_, Arc<IndexControl>>,
    input: serde_json::Value,
    on_event: Channel<IndexEvent>,
) -> Result<(), CommandError> {
    let request: IndexRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let token = control.begin(&request.workspace)?;
    let store = Arc::clone(&state.store);
    let job =
        blocking(move || prepare(&store, &default_blocked_roots(), &request.workspace, token))
            .await?;
    tauri::async_runtime::spawn(async move {
        let progress = on_event.clone();
        let last = blocking(move || {
            Ok(job.run(&mut |event| {
                let _ = progress.send(event);
            }))
        })
        .await
        .unwrap_or_else(|error| IndexEvent::Failed {
            message: error.message().to_string(),
        });
        let _ = on_event.send(last);
    });
    Ok(())
}

/// Asks the run that is going on to stop. The channel of the run says when it did. A cancel with no run is not an error.
#[tauri::command]
pub fn project_index_cancel(control: State<'_, Arc<IndexControl>>) {
    control.cancel();
}

/// Searches the index of a project. The argument is `{ workspace, query }`.
#[tauri::command]
pub async fn project_index_search(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<IndexSearchResults, CommandError> {
    let request: IndexSearchRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    blocking(move || search(&*lock(&store)?, &default_blocked_roots(), &request)).await
}
