//! "Índice do projeto": what a run keeps of a project, what it never reads, how it ends, and what the search returns.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::error::CommandError;
use lume_app::project_index::{IndexControl, overview, prepare, search};
use lume_core::code_intelligence::{ProjectIndexRunStatus, ProjectSymbolKind};
use lume_core::project_index::{IndexEvent, IndexOverview, IndexSearchRequest, IndexSearchResults};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const SECRET: &str = "valor-sigiloso-xyz";

struct Fixture {
    _data: Scratch,
    project: Scratch,
    persistence: Persistence,
    control: Arc<IndexControl>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let data = Scratch::new(&format!("{name}-data"));
        let project = Scratch::new(&format!("{name}-project"));
        let persistence = bootstrap::open(data.path()).expect("the shell opens");
        let fixture = Self {
            _data: data,
            project,
            persistence,
            control: Arc::default(),
        };
        let store = fixture.persistence.store.lock().unwrap();
        store.workspaces().touch(&fixture.workspace()).unwrap();
        drop(store);
        fixture
    }

    fn workspace(&self) -> String {
        self.project.path().to_string_lossy().into_owned()
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let target = self.project.path().join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content).unwrap();
    }

    /// Runs to the end and returns the last event, with the progress events before it.
    fn run(&self) -> (IndexEvent, Vec<IndexEvent>) {
        self.run_with(|_| {})
    }

    fn run_with(&self, mut seen: impl FnMut(&IndexEvent)) -> (IndexEvent, Vec<IndexEvent>) {
        let token = self.control.begin(&self.workspace()).unwrap();
        let job = prepare(&self.persistence.store, &[], &self.workspace(), token).unwrap();
        let mut events = Vec::new();
        let last = job.run(&mut |event| {
            // The store is free while the project is read and between the batches.
            assert!(self.persistence.store.try_lock().is_ok());
            seen(&event);
            events.push(event);
        });
        (last, events)
    }

    fn index(&self) -> IndexOverview {
        match self.run().0 {
            IndexEvent::Done { overview } => overview,
            other => panic!("the run ends completed, not {other:?}"),
        }
    }

    fn search(&self, query: &str) -> IndexSearchResults {
        let request = IndexSearchRequest {
            workspace: self.workspace(),
            query: query.to_string(),
        };
        search(&self.persistence.store.lock().unwrap(), &[], &request).unwrap()
    }

    fn texts(&self, query: &str) -> Vec<(String, i64)> {
        let mut found: Vec<_> = self
            .search(query)
            .texts
            .into_iter()
            .map(|hit| (hit.path, hit.line))
            .collect();
        found.sort();
        found
    }

    /// When each file was analysed, by path.
    fn analysed(&self) -> Vec<(String, Option<String>)> {
        let store = self.persistence.store.lock().unwrap();
        let files = store.project_index().list_files(&self.workspace(), None);
        files
            .unwrap()
            .into_iter()
            .map(|file| (file.relative_path, file.analyzed_at))
            .collect()
    }
}

fn sample(fixture: &Fixture) {
    fixture.write(".gitignore", "*.log\n/privado/\n");
    fixture.write("Cargo.toml", "[dependencies]\ntokio = \"1\"\n");
    fixture.write("Cargo.lock", "tokio");
    fixture.write(
        "src/lib.rs",
        "pub struct Mapa;\n\nimpl Mapa {\n    pub fn abrir_mapa(&self) {\n        // região costeira\n    }\n}\n",
    );
    fixture.write("web/app.ts", "export function abrir() {}\n");
    fixture.write("README.md", "# Projeto\n\nUma região calma.\n");
    fixture.write("dados.dat", [0_u8, 159, 146, 150]);
    fixture.write("grande.txt", "x".repeat(300 * 1024));
    fixture.write(".env", format!("CHAVE={SECRET}"));
    fixture.write("src/token_store.rs", format!("fn abrir_{SECRET}() {{}}"));
    fixture.write("server.pem", SECRET);
    fixture.write("debug.log", SECRET);
    fixture.write("privado/plano.rs", format!("// {SECRET}"));
    fixture.write("node_modules/x/index.js", format!("// {SECRET}"));
}

fn named(overview: &IndexOverview) -> Vec<(&str, i64)> {
    let mut excluded: Vec<_> = overview
        .excluded
        .iter()
        .map(|item| (item.name.as_str(), item.files))
        .collect();
    excluded.sort();
    excluded
}

