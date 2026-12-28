//! The files a provider call carries: the project tree (names and sizes, no content) and the text of the chosen files.
//!
//! The tree is walked from the project folder without following a symbolic link. It skips the ignored folders and what the
//! project's `.gitignore` files ignore (the walk does not enter an ignored folder), and stops at `MAXIMUM_TREE_ENTRIES`
//! files. A sensitive file is listed for the window as blocked, and is never sent, not even by name.
//!
//! Without a choice of the person, the context is automatic: every file that may be sent, less generated and binary
//! files, in the order of `context::prioritize`, until the budget of the model is spent (`context::budget_bytes`: 60% of
//! its context, never more than 2 MiB, less the tree). The person's choice ("Escolher arquivos") is kept per project in
//! the settings, under the hidden `maintenance.` prefix, and stays the project's context until "Automático" clears it; it
//! passes the same budget. Files are read with the path rules of a proposed change (`resolve_target`), within
//! `MAXIMUM_FILE_BYTES` and as UTF-8 text.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lume_core::agent::AgentMode;
use lume_core::ai::catalog::CatalogModel;
use lume_core::ai::context::{
    self, ContextFile, Exclusion, ProjectFile, TreeEntry, is_sendable_path,
};
use lume_core::ai::gitignore::IgnoreRules;
use lume_core::ai::local::Destination;
use lume_core::file_change::check_relative_path;
use lume_core::limits::provider_context::{
    DEFAULT_MODEL_CONTEXT_TOKENS, MAXIMUM_FILE_BYTES, MAXIMUM_IGNORE_FILE_BYTES,
    MAXIMUM_LISTED_EXCLUSIONS, MAXIMUM_SELECTED_FILES, MAXIMUM_TREE_ENTRIES,
};
use lume_core::undo::is_retained_name;
use lume_db::store::Store;
use serde::{Deserialize, Serialize};

use crate::error::CommandError;
use crate::file_changes::{read_base, resolve_target};
use crate::services;

const SELECTION_PREFIX: &str = "maintenance.context.";
const IGNORE_FILE: &str = ".gitignore";

/// The request of the tree. `agents` are the agents that would answer (one to three); their models set the budget.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TreeRequest {
    pub workspace: String,
    #[serde(default)]
    pub agents: Vec<AgentMode>,
}

/// The request that keeps a choice of files. `paths: null` goes back to the automatic context.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SelectionRequest {
    pub workspace: String,
    pub paths: Option<Vec<String>>,
    #[serde(default)]
    pub agents: Vec<AgentMode>,
}

/// The agents of a request: the ones given, or Revisão alone. A list that is too long or repeats an agent is refused.
pub fn agents_of(agents: &[AgentMode]) -> Result<Vec<AgentMode>, CommandError> {
    if agents.is_empty() {
        return Ok(vec![AgentMode::Review]);
    }
    lume_core::agents::agent_set(agents).map_err(|_| CommandError::InvalidInput)
}

/// One file of the tree as the window lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowEntry {
    pub path: String,
    pub bytes: u64,
    /// A sensitive or ignored file: shown, never chosen, never sent.
    pub blocked: bool,
    /// Seconds since the epoch of the last change, for the automatic order. Not sent to the window.
    #[serde(skip)]
    pub modified: u64,
}

/// The project as the walk found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk {
    pub entries: Vec<WindowEntry>,
    /// Whether the project has more files than the tree lists.
    pub truncated: bool,
    /// How many files and folders the `.gitignore` files and the ignored folders left out. They are not listed.
    pub ignored: usize,
    /// The paths of the first of them, at most as many as the entries.
    pub ignored_paths: Vec<String>,
}

/// The size the context is fitted to: the context window of the smallest model among the agents, and how many agents
/// answer, each with the same files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizing {
    pub model_tokens: u64,
    /// Whether every model's window was known; otherwise the default of 32k tokens stood in for the unknown ones.
    pub known: bool,
    pub agents: usize,
}

impl Default for Sizing {
    fn default() -> Self {
        Self {
            model_tokens: DEFAULT_MODEL_CONTEXT_TOKENS,
            known: false,
            agents: 1,
        }
    }
}

