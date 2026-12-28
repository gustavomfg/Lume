//! The client of the rollback worker (`lume-native`, docs/native-rollback-v1.md). It starts one worker for one operation on
//! one file, sends one command at a time, and reads one bounded answer to each. A lost or late answer is an unknown result:
//! the worker is ended and nothing more is asked of it.
//!
//! The executable is looked for only beside the application's own executable. No setting, environment variable, search path or
//! value from the window names it. It is started without a shell and with an empty environment.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lume_core::limits::file_change::MAXIMUM_FILE_BYTES;
use lume_core::limits::rollback_worker::{COMMAND_DEADLINE_MS, SHUTDOWN_GRACE_MS};
use lume_core::undo::{UndoAttempt, UndoMoved, UndoOutcome};
use lume_native::protocol::{hex, unhex};
use serde_json::json;

/// The worker's file name, without the extension of the system.
const WORKER_NAME: &str = "rollback-boundary";
/// The longest answer that is read: the hex of a file a change may have, and room for the other fields.
const MAXIMUM_ANSWER_BYTES: u64 = MAXIMUM_FILE_BYTES * 2 + 16 * 1024;
const POLL: Duration = Duration::from_millis(5);
/// Permission bits that a file may have besides the ones the worker writes: set-user-ID, set-group-ID and sticky.
const SPECIAL_MODE_BITS: u32 = 0o7000;

/// Whether this system's backend is offered. The others exist and pass their tests, but no undo was checked on a person's
/// own APFS or NTFS volume yet (docs/rust-native-rollback-backends.md).
const OFFERED: bool = cfg!(target_os = "linux");

/// What is started as the worker.
#[derive(Debug, Clone)]
struct Program {
    path: PathBuf,
    arguments: Vec<OsString>,
}

#[derive(Default)]
struct Lifecycle {
    /// Advanced by the shutdown. A ticket of an earlier epoch starts nothing.
    epoch: u64,
    closed: bool,
    running: Option<Arc<Mutex<Child>>>,
}

/// Starts the workers and ends them with the application.
pub struct RollbackService {
    program: Option<Program>,
    offered: bool,
    deadline: Duration,
    lifecycle: Mutex<Lifecycle>,
    changed: Condvar,
}

/// The right to start one worker, taken before the work is queued.
#[derive(Debug, Clone, Copy)]
pub struct Ticket {
    epoch: u64,
}

impl RollbackService {
    /// The service of the application: the worker beside its executable, if it is there.
    pub fn beside_application() -> Self {
        let program = std::env::current_exe()
            .ok()
            .and_then(|application| worker_beside(&application))
            .map(|path| Program {
                path,
                arguments: Vec::new(),
            });
        Self::new(program, OFFERED, Duration::from_millis(COMMAND_DEADLINE_MS))
    }

    /// A service with another program, or none, and another deadline. It is for the tests: no command, setting or variable
    /// reaches it.
    pub fn for_tests(program: Option<(PathBuf, Vec<OsString>)>, deadline: Duration) -> Self {
        let program = program.map(|(path, arguments)| Program { path, arguments });
        Self::new(program, true, deadline)
    }