#[test]
fn a_run_records_the_project_and_its_search_finds_symbols_and_text() {
    let fixture = Fixture::new("index-run");
    sample(&fixture);
    let overview = fixture.index();

    assert_eq!(
        overview.files, 5,
        ".gitignore, manifest, two sources, README"
    );
    assert_eq!((overview.symbols, overview.failed_files), (3, 0));
    let languages: Vec<_> = overview.languages.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(languages, ["Rust", "TypeScript"]);
    assert_eq!(overview.stack, ["Cargo", "Tokio"]);
    assert_eq!(
        named(&overview),
        [
            ("generated", 1),
            ("ignored", 3),
            ("not-text", 1),
            ("sensitive", 3),
            ("too-large", 1)
        ]
    );
    let run = overview.last_run.unwrap();
    assert_eq!(run.status, ProjectIndexRunStatus::Completed);
    assert!(run.completed_at.is_some() && run.note.is_none());

    let found = fixture.search("ABRIR");
    let symbols: Vec<_> = found
        .symbols
        .iter()
        .map(|hit| (hit.path.as_str(), hit.line, hit.name.as_str(), hit.kind))
        .collect();
    assert_eq!(
        symbols,
        [
            ("web/app.ts", 1, "abrir", ProjectSymbolKind::Function),
            (
                "src/lib.rs",
                4,
                "Mapa.abrir_mapa",
                ProjectSymbolKind::Method
            ),
        ],
        "the whole name comes before a part of a name"
    );
    assert_eq!(
        fixture.texts("regiao"),
        [("README.md".to_string(), 3), ("src/lib.rs".to_string(), 5)],
        "the words are compared without accents"
    );
    let excerpt = &fixture.search("região costeira").texts[0].excerpt;
    assert_eq!(excerpt, "// região costeira");
}

#[test]
fn sensitive_and_ignored_files_are_never_kept_nor_found() {
    let fixture = Fixture::new("index-sensitive");
    sample(&fixture);
    fixture.index();
    let found = fixture.search(SECRET);
    assert!(found.symbols.is_empty() && found.texts.is_empty());
    let analysed = fixture.analysed();
    let paths: Vec<&str> = analysed.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            ".gitignore",
            "Cargo.toml",
            "README.md",
            "dados.dat",
            "src/lib.rs",
            "web/app.ts"
        ]
    );

    // A row that an older rule would have let in is not returned either.
    let store = fixture.persistence.store.lock().unwrap();
    store
        .connection()
        .execute_batch(
            "PRAGMA foreign_keys=OFF;
             UPDATE project_index_files SET relative_path='web/secret.ts' WHERE relative_path='web/app.ts';
             UPDATE project_index_symbols SET relative_path='web/secret.ts' WHERE relative_path='web/app.ts';
             UPDATE semantic_units SET relative_path='web/secret.ts' WHERE relative_path='web/app.ts';
             PRAGMA foreign_keys=ON;",
        )
        .unwrap();
    drop(store);
    let found = fixture.search("abrir");
    assert!(found.symbols.iter().all(|hit| hit.path == "src/lib.rs"));
    assert!(found.texts.iter().all(|hit| hit.path == "src/lib.rs"));
}

