//! The start with a damaged database: what is offered, what is refused, and what a restore leaves. The commands run through
//! Tauri's mock runtime, with the capabilities of the application.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::Scratch;
use lume_app::bootstrap::{self, BootstrapError, Persistence};
use lume_app::command_names;
use lume_app::data_backup::PendingImport;
use lume_app::startup_recovery::{ALLOWED, Startup, open_or_recover};
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const DAMAGED: &[u8] = b"this is not a database, and it is long enough to be read as a header";

/// A data folder with one authorized project and one copy, whose database was then damaged.
fn damaged_folder(scratch: &Scratch) -> String {
    let persistence = bootstrap::open(scratch.path()).expect("the shell opens");
    let store = persistence.store.lock().expect("store");
    store.workspaces().touch("/work/app").expect("project");
    let copy = store.create_recovery_snapshot(5).expect("copy");
    drop(store);
    drop(persistence);
    for sidecar in ["lume.db-wal", "lume.db-shm"] {
        let _ = fs::remove_file(scratch.path().join(sidecar));
    }
    fs::write(scratch.path().join("lume.db"), DAMAGED).expect("damage");
    copy.file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned()
}

fn app_of(startup: Startup) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let builder = mock_builder().manage(Arc::new(PendingImport::default()));
    let builder = match startup {
        Startup::Ready(persistence) => builder.manage(persistence),
        Startup::Damaged(recovery) => builder.manage(Arc::new(recovery)),
    };
    let app = builder
        .invoke_handler(lume_app::command_handler())
        .build(lume_app::context())
        .expect("the mock application builds");
    let window = WebviewWindowBuilder::new(&app, "main", WebviewUrl::App("index.html".into()))
        .build()
        .expect("the window is created");
    (app, window)
}

fn call(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> Result<Value, Value> {
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.to_string(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: window.url().expect("the window has the URL of its page"),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map(|body| body.deserialize::<Value>().expect("the body is JSON"))
}

fn code(result: Result<Value, Value>) -> Value {
    result.expect_err("the command is refused")["code"].clone()
}

fn quarantined(directory: &Path) -> Vec<Vec<u8>> {
    fs::read_dir(directory)
        .expect("folder")
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("database-corrupt-")
        })
        .map(|entry| fs::read(entry.path().join("lume.db")).expect("the damaged file"))
        .collect()
}

#[test]
fn with_a_damaged_database_only_the_recovery_commands_run() {
    let scratch = Scratch::new("damaged-gate");
    let copy = damaged_folder(&scratch);
    let (_app, window) = app_of(open_or_recover(scratch.path(), None).expect("a recovery"));

    for command in command_names::ALL {
        if !ALLOWED.contains(command) {
            assert_eq!(
                code(call(&window, command, json!({ "input": {} }))),
                "database-damaged",
                "{command}"
            );
        }
    }
    assert_eq!(
        call(&window, "recovery_status", json!({})),
        Ok(json!({ "needed": true }))
    );
    let listed = call(&window, "data_copies_list", json!({})).expect("the copies");
    assert_eq!(listed[0]["name"], json!(copy));
    assert_eq!(
        fs::read(scratch.path().join("lume.db")).expect("database"),
        DAMAGED,
        "nothing is restored without a choice"
    );
}

#[test]
fn a_chosen_copy_opens_the_application_with_unauthorized_projects() {
    let scratch = Scratch::new("damaged-restore");
    let copy = damaged_folder(&scratch);
    let keys = scratch.path().join("keys");
    let startup = open_or_recover(scratch.path(), Some(keys.clone())).expect("a recovery");
    let (app, window) = app_of(startup);

    for name in ["../lume.db", "outra.db", "lume.db"] {
        assert_eq!(
            code(call(&window, "recovery_restore", json!({ "input": name }))),
            "unknown-copy"
        );
    }
    assert_eq!(
        code(call(&window, "recovery_restore", json!({ "input": 3 }))),
        "invalid-input"
    );
    assert!(quarantined(scratch.path()).is_empty());

    call(&window, "recovery_restore", json!({ "input": copy })).expect("the restore");

    assert_eq!(
        call(&window, "recovery_status", json!({})),
        Ok(json!({ "needed": false }))
    );
    let page = call(
        &window,
        "workspaces_list",
        json!({ "input": { "limit": 10 } }),
    )
    .expect("the application works without a restart");
    assert_eq!(page["items"][0]["path"], "/work/app");
    assert_eq!(page["items"][0]["authorized"], false);
    assert_eq!(app.state::<Persistence>().key_directory, keys);
    assert_eq!(quarantined(scratch.path()), [DAMAGED]);
    assert_eq!(
        code(call(&window, "recovery_restore", json!({ "input": copy }))),
        "recovery-not-needed"
    );
}

#[test]
fn a_healthy_start_offers_no_restore() {
    let scratch = Scratch::new("healthy-start");
    let (_app, window) = app_of(open_or_recover(scratch.path(), None).expect("a start"));

    assert_eq!(
        call(&window, "recovery_status", json!({})),
        Ok(json!({ "needed": false }))
    );
    assert_eq!(
        code(call(&window, "recovery_restore", json!({ "input": "x" }))),
        "recovery-not-needed"
    );
    assert_eq!(call(&window, "data_copies_list", json!({})), Ok(json!([])));
    let copies = call(&window, "data_copy_create", json!({})).expect("a copy");
    assert_eq!(copies.as_array().expect("list").len(), 1);
    assert_eq!(
        code(call(
            &window,
            "data_import_confirm",
            json!({ "input": "x" })
        )),
        "backup-preview-gone"
    );
    assert_eq!(
        code(call(&window, "data_import_confirm", json!({ "input": "" }))),
        "invalid-input"
    );
}

/// A database of a newer version is not damaged: the start still stops, and nothing is offered in its place.
#[test]
fn a_database_that_is_not_damaged_still_stops_the_start() {
    let scratch = Scratch::new("newer-database");
    {
        let persistence = bootstrap::open(scratch.path()).expect("the shell opens");
        let store = persistence.store.lock().expect("store");
        store
            .connection()
            .pragma_update(None, "user_version", 99)
            .expect("a newer version");
    }

    assert!(matches!(
        open_or_recover(scratch.path(), None),
        Err(BootstrapError::Database(_))
    ));
}