    fn new(program: Option<Program>, offered: bool, deadline: Duration) -> Self {
        Self {
            program,
            offered,
            deadline,
            lifecycle: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// Why no worker can run here, known without starting one.
    pub fn unavailable(&self) -> Option<UndoOutcome> {
        if !self.offered {
            Some(UndoOutcome::Unsupported)
        } else if self.program.is_none() {
            Some(UndoOutcome::WorkerMissing)
        } else {
            None
        }
    }

    pub fn ticket(&self) -> Ticket {
        Ticket {
            epoch: self.lock().epoch,
        }
    }

    /// Ends the admission of workers, gives the running one a short time to finish, and kills it if it does not.
    pub fn shutdown(&self) {
        let mut lifecycle = self.lock();
        lifecycle.closed = true;
        lifecycle.epoch += 1;
        self.changed.notify_all();
        let (lifecycle, _) = self
            .changed
            .wait_timeout_while(lifecycle, grace(), |state| state.running.is_some())
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(child) = &lifecycle.running {
            let _ = locked(child).kill();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Lifecycle> {
        locked(&self.lifecycle)
    }

    /// Starts one worker, after the one that is running. The state stays locked during the start, so a shutdown either
    /// refuses this worker or sees it.
    fn start(&self, ticket: Ticket, folder: &Path) -> Result<Worker<'_>, UndoOutcome> {
        let program = self.program.as_ref().ok_or(UndoOutcome::WorkerMissing)?;
        let mut lifecycle = self
            .changed
            .wait_while(self.lock(), |state| {
                state.running.is_some() && !state.closed
            })
            .unwrap_or_else(PoisonError::into_inner);
        if lifecycle.closed || lifecycle.epoch != ticket.epoch {
            return Err(UndoOutcome::Revoked);
        }
        let mut child = Command::new(&program.path)
            .args(&program.arguments)
            .env_clear()
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| UndoOutcome::WorkerMissing)?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let child = Arc::new(Mutex::new(child));
        lifecycle.running = Some(Arc::clone(&child));
        drop(lifecycle);
        let (commands, queue) = mpsc::channel();
        let (replies, answers) = mpsc::channel();
        if let Some((stdin, stdout)) = pipes {
            // The thread is not joined: it ends when the pipes close, which the end of the worker does.
            std::thread::spawn(move || converse(stdin, stdout, &queue, &replies));
        }
        Ok(Worker {
            service: self,
            child,
            commands: Some(commands),
            answers,
        })
    }
}

/// The worker in the folder of `application`: a regular file, not a link.
pub fn worker_beside(application: &Path) -> Option<PathBuf> {
    let name = format!("{WORKER_NAME}{}", std::env::consts::EXE_SUFFIX);
    let path = application.parent()?.join(name);
    std::fs::symlink_metadata(&path)
        .is_ok_and(|metadata| metadata.is_file())
        .then_some(path)
}

fn grace() -> Duration {
    Duration::from_millis(SHUTDOWN_GRACE_MS)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes each command and reads its answer, until the client ends the conversation or a pipe fails.
fn converse(
    mut stdin: ChildStdin,
    stdout: ChildStdout,
    queue: &Receiver<String>,
    replies: &Sender<String>,
) {
    let mut stdout = BufReader::new(stdout);
    for command in queue {
        let sent = stdin
            .write_all(command.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush());
        if sent.is_err() {
            return;
        }
        let Some(answer) = read_answer(&mut stdout) else {
            return;
        };
        if replies.send(answer).is_err() {
            return;
        }
    }
    let _ = stdin.write_all(b"CLOSE\n");
}

/// One whole line within the limit. A line that is cut or too long is a lost answer.
fn read_answer(stdout: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    stdout
        .take(MAXIMUM_ANSWER_BYTES)
        .read_until(b'\n', &mut line)
        .ok()?;
    (line.pop() == Some(b'\n')).then_some(())?;
    String::from_utf8(line).ok()
}

/// One running worker. It is ended when this is dropped.
struct Worker<'a> {
    service: &'a RollbackService,
    child: Arc<Mutex<Child>>,
    /// Taken away once an answer is lost, so nothing more is asked.
    commands: Option<Sender<String>>,
    answers: Receiver<String>,
}

impl Worker<'_> {
    /// Sends one command and waits for its answer, which must start with `expected`. Returns the fields after it.
    fn ask(&mut self, command: String, expected: &str) -> Result<Vec<String>, UndoOutcome> {
        let sent = self
            .commands
            .as_ref()
            .is_some_and(|commands| commands.send(command).is_ok());
        let answer = sent
            .then(|| self.answers.recv_timeout(self.service.deadline).ok())
            .flatten();
        let fields: Vec<String> = answer
            .iter()
            .flat_map(|line| line.split('\t'))
            .map(str::to_string)
            .collect();
        match fields.first().map(String::as_str) {
            Some(first) if first == expected => Ok(fields[1..].to_vec()),
            Some("ERR") => Err(refusal(fields.get(1).map(String::as_str))),
            _ => {
                self.commands = None;
                Err(UndoOutcome::Unknown)
            }
        }
    }

    fn ended_within(&self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            if matches!(locked(&self.child).try_wait(), Ok(Some(_))) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(POLL);
        }
    }
}

