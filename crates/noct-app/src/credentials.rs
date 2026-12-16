//! Provider keys in the credential vault of `noct-secrets`. The vault keeps its master key in the operating system
//! credential store, or, on Unix systems without one, in a private file under `VaultPaths::keys`.
//!
//! The interface sends a key once and reads back only whether one is configured. The reference that names a key is not
//! secret. It is kept in the settings table under `OPENROUTER_REFERENCE`, a key with the `maintenance.` prefix. Both the
//! shell and the Electron app hide that prefix from their settings reads, so the interface never sees the reference, and
//! the Electron app does not see it either while the two share the database. The store lock is held while the settings
//! are read or written, never while the operating system store is called, and the vault is opened only when a call needs
//! it.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use noct_core::ai::provider_key::{
    ProviderKeyInput, ProviderKeyProvider, ProviderKeyStatus, VaultStatus,
};
use noct_db::store::Store;
use noct_secrets::{CredentialReference, ProviderCredentialVault, SecretString, VaultError};

use crate::bootstrap::Persistence;
use crate::error::CommandError;

/// The folder of the vault, inside the data directory.
pub const VAULT_DIRECTORY: &str = "provider-credentials";

/// The folder of the local master key inside a data directory given with `--data-dir` (`NOCT_DATA_DIR`), so that a
/// test or development run never uses the key of the real installation.
pub const KEY_DIRECTORY_IN_DATA: &str = "vault";

/// The folder of the local master key under the user's data home (`$XDG_DATA_HOME`, by default `~/.local/share`).
/// It is apart from the data directory, so that a copy of the database and the encrypted secrets never carries the key
/// that opens them. `~/.config` is avoided on purpose: dotfiles there are often versioned and published.
pub const KEY_DIRECTORY_NAME: &str = "noct-vault";

/// Where the vault keeps its files. `documents` holds the encrypted secrets and their index; `keys` is the folder of
/// the local master key file, used only when the operating system store does not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultPaths {
    pub documents: PathBuf,
    pub keys: PathBuf,
}

impl VaultPaths {
    pub fn of(persistence: &Persistence) -> Self {
        Self {
            documents: persistence.data_directory.join(VAULT_DIRECTORY),
            keys: persistence.key_directory.clone(),
        }
    }
}

/// The folder of the local master key for an installation started without `--data-dir`: `$XDG_DATA_HOME/noct-vault`
/// when that variable is an absolute path, otherwise `$HOME/.local/share/noct-vault`. `None` when neither is known.
pub fn user_key_directory(data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let data_home = data_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local").join("share"))
        })?;
    Some(data_home.join(KEY_DIRECTORY_NAME))
}

/// The key folder inside a data directory: the default of the persistence, and the folder used with `--data-dir`.
pub fn key_directory_in(data_directory: &Path) -> PathBuf {
    data_directory.join(KEY_DIRECTORY_IN_DATA)
}

/// Opens the vault, choosing where its master key lives (see `ProviderCredentialVault::select`).
pub fn open_vault(paths: &VaultPaths) -> Result<ProviderCredentialVault, CommandError> {
    ProviderCredentialVault::open_auto(&paths.documents, &paths.keys).map_err(map_vault)
}

/// The settings key that names the reference of the OpenRouter key. Empty means no key.
pub const OPENROUTER_REFERENCE: &str = "maintenance.secret.openrouter.reference";

/// Serializes the key saves and removals of this process. A save reads the reference, asks the vault for a secret and
/// writes the reference. Two of them in parallel could let one save's cleanup delete the secret the other has just
/// created, or write a reference to a secret that is already gone. The lock is always taken before the store lock, and
/// no code takes it while holding the store lock, so the order cannot invert. It guards no data, so a poisoned lock is
/// taken over: each operation reads the reference and the vault again, and a panic cannot leave the key unusable until
/// the next start.
static KEY_OPERATIONS: Mutex<()> = Mutex::new(());

