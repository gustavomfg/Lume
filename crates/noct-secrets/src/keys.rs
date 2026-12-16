//! Where the master key lives: the operating system credential store, or a local file on Unix.
//!
//! The envelope encryption of the secrets is the same for both. Only the place of the 32-byte master key changes.

use std::sync::Arc;

use keyring_core::{CredentialStore, Entry, Error as KeyringError};
use noct_core::ai::provider_key::VaultMethod;
use zeroize::Zeroizing;

use crate::VaultError;
#[cfg(unix)]
use crate::key_file::KeyFile;

/// Account of the throwaway value written by [`keyring_works`]. It never holds a key.
const PROBE_ACCOUNT: &str = "probe-v1";

/// The source of the master key.
pub(crate) enum KeySource {
    Keyring {
        store: Arc<CredentialStore>,
        service: String,
        account: String,
    },
    #[cfg(unix)]
    File(KeyFile),
}

impl KeySource {
    pub(crate) fn method(&self) -> VaultMethod {
        match self {
            Self::Keyring { .. } => VaultMethod::Keyring,
            #[cfg(unix)]
            Self::File(_) => VaultMethod::LocalFile,
        }
    }

    /// The stored key bytes, or `None` when no key is stored.
    pub(crate) fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        match self {
            Self::Keyring {
                store,
                service,
                account,
            } => {
                let entry = entry(store, service, account).map_err(read_error)?;
                match entry.get_secret() {
                    Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
                    Err(KeyringError::NoEntry) => Ok(None),
                    Err(error) => Err(read_error(error)),
                }
            }
            #[cfg(unix)]
            Self::File(file) => file.read(),
        }
    }

    /// Stores a new key.
    pub(crate) fn write(&self, key: &[u8]) -> Result<(), VaultError> {
        match self {
            Self::Keyring {
                store,
                service,
                account,
            } => entry(store, service, account)
                .map_err(write_error)?
                .set_secret(key)
                .map_err(write_error),
            #[cfg(unix)]
            Self::File(file) => file.create(key),
        }
    }

    /// Checks that the key can be removed, before anything else of the vault is cleared. A locked or unavailable
    /// operating system store fails here, so a reset changes nothing then. The file needs no check: it is removed
    /// without being read.
    pub(crate) fn check_removable(&self) -> Result<(), VaultError> {
        match self {
            Self::Keyring { .. } => self.read().map(|_| ()),
            #[cfg(unix)]
            Self::File(_) => Ok(()),
        }
    }

    /// Removes the key. A missing key is not an error.
    pub(crate) fn remove(&self) -> Result<(), VaultError> {
        match self {
            Self::Keyring {
                store,
                service,
                account,
            } => match entry(store, service, account)
                .map_err(write_error)?
                .delete_credential()
            {
                Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
                Err(error) => Err(write_error(error)),
            },
            #[cfg(unix)]
            Self::File(file) => file.remove(),
        }
    }
}

/// Whether the store works: a throwaway value is written, read back and removed. The value is random and is not a
/// key. Any failure answers `false`, and the probe entry is removed whenever it may have been written.
pub(crate) fn keyring_works(store: &Arc<CredentialStore>, service: &str) -> bool {
    let Ok(entry) = entry(store, service, PROBE_ACCOUNT) else {
        return false;
    };
    let mut value = Zeroizing::new([0_u8; 16]);
    if getrandom::fill(&mut value[..]).is_err() {
        return false;
    }
    let written = entry.set_secret(&value[..]).is_ok();
    let read_back = written
        && entry
            .get_secret()
            .map(|bytes| Zeroizing::new(bytes).as_slice() == &value[..])
            .unwrap_or(false);
    let removed = entry.delete_credential().is_ok();
    written && read_back && removed
}

fn entry(
    store: &Arc<CredentialStore>,
    service: &str,
    account: &str,
) -> keyring_core::Result<Entry> {
    store.build(service, account, None)
}

/// A store that is locked or refuses access is reported as unavailable, so the user is asked to unlock it instead of
/// seeing a generic failure.
pub(crate) fn write_error(error: KeyringError) -> VaultError {
    match error {
        KeyringError::NoStorageAccess(_) => VaultError::SecureStorageUnavailable,
        _ => VaultError::WriteFailed,
    }
}

pub(crate) fn read_error(error: KeyringError) -> VaultError {
    match error {
        KeyringError::NoStorageAccess(_) => VaultError::SecureStorageUnavailable,
        _ => VaultError::ReadFailed,
    }
}
