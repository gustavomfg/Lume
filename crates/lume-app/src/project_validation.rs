//! "Validar": the checks of a project, run one at a time after the person confirmed the exact command.
//!
//! The window sends a project and the identifier of a check. The project must be authorized, and the check must be one its
//! manifests offer now. The command comes from the fixed list of `lume_core::validation_checks`, and
//! `validation_process` starts it. Nothing else starts a run: no answer of a model, no suggestion, no agent and no timer.
//!
//! A run is recorded before its process starts and again when it ends. The store is free in between. A run that the end of
//! the application cut is recorded as failed when the store opens again (`operation_recovery`); it is never repeated.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lume_core::limits::validation_run::{LISTED_RUNS, MAXIMUM_MANIFEST_BYTES, TIME_LIMIT_MINUTES};
use lume_core::validation_checks::{
    CheckId, CheckView, InterruptedKind, InterruptedReport, InterruptedView, RunningCheck,
    ValidationEvent, ValidationOverview, ValidationRequest, ValidationStartRequest, offered_checks,
};
use lume_core::validation_run::{ValidationRun, ValidationRunStatus};
use lume_db::store::Store;
use tauri::State;
use tauri::ipc::Channel;
use uuid::Uuid;

use crate::bootstrap::Persistence;
use crate::commands::blocking;
use crate::error::CommandError;
use crate::file_changes::resolve_target;
use crate::project_index::{lock, now_iso, persistence};
use crate::services;
use crate::validation_process::{self, Ending, Outcome, Plan, SUPPORTED, Toolbox};
use crate::workspace_scope::default_blocked_roots;

const NOT_STARTED: &str = "O comando não pôde ser iniciado ou acompanhado.";
const ENDED_WITH_FAILURE: &str = "O comando terminou com falha.";
const ENDED_BY_SIGNAL: &str = "O comando foi encerrado por um sinal do sistema.";

/// The run that is going on, if any, and the moment this start of the application began.
#[derive(Default)]
pub struct ValidationControl {
    state: Mutex<ControlState>,
    ended: Condvar,
    started_at: String,
}

#[derive(Default)]
struct ControlState {
    running: Option<Running>,
    /// Set when the application ends: no other run starts.
    closed: bool,
}

struct Running {
    workspace: String,
    check: CheckId,
    cancelled: Arc<AtomicBool>,
}

/// The right to run. The next run may start once it is dropped.
pub struct RunToken {
    control: Arc<ValidationControl>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for RunToken {
    fn drop(&mut self) {
        self.control.lock().running = None;
        self.control.ended.notify_all();
    }
}

impl ValidationControl {
    /// The control of a new start of the application. It is made before the store opens, so that what the store finds
    /// interrupted is later than it.
    pub fn starting_now() -> Self {
        Self {
            started_at: now_iso(),
            ..Self::default()
        }
    }

