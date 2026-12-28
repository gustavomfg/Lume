//! The local providers: the stored configuration, the checks of a question for a local model, and the calls. The calls run
//! against a fake server on loopback, on a port the system chose, through the real policy and transport. No test reaches the
//! ports of the presets, so a server that runs on this machine is never asked.

mod common;

use std::collections::BTreeMap;
use std::io::Write;

use common::Scratch;
use common::fake_provider::{KEY, events, head, limits, serve};
use lume_app::bootstrap::{self, Persistence};
use lume_app::credentials::OPENROUTER_REFERENCE;
use lume_app::error::CommandError;
use lume_app::local_provider::{
    LocalEndpoint, chat_run, failure_code, fetch_models, is_enabled, list, set_enabled,
};
use lume_app::provider_chat::{ChatEvent, ChatRequest, prepare, prepare_agents, run_chat};
use lume_app::{agent_profiles, command_handler, consent, services};
use lume_core::agent::AgentMode;
use lume_core::ai::ProviderSource;
use lume_core::ai::bindings::DefaultModelRequest;
use lume_core::ai::consent::ProjectConsentRequest;
use lume_core::ai::local::{LocalPreset, LocalSwitchRequest, ModelRoute};
use lume_core::ai::network::BUILTIN_APPROVALS;
use lume_core::limits::local_provider::MAXIMUM_RESPONSE_BYTES;
use lume_db::store::Store;
use lume_secrets::SecretString;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{WebviewWindow, WebviewWindowBuilder};

const LOCAL_MODEL: &str = "ollama@llama3.2:3b";
const KEY_REFERENCE: &str = "00000000-0000-4000-8000-000000000001";

fn fixture(name: &str) -> (Scratch, Persistence) {
    let scratch = Scratch::new(name);
    let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
    (scratch, persistence)
}

fn project(scratch: &Scratch, persistence: &Persistence) -> String {
    let folder = scratch.path().join("app");
    std::fs::create_dir(&folder).expect("the folder is created");
    let path = folder.to_string_lossy().into_owned();
    let guard = persistence.store.lock().expect("the store is open");
    guard
        .workspaces()
        .touch(&path)
        .expect("the project is saved");
    path
}

fn switch(store: &Store, preset: LocalPreset, enabled: bool) {
    set_enabled(store, LocalSwitchRequest { preset, enabled }).expect("the switch is stored");
}

fn set_default(store: &Store, workspace: &str, model: &str) {
    let request = DefaultModelRequest {
        workspace: workspace.to_string(),
        model_id: json!(model),
    };
    services::models_set_default(store, &[], request).expect("the model is stored");
}

fn save_key_reference(store: &Store) {
    let values = BTreeMap::from([(OPENROUTER_REFERENCE.to_string(), KEY_REFERENCE.to_string())]);
    store
        .settings()
        .set(&values)
        .expect("the reference is saved");
}

fn question(workspace: &str, agents: &[AgentMode]) -> ChatRequest {
    ChatRequest {
        workspace: workspace.to_string(),
        question: "O que mudou?".to_string(),
        mode: AgentMode::Review,
        agents: agents.to_vec(),
    }
}

#[test]
fn a_provider_is_off_until_it_is_turned_on_and_its_configuration_is_kept_once() {
    let (_scratch, persistence) = fixture("local-switch");
    let guard = persistence.store.lock().expect("the store is open");
    assert!(list(&guard).unwrap().iter().all(|view| !view.enabled));

    switch(&guard, LocalPreset::Ollama, false);
    assert!(
        guard.provider_configurations().list().unwrap().is_empty(),
        "turning off what was never on stores nothing"
    );
    switch(&guard, LocalPreset::Ollama, true);
    switch(&guard, LocalPreset::Ollama, false);
    assert!(!is_enabled(&guard, LocalPreset::Ollama).unwrap());
    switch(&guard, LocalPreset::Ollama, true);
    assert!(is_enabled(&guard, LocalPreset::Ollama).unwrap());
    assert!(!is_enabled(&guard, LocalPreset::LmStudio).unwrap());

    let rows = guard.provider_configurations().list().unwrap();
    assert_eq!(rows.len(), 1, "one configuration, updated in place");
    assert_eq!(rows[0].source, ProviderSource::Local);
    assert_eq!(rows[0].base_url, "http://127.0.0.1:11434/v1");
    assert!(!rows[0].requires_authentication && !rows[0].credential_configured);
}

#[test]
fn a_stored_row_that_is_not_the_preset_counts_for_nothing() {
    let (_scratch, persistence) = fixture("local-tampered");
    let guard = persistence.store.lock().expect("the store is open");
    switch(&guard, LocalPreset::Ollama, true);
    for change in [
        "base_url='http://10.0.0.5:11434/v1'",
        "base_url='http://127.0.0.1:22/v1'",
        "base_url='http://127.0.0.1:11434/v1', source='remote'",
        "source='local', requires_authentication=1",
    ] {
        guard
            .connection()
            .execute(&format!("UPDATE provider_configs SET {change}"), [])
            .expect("the row is changed");
        assert!(
            !is_enabled(&guard, LocalPreset::Ollama).unwrap(),
            "{change}"
        );
    }
}

