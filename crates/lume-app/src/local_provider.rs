//! The local providers of Ajustes › Modelo local: Ollama and LM Studio on this machine.
//!
//! A provider is turned on by its preset, and the configuration is kept through the provider configurations of the store.
//! The window sends the preset only. The address a call uses is always the one of the preset in `lume_core::ai::local`, never
//! the text of the stored row, and a row that does not match its preset exactly counts for nothing, so a changed database
//! cannot point a call elsewhere.
//!
//! Every call goes through the provider transport with a local source: loopback only, on the preset's port, the address
//! checked and pinned, no proxy, no redirect, the time and size caps. No credential is read for a local provider, and none
//! is sent.

use std::sync::Arc;
use std::time::Duration;

use lume_core::ai::ProviderSource;
use lume_core::ai::catalog::CatalogError;
use lume_core::ai::local::{
    LocalModel, LocalModelsRequest, LocalPreset, LocalProviderView, LocalSwitchRequest, ModelRoute,
    parse_local_models,
};
use lume_core::ai::network::{Approval, BUILTIN_APPROVALS};
use lume_core::ai::openrouter::ChatFailure;
use lume_core::ai::provider_configuration::{
    ProviderConfigurationInput, ProviderConfigurationSummary, ProviderConfigurationType,
};
use lume_core::limits::local_provider::{LIST_TIMEOUT_MS, MAXIMUM_RESPONSE_BYTES};
use lume_db::repositories::provider_configurations::CredentialChange;
use lume_db::store::Store;
use lume_secrets::SecretString;
use tauri::State;

use crate::bootstrap::Persistence;
use crate::commands::{blocking, lock};
use crate::error::CommandError;
use crate::provider_chat::{ChatRun, OPENROUTER_CHAT_URL};
use crate::provider_transport::{Limits, SystemResolver, fetch_json, verify_target};

/// Where the calls of a local provider go: its approval and its base URL.
#[derive(Debug, Clone)]
pub struct LocalEndpoint {
    approval: Approval,
    base_url: String,
}

impl LocalEndpoint {
    pub fn of(preset: LocalPreset) -> Self {
        Self {
            approval: preset.approval(),
            base_url: preset.base_url(),
        }
    }

    /// The endpoint of a fake server of the tests, on a port the system chose. The commands use [`LocalEndpoint::of`].
    pub fn on_loopback(port: u16) -> Self {
        Self {
            approval: Approval {
                host: "127.0.0.1",
                port,
                source: ProviderSource::Local,
            },
            base_url: format!("http://127.0.0.1:{port}/v1"),
        }
    }

    /// The chat call to this endpoint. It takes no key, so none can be sent.
    pub fn chat_run(&self, body: String, limits: Limits) -> ChatRun {
        ChatRun {
            approvals: vec![self.approval],
            resolver: Arc::new(SystemResolver),
            source: ProviderSource::Local,
            url: format!("{}/chat/completions", self.base_url),
            key: None,
            body,
            limits,
        }
    }
}

/// The call that asks the provider of `route`. A local route drops the key; OpenRouter needs one.
pub fn chat_run(
    route: &ModelRoute,
    key: Option<SecretString>,
    body: String,
) -> Result<ChatRun, CommandError> {
    match route.preset() {
        Some(preset) => Ok(LocalEndpoint::of(preset).chat_run(body, Limits::beta_one())),
        None => Ok(ChatRun {
            approvals: BUILTIN_APPROVALS.to_vec(),
            resolver: Arc::new(SystemResolver),
            source: ProviderSource::Remote,
            url: OPENROUTER_CHAT_URL.to_string(),
            key: Some(key.ok_or(CommandError::KeyNotConfigured)?),
            body,
            limits: Limits::beta_one(),
        }),
    }
}

/// The code the window gets for a failed call. The words of the general codes name OpenRouter, so a local call that could
/// not be made, or that the server refused, has codes of its own.
pub fn failure_code(route: &ModelRoute, code: String) -> String {
    if route.preset().is_none() {
        return code;
    }
    match code.as_str() {
        "transport" | "provider-unavailable" => CommandError::LocalUnreachable.code().to_string(),
        "provider-unauthorized"
        | "provider-rate-limited"
        | "provider-rejected"
        | "provider-error" => "local-refused".to_string(),
        _ => code,
    }
}

fn configuration(preset: LocalPreset, enabled: bool) -> ProviderConfigurationInput {
    ProviderConfigurationInput {
        provider_type: ProviderConfigurationType::ChatCompletions,
        display_name: preset.name().to_string(),
        source: ProviderSource::Local,
        base_url: preset.base_url(),
        enabled,
        requires_authentication: false,
        timeout_ms: LIST_TIMEOUT_MS,
    }
}