fn key_operations() -> MutexGuard<'static, ()> {
    KEY_OPERATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The vault operations the key commands use. `ProviderCredentialVault` implements it. Tests implement it in memory,
/// so that no test writes to the operating system store.
pub trait KeyVault {
    fn create(&self, secret: &SecretString) -> Result<CredentialReference, VaultError>;
    fn replace(&self, reference: &str, secret: &SecretString) -> Result<(), VaultError>;
    fn has(&self, reference: &str) -> Result<bool, VaultError>;
    fn delete(&self, reference: &str) -> Result<bool, VaultError>;
    /// Removes every secret that is not in `allowed`, and returns how many went.
    fn prune(&self, allowed: &[&str]) -> Result<usize, VaultError>;
}

impl KeyVault for ProviderCredentialVault {
    fn create(&self, secret: &SecretString) -> Result<CredentialReference, VaultError> {
        ProviderCredentialVault::create(self, secret)
    }

    fn replace(&self, reference: &str, secret: &SecretString) -> Result<(), VaultError> {
        ProviderCredentialVault::replace(self, reference, secret)
    }

    fn has(&self, reference: &str) -> Result<bool, VaultError> {
        ProviderCredentialVault::has(self, reference)
    }

    fn delete(&self, reference: &str) -> Result<bool, VaultError> {
        ProviderCredentialVault::delete(self, reference)
    }

    fn prune(&self, allowed: &[&str]) -> Result<usize, VaultError> {
        ProviderCredentialVault::prune(self, allowed)
    }
}

impl<T: KeyVault + ?Sized> KeyVault for &T {
    fn create(&self, secret: &SecretString) -> Result<CredentialReference, VaultError> {
        (**self).create(secret)
    }

    fn replace(&self, reference: &str, secret: &SecretString) -> Result<(), VaultError> {
        (**self).replace(reference, secret)
    }

    fn has(&self, reference: &str) -> Result<bool, VaultError> {
        (**self).has(reference)
    }

    fn delete(&self, reference: &str) -> Result<bool, VaultError> {
        (**self).delete(reference)
    }

    fn prune(&self, allowed: &[&str]) -> Result<usize, VaultError> {
        (**self).prune(allowed)
    }
}

/// Maps a vault failure to the code the interface shows. The vault's own message is never used.
pub fn map_vault(error: VaultError) -> CommandError {
    match error {
        VaultError::SecureStorageUnavailable => CommandError::SecureStorageUnavailable,
        VaultError::InvalidSecret => CommandError::InvalidInput,
        VaultError::MasterKeyMissing => CommandError::VaultUnrecoverable,
        VaultError::InsecureKeyFile => CommandError::VaultInsecure,
        _ => CommandError::CredentialStore,
    }
}

/// The method and state of the vault. It carries no secret.
pub fn vault_status(vault: &ProviderCredentialVault) -> Result<VaultStatus, CommandError> {
    vault.status().map_err(map_vault)
}

/// Clears the vault after the person confirmed it: the secrets, their index, the master key, and the saved reference
/// of the OpenRouter key, which would name a secret that no longer exists. Nothing else in the database is touched:
/// projects, conversations, history and settings stay. The vault is cleared first; if that fails, the reference stays
/// and nothing is lost that was still readable.
pub fn reset_vault(
    store: &Mutex<Store>,
    vault: &ProviderCredentialVault,
) -> Result<VaultStatus, CommandError> {
    let _operation = key_operations();
    vault.reset().map_err(map_vault)?;
    write_reference(store, "")?;
    vault_status(vault)
}