#[test]
fn a_question_for_a_local_model_needs_no_consent_and_no_key_but_every_other_check() {
    let (scratch, persistence) = fixture("local-prepare");
    let workspace = project(&scratch, &persistence);
    let guard = persistence.store.lock().expect("the store is open");
    set_default(&guard, &workspace, LOCAL_MODEL);
    let ask = |enabled| prepare(&guard, &[], question(&workspace, &[]), enabled, None);

    assert_eq!(ask(true), Err(CommandError::LocalProviderOff));
    switch(&guard, LocalPreset::Ollama, true);
    save_key_reference(&guard);
    let prepared = ask(true).expect("a local question is ready");
    assert_eq!(prepared.route, ModelRoute::parse(LOCAL_MODEL).unwrap());
    assert_eq!(
        prepared.key_reference, None,
        "the saved key is not even named for a local model"
    );
    assert_eq!(ask(false), Err(CommandError::ChatDisabled));

    guard
        .connection()
        .execute("UPDATE workspaces SET authorized = 0", [])
        .expect("the project is marked as restored");
    assert_eq!(ask(true), Err(CommandError::UnknownWorkspace));
}

#[test]
fn one_agent_on_openrouter_asks_for_the_consent_and_the_key_of_the_whole_question() {
    use AgentMode::{Build, Review};
    let (scratch, persistence) = fixture("local-mixed");
    let workspace = project(&scratch, &persistence);
    {
        let guard = persistence.store.lock().expect("the store is open");
        switch(&guard, LocalPreset::Ollama, true);
        set_default(&guard, &workspace, "openai/gpt-4o");
        let request = json!({ "mode": "review", "instruction": "Revise.", "model": LOCAL_MODEL });
        agent_profiles::set(&guard, &serde_json::from_value(request).unwrap())
            .expect("an agent may have a local model of its own");
    }
    let ask = |agents: &[AgentMode]| {
        let guard = persistence.store.lock().expect("the store is open");
        let profiles = agent_profiles::load(&guard).expect("the agents are read");
        prepare_agents(&guard, &[], question(&workspace, agents), true, &profiles)
    };
    assert!(
        ask(&[Review]).is_ok(),
        "the local agent alone needs nothing"
    );
    assert_eq!(ask(&[Review, Build]), Err(CommandError::ConsentRequired));
    consent::grant(
        &persistence.store,
        ProjectConsentRequest {
            workspace: workspace.clone(),
        },
    )
    .expect("the consent is granted");
    assert_eq!(ask(&[Review, Build]), Err(CommandError::KeyNotConfigured));
    save_key_reference(&persistence.store.lock().unwrap());
    let prepared = ask(&[Review, Build]).expect("ready");
    assert_eq!(prepared.key_reference.as_deref(), Some(KEY_REFERENCE));
}

#[test]
fn the_call_of_a_local_model_drops_the_key_and_the_remote_call_keeps_its_policy() {
    let key = || Some(SecretString::from(KEY.to_string()));
    let local = ModelRoute::parse(LOCAL_MODEL).unwrap();
    let run = chat_run(&local, key(), "{}".to_string()).expect("a local call");
    assert!(run.key.is_none());
    assert_eq!(run.source, ProviderSource::Local);
    assert_eq!(run.approvals, vec![LocalPreset::Ollama.approval()]);
    assert_eq!(run.url, "http://127.0.0.1:11434/v1/chat/completions");

    let remote = ModelRoute::parse("openai/gpt-4o").unwrap();
    let run = chat_run(&remote, key(), "{}".to_string()).expect("a remote call");
    assert_eq!(run.source, ProviderSource::Remote);
    assert_eq!(run.approvals, BUILTIN_APPROVALS.to_vec());
    assert!(run.url.starts_with("https://openrouter.ai/"));
    assert_eq!(
        chat_run(&remote, None, "{}".to_string()).err(),
        Some(CommandError::KeyNotConfigured)
    );
}

#[test]
fn a_local_answer_streams_and_no_authorization_header_reaches_the_server() {
    let server = serve(|_, stream| {
        let body = format!("{}data: [DONE]\n\n", events(&["ol", "á"]));
        let _ = stream.write_all(format!("{}{body}", head("200 OK", "")).as_bytes());
    });
    let endpoint = LocalEndpoint::on_loopback(server.port);
    let mut seen = Vec::new();
    // The second call is given the key by mistake: the call drops it, because its source is local.
    for key in [None, Some(SecretString::from(KEY.to_string()))] {
        let mut run = endpoint.chat_run("{\"model\":\"llama3.2:3b\"}".to_string(), limits());
        run.key = key;
        tauri::async_runtime::block_on(run_chat(run, &mut |event| seen.push(event)));
    }
    let answer = |text: &str| ChatEvent::Delta {
        text: text.to_string(),
    };
    let once = [answer("ol"), answer("á"), ChatEvent::Done];
    assert_eq!(seen, [once.clone(), once].concat());
    let requests = server.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    for request in requests {
        assert!(request.starts_with("POST /v1/chat/completions "));
        assert!(!request.to_ascii_lowercase().contains("authorization"));
        assert!(!request.contains(KEY));
    }
}

