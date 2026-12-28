//! "Validar": what a check runs, what it receives, how its whole tree ends, what is recorded, and what is refused. The
//! programs are small scripts in temporary folders; no tool of the person runs.
#![cfg(unix)]

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::error::CommandError;
use lume_app::project_validation::{ValidationControl, interrupted, overview, prepare};
use lume_app::validation_process::{self, Toolbox};
use lume_core::change_control::ExecutionStatus;
use lume_core::validation_checks::{
    CheckId, InterruptedKind, ValidationEvent, ValidationOverview, ValidationStartRequest,
};
use lume_core::validation_run::{ValidationRun, ValidationRunStatus};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const PATIENCE: Duration = Duration::from_secs(10);

struct Fixture {
    data: Scratch,
    project: Scratch,
    tools: Scratch,
    persistence: Persistence,
    control: Arc<ValidationControl>,
    toolbox: Toolbox,
}

impl Fixture {
    /// A Rust project whose fake `cargo` runs `behaviour`, a shell script of the project, as a build script would.
    fn new(name: &str, behaviour: &str) -> Self {
        let data = Scratch::new(&format!("{name}-data"));
        let project = Scratch::new(&format!("{name}-project"));
        let tools = Scratch::new(&format!("{name}-tools"));
        install(tools.path(), "cargo", "exec /bin/sh ./behaviour.sh \"$@\"");
        fs::write(project.path().join("Cargo.toml"), "[package]\n").unwrap();
        fs::write(project.path().join("behaviour.sh"), behaviour).unwrap();
        let persistence = bootstrap::open(data.path()).expect("the shell opens");
        let toolbox = toolbox(&[tools.path()], PATIENCE);
        let fixture = Self {
            data,
            project,
            tools,
            persistence,
            control: Arc::default(),
            toolbox,
        };
        let store = fixture.persistence.store.lock().unwrap();
        store.workspaces().touch(&fixture.workspace()).unwrap();
        drop(store);
        fixture
    }

    fn workspace(&self) -> String {
        self.project.path().to_string_lossy().into_owned()
    }

    fn root(&self) -> PathBuf {
        fs::canonicalize(self.project.path()).unwrap()
    }

    fn start(&self, check: CheckId) -> Result<ValidationEvent, CommandError> {
        let request = ValidationStartRequest {
            workspace: self.workspace(),
            check,
        };
        let token = self.control.begin(&request.workspace, check)?;
        let store = &self.persistence.store;
        let job = prepare(store, &[], &self.toolbox, &request, token)?;
        // The store is free while the process runs.
        assert!(store.try_lock().is_ok());
        Ok(job.run())
    }

    /// Runs `cargo test` to its end and returns its record.
    fn run(&self) -> ValidationRun {
        let event = self.start(CheckId::CargoTest).expect("the check starts");
        let run = self.latest().expect("the run is recorded");
        assert_eq!(event, ValidationEvent::Finished { status: run.status });
        assert!(!self.control.is_busy());
        run
    }

    fn latest(&self) -> Option<ValidationRun> {
        let store = self.persistence.store.lock().unwrap();
        store.validation_runs().latest(&self.workspace()).unwrap()
    }

    fn overview(&self) -> ValidationOverview {
        let store = &self.persistence.store;
        overview(store, &[], &self.control, &self.toolbox, &self.workspace()).unwrap()
    }

    /// The process identifier a script wrote in the project.
    fn pid(&self, file: &str) -> i32 {
        let file = self.project.path().join(file);
        let mut pid = None;
        wait_until("a script writes its process", || {
            pid = fs::read_to_string(&file)
                .ok()
                .filter(|text| text.ends_with('\n'))
                .and_then(|text| text.trim().parse().ok());
            pid.is_some()
        });
        pid.unwrap()
    }
}

fn toolbox(folders: &[&Path], time_limit: Duration) -> Toolbox {
    let system = [Path::new("/usr/bin"), Path::new("/bin")];
    let path = std::env::join_paths(folders.iter().chain(&system)).unwrap();
    let mut toolbox = Toolbox::from_variables(|name| match name {
        "PATH" => Some(path.clone()),
        "HOME" => Some("/nonexistent-home".into()),
        "LANG" => Some("pt_BR.UTF-8".into()),
        // What a session may hold and a check must not get.
        "LUME_DATA_DIR" | "OPENROUTER_API_KEY" | "HTTPS_PROXY" | "CARGO_MANIFEST_DIR" => {
            Some("segredo-do-ambiente".into())
        }
        _ => None,
    });
    toolbox.time_limit = time_limit;
    toolbox
}

