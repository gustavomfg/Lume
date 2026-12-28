//! The process of a check: which program runs, what it receives, and how its whole tree ends.
//!
//! This is not a sandbox. The process runs the project's own code with the permissions of the person. What this module
//! controls is what the shell hands over: a fixed program found outside the project, fixed arguments and no shell, an
//! environment built from a short list, no input, and a process group that is always ended, so a check leaves nothing
//! running by accident. A process that leaves the group on purpose is not followed.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lume_core::limits::validation_run::TIME_LIMIT_MINUTES;
use lume_core::validation_checks::CheckId;

#[cfg(unix)]
pub use unix::run;

/// Whether this system lets the shell end a whole process tree. Windows needs a job object, which the shell does not have
/// yet, so no check runs there.
pub const SUPPORTED: bool = cfg!(unix);

/// The variables a check receives when the shell has them. Everything else stays out: the variables of Lume, the ones of
/// the Cargo that may have started it, proxies (their addresses may hold a password) and every credential.
const PASSED_VARIABLES: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

/// The variables every check receives: no colours, and no tool that waits for a person.
const FIXED_VARIABLES: &[(&str, &str)] = &[
    ("CI", "true"),
    ("NO_COLOR", "1"),
    ("CARGO_TERM_COLOR", "never"),
    ("TERM", "dumb"),
];

/// Where programs are looked for, what a check receives, and how long it may run.
#[derive(Debug, Clone)]
pub struct Toolbox {
    folders: Vec<PathBuf>,
    variables: Vec<(OsString, OsString)>,
    pub time_limit: Duration,
}

impl Toolbox {
    /// The tools of the person who runs the shell.
    pub fn of_the_shell() -> Self {
        Self::from_variables(|name| env::var_os(name))
    }

    /// The tools an environment names: the folders of its `PATH`, then the folder where rustup installs, which a session
    /// started from the desktop may not have in its `PATH`.
    pub fn from_variables(variable: impl Fn(&str) -> Option<OsString>) -> Self {
        let mut folders: Vec<PathBuf> = variable("PATH")
            .map(|path| env::split_paths(&path).collect())
            .unwrap_or_default();
        let cargo = variable("CARGO_HOME")
            .map(PathBuf::from)
            .or_else(|| variable("HOME").map(|home| Path::new(&home).join(".cargo")));
        folders.extend(cargo.map(|cargo| cargo.join("bin")));
        let variables = PASSED_VARIABLES
            .iter()
            .filter_map(|name| Some((OsString::from(name), variable(name)?)))
            .collect();
        Self {
            folders,
            variables,
            time_limit: Duration::from_secs(TIME_LIMIT_MINUTES * 60),
        }
    }

    /// The folders of programs for a project whose canonical root is `root`: absolute, resolved, and outside of it.
    fn folders_outside(&self, root: &Path) -> Vec<PathBuf> {
        let mut outside = Vec::new();
        for folder in &self.folders {
            if !folder.is_absolute() {
                continue;
            }
            let Ok(folder) = fs::canonicalize(folder) else {
                continue;
            };
            if !folder.starts_with(root) && !outside.contains(&folder) {
                outside.push(folder);
            }
        }
        outside
    }

    /// The file of a program. A file in the project, or a link to one, is not used.
    pub fn find(&self, program: &str, root: &Path) -> Option<PathBuf> {
        self.folders_outside(root)
            .into_iter()
            .map(|folder| folder.join(program))
            .find(|file| {
                fs::canonicalize(file).is_ok_and(|target| !target.starts_with(root))
                    && is_executable(file)
            })
    }

    /// The process of a check in the project whose canonical root is `root`, or `None` when its program was not found.
    pub fn plan(&self, check: CheckId, root: &Path) -> Option<Plan> {
        let path = env::join_paths(self.folders_outside(root)).ok()?;
        let mut environment = self.variables.clone();
        environment.push(("PATH".into(), path));
        for (name, value) in FIXED_VARIABLES {
            environment.push((name.into(), value.into()));
        }
        Some(Plan {
            program: self.find(check.program(), root)?,
            arguments: check.arguments(),
            folder: root.to_path_buf(),
            environment,
            time_limit: self.time_limit,
        })
    }
}

#[cfg(unix)]
fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(file: &Path) -> bool {
    file.is_file()
}

