//! The local providers: OpenAI-compatible servers that run on this machine (Ollama and LM Studio), and the route of a model,
//! which says which provider answers with it.
//!
//! A local provider is a preset. Its host and port are fixed here, and the window names a preset by its identifier, never
//! an address. The network policy of `ai::network` still decides: the source is local, so only loopback is reached, and the
//! approval of a preset covers its own port and no other.
//!
//! A model of a local provider is written `preset@model` wherever a model is one text, such as an agent's own model. The
//! character `@` is not allowed in an OpenRouter identifier, so the two forms never overlap, and a stored identifier without
//! it keeps meaning OpenRouter.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ProviderSource;
use super::bindings::OPENROUTER_PROVIDER_ID;
use super::catalog::CatalogError;
use super::model::ModelReference;
use super::network::Approval;
use super::openrouter::validated_model_id;
use crate::limits::local_provider::MAXIMUM_MODELS;
use crate::limits::provider_chat::MAXIMUM_MODEL_CHARACTERS;
use crate::validation::ContractError;

/// The separator of a preset and its model in one text.
const SEPARATOR: char = '@';

/// The host of every preset. It is an address, not a name, so no lookup can point it elsewhere.
const LOOPBACK: &str = "127.0.0.1";

/// The built-in local providers, from section 5 of `docs/provider-allowlist-design.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalPreset {
    Ollama,
    LmStudio,
}

impl LocalPreset {
    /// The presets in the order Ajustes lists them.
    pub const ALL: [Self; 2] = [Self::Ollama, Self::LmStudio];

    /// The identifier: what the window sends, and the provider of a stored model binding.
    pub fn id(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::LmStudio => "lm-studio",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
        }
    }

    pub fn port(self) -> u16 {
        match self {
            Self::Ollama => 11434,
            Self::LmStudio => 1234,
        }
    }

    /// The host and the port, as Ajustes shows them.
    pub fn address(self) -> String {
        format!("{LOOPBACK}:{}", self.port())
    }

    /// The base URL kept in the configuration.
    pub fn base_url(self) -> String {
        format!("http://{}/v1", self.address())
    }

    /// The approval of this preset: loopback, its own port, and a local source.
    pub fn approval(self) -> Approval {
        Approval {
            host: LOOPBACK,
            port: self.port(),
            source: ProviderSource::Local,
        }
    }
}

/// Which provider answers with a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelRoute {
    OpenRouter(String),
    Local {
        preset: LocalPreset,
        model_id: String,
    },
}

impl ModelRoute {
    /// Reads a model written as one text: `preset@model` for a local provider, `vendor/name` for OpenRouter.
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let Some((preset, model_id)) = text.split_once(SEPARATOR) else {
            return validated_model_id(text).map(|id| Self::OpenRouter(id.to_string()));
        };
        let preset =
            LocalPreset::from_id(preset).ok_or_else(|| ContractError::invalid("modelId"))?;
        Self::local(preset, model_id)
    }

    /// A model of a local provider, with its identifier checked.
    pub fn local(preset: LocalPreset, model_id: &str) -> Result<Self, ContractError> {
        Ok(Self::Local {
            preset,
            model_id: validated_local_model_id(model_id)?.to_string(),
        })
    }

    /// The route of a stored binding, or `None` when its provider does not answer the chat or its model is not valid.
    pub fn from_reference(reference: &ModelReference) -> Option<Self> {
        if reference.provider_id == OPENROUTER_PROVIDER_ID {
            let id = validated_model_id(&reference.model_id).ok()?;
            return Some(Self::OpenRouter(id.to_string()));
        }
        Self::local(
            LocalPreset::from_id(&reference.provider_id)?,
            &reference.model_id,
        )
        .ok()
    }

    /// The binding that stores this model.
    pub fn reference(&self) -> ModelReference {
        let provider_id = match self {
            Self::OpenRouter(_) => OPENROUTER_PROVIDER_ID,
            Self::Local { preset, .. } => preset.id(),
        };
        ModelReference {
            provider_id: provider_id.to_string(),
            model_id: self.model_id().to_string(),
        }
    }

    /// The identifier the provider knows, which goes in the request.
    pub fn model_id(&self) -> &str {
        match self {
            Self::OpenRouter(model_id) | Self::Local { model_id, .. } => model_id,
        }
    }

    /// The model as one text, which [`ModelRoute::parse`] reads back.
    pub fn choice(&self) -> String {
        match self {
            Self::OpenRouter(model_id) => model_id.clone(),
            Self::Local { preset, model_id } => format!("{}{SEPARATOR}{model_id}", preset.id()),
        }
    }

    /// The model as the person reads it: a local one names its provider.
    pub fn label(&self) -> String {
        match self {
            Self::OpenRouter(model_id) => model_id.clone(),
            Self::Local { preset, model_id } => format!("{model_id} · {}", preset.name()),
        }
    }

    pub fn preset(&self) -> Option<LocalPreset> {
        match self {
            Self::OpenRouter(_) => None,
            Self::Local { preset, .. } => Some(*preset),
        }
    }
}