impl Drop for Worker<'_> {
    /// A worker that answered is asked to close and has a short time for it. One whose answer was lost is killed at once.
    fn drop(&mut self) {
        let answered = self.commands.take().is_some();
        if !(answered && self.ended_within(grace())) {
            let _ = locked(&self.child).kill();
            self.ended_within(grace());
        }
        self.service.lock().running = None;
        self.service.changed.notify_all();
    }
}

fn refusal(code: Option<&str>) -> UndoOutcome {
    match code {
        Some("CONFLICT") => UndoOutcome::Conflict,
        Some("REVOKED") => UndoOutcome::Revoked,
        Some("UNSUPPORTED") => UndoOutcome::Unsupported,
        _ => UndoOutcome::Unknown,
    }
}

/// A folder held open, with the identity the worker must find at its path. While it is held, the system cannot give the
/// identity to another folder.
pub struct Custody {
    #[cfg(unix)]
    _held: std::fs::File,
    path: PathBuf,
    identity: String,
}

impl Custody {
    #[cfg(unix)]
    pub fn hold(folder: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let path = std::fs::canonicalize(folder).ok()?;
        let held = std::fs::File::open(&path).ok()?;
        let metadata = held.metadata().ok()?;
        let identity = format!("{}:{}", metadata.dev(), metadata.ino());
        metadata.is_dir().then_some(Self {
            _held: held,
            path,
            identity,
        })
    }

    /// Windows needs a holder worker (`BIND`) to name an identity. It is not written, and the backend is not offered.
    #[cfg(not(unix))]
    pub fn hold(_folder: &Path) -> Option<Self> {
        None
    }

    /// The path and the identity, as `INIT` takes them.
    fn fields(&self) -> String {
        let path = self.path.as_os_str().as_encoded_bytes();
        format!("{}\t{}", hex(path), hex(self.identity.as_bytes()))
    }
}

/// One undo: the file must hold `expected`, and gets `base` back, or leaves the project when `base` is `None`.
pub struct Undo<'a> {
    pub operation: &'a str,
    pub change: &'a str,
    pub project: &'a Custody,
    /// The private folder of this operation's journal. It must be empty.
    pub recovery: &'a Custody,
    pub path: &'a str,
    pub expected: &'a str,
    pub base: Option<&'a str>,
    /// The name the approved file is kept under, in its folder.
    pub retained: &'a str,
}

/// How far the operation went, for what a refusal leaves behind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Progress {
    NothingAsked,
    MoveAsked,
    Moved,
}

/// Runs one undo in its own worker. `Ok` means that the worker verified the file and recorded it.
pub fn run(service: &RollbackService, ticket: Ticket, undo: &Undo) -> Result<(), UndoAttempt> {
    if let Some(outcome) = service.unavailable() {
        return Err(UndoAttempt::untouched(outcome));
    }
    let mut worker = service
        .start(ticket, &undo.recovery.path)
        .map_err(UndoAttempt::untouched)?;
    let mut progress = Progress::NothingAsked;
    restore(&mut worker, undo, &mut progress).map_err(|outcome| {
        let step = json!({ "step": "failed", "outcome": outcome });
        let _ = record(&mut worker, undo, step);
        let moved = moved(undo, progress, outcome);
        UndoAttempt { outcome, moved }
    })
}