/// Everything a process starts with. Only [`Toolbox::plan`] makes one, so its command is one of the list.
#[derive(Debug)]
#[cfg_attr(not(unix), allow(dead_code))]
pub struct Plan {
    program: PathBuf,
    arguments: &'static [&'static str],
    folder: PathBuf,
    environment: Vec<(OsString, OsString)>,
    time_limit: Duration,
}

impl Plan {
    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn environment(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.environment
            .iter()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
    }
}

/// How a process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// By itself, with its exit code, or with none when a signal ended it.
    Exited(Option<i32>),
    Cancelled,
    TimedOut,
}

#[derive(Debug)]
pub struct Outcome {
    pub ending: Ending,
    /// The output and the errors, together, cleaned, redacted and bounded.
    pub output: String,
}

/// No process starts on a system where its tree could not be ended.
#[cfg(not(unix))]
pub fn run(_: &Plan, _: &std::sync::atomic::AtomicBool) -> std::io::Result<Outcome> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
mod unix {
    use std::io::{self, ErrorKind, Read};
    use std::os::fd::{AsRawFd, OwnedFd, RawFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use std::time::{Duration, Instant};

    use lume_core::process_output::{OutputLog, OutputStream};

    use super::{Ending, Outcome, Plan};

    /// How long one wait for output lasts, which is also how fast a cancel is seen.
    const POLL_MILLISECONDS: libc::c_int = 50;
    /// How long the last output is waited for once the group was ended. Only a process that left the group can still hold
    /// the output open, and it is not waited for.
    const DRAIN: Duration = Duration::from_millis(500);
    const READ_BYTES: usize = 64 * 1024;

    /// The group that runs now, for [`end_with_the_shell`]. Zero when there is none.
    static RUNNING_GROUP: AtomicI32 = AtomicI32::new(0);

    /// Runs a check to its end, a cancel or its time limit. The whole group is ended before it returns, in every case.
    pub fn run(plan: &Plan, cancelled: &AtomicBool) -> io::Result<Outcome> {
        let mut group = Group::start(plan)?;
        let mut pipes = group.pipes()?;
        let mut log = OutputLog::default();
        let started = Instant::now();
        let stopped = loop {
            read_ready(&mut pipes, &mut log)?;
            if group.has_ended()? {
                break None;
            }
            if cancelled.load(Ordering::Relaxed) {
                break Some(Ending::Cancelled);
            }
            if started.elapsed() >= plan.time_limit {
                break Some(Ending::TimedOut);
            }
        };
        let status = {
            group.kill();
            let killed = Instant::now();
            while pipes.iter().any(|pipe| pipe.source.is_some()) && killed.elapsed() < DRAIN {
                read_ready(&mut pipes, &mut log)?;
            }
            group.reap()?
        };
        for pipe in &mut pipes {
            pipe.stream.finish(&mut log);
        }
        Ok(Outcome {
            ending: stopped.unwrap_or(Ending::Exited(status.code())),
            output: log.into_text(),
        })
    }

    /// A process and its group, which has the identifier of the process. The process is reaped only after the group was
    /// ended: until then the system gives the identifier to nobody else, so the signal cannot reach a stranger.
    struct Group {
        child: Child,
        reaped: bool,
    }

    impl Group {
        fn start(plan: &Plan) -> io::Result<Self> {
            end_children_with_the_shell();
            let child = Command::new(&plan.program)
                .args(plan.arguments)
                .current_dir(&plan.folder)
                .env_clear()
                .envs(plan.environment())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0)
                .spawn()?;
            RUNNING_GROUP.store(child.id() as i32, Ordering::SeqCst);
            Ok(Self {
                child,
                reaped: false,
            })
        }

        fn pipes(&mut self) -> io::Result<[Pipe; 2]> {
            let (Some(output), Some(errors)) = (self.child.stdout.take(), self.child.stderr.take())
            else {
                return Err(ErrorKind::BrokenPipe.into());
            };
            Ok([Pipe::new(output.into())?, Pipe::new(errors.into())?])
        }

        /// Whether the first process ended. It is not reaped here.
        fn has_ended(&self) -> io::Result<bool> {
            // SAFETY: an all-zero `siginfo_t` is a valid value, and the call writes only to it.
            let (result, info) = unsafe {
                let mut info: libc::siginfo_t = std::mem::zeroed();
                let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
                let id = self.child.id() as libc::id_t;
                (libc::waitid(libc::P_PID, id, &mut info, options), info)
            };
            if result == 0 {
                return Ok(info.si_signo != 0);
            }
            match io::Error::last_os_error() {
                error if error.kind() == ErrorKind::Interrupted => Ok(false),
                error => Err(error),
            }
        }

        fn kill(&self) {
            // SAFETY: `kill` takes no pointer. The process was not reaped, so the group is still the one of this run.
            unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };
        }