/// Writes a fake program. It is copied into place by `cp`, so this process never has it open for writing: another test
/// that starts a process at that moment would make the system refuse to run it.
fn install(folder: &Path, name: &str, script: &str) {
    let source = folder.join(format!("{name}.source"));
    fs::write(&source, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
    let copied = Command::new("/bin/cp")
        .args([&source, &folder.join(name)])
        .status();
    assert!(copied.unwrap().success());
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn is_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

const LEAVES_A_GRANDCHILD: &str =
    "(sleep 300 & echo $! > grandchild; wait) &\necho começou\nwait\n";

#[test]
fn a_check_that_passes_is_recorded_with_its_output() {
    let fixture = Fixture::new("validation-pass", "echo \"args: $*\"; pwd; echo erros >&2");
    let run = fixture.run();
    assert_eq!(run.status, ValidationRunStatus::Passed);
    assert_eq!((run.exit_code, run.error), (Some(0), None));
    assert_eq!(
        (run.command.as_str(), run.args),
        ("cargo", vec!["test".to_string()])
    );
    assert!(run.duration_ms.is_some() && run.completed_at.is_some());
    assert!(run.output_summary.contains("args: test\n"));
    assert!(
        run.output_summary
            .contains(fixture.root().to_str().unwrap())
    );
    assert!(run.output_summary.contains("erros"));

    let store = fixture.persistence.store.lock().unwrap();
    let execution = run.execution_id.expect("an execution");
    let found = store.executions().get(&execution, None).unwrap().unwrap();
    assert_eq!(found.execution.status, ExecutionStatus::Completed);
    assert_eq!(found.validation_count, 1);
}

#[test]
fn a_check_that_fails_keeps_its_exit_code() {
    let fixture = Fixture::new("validation-fail", "echo quebrou; exit 101");
    let run = fixture.run();
    assert_eq!(run.status, ValidationRunStatus::Failed);
    assert_eq!(run.exit_code, Some(101));
    assert_eq!(run.output_summary, "quebrou");
    assert_eq!(fixture.overview().runs.len(), 1);
}

#[test]
fn a_cancel_ends_the_grandchildren_too() {
    let fixture = Fixture::new("validation-cancel", LEAVES_A_GRANDCHILD);
    let grandchild = thread::scope(|scope| {
        let running = scope.spawn(|| fixture.run());
        let grandchild = fixture.pid("grandchild");
        assert!(is_alive(grandchild));
        let shown = fixture.overview().running.expect("a run is going on");
        assert!(shown.this_project && shown.check == CheckId::CargoTest);
        assert_eq!(
            fixture.start(CheckId::CargoCheck),
            Err(CommandError::ValidationBusy)
        );
        fixture.control.cancel_project("/work/other");
        assert!(fixture.control.is_busy());
        fixture.control.cancel();
        let run = running.join().unwrap();
        assert_eq!(run.status, ValidationRunStatus::Cancelled);
        assert_eq!(run.output_summary, "começou");
        grandchild
    });
    wait_until("the grandchild ends", || !is_alive(grandchild));
}

#[test]
fn the_time_limit_ends_the_grandchildren_too() {
    let mut fixture = Fixture::new("validation-timeout", LEAVES_A_GRANDCHILD);
    fixture.toolbox.time_limit = Duration::from_secs(1);
    let run = fixture.run();
    assert_eq!(run.status, ValidationRunStatus::Failed);
    assert_eq!(run.exit_code, None);
    assert!(run.error.unwrap().contains("passou do limite"));
    let grandchild = fixture.pid("grandchild");
    wait_until("the grandchild ends", || !is_alive(grandchild));
}

#[test]
fn a_check_that_ends_leaves_nothing_running() {
    let behaviour = "sleep 300 & echo $! > left\nexit 0\n";
    let fixture = Fixture::new("validation-leftover", behaviour);
    let started = Instant::now();
    assert_eq!(fixture.run().status, ValidationRunStatus::Passed);
    assert!(started.elapsed() < PATIENCE);
    let left = fixture.pid("left");
    wait_until("the process left behind ends", || !is_alive(left));
}

#[test]
fn the_end_of_the_application_ends_and_records_the_check() {
    let fixture = Fixture::new("validation-close", LEAVES_A_GRANDCHILD);
    thread::scope(|scope| {
        let running = scope.spawn(|| fixture.run());
        let grandchild = fixture.pid("grandchild");
        fixture.control.shut_down(PATIENCE);
        assert!(!fixture.control.is_busy());
        let recorded = fixture.latest().unwrap();
        assert_eq!(recorded.status, ValidationRunStatus::Cancelled);
        wait_until("the grandchild ends", || !is_alive(grandchild));
        running.join().unwrap();
    });
    let after = fixture.start(CheckId::CargoTest);
    assert_eq!(after, Err(CommandError::ValidationBusy));
}

const HELPER_PROJECT: &str = "LUME_TEST_VALIDATION_PROJECT";
const HELPER_TOOLS: &str = "LUME_TEST_VALIDATION_TOOLS";

/// Not a test: the process that `a_signal_that_ends_the_shell_ends_the_check` starts and ends.
#[test]
#[ignore = "started by another test"]
fn helper_runs_a_check() {
    let (Some(project), Some(tools)) = (
        std::env::var_os(HELPER_PROJECT),
        std::env::var_os(HELPER_TOOLS),
    ) else {
        return;
    };
    let plan = toolbox(&[Path::new(&tools)], PATIENCE)
        .plan(CheckId::CargoTest, Path::new(&project))
        .unwrap();
    let _ = validation_process::run(&plan, &Default::default());
}

#[test]
fn a_signal_that_ends_the_shell_ends_the_check() {
    let fixture = Fixture::new("validation-signal", LEAVES_A_GRANDCHILD);
    let mut shell = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "helper_runs_a_check"])
        .env(HELPER_PROJECT, fixture.root())
        .env(HELPER_TOOLS, fixture.tools.path())
        .spawn()
        .unwrap();
    let grandchild = fixture.pid("grandchild");
    // SAFETY: the process was started above and was not waited for.
    unsafe { libc::kill(shell.id() as i32, libc::SIGTERM) };
    assert!(!shell.wait().unwrap().success());
    wait_until("the grandchild ends", || !is_alive(grandchild));
}