fn restore(worker: &mut Worker, undo: &Undo, progress: &mut Progress) -> Result<(), UndoOutcome> {
    let (project, recovery) = (undo.project.fields(), undo.recovery.fields());
    worker.ask(format!("INIT\t{project}\t{recovery}"), "OK")?;
    record(worker, undo, json!({ "step": "started" }))?;
    let path = hex(undo.path.as_bytes());
    let observed = worker.ask(format!("OPEN\t{path}"), "DATA")?;
    let mode = approved_mode(&observed, undo.expected)?;
    let mut staged = Vec::new();
    if let Some(base) = undo.base {
        let content = hex(base.as_bytes());
        staged = worker.ask(format!("STAGE\t{content}\t{mode}"), "STAGED")?;
    }
    record(
        worker,
        undo,
        json!({ "step": "displace-intent", "observed": text(&observed, 2), "staged": text(&staged, 0), "stagedName": text(&staged, 1) }),
    )?;
    *progress = Progress::MoveAsked;
    let retained = hex(undo.retained.as_bytes());
    worker.ask(format!("DISPLACE\t{retained}"), "DISPLACED")?;
    *progress = Progress::Moved;
    record(worker, undo, json!({ "step": "publish-intent" }))?;
    worker.ask("PUBLISH".to_string(), "OK")?;
    record(worker, undo, json!({ "step": "restored" }))
}

/// The permission bits of the file that `OPEN` read, if it holds what the approval wrote.
fn approved_mode(observed: &[String], expected: &str) -> Result<u32, UndoOutcome> {
    let [exists, mode, _identity, content, ..] = observed else {
        return Err(UndoOutcome::Unknown);
    };
    if exists != "1" || *content != hex(expected.as_bytes()) {
        return Err(UndoOutcome::Conflict);
    }
    let mode: u32 = mode.parse().map_err(|_| UndoOutcome::Unknown)?;
    if mode & SPECIAL_MODE_BITS != 0 {
        return Err(UndoOutcome::Unsupported);
    }
    Ok(mode & 0o777)
}

/// Appends one step to the operation's journal. Nothing moves after a step that was not recorded.
fn record(
    worker: &mut Worker,
    undo: &Undo,
    mut step: serde_json::Value,
) -> Result<(), UndoOutcome> {
    step["operation"] = json!(undo.operation);
    step["change"] = json!(undo.change);
    step["path"] = json!(undo.path);
    step["retained"] = json!(undo.retained);
    let entry = hex(step.to_string().as_bytes());
    step["project"] = json!(undo.project.path.to_string_lossy());
    let snapshot = hex(step.to_string().as_bytes());
    worker
        .ask(format!("JOURNAL\t{snapshot}\t{entry}"), "OK")
        .map(|_| ())
}

/// A hex field of an answer as text, for the journal.
fn text(fields: &[String], index: usize) -> Option<String> {
    let bytes = unhex(fields.get(index)?.as_bytes()).ok()?;
    String::from_utf8(bytes).ok()
}

/// What a refused operation left. The retained name is new in each operation, so a file with it is the one that was moved.
/// Its absence proves nothing after a lost answer or in a folder that was replaced.
fn moved(undo: &Undo, progress: Progress, outcome: UndoOutcome) -> UndoMoved {
    match progress {
        Progress::NothingAsked => UndoMoved::No,
        Progress::Moved => UndoMoved::Yes,
        Progress::MoveAsked => {
            let retained = undo
                .project
                .path
                .join(undo.path)
                .with_file_name(undo.retained);
            match std::fs::symlink_metadata(retained) {
                Ok(_) => UndoMoved::Yes,
                // The worker checks its authority, and the system its support, before the move.
                Err(_) if matches!(outcome, UndoOutcome::Revoked | UndoOutcome::Unsupported) => {
                    UndoMoved::No
                }
                Err(_) => UndoMoved::Possibly,
            }
        }
    }
}