impl Sizing {
    /// The sizing for the agents' models, from the model list when it is at hand. An unknown model counts as 32k tokens.
    pub fn of(models: &[String], catalog: Option<&[CatalogModel]>, agents: usize) -> Self {
        let mut sizing = Self {
            agents: agents.max(1),
            ..Self::default()
        };
        let windows: Vec<Option<u64>> = models
            .iter()
            .map(|model| {
                catalog?
                    .iter()
                    .find(|entry| &entry.id == model)
                    .and_then(|entry| entry.context_length)
                    .filter(|tokens| *tokens > 0)
            })
            .collect();
        if windows.is_empty() {
            return sizing;
        }
        sizing.known = windows.iter().all(Option::is_some);
        sizing.model_tokens = windows
            .iter()
            .map(|window| window.unwrap_or(DEFAULT_MODEL_CONTEXT_TOKENS))
            .min()
            .unwrap_or(DEFAULT_MODEL_CONTEXT_TOKENS);
        sizing
    }
}

/// A file left out of the context, with the reason the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub path: String,
    pub reason: &'static str,
}

/// How many files each rule left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exclusions {
    /// Sensitive names (`.env`, keys, certificates, credentials): never sent.
    pub sensitive: usize,
    /// Files and folders the `.gitignore` files or the dependency and build folders leave out.
    pub ignored: usize,
    /// Lock files, minified, maps and generated files.
    pub generated: usize,
    /// Images, fonts, archives and other binaries.
    pub binary: usize,
    /// Files over the per-file cap.
    pub too_large: usize,
    /// Files that did not fit the budget.
    pub over_budget: usize,
}

/// What a call of the project would carry, and why the rest stays out. Paths and counts only, no content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPlan {
    /// The files that go, in the order they are sent.
    pub included: Vec<String>,
    pub bytes: u64,
    /// The estimate of tokens of the files and the tree, at four bytes per token.
    pub tokens: u64,
    pub tree_tokens: u64,
    /// The context window the plan is fitted to, and whether it was known.
    pub model_tokens: u64,
    pub model_known: bool,
    /// The tokens the files may take: 60% of the window, at most 2 MiB, less the tree.
    pub budget_tokens: u64,
    /// How many agents receive the same context.
    pub agents: usize,
    /// The files left out, at most `MAXIMUM_LISTED_EXCLUSIONS`, with `left_out_total` the full count.
    pub left_out: Vec<LeftOut>,
    pub left_out_total: usize,
    pub exclusions: Exclusions,
}

/// The tree and the choice of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextTree {
    pub entries: Vec<WindowEntry>,
    /// Whether the project has more files than the tree lists.
    pub truncated: bool,
    /// The files that go: the plan's.
    pub selected: Vec<String>,
    /// Whether the choice is the person's, not the automatic one.
    pub custom: bool,
    pub plan: ContextPlan,
    /// Where a question of these agents goes, which the window names.
    pub destination: Destination,
}

/// What one call carries.
pub struct Gathered {
    pub files: Vec<(String, String)>,
    pub tree: String,
}

impl Gathered {
    pub fn sent_paths(&self) -> Vec<String> {
        self.files.iter().map(|(path, _)| path.clone()).collect()
    }
}

/// Walks the project: files only, in name order, folder by folder, no link followed, ignored folders and what the
/// `.gitignore` files ignore skipped.
pub fn walk(root: &Path) -> Result<Walk, CommandError> {
    let walked = walk_within(root, MAXIMUM_TREE_ENTRIES, &|| false)?;
    walked.ok_or(CommandError::Internal)
}

/// Walks the project as [`walk`] does, up to `maximum` files. `stopped` is asked before each folder; once it is true, the
/// walk ends with nothing.
pub fn walk_within(
    root: &Path,
    maximum: usize,
    stopped: &dyn Fn() -> bool,
) -> Result<Option<Walk>, CommandError> {
    let mut entries = Vec::new();
    let mut ignored_paths = Vec::new();
    let mut folders = vec![String::new()];
    let mut truncated = false;
    let mut ignored = 0;
    let mut rules = IgnoreRules::default();
    while let Some(folder) = folders.pop() {
        if stopped() {
            return Ok(None);
        }
        let directory = if folder.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&folder)
        };
        let Ok(read) = fs::read_dir(&directory) else {
            if folder.is_empty() {
                return Err(CommandError::UnknownWorkspace);
            }
            continue;
        };
        if let Some(text) = read_ignore_file(&directory.join(IGNORE_FILE)) {
            rules.add(&folder, &text);
        }
        let mut names: Vec<(String, fs::Metadata)> = read
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let metadata = entry.path().symlink_metadata().ok()?;
                Some((name, metadata))
            })
            .collect();
        names.sort_by(|left, right| left.0.cmp(&right.0));
        let mut subfolders = Vec::new();
        for (name, metadata) in names {
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            // What a protected undo moved aside is not part of the project: it is neither listed nor counted.
            let retained = path.rsplit('/').next().is_some_and(is_retained_name);
            if metadata.file_type().is_symlink() || retained {
                continue;
            }
            if metadata.is_dir() {
                if context::is_ignored_relative_path(&path) || rules.is_ignored(&path, true) {
                    ignored += 1;
                    if ignored_paths.len() < maximum {
                        ignored_paths.push(path);
                    }
                } else {
                    subfolders.push(path);
                }
            } else if metadata.is_file() {
                if rules.is_ignored(&path, false) {
                    ignored += 1;
                    if ignored_paths.len() < maximum {
                        ignored_paths.push(path);
                    }
                    continue;
                }
                if entries.len() >= maximum {
                    truncated = true;
                    break;
                }
                let blocked = !is_sendable_path(&path) || check_relative_path(&path).is_err();
                let modified = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_secs());
                entries.push(WindowEntry {
                    path,
                    bytes: metadata.len(),
                    blocked,
                    modified,
                });
            }
        }
        if truncated {
            break;
        }
        // The stack takes the last folder first, so the folders are pushed in reverse to be walked in name order.
        folders.extend(subfolders.into_iter().rev());
    }
    Ok(Some(Walk {
        entries,
        truncated,
        ignored,
        ignored_paths,
    }))
}