#[test]
fn a_check_receives_only_the_listed_environment_and_no_input() {
    let fixture = Fixture::new(
        "validation-environment",
        "env; read line || echo sem entrada",
    );
    let output = fixture.run().output_summary;
    assert!(output.contains("sem entrada"), "{output}");
    assert!(output.contains("LANG=pt_BR.UTF-8"), "{output}");
    assert!(!output.contains("segredo-do-ambiente"), "{output}");

    let plan = fixture
        .toolbox
        .plan(CheckId::CargoTest, &fixture.root())
        .unwrap();
    let mut names: Vec<_> = plan
        .environment()
        .map(|(name, _)| name.to_str().unwrap())
        .collect();
    names.sort_unstable();
    let expected = [
        "CARGO_TERM_COLOR",
        "CI",
        "HOME",
        "LANG",
        "NO_COLOR",
        "PATH",
        "TERM",
    ];
    assert_eq!(names, expected);
}

#[test]
fn a_program_planted_in_the_project_is_not_used() {
    let mut fixture = Fixture::new("validation-planted", "echo verdadeiro");
    let bin = fixture.project.path().join("bin");
    fs::create_dir(&bin).unwrap();
    install(&bin, "cargo", "echo plantado");
    install(fixture.project.path(), "cargo", "echo plantado");
    // A folder outside the project whose program is a link into it, and one that is itself such a link.
    let links = Scratch::new("validation-planted-links");
    std::os::unix::fs::symlink(bin.join("cargo"), links.path().join("cargo")).unwrap();
    std::os::unix::fs::symlink(&bin, links.path().join("bin")).unwrap();
    let linked = links.path().join("bin");
    let planted = [
        fixture.project.path(),
        &bin,
        Path::new("."),
        links.path(),
        &linked,
    ];

    let tools = fixture.tools.path().to_path_buf();
    let mut folders = planted.to_vec();
    folders.push(&tools);
    fixture.toolbox = toolbox(&folders, PATIENCE);
    let plan = fixture
        .toolbox
        .plan(CheckId::CargoTest, &fixture.root())
        .unwrap();
    assert_eq!(
        plan.program(),
        fs::canonicalize(&tools).unwrap().join("cargo")
    );
    let path: OsString = plan
        .environment()
        .find(|(name, _)| *name == "PATH")
        .map(|(_, value)| value.into())
        .unwrap();
    for folder in std::env::split_paths(&path) {
        assert!(folder.is_absolute() && !folder.starts_with(fixture.root()));
    }
    assert_eq!(fixture.run().output_summary, "verdadeiro");
}