        fn reap(&mut self) -> io::Result<ExitStatus> {
            RUNNING_GROUP.store(0, Ordering::SeqCst);
            self.reaped = true;
            self.child.wait()
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            if !self.reaped {
                self.kill();
                let _ = self.reap();
            }
        }
    }

    /// One stream of the process. The source is dropped at its end.
    struct Pipe {
        source: Option<std::fs::File>,
        stream: OutputStream,
    }

    impl Pipe {
        fn new(source: OwnedFd) -> io::Result<Self> {
            // SAFETY: the descriptor is open and owned here, and the calls take no pointer.
            let changed = unsafe {
                let flags = libc::fcntl(source.as_raw_fd(), libc::F_GETFL);
                libc::fcntl(source.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK)
            };
            if changed < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                source: Some(source.into()),
                stream: OutputStream::default(),
            })
        }

        fn descriptor(&self) -> RawFd {
            self.source.as_ref().map_or(-1, AsRawFd::as_raw_fd)
        }

        fn read(&mut self, buffer: &mut [u8], log: &mut OutputLog) {
            let Some(source) = &mut self.source else {
                return;
            };
            match source.read(buffer) {
                Ok(count) if count > 0 => self.stream.feed(&buffer[..count], log),
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                _ => self.source = None,
            }
        }
    }

    /// Waits a moment for output and takes one piece of each stream that has some. With both streams closed it only waits.
    fn read_ready(pipes: &mut [Pipe; 2], log: &mut OutputLog) -> io::Result<()> {
        let mut entries = pipes.each_ref().map(|pipe| libc::pollfd {
            fd: pipe.descriptor(),
            events: libc::POLLIN,
            revents: 0,
        });
        // SAFETY: the pointer and the length are the ones of `entries`. A negative descriptor is ignored.
        let ready = unsafe {
            libc::poll(
                entries.as_mut_ptr(),
                entries.len() as libc::nfds_t,
                POLL_MILLISECONDS,
            )
        };
        if ready < 0 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                ErrorKind::Interrupted => Ok(()),
                _ => Err(error),
            };
        }
        let mut buffer = vec![0; READ_BYTES];
        for (pipe, entry) in pipes.iter_mut().zip(entries) {
            if entry.revents != 0 {
                pipe.read(&mut buffer, log);
            }
        }
        Ok(())
    }

    /// Makes a signal that ends the shell (the end of the session, Ctrl+C in its terminal) end the running group too. The
    /// normal close of the window is handled by `ValidationControl::shut_down`. A signal the application already handles
    /// is left as it is. Nothing can be done for SIGKILL.
    fn end_children_with_the_shell() {
        static INSTALLED: Once = Once::new();
        INSTALLED.call_once(|| {
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                // SAFETY: both actions are valid values for the call, and the handler only calls functions that are
                // allowed in a signal handler.
                unsafe {
                    let mut current: libc::sigaction = std::mem::zeroed();
                    if libc::sigaction(signal, std::ptr::null(), &mut current) != 0
                        || current.sa_sigaction != libc::SIG_DFL
                    {
                        continue;
                    }
                    let mut action: libc::sigaction = std::mem::zeroed();
                    action.sa_sigaction =
                        end_with_the_shell as extern "C" fn(libc::c_int) as libc::sighandler_t;
                    action.sa_flags = libc::SA_RESTART;
                    libc::sigaction(signal, &action, std::ptr::null_mut());
                }
            }
        });
    }

    /// Ends the running group, then lets the signal end the shell as it does by default.
    extern "C" fn end_with_the_shell(signal: libc::c_int) {
        let group = RUNNING_GROUP.load(Ordering::SeqCst);
        // SAFETY: `kill`, `signal` and `raise` may be called from a signal handler and take no pointer.
        unsafe {
            if group > 0 {
                libc::kill(-group, libc::SIGKILL);
            }
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }
}