#[cfg(unix)]
#[test]
fn a_link_is_not_followed_and_an_unreadable_file_is_a_failure() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new("index-link");
    let outside = Scratch::new("index-outside");
    fs::write(outside.path().join("fora.rs"), "fn de_fora() {}").unwrap();
    fixture.write("a.rs", "fn dentro() {}\n");
    fixture.write("b.rs", "fn fechado() {}\n");
    let root = fixture.project.path();
    std::os::unix::fs::symlink(outside.path(), root.join("pasta")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("fora.rs"), root.join("c.rs")).unwrap();
    fs::set_permissions(root.join("b.rs"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(root.join("b.rs")).is_ok() {
        return; // The tests run as root, which reads any file.
    }

    let overview = fixture.index();
    assert_eq!((overview.files, overview.failed_files), (1, 1));
    assert_eq!(overview.failures[0].path, "b.rs");
    assert!(fixture.search("de_fora").symbols.is_empty());

    // A failed file is tried again, and its failure goes away.
    fs::set_permissions(root.join("b.rs"), fs::Permissions::from_mode(0o600)).unwrap();
    let overview = fixture.index();
    assert_eq!((overview.files, overview.failed_files), (2, 0));
}

#[test]
fn a_second_run_analyses_only_what_changed_and_drops_what_is_gone() {
    let fixture = Fixture::new("index-again");
    for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
        fixture.write(name, format!("fn da_{}() {{}}\n", &name[..1]));
    }
    fixture.index();
    let before = fixture.analysed();
    std::thread::sleep(std::time::Duration::from_millis(20));

    fixture.write("b.rs", "fn novo_nome() {}\n");
    // The same content with a new time is not analysed again.
    fixture.write("c.rs", "fn da_c() {}\n");
    fs::remove_file(fixture.project.path().join("d.rs")).unwrap();
    let overview = fixture.index();
    let after = fixture.analysed();

    assert_eq!((overview.files, overview.symbols), (3, 3));
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], before[0], "a file that did not change is kept");
    assert_ne!(after[1], before[1], "a changed file is analysed again");
    assert_eq!(after[2], before[2], "the same content is kept");
    assert!(fixture.search("da_b").symbols.is_empty());
    assert!(fixture.texts("da_d").is_empty());
    assert_eq!(fixture.texts("novo_nome"), [("b.rs".to_string(), 1)]);
}

#[test]
fn a_cancelled_run_is_recorded_and_the_next_one_finishes_the_work() {
    let fixture = Fixture::new("index-cancel");
    for number in 0..80 {
        fixture.write(
            &format!("f{number:02}.rs"),
            format!("fn f{number}() {{}}\n"),
        );
    }
    let control = Arc::clone(&fixture.control);
    let (last, _) = fixture.run_with(|event| {
        if matches!(event, IndexEvent::Progress { processed, .. } if *processed > 0) {
            control.cancel();
        }
    });
    let IndexEvent::Cancelled { overview } = last else {
        panic!("the run ends cancelled, not {last:?}");
    };
    assert_eq!(
        overview.last_run.unwrap().status,
        ProjectIndexRunStatus::Cancelled
    );
    assert!(
        overview.files > 0 && overview.files < 80,
        "{}",
        overview.files
    );
    assert_eq!(fixture.index().files, 80);
}

#[test]
fn one_run_goes_on_at_a_time() {
    let fixture = Fixture::new("index-busy");
    let token = fixture.control.begin("/work/a").unwrap();
    assert_eq!(
        fixture.control.begin("/work/b").err(),
        Some(CommandError::IndexBusy)
    );
    assert!(fixture.control.is_running("/work/a") && !fixture.control.is_running("/work/b"));
    drop(token);
    assert!(fixture.control.begin("/work/b").is_ok());
}

#[test]
fn a_project_folder_that_goes_away_fails_the_run_and_keeps_the_index() {
    let fixture = Fixture::new("index-gone");
    fixture.write("a.rs", "fn a() {}\n");
    fixture.index();
    let token = fixture.control.begin(&fixture.workspace()).unwrap();
    let job = prepare(&fixture.persistence.store, &[], &fixture.workspace(), token).unwrap();
    fs::remove_dir_all(fixture.project.path()).unwrap();
    let IndexEvent::Failed { message } = job.run(&mut |_| {}) else {
        panic!("the run fails");
    };
    assert_eq!(message, CommandError::UnknownWorkspace.message());
    let store = fixture.persistence.store.lock().unwrap();
    let run = store.project_index().latest_run(&fixture.workspace());
    assert_eq!(run.unwrap().unwrap().status, ProjectIndexRunStatus::Failed);
    assert_eq!(fixture_files(&store, &fixture.workspace()), 1);
}

fn fixture_files(store: &lume_db::store::Store, workspace: &str) -> i64 {
    store.project_index().summary(workspace).unwrap().files
}

#[test]
fn a_project_that_is_not_authorized_is_refused_everywhere() {
    let fixture = Fixture::new("index-refused");
    let unknown = Path::new("/synthetic/never-saved").to_string_lossy();
    let store = fixture.persistence.store.lock().unwrap();
    let refused = Some(CommandError::UnknownWorkspace);
    assert_eq!(overview(&store, &[], &unknown, false).err(), refused);
    let request = IndexSearchRequest {
        workspace: unknown.to_string(),
        query: "a".to_string(),
    };
    assert_eq!(search(&store, &[], &request).err(), refused);
    drop(store);
    let token = fixture.control.begin(&unknown).unwrap();
    assert_eq!(
        prepare(&fixture.persistence.store, &[], &unknown, token).err(),
        refused
    );
    assert!(
        !fixture.control.is_running(&unknown),
        "a refusal frees the run"
    );
}