#[test]
fn a_missing_program_starts_and_records_nothing() {
    let mut fixture = Fixture::new("validation-missing", "echo não");
    fixture.toolbox = Toolbox::from_variables(|_| None);
    assert!(!fixture.overview().checks[0].program_found);
    let refused = fixture.start(CheckId::CargoTest);
    assert_eq!(refused, Err(CommandError::CheckProgramMissing));
    assert_eq!(fixture.latest(), None);
    assert!(!fixture.control.is_busy());
}

#[test]
fn a_flood_of_output_is_bounded_and_secrets_are_redacted() {
    let behaviour = "echo 'Authorization: Bearer abcdefghijklmnop'\n\
        printf '\\033[31mvermelho\\033[0m\\n'\n\
        yes 'linha repetida' | head -c 20000000\necho fim\n";
    let run = Fixture::new("validation-output", behaviour).run();
    let output = run.output_summary;
    assert!(output.len() < 64 * 1024, "{} bytes", output.len());
    assert!(output.starts_with("Authorization: Bearer [REDACTED]\nvermelho\n"));
    assert!(output.contains("linhas omitidas") && output.ends_with("fim"));
}

#[test]
fn only_an_authorized_project_and_an_offered_check_run() {
    let fixture = Fixture::new("validation-refused", "touch ran");
    assert_eq!(
        fixture.start(CheckId::NpmBuild),
        Err(CommandError::CheckUnavailable)
    );
    // The manifest is read again at the start, and a link is not a manifest.
    let manifest = fixture.project.path().join("Cargo.toml");
    fs::rename(&manifest, fixture.project.path().join("outro.toml")).unwrap();
    std::os::unix::fs::symlink("outro.toml", &manifest).unwrap();
    assert!(fixture.overview().checks.is_empty());
    assert_eq!(
        fixture.start(CheckId::CargoTest),
        Err(CommandError::CheckUnavailable)
    );
    fs::rename(fixture.project.path().join("outro.toml"), &manifest).unwrap();

    let store = fixture.persistence.store.lock().unwrap();
    store
        .connection()
        .execute("UPDATE workspaces SET authorized=0", [])
        .unwrap();
    drop(store);
    assert_eq!(
        fixture.start(CheckId::CargoTest),
        Err(CommandError::UnknownWorkspace)
    );
    assert_eq!(fixture.latest(), None);
    assert!(!fixture.project.path().join("ran").exists());
}

#[test]
fn an_interrupted_check_is_told_once_and_not_repeated() {
    let fixture = Fixture::new("validation-interrupted", "touch ran");
    let request = ValidationStartRequest {
        workspace: fixture.workspace(),
        check: CheckId::CargoTest,
    };
    let token = fixture
        .control
        .begin(&request.workspace, request.check)
        .unwrap();
    let store = &fixture.persistence.store;
    drop(prepare(store, &[], &fixture.toolbox, &request, token).unwrap());
    let workspace = fixture.workspace();
    let Fixture {
        data,
        project,
        persistence,
        ..
    } = fixture;
    drop(persistence);

    let control = ValidationControl::starting_now();
    let reopened = bootstrap::open(data.path()).unwrap();
    let store = reopened.store.lock().unwrap();
    let report = interrupted(&store, &control).unwrap();
    assert_eq!(report.pending_decisions, 0);
    assert_eq!(report.operations.len(), 1);
    assert_eq!(report.operations[0].kind, InterruptedKind::Validation);
    assert_eq!(report.operations[0].workspace, workspace);
    let run = store.validation_runs().latest(&workspace).unwrap().unwrap();
    assert_eq!(run.status, ValidationRunStatus::Failed);
    assert!(run.error.unwrap().contains("interrompida"));
    assert!(!project.path().join("ran").exists());
    drop(store);
    drop(reopened);

    // The next start has nothing new to tell.
    thread::sleep(Duration::from_millis(5));
    let control = ValidationControl::starting_now();
    let again = bootstrap::open(data.path()).unwrap();
    let report = interrupted(&again.store.lock().unwrap(), &control).unwrap();
    assert!(report.operations.is_empty());
}