/// Whether a key is configured: the reference is saved and the vault holds its secret. With no saved reference the
/// vault is not opened, so a system without a credential store still answers "not configured".
pub fn status<V, F>(
    store: &Mutex<Store>,
    open: F,
    provider: ProviderKeyProvider,
) -> Result<ProviderKeyStatus, CommandError>
where
    V: KeyVault,
    F: FnOnce() -> Result<V, CommandError>,
{
    let configured = match reference(store)? {
        Some(current) => open()?.has(&current).map_err(map_vault)?,
        None => false,
    };
    Ok(ProviderKeyStatus {
        provider,
        configured,
    })
}

/// Saves the key. The input is validated before the vault is opened, so an invalid key never reaches the operating
/// system store. A key that is already configured is replaced under the same reference. The status carries no key.
pub fn save<V, F>(
    store: &Mutex<Store>,
    open: F,
    input: ProviderKeyInput,
) -> Result<ProviderKeyStatus, CommandError>
where
    V: KeyVault,
    F: FnOnce() -> Result<V, CommandError>,
{
    let ProviderKeyInput { provider, key } =
        input.validated().map_err(|_| CommandError::InvalidInput)?;
    let secret = SecretString::from(key);
    let _operation = key_operations();
    let vault = open()?;
    match reference(store)? {
        Some(current) if vault.has(&current).map_err(map_vault)? => {
            vault.replace(&current, &secret).map_err(map_vault)?;
        }
        _ => {
            // The secret is written first, then its reference. A crash between the two leaves a secret that no
            // reference names: it is never configured, and the vault's prune removes it.
            let created = vault.create(&secret).map_err(map_vault)?;
            write_reference(store, &created.to_string())?;
        }
    }
    prune_leftovers(store, &vault);
    Ok(ProviderKeyStatus {
        provider,
        configured: true,
    })
}

/// Removes the key. The secret is deleted first and the reference is cleared afterwards. If clearing fails, the status
/// still reads as not configured, because the vault no longer holds the secret. With no saved reference the vault is
/// not opened.
pub fn remove<V, F>(
    store: &Mutex<Store>,
    open: F,
    provider: ProviderKeyProvider,
) -> Result<ProviderKeyStatus, CommandError>
where
    V: KeyVault,
    F: FnOnce() -> Result<V, CommandError>,
{
    let _operation = key_operations();
    if let Some(current) = reference(store)? {
        let vault = open()?;
        vault.delete(&current).map_err(map_vault)?;
        write_reference(store, "")?;
        prune_leftovers(store, &vault);
    }
    Ok(ProviderKeyStatus {
        provider,
        configured: false,
    })
}

/// Removes the secrets that no saved reference names. Such a secret is the leftover of a save that stopped before its
/// reference was written. The vault removes every secret not passed, so each provider's reference must be passed here;
/// the OpenRouter key is the only one in beta 1. If the reference cannot be read, nothing is removed: an unreadable
/// setting must never be taken for "no key". A failed cleanup is not reported, because the save or removal already
/// succeeded; the leftover waits for the next call.
fn prune_leftovers<V: KeyVault>(store: &Mutex<Store>, vault: &V) {
    let Ok(current) = reference(store) else {
        return;
    };
    let live: Vec<&str> = current.iter().map(String::as_str).collect();
    let _ = vault.prune(&live);
}

/// The saved reference of the OpenRouter key, if one is saved.
pub fn reference(store: &Mutex<Store>) -> Result<Option<String>, CommandError> {
    let guard = store.lock().map_err(|_| CommandError::Internal)?;
    let saved = guard
        .settings()
        .value(OPENROUTER_REFERENCE)
        .map_err(|_| CommandError::Persistence)?;
    Ok(saved.filter(|value| !value.is_empty()))
}

fn write_reference(store: &Mutex<Store>, value: &str) -> Result<(), CommandError> {
    let guard = store.lock().map_err(|_| CommandError::Internal)?;
    let values = BTreeMap::from([(OPENROUTER_REFERENCE.to_string(), value.to_string())]);
    guard
        .settings()
        .set(&values)
        .map_err(|_| CommandError::Persistence)
}