/// Whether a stored row is the configuration of the preset: a local source at the preset's own address, with no credential.
fn is_of(row: &ProviderConfigurationSummary, preset: LocalPreset) -> bool {
    row.source == ProviderSource::Local
        && row.base_url == preset.base_url()
        && !row.requires_authentication
        && !row.credential_configured
}

fn rows(store: &Store) -> Result<Vec<ProviderConfigurationSummary>, CommandError> {
    store
        .provider_configurations()
        .list()
        .map_err(|_| CommandError::Persistence)
}

/// Whether the person turned the provider on.
pub fn is_enabled(store: &Store, preset: LocalPreset) -> Result<bool, CommandError> {
    Ok(rows(store)?
        .iter()
        .any(|row| row.enabled && is_of(row, preset)))
}

/// The local providers, in the order of the presets.
pub fn list(store: &Store) -> Result<Vec<LocalProviderView>, CommandError> {
    let rows = rows(store)?;
    Ok(LocalPreset::ALL
        .into_iter()
        .map(|preset| LocalProviderView {
            preset,
            name: preset.name().to_string(),
            address: preset.address(),
            enabled: rows.iter().any(|row| row.enabled && is_of(row, preset)),
        })
        .collect())
}

/// Turns a provider on or off, and returns the providers as stored afterwards. The configuration is kept when it is turned
/// off, and the models chosen from it are kept too: a question for one of them is refused until it is on again.
pub fn set_enabled(
    store: &Store,
    request: LocalSwitchRequest,
) -> Result<Vec<LocalProviderView>, CommandError> {
    let LocalSwitchRequest { preset, enabled } = request;
    let known: Vec<String> = rows(store)?
        .into_iter()
        .filter(|row| is_of(row, preset))
        .map(|row| row.id)
        .collect();
    let configurations = store.provider_configurations();
    if known.is_empty() && enabled {
        configurations
            .create(configuration(preset, true), None)
            .map_err(|_| CommandError::Persistence)?;
    }
    for id in known {
        configurations
            .update(&id, configuration(preset, enabled), CredentialChange::Keep)
            .map_err(|_| CommandError::Persistence)?;
    }
    list(store)
}

fn list_failure(failure: ChatFailure) -> CommandError {
    match failure {
        ChatFailure::Transport | ChatFailure::Timeout | ChatFailure::Unavailable => {
            CommandError::LocalUnreachable
        }
        _ => CommandError::LocalInvalid,
    }
}

/// Reads the models of a local server. It is also the connection test: a list, even an empty one, is a server that answers.
pub async fn fetch_models(
    preset: LocalPreset,
    endpoint: LocalEndpoint,
) -> Result<Vec<LocalModel>, CommandError> {
    let target = tauri::async_runtime::spawn_blocking(move || {
        verify_target(
            &[endpoint.approval],
            &SystemResolver,
            &format!("{}/models", endpoint.base_url),
            ProviderSource::Local,
        )
    })
    .await
    .map_err(|_| CommandError::Internal)?
    .map_err(list_failure)?;
    let timeout = Duration::from_millis(LIST_TIMEOUT_MS);
    let limits = Limits {
        stall: timeout,
        total: timeout,
        reply_bytes: MAXIMUM_RESPONSE_BYTES,
        ..Limits::beta_one()
    };
    let body = fetch_json(&target, &limits).await.map_err(list_failure)?;
    parse_local_models(preset, &body).map_err(|error| match error {
        CatalogError::Invalid | CatalogError::TooMany => CommandError::LocalInvalid,
    })
}

/// The local providers and whether each is on. There is no argument, and nothing is connected.
#[tauri::command]
pub async fn local_providers_list(
    state: State<'_, Persistence>,
) -> Result<Vec<LocalProviderView>, CommandError> {
    let store = state.store.clone();
    blocking(move || list(&*lock(&store)?)).await
}

/// Turns a local provider on or off. The argument is `{ input: { preset, enabled } }`; an address is refused as an unknown
/// field. The reply is the providers as stored afterwards.
#[tauri::command]
pub async fn local_provider_set_enabled(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<Vec<LocalProviderView>, CommandError> {
    let request: LocalSwitchRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = state.store.clone();
    blocking(move || set_enabled(&*lock(&store)?, request)).await
}

/// The models of a local provider, read from its server now. The argument is `{ input: { preset } }`. A provider that is off
/// is refused before any connection.
#[tauri::command]
pub async fn local_provider_models(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<Vec<LocalModel>, CommandError> {
    let LocalModelsRequest { preset } =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = state.store.clone();
    let enabled = blocking(move || is_enabled(&*lock(&store)?, preset)).await?;
    if !enabled {
        return Err(CommandError::LocalProviderOff);
    }
    fetch_models(preset, LocalEndpoint::of(preset)).await
}