#[test]
fn odd_searches_are_text_and_not_syntax() {
    let fixture = Fixture::new("index-odd");
    fixture.write("a.rs", "fn a_b() {}\nfn axb() {}\n// 100% \"certo\"\n");
    fixture.index();
    for query in [
        "()",
        "\"",
        "*",
        "a OR",
        "NEAR(a b)",
        "%",
        "_",
        "\\",
        "-x",
        "col:a",
    ] {
        fixture.search(query);
    }
    assert_eq!(fixture.search("a_b").symbols.len(), 1);
    assert!(fixture.search("%").symbols.is_empty());
    assert_eq!(fixture.texts("\"certo\""), [("a.rs".to_string(), 3)]);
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

/// The commands through the real capabilities: the main window may call them, another window may not, and a request outside
/// the contract is refused.
#[test]
fn the_commands_are_granted_to_the_main_window_and_check_their_requests() {
    let fixture = Fixture::new("index-acl");
    fixture.write("a.rs", "fn alvo() {}\n");
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .manage(Arc::clone(&fixture.control))
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = |label: &str| {
        WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into()))
            .build()
            .expect("the window is created")
    };
    let main = window("main");
    let other = window("other");
    let call = |window: &WebviewWindow<MockRuntime>, command: &str, body: Value| {
        get_ipc_response(window, request(window, command, body))
            .map(|reply| reply.deserialize::<Value>().unwrap())
    };
    let workspace = fixture.workspace();

    let started = json!({ "input": { "workspace": workspace }, "onEvent": "__CHANNEL__:7" });
    assert_eq!(
        call(&main, "project_index_start", started.clone()),
        Ok(Value::Null)
    );
    let summary = || {
        let body = json!({ "input": { "workspace": workspace } });
        call(&main, "project_index_summary", body).unwrap()
    };
    let finished = (0..500).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        summary()["running"] == false
    });
    assert!(finished, "the run ends");
    assert_eq!(summary()["lastRun"]["status"], "completed");
    let found = call(
        &main,
        "project_index_search",
        json!({ "input": { "workspace": workspace, "query": "alvo" } }),
    )
    .unwrap();
    assert_eq!(found["symbols"][0]["path"], "a.rs");
    assert_eq!(
        call(&main, "project_index_cancel", json!({})),
        Ok(Value::Null)
    );

    for (command, input) in [
        ("project_index_summary", json!({})),
        ("project_index_summary", json!({ "workspace": 1 })),
        (
            "project_index_start",
            json!({ "workspace": workspace, "kind": "x" }),
        ),
        ("project_index_search", json!({ "workspace": workspace })),
        (
            "project_index_search",
            json!({ "workspace": workspace, "query": " " }),
        ),
        (
            "project_index_search",
            json!({ "workspace": workspace, "query": "a".repeat(201) }),
        ),
    ] {
        let body = json!({ "input": input, "onEvent": "__CHANNEL__:8" });
        let error = call(&main, command, body).expect_err("the request is refused");
        assert_eq!(error["code"], "invalid-input", "{command} {input}");
    }
    for command in [
        "project_index_summary",
        "project_index_start",
        "project_index_cancel",
        "project_index_search",
    ] {
        assert!(
            call(&other, command, started.clone()).is_err(),
            "{command} is not granted to another window"
        );
    }
}

/// A run writes to the data that an import replaces, so the import waits for its end.
#[test]
fn a_backup_is_not_imported_while_a_project_is_indexed() {
    let fixture = Fixture::new("index-import");
    let app = mock_builder()
        .manage(fixture.persistence.clone())
        .manage(Arc::clone(&fixture.control))
        .manage(Arc::new(lume_app::data_backup::PendingImport::default()))
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
        .build()
        .expect("the window is created");
    let confirm = || {
        let body = json!({ "input": "x" });
        get_ipc_response(&window, request(&window, "data_import_confirm", body))
            .expect_err("nothing is imported")["code"]
            .clone()
    };

    let token = fixture.control.begin("/work/other").expect("the first run");
    assert_eq!(confirm(), "index-busy");
    drop(token);
    assert_eq!(confirm(), "backup-preview-gone");
}