    /// Takes the right to run, unless a check of any project is running or the application is ending.
    pub fn begin(
        self: &Arc<Self>,
        workspace: &str,
        check: CheckId,
    ) -> Result<RunToken, CommandError> {
        let mut state = self.lock();
        if state.closed || state.running.is_some() {
            return Err(CommandError::ValidationBusy);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        state.running = Some(Running {
            workspace: workspace.to_string(),
            check,
            cancelled: Arc::clone(&cancelled),
        });
        Ok(RunToken {
            control: Arc::clone(self),
            cancelled,
        })
    }

    /// Asks the run to stop. Its process group is ended, and only then is it recorded as cancelled.
    pub fn cancel(&self) {
        if let Some(running) = &self.lock().running {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }

    /// Stops the run of a project that leaves Lume.
    pub fn cancel_project(&self, workspace: &str) {
        if let Some(running) = &self.lock().running
            && running.workspace == workspace
        {
            running.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.lock().running.is_some()
    }

    /// Ends the run because the application ends, and waits until its processes are gone and it is recorded.
    pub fn shut_down(&self, patience: Duration) {
        self.lock().closed = true;
        self.cancel();
        let until = Instant::now() + patience;
        let mut state = self.lock();
        while state.running.is_some() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self
                .ended
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn running_for(&self, workspace: &str) -> Option<RunningCheck> {
        self.lock().running.as_ref().map(|running| RunningCheck {
            check: running.check,
            this_project: running.workspace == workspace,
        })
    }

    fn lock(&self) -> MutexGuard<'_, ControlState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The text of a manifest in the root of the project. A link, a file over the limit or one that is not text is none.
fn read_manifest(root: &Path, name: &str) -> Option<String> {
    let target = resolve_target(root, &[name.to_string()]).ok()?;
    if !fs::symlink_metadata(&target).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(&target)
        .ok()?
        .take(MAXIMUM_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAXIMUM_MANIFEST_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn canonical_root(workspace: &str) -> Result<PathBuf, CommandError> {
    fs::canonicalize(workspace).map_err(|_| CommandError::UnknownWorkspace)
}

/// The checks, the run that is going on and the latest runs of an authorized project. Nothing of the project runs.
pub fn overview(
    store: &Mutex<Store>,
    blocked: &[PathBuf],
    control: &ValidationControl,
    tools: &Toolbox,
    workspace: &str,
) -> Result<ValidationOverview, CommandError> {
    let runs = {
        let guard = lock(store)?;
        services::authorized_workspace(&guard, blocked, workspace)?;
        guard
            .validation_runs()
            .list(workspace, Some(LISTED_RUNS as i64))
            .map_err(persistence)?
    };
    let root = canonical_root(workspace)?;
    let checks = offered_checks(|name| read_manifest(&root, name))
        .into_iter()
        .map(|check| CheckView {
            id: check.id,
            command: check.id.command_line(),
            kind: check.id.kind(),
            script: check.script,
            program_found: tools.find(check.id.program(), &root).is_some(),
        })
        .collect();
    Ok(ValidationOverview {
        supported: SUPPORTED,
        time_limit_minutes: TIME_LIMIT_MINUTES,
        checks,
        running: control.running_for(workspace),
        runs,
    })
}

/// A check that is recorded as started and whose process was not started yet.
pub struct ValidationJob {
    store: Arc<Mutex<Store>>,
    plan: Plan,
    run: ValidationRun,
    token: RunToken,
}

/// Checks the project and the check, and records the start of the run. A refusal starts and records nothing.
pub fn prepare(
    store: &Arc<Mutex<Store>>,
    blocked: &[PathBuf],
    tools: &Toolbox,
    request: &ValidationStartRequest,
    token: RunToken,
) -> Result<ValidationJob, CommandError> {
    if !SUPPORTED {
        return Err(CommandError::ValidationUnsupported);
    }
    let workspace = request.workspace.as_str();
    services::authorized_workspace(&*lock(store)?, blocked, workspace)?;
    let root = canonical_root(workspace)?;
    if !offered_checks(|name| read_manifest(&root, name))
        .iter()
        .any(|check| check.id == request.check)
    {
        return Err(CommandError::CheckUnavailable);
    }
    let plan = tools
        .plan(request.check, &root)
        .ok_or(CommandError::CheckProgramMissing)?;
    let guard = lock(store)?;
    // The store was free while the manifests were read, so the authorization is read again.
    services::authorized_workspace(&guard, blocked, workspace)?;
    let run = guard
        .start_validation(new_run(workspace, request.check))
        .map_err(persistence)?;
    Ok(ValidationJob {
        store: Arc::clone(store),
        plan,
        run,
        token,
    })
}

fn new_run(workspace: &str, check: CheckId) -> ValidationRun {
    ValidationRun {
        id: Uuid::new_v4().to_string(),
        workspace: workspace.to_string(),
        execution_id: None,
        kind: check.kind(),
        command: check.program().to_string(),
        args: check.arguments().iter().map(ToString::to_string).collect(),
        status: ValidationRunStatus::Running,
        exit_code: None,
        duration_ms: None,
        output_summary: String::new(),
        artifacts: Vec::new(),
        started_at: now_iso(),
        completed_at: None,
        error: None,
    }
}

impl ValidationJob {
    /// Runs the process to its end and records how it ended. The next run may start when it returns.
    pub fn run(mut self) -> ValidationEvent {
        let started = Instant::now();
        let outcome = validation_process::run(&self.plan, &self.token.cancelled);
        self.run.duration_ms = i64::try_from(started.elapsed().as_millis()).ok();
        self.run.completed_at = Some(now_iso());
        settle(&mut self.run, outcome.ok());
        let recorded = lock(&self.store)
            .and_then(|store| store.finish_validation(&self.run).map_err(persistence));
        match recorded {
            Ok(()) => ValidationEvent::Finished {
                status: self.run.status,
            },
            Err(error) => ValidationEvent::Failed {
                message: error.message().to_string(),
            },
        }
    }
}

/// Writes the outcome in the record. No outcome means that the process did not start, or that the shell lost it.
fn settle(run: &mut ValidationRun, outcome: Option<Outcome>) {
    let Some(outcome) = outcome else {
        run.status = ValidationRunStatus::Blocked;
        run.error = Some(NOT_STARTED.to_string());
        return;
    };
    run.output_summary = outcome.output;
    let (status, exit_code, error) = match outcome.ending {
        Ending::Exited(Some(0)) => (ValidationRunStatus::Passed, Some(0), None),
        Ending::Exited(Some(code)) => (
            ValidationRunStatus::Failed,
            Some(i64::from(code)),
            Some(ENDED_WITH_FAILURE.to_string()),
        ),
        Ending::Exited(None) => (
            ValidationRunStatus::Failed,
            None,
            Some(ENDED_BY_SIGNAL.to_string()),
        ),
        Ending::Cancelled => (ValidationRunStatus::Cancelled, None, None),
        Ending::TimedOut => (
            ValidationRunStatus::Failed,
            None,
            Some(format!(
                "O comando passou do limite de {TIME_LIMIT_MINUTES} minutos e foi encerrado."
            )),
        ),
    };
    run.status = status;
    run.exit_code = exit_code;
    run.error = error;
}

/// What this start of the application found interrupted. A check leaves three records (its execution, its command and
/// itself) and an index run two, so each one is told once. Only reads: nothing is repeated or undone.
pub fn interrupted(
    store: &Store,
    control: &ValidationControl,
) -> Result<InterruptedReport, CommandError> {
    let recovery = store.operation_recovery();
    let found = recovery.list().map_err(persistence)?;
    let checks: HashSet<&str> = found
        .iter()
        .filter(|item| item.kind == "validation")
        .filter_map(|item| item.execution_id.as_deref())
        .collect();
    let operations = found
        .iter()
        .filter(|item| item.detected_at >= control.started_at)
        .filter_map(|item| {
            let of_a_check = item
                .execution_id
                .as_deref()
                .is_some_and(|execution| checks.contains(execution));
            let kind = match item.kind.as_str() {
                "validation" => InterruptedKind::Validation,
                "project-index" => InterruptedKind::Index,
                "semantic-index" | "awaiting-decision" => return None,
                _ if of_a_check => return None,
                _ => InterruptedKind::Other,
            };
            Some(InterruptedView {
                workspace: item.workspace.clone(),
                kind,
                detected_at: item.detected_at.clone(),
            })
        })
        .collect();
    Ok(InterruptedReport {
        operations,
        pending_decisions: recovery.pending_decisions().map_err(persistence)?.len(),
    })
}

/// The checks and the latest runs of a project. The argument is `{ workspace }`.
#[tauri::command]
pub async fn validation_overview(
    state: State<'_, Persistence>,
    control: State<'_, Arc<ValidationControl>>,
    input: serde_json::Value,
) -> Result<ValidationOverview, CommandError> {
    let request: ValidationRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    let control = Arc::clone(&control);
    blocking(move || {
        overview(
            &store,
            &default_blocked_roots(),
            &control,
            &Toolbox::of_the_shell(),
            &request.workspace,
        )
    })
    .await
}

/// Starts a check. The argument is `{ input: { workspace, check }, onEvent }`, where `check` is an identifier of the fixed
/// list. The command replies when the run is recorded as started, or refuses before anything runs; the channel then
/// carries one event, when the run ended.
#[tauri::command]
pub async fn validation_start(
    state: State<'_, Persistence>,
    control: State<'_, Arc<ValidationControl>>,
    input: serde_json::Value,
    on_event: Channel<ValidationEvent>,
) -> Result<(), CommandError> {
    let request: ValidationStartRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let token = control.begin(&request.workspace, request.check)?;
    let store = Arc::clone(&state.store);
    let job = blocking(move || {
        let tools = Toolbox::of_the_shell();
        prepare(&store, &default_blocked_roots(), &tools, &request, token)
    })
    .await?;
    tauri::async_runtime::spawn(async move {
        let last = blocking(move || Ok(job.run()))
            .await
            .unwrap_or_else(|error| ValidationEvent::Failed {
                message: error.message().to_string(),
            });
        let _ = on_event.send(last);
    });
    Ok(())
}

/// Asks the check that is running to stop. The channel of the run says when it did. A cancel with no run is not an error.
#[tauri::command]
pub fn validation_cancel(control: State<'_, Arc<ValidationControl>>) {
    control.cancel();
}

/// What this start of the application found interrupted, of every project. It takes no argument.
#[tauri::command]
pub async fn operations_interrupted(
    state: State<'_, Persistence>,
    control: State<'_, Arc<ValidationControl>>,
) -> Result<InterruptedReport, CommandError> {
    let store = Arc::clone(&state.store);
    let control = Arc::clone(&control);
    blocking(move || interrupted(&*lock(&store)?, &control)).await
}