/// The text of a `.gitignore`: a regular file within its cap, read without following a link. Anything else is not read.
fn read_ignore_file(path: &Path) -> Option<String> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAXIMUM_IGNORE_FILE_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn setting_of(workspace: &str) -> String {
    format!("{SELECTION_PREFIX}{workspace}")
}

fn saved_selection(store: &Store, workspace: &str) -> Result<Option<Vec<String>>, CommandError> {
    let saved = store
        .settings()
        .value(&setting_of(workspace))
        .map_err(|_| CommandError::Persistence)?;
    Ok(saved
        .filter(|text| !text.is_empty())
        .and_then(|text| serde_json::from_str(&text).ok()))
}

/// The tree text a call carries: every file that may be sent, names and sizes.
fn tree_text_of(entries: &[WindowEntry]) -> String {
    let tree_entries: Vec<TreeEntry> = entries
        .iter()
        .filter(|entry| !entry.blocked)
        .map(|entry| TreeEntry {
            path: entry.path.clone(),
            bytes: entry.bytes,
        })
        .collect();
    context::tree_text(&tree_entries)
}

fn reason_of(exclusion: Exclusion) -> &'static str {
    exclusion.code()
}

/// The plan of a project: the person's choice when there is one (`saved`), otherwise the automatic context.
pub fn plan(walk: &Walk, saved: Option<&[String]>, question: &str, sizing: Sizing) -> ContextPlan {
    let tree_bytes = tree_text_of(&walk.entries).len() as u64;
    let budget = context::budget_bytes(Some(sizing.model_tokens), tree_bytes);
    let mut exclusions = Exclusions {
        ignored: walk.ignored,
        ..Exclusions::default()
    };
    let mut left_out: Vec<(String, Exclusion)> = Vec::new();
    let candidates: Vec<ContextFile> = match saved {
        Some(paths) => paths
            .iter()
            .filter_map(|path| {
                walk.entries
                    .iter()
                    .find(|entry| &entry.path == path && !entry.blocked)
                    .map(|entry| ContextFile {
                        relative_path: entry.path.clone(),
                        bytes: entry.bytes,
                    })
            })
            .collect(),
        None => {
            let mut files = Vec::new();
            for entry in &walk.entries {
                if entry.blocked {
                    if context::is_potentially_sensitive_path(&entry.path) {
                        left_out.push((entry.path.clone(), Exclusion::Sensitive));
                    } else {
                        left_out.push((entry.path.clone(), Exclusion::Ignored));
                    }
                    continue;
                }
                if let Some(kind) = context::skipped_kind(&entry.path) {
                    left_out.push((entry.path.clone(), kind));
                    continue;
                }
                files.push(ProjectFile {
                    path: entry.path.clone(),
                    bytes: entry.bytes,
                    modified: entry.modified,
                });
            }
            context::prioritize(&files, question)
        }
    };
    let selection = context::select(&candidates, budget);
    left_out.extend(selection.excluded);
    for (_, reason) in &left_out {
        match reason {
            Exclusion::Sensitive => exclusions.sensitive += 1,
            Exclusion::Ignored | Exclusion::OutsideProject => exclusions.ignored += 1,
            Exclusion::Generated => exclusions.generated += 1,
            Exclusion::Binary | Exclusion::NotText => exclusions.binary += 1,
            Exclusion::TooLarge => exclusions.too_large += 1,
            Exclusion::OverBudget => exclusions.over_budget += 1,
        }
    }
    let left_out_total = left_out.len();
    ContextPlan {
        tokens: context::estimate_tokens(selection.bytes + tree_bytes),
        tree_tokens: context::estimate_tokens(tree_bytes),
        bytes: selection.bytes,
        included: selection.included,
        model_tokens: sizing.model_tokens,
        model_known: sizing.known,
        budget_tokens: context::estimate_tokens(budget),
        agents: sizing.agents,
        left_out: left_out
            .into_iter()
            .take(MAXIMUM_LISTED_EXCLUSIONS)
            .map(|(path, reason)| LeftOut {
                path,
                reason: reason_of(reason),
            })
            .collect(),
        left_out_total,
        exclusions,
    }
}