/// Checks the identifier of a local model. Local servers use names (`llama3.2:3b`), paths (`hf.co/org/name:Q4_K_M`) and
/// variants (`name@q4_k_m`). An Ollama cloud model is refused: the local server would send the project to another machine,
/// and a local provider is used without a consent because nothing leaves this one.
pub fn validated_local_model_id(value: &str) -> Result<&str, ContractError> {
    let length = value.chars().count();
    let allowed = value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | ':' | '-' | '@' | '+'));
    if length == 0 || length > MAXIMUM_MODEL_CHARACTERS || !allowed || is_cloud_model(value) {
        return Err(ContractError::invalid("modelId"));
    }
    Ok(value)
}

/// Whether a tag names a model that runs in the provider's cloud: `gemma4:cloud`, `gpt-oss:120b-cloud`.
fn is_cloud_model(value: &str) -> bool {
    value.rsplit_once(':').is_some_and(|(_, tag)| {
        let tag = tag.to_ascii_lowercase();
        tag == "cloud" || tag.ends_with("-cloud")
    })
}

/// One model of a local server, as the window shows it. `id` is the [`ModelRoute::choice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LocalModel {
    pub id: String,
    pub name: String,
}

/// Reads the reply of `GET /v1/models`. Only the identifiers are read; one that is not valid, or repeats, is dropped, and
/// the rest is sorted by name. The reply is untrusted, and nothing else of it is kept.
pub fn parse_local_models(
    preset: LocalPreset,
    body: &[u8],
) -> Result<Vec<LocalModel>, CatalogError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| CatalogError::Invalid)?;
    let entries = match value.get("data") {
        Some(Value::Array(entries)) => entries.as_slice(),
        // Ollama writes `null` when no model is installed.
        Some(Value::Null) => &[],
        _ => return Err(CatalogError::Invalid),
    };
    if entries.len() > MAXIMUM_MODELS {
        return Err(CatalogError::TooMany);
    }
    let mut models: Vec<LocalModel> = entries
        .iter()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str))
        .filter_map(|id| ModelRoute::local(preset, id).ok())
        .map(|route| LocalModel {
            id: route.choice(),
            name: route.model_id().to_string(),
        })
        .collect();
    models.sort_by(|left, right| left.name.cmp(&right.name));
    models.dedup();
    Ok(models)
}

/// One local provider as Ajustes shows it. The address is only shown; no command takes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LocalProviderView {
    pub preset: LocalPreset,
    pub name: String,
    pub address: String,
    pub enabled: bool,
}

/// The request that turns a local provider on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalSwitchRequest {
    pub preset: LocalPreset,
    pub enabled: bool,
}

/// The request for the models of a local provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalModelsRequest {
    pub preset: LocalPreset,
}

/// Where the next question goes: to OpenRouter, to local providers, or to both when its agents differ.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    pub remote: bool,
    pub local: Vec<LocalPreset>,
}

impl Destination {
    pub fn of<'a>(routes: impl IntoIterator<Item = &'a ModelRoute>) -> Self {
        let mut destination = Self::default();
        for route in routes {
            match route.preset() {
                None => destination.remote = true,
                Some(preset) if !destination.local.contains(&preset) => {
                    destination.local.push(preset);
                }
                Some(_) => {}
            }
        }
        destination
    }

    /// The destination in words, or `None` when no agent has a model.
    pub fn words(&self) -> Option<String> {
        let local: Vec<&str> = self.local.iter().map(|preset| preset.name()).collect();
        let local = local.join(" e ");
        match (self.remote, local.is_empty()) {
            (true, true) => Some("para o OpenRouter".to_string()),
            (true, false) => Some(format!("para o OpenRouter e, neste computador, {local}")),
            (false, false) => Some(format!("para {local}, neste computador")),
            (false, true) => None,
        }
    }
}