fn models_from(
    reply: impl Fn(&mut std::net::TcpStream) + Send + Sync + 'static,
) -> (Result<Vec<String>, CommandError>, Vec<String>) {
    let server = serve(move |_, stream| reply(stream));
    let read = fetch_models(LocalPreset::Ollama, LocalEndpoint::on_loopback(server.port));
    let models = tauri::async_runtime::block_on(read)
        .map(|models| models.into_iter().map(|model| model.id).collect());
    let requests = server.requests.lock().unwrap().clone();
    (models, requests)
}

fn json_reply(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn the_model_list_is_read_without_a_credential_and_leaves_cloud_models_out() {
    let (models, requests) = models_from(|stream| {
        let body = r#"{"data":[{"id":"llama3.2:3b"},{"id":"gemma4:cloud"}]}"#;
        let _ = stream.write_all(json_reply(body).as_bytes());
    });
    assert_eq!(models, Ok(vec![LOCAL_MODEL.to_string()]));
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /v1/models "));
    assert!(!requests[0].to_ascii_lowercase().contains("authorization"));
}

#[test]
fn a_reply_that_is_not_a_list_a_redirect_and_a_large_reply_are_refused() {
    let (html, _) = models_from(|stream| {
        let _ = stream.write_all(json_reply("<html>").as_bytes());
    });
    assert_eq!(html, Err(CommandError::LocalInvalid));
    let (redirect, requests) = models_from(|stream| {
        let _ = stream.write_all(
            b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    });
    assert_eq!(redirect, Err(CommandError::LocalInvalid));
    assert_eq!(requests.len(), 1, "the redirect is not followed");
    let (large, _) = models_from(|stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            MAXIMUM_RESPONSE_BYTES + 1
        );
        let _ = stream.write_all(head.as_bytes());
    });
    assert_eq!(large, Err(CommandError::LocalInvalid));
}

#[test]
fn a_server_that_is_not_running_is_unreachable() {
    // The port is taken from the system and released, so nothing listens on it.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    let read = fetch_models(LocalPreset::Ollama, LocalEndpoint::on_loopback(port));
    assert_eq!(
        tauri::async_runtime::block_on(read),
        Err(CommandError::LocalUnreachable)
    );
}

#[test]
fn a_local_failure_has_its_own_code_and_a_remote_one_keeps_it() {
    let local = ModelRoute::parse(LOCAL_MODEL).unwrap();
    let remote = ModelRoute::parse("a/b").unwrap();
    for (code, expected) in [
        ("transport", "local-unreachable"),
        ("provider-unauthorized", "local-refused"),
        ("timeout", "timeout"),
    ] {
        assert_eq!(failure_code(&local, code.to_string()), expected);
        assert_eq!(failure_code(&remote, code.to_string()), code);
    }
}

fn call(window: &WebviewWindow<MockRuntime>, command: &str, body: Value) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: command.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: window.url().expect("the window has a URL"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(window, request).map(|body| body.deserialize().expect("the body is JSON"))
}

#[test]
fn the_commands_are_granted_to_the_main_window_and_take_a_preset_only() {
    let (_scratch, persistence) = fixture("local-acl");
    let app = mock_builder()
        .invoke_handler(command_handler())
        .manage(persistence)
        .build(lume_app::context())
        .expect("the application builds");
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("the window is created");

    let listed = call(&main, "local_providers_list", json!({})).expect("the list is granted");
    assert_eq!(
        listed[0],
        json!({ "preset": "ollama", "name": "Ollama", "address": "127.0.0.1:11434", "enabled": false })
    );
    let off = call(
        &main,
        "local_provider_models",
        json!({ "input": { "preset": "ollama" } }),
    );
    assert_eq!(
        off.expect_err("a provider that is off is not asked")["code"],
        "local-provider-off"
    );
    for (command, input) in [
        ("local_provider_models", json!({ "preset": "outro" })),
        (
            "local_provider_models",
            json!({ "preset": "ollama", "baseUrl": "http://10.0.0.1" }),
        ),
        ("local_provider_set_enabled", json!({ "preset": "ollama" })),
        (
            "local_provider_set_enabled",
            json!({ "preset": "ollama", "enabled": true, "port": 22 }),
        ),
    ] {
        let refused = call(&main, command, json!({ "input": input }));
        assert_eq!(
            refused.expect_err("the input is refused")["code"],
            "invalid-input"
        );
    }
    let on = json!({ "input": { "preset": "lm-studio", "enabled": true } });
    let stored = call(&main, "local_provider_set_enabled", on).expect("the switch is granted");
    assert_eq!(stored[1]["enabled"], true);

    let other = WebviewWindowBuilder::new(&app, "other", Default::default())
        .build()
        .expect("the window is created");
    for command in [
        "local_providers_list",
        "local_provider_set_enabled",
        "local_provider_models",
    ] {
        let refused = call(&other, command, json!({ "input": { "preset": "ollama" } }));
        let error = refused.expect_err("another window is refused");
        assert!(error.to_string().contains("not allowed"), "{error}");
    }
}
