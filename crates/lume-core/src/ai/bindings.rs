//! Workspace model bindings.

use serde::{Deserialize, Serialize};

use super::local::ModelRoute;
use super::model::ModelReference;
use crate::validation::{ContractError, text};
use crate::wire::present;

/// The longest identifier, in characters after trimming.
const WORKSPACE_ID_CHARACTERS: u64 = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WorkspaceModelBindings {
    pub workspace_id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub default_binding: Option<ModelReference>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub embedding_binding: Option<ModelReference>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub remote_embedding_allowed: Option<bool>,
}

impl WorkspaceModelBindings {
    pub fn validated(self) -> Result<Self, ContractError> {
        Ok(Self {
            workspace_id: text("workspaceId", &self.workspace_id, WORKSPACE_ID_CHARACTERS)?,
            default_binding: self
                .default_binding
                .map(ModelReference::validated)
                .transpose()?,
            embedding_binding: self
                .embedding_binding
                .map(ModelReference::validated)
                .transpose()?,
            remote_embedding_allowed: self.remote_embedding_allowed,
        })
    }
}

/// A request for the model bindings of one project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectBindingsRequest {
    pub workspace: String,
}

/// A request to set or clear the default model of one project: an OpenRouter identifier, or a local model written
/// `preset@model` (`ai::local`). `model_id` is read as a value so that a missing
/// field is refused rather than taken for "clear": only `null` clears the default.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DefaultModelRequest {
    pub workspace: String,
    pub model_id: serde_json::Value,
}

impl DefaultModelRequest {
    /// The identifier to bind, or `None` to clear the default. Any value other than a string or `null` is refused.
    pub fn model_id(&self) -> Result<Option<&str>, ContractError> {
        match &self.model_id {
            serde_json::Value::Null => Ok(None),
            serde_json::Value::String(id) => Ok(Some(id.as_str())),
            _ => Err(ContractError::invalid("modelId")),
        }
    }
}

/// The provider id of the OpenRouter models. The other providers a binding may name for the chat are the presets of
/// `ai::local`.
pub const OPENROUTER_PROVIDER_ID: &str = "openrouter";

/// The binding of a model the person chose, written as one text. An OpenRouter identifier is checked by its length, its
/// characters and its `vendor/name` shape; `:free` is not a rule here, it is a filter and a suggestion in the interface.
pub fn default_model(choice: &str) -> Result<ModelReference, ContractError> {
    ModelRoute::parse(choice).map(|route| route.reference())
}