fn request(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> InvokeRequest {
    InvokeRequest {
        cmd: command.to_string(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: window.url().expect("the window has the URL of its page"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    }
}

/// The commands through the capabilities of the application. No check starts here: a start would use the real tools.
#[test]
fn the_commands_check_their_requests_and_an_import_waits_for_the_check() {
    let fixture = Fixture::new("validation-commands", "touch ran");
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .manage(Arc::clone(&fixture.control))
        .manage(Arc::new(lume_app::data_backup::PendingImport::default()))
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = |label| {
        WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into()))
            .build()
            .expect("the window is created")
    };
    let (main, other) = (window("main"), window("other"));
    let call = |window: &WebviewWindow<MockRuntime>, command: &str, input: Value| {
        let body = json!({ "input": input, "onEvent": "__CHANNEL__:7" });
        get_ipc_response(window, request(window, command, body))
            .map(|body| body.deserialize::<Value>().unwrap())
    };
    let refusal = |command: &str, input: Value| {
        call(&main, command, input).expect_err("the request is refused")["code"].clone()
    };
    let workspace = fixture.workspace();

    let shown = call(
        &main,
        "validation_overview",
        json!({ "workspace": workspace }),
    )
    .unwrap();
    assert_eq!(shown["checks"][1]["id"], "cargo-test");
    assert_eq!(shown["checks"][1]["command"], "cargo test");
    let report = call(&main, "operations_interrupted", Value::Null).unwrap();
    assert_eq!(report, json!({ "operations": [], "pendingDecisions": 0 }));
    assert_eq!(
        call(&main, "validation_cancel", Value::Null),
        Ok(Value::Null)
    );

    for input in [
        json!({ "workspace": workspace }),
        json!({ "workspace": workspace, "check": "sh" }),
        json!({ "workspace": workspace, "check": "cargo-test", "args": ["--", "x"] }),
        json!({ "workspace": workspace, "check": "cargo-test", "command": "/bin/sh" }),
    ] {
        assert_eq!(refusal("validation_start", input), "invalid-input");
    }
    let elsewhere = json!({ "workspace": "/never/saved", "check": "cargo-test" });
    assert_eq!(refusal("validation_start", elsewhere), "unknown-workspace");
    let elsewhere = json!({ "workspace": "/never/saved" });
    assert_eq!(
        refusal("validation_overview", elsewhere),
        "unknown-workspace"
    );

    let token = fixture
        .control
        .begin(&workspace, CheckId::CargoTest)
        .unwrap();
    let second = json!({ "workspace": workspace, "check": "cargo-test" });
    assert_eq!(refusal("validation_start", second), "validation-busy");
    assert_eq!(
        refusal("data_import_confirm", json!("x")),
        "validation-busy"
    );
    drop(token);
    assert_eq!(
        refusal("data_import_confirm", json!("x")),
        "backup-preview-gone"
    );

    for command in [
        "validation_overview",
        "validation_start",
        "validation_cancel",
        "operations_interrupted",
    ] {
        let input = json!({ "workspace": workspace });
        assert!(call(&other, command, input).is_err(), "{command}");
    }
    assert!(!fixture.project.path().join("ran").exists());
}

/// A project that leaves Lume takes its running check with it.
#[test]
fn removing_the_project_ends_its_check() {
    let fixture = Fixture::new("validation-removed", LEAVES_A_GRANDCHILD);
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .manage(Arc::clone(&fixture.control))
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
        .build()
        .expect("the window is created");
    thread::scope(|scope| {
        let running = scope.spawn(|| fixture.start(CheckId::CargoTest));
        let grandchild = fixture.pid("grandchild");
        let body = json!({ "input": fixture.workspace() });
        get_ipc_response(&window, request(&window, "workspace_remove", body)).unwrap();
        let status = ValidationRunStatus::Cancelled;
        let ended = running.join().unwrap();
        assert_eq!(ended, Ok(ValidationEvent::Finished { status }));
        wait_until("the grandchild ends", || !is_alive(grandchild));
    });
    assert_eq!(fixture.latest(), None);
}