fn tree_of(store: &Store, workspace: &str, sizing: Sizing) -> Result<ContextTree, CommandError> {
    let walk = walk(Path::new(workspace))?;
    let saved = saved_selection(store, workspace)?;
    let plan = plan(&walk, saved.as_deref(), "", sizing);
    Ok(ContextTree {
        selected: plan.included.clone(),
        custom: saved.is_some(),
        entries: walk.entries,
        truncated: walk.truncated,
        plan,
        destination: Destination::default(),
    })
}

/// The tree, the choice and the plan of an authorized project.
pub fn tree(
    store: &Store,
    blocked: &[PathBuf],
    workspace: &str,
    sizing: Sizing,
) -> Result<ContextTree, CommandError> {
    services::authorized_workspace(store, blocked, workspace)?;
    tree_of(store, workspace, sizing)
}

/// Keeps the choice of files of a project, or goes back to the automatic context. Every path must be a project path that
/// may be sent; a list with any other path is refused whole.
pub fn set_selection(
    store: &Store,
    blocked: &[PathBuf],
    request: &SelectionRequest,
    sizing: Sizing,
) -> Result<ContextTree, CommandError> {
    services::authorized_workspace(store, blocked, &request.workspace)?;
    let value = match &request.paths {
        None => String::new(),
        Some(paths) => {
            if paths.len() > MAXIMUM_SELECTED_FILES
                || paths
                    .iter()
                    .any(|path| !is_sendable_path(path) || check_relative_path(path).is_err())
            {
                return Err(CommandError::InvalidInput);
            }
            let mut unique: Vec<&String> = Vec::new();
            for path in paths {
                if !unique.contains(&path) {
                    unique.push(path);
                }
            }
            serde_json::to_string(&unique).map_err(|_| CommandError::Internal)?
        }
    };
    let values = BTreeMap::from([(setting_of(&request.workspace), value)]);
    store
        .settings()
        .set(&values)
        .map_err(|_| CommandError::Persistence)?;
    tree_of(store, &request.workspace, sizing)
}

/// What a call of an authorized project carries: the planned files read as text, in plan order, and the tree of the files
/// that may be sent. `question` raises the files it names in the automatic order. A file that cannot be read within the
/// rules at the time it is read is left out.
pub fn gather(
    store: &Store,
    blocked: &[PathBuf],
    workspace: &str,
    question: &str,
    sizing: Sizing,
) -> Result<Gathered, CommandError> {
    services::authorized_workspace(store, blocked, workspace)?;
    let walk = walk(Path::new(workspace))?;
    let saved = saved_selection(store, workspace)?;
    let plan = plan(&walk, saved.as_deref(), question, sizing);
    let root = Path::new(workspace);
    let files = plan
        .included
        .iter()
        .filter_map(|path| Some((path.clone(), read_context_text(root, path)?)))
        .collect();
    Ok(Gathered {
        files,
        tree: tree_text_of(&walk.entries),
    })
}

/// The text of a project file for the context: a project path that may be sent, no link on the way, nothing outside the
/// project, a regular file of at most `MAXIMUM_FILE_BYTES`, UTF-8 text.
pub fn read_context_text(root: &Path, path: &str) -> Option<String> {
    if !is_sendable_path(path) {
        return None;
    }
    let names = check_relative_path(path).ok()?;
    let target = resolve_target(root, &names).ok()?;
    let metadata = fs::symlink_metadata(&target).ok()?;
    if !metadata.is_file() || metadata.len() > MAXIMUM_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(&target)
        .ok()?
        .take(MAXIMUM_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAXIMUM_FILE_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The text of a project file, read with the rules of a proposed change: a project path that may be sent, no link on the
/// way, nothing outside the project, text within the per-file cap of a change. The evidence checks use it.
pub fn read_project_text(root: &Path, path: &str) -> Option<String> {
    if !is_sendable_path(path) {
        return None;
    }
    let names = check_relative_path(path).ok()?;
    let target = resolve_target(root, &names).ok()?;
    read_base(&target).ok().flatten()
}
