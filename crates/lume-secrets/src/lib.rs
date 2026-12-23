//! Provider credentials for Lume.
//!
//! The secrets are sealed in an encrypted file (XChaCha20-Poly1305). The 32-byte master key that
//! opens it lives apart from it: in the operating system credential store (Secret Service on Linux,
//! Keychain on macOS, Credential Manager on Windows), or, on Unix systems without a working store, in
//! a private local file (`key_file`). The choice is made by `ProviderCredentialVault::select`. The application keeps two plain things: opaque UUID
//! references, which SQLite may store, and a non-secret index of those references on disk, so that
//! `has` and the pruning of unused secrets never need the operating system store.
//!
//! Secrets are never written to SQLite, to logs or to the renderer. The file holds only
//! ciphertext, and the key source never receives a secret. There is no plaintext fallback. On Windows,
//! when the operating system store cannot be opened, the vault cannot be used.
//!
//! Operations block on the operating system store and on the filesystem. Call them from a blocking
//! task, never directly from an async command handler.

mod document;
mod envelope;
mod error;
mod file;
mod index;
#[cfg(unix)]
mod key_file;
mod keys;
mod platform;
mod reference;
mod vault;

pub use error::VaultError;
#[cfg(unix)]
pub use key_file::KEY_FILE;
pub use keyring_core::CredentialStore;
pub use lume_core::ai::provider_key::{VaultMethod, VaultStatus};
pub use platform::default_store;
pub use reference::CredentialReference;
pub use secrecy::{ExposeSecret, SecretString};
pub use vault::{MASTER_KEY_ACCOUNT, ProviderCredentialVault, SERVICE_NAME};
