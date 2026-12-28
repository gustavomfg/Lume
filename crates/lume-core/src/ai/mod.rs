//! AI contracts: models, provider sources and workspace model bindings.

pub mod bindings;
pub mod catalog;
pub mod consent;
pub mod context;
pub mod gitignore;
pub mod local;
pub mod model;
pub mod network;
pub mod openrouter;
pub mod provider_configuration;
pub mod provider_key;
pub mod sse;
pub mod turn;

use serde::{Deserialize, Serialize};

/// Where a provider runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderSource {
    Local,
    Remote,
}
