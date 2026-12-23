use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use keyring_core::CredentialStore;
use lume_core::ai::provider_key::{VaultMethod, VaultStatus};
use secrecy::{ExposeSecret, SecretString};

use crate::document::{DocumentFile, MAX_DOCUMENT_BYTES, SecretDocument};
use crate::envelope::MasterKey;
use crate::index::CredentialIndex;
#[cfg(unix)]
use crate::key_file::KeyFile;
use crate::keys::{self, KeySource};
use crate::{CredentialReference, VaultError, default_store};

/// Service name under which the master key is stored in the operating system.
pub const SERVICE_NAME: &str = "io.github.gustavomfg.lume.provider-credentials";

/// Account name of the master key. It is the only entry the vault writes to the operating system;
/// every secret lives in the encrypted document.
pub const MASTER_KEY_ACCOUNT: &str = "master-key-v1";

/// Keeps provider secrets in an encrypted file and their master key in a [`KeySource`]: the
/// operating system credential store, or a private local file on Unix. The non-secret index lists
/// the references that exist.
///
/// A reference is configured only when the index names it and the document holds its secret. Any
/// other state is treated as not configured: the index without the secret, the secret without an
/// index entry, or a missing document. Such a reference resolves to nothing, and `prune` removes
/// what it finds in the document that the index does not name.
///
/// Every operation holds one lock, so the index, the document and the key never change under a
/// concurrent caller of this process.
pub struct ProviderCredentialVault {
    keys: KeySource,
    index: CredentialIndex,
    document: DocumentFile,
    guard: Mutex<()>,
}

impl ProviderCredentialVault {
    /// Opens the vault on the operating system store. `directory` holds the index and the
    /// encrypted document, and is created with mode 0700 on Unix if it does not exist.
    pub fn open(directory: impl Into<PathBuf>) -> Result<Self, VaultError> {
        Ok(Self::with_store(default_store()?, directory))
    }

    /// Opens the vault on the operating system store under another service name. The operating
    /// system test uses it, so that it never reads or removes the master key of the installed
    /// application.
    pub fn open_in_service(
        directory: impl Into<PathBuf>,
        service: &str,
    ) -> Result<Self, VaultError> {
        Ok(Self::build(default_store()?, service, directory))
    }

    /// Opens the vault on an explicit store. Production code uses [`Self::select`]; tests use an
    /// in-memory store.
    pub fn with_store(store: Arc<CredentialStore>, directory: impl Into<PathBuf>) -> Self {
        Self::build(store, SERVICE_NAME, directory)
    }

    /// Opens the vault with its master key in a local file inside `key_directory`. The file is
    /// created only when the first secret is stored.
    #[cfg(unix)]
    pub fn with_key_file(directory: impl Into<PathBuf>, key_directory: impl Into<PathBuf>) -> Self {
        Self::from_source(KeySource::File(KeyFile::new(key_directory)), directory)
    }

    /// Opens the vault and chooses where its master key lives, without asking the user:
    ///
    /// 1. A key file in `key_directory` is used when one exists, and the operating system store
    ///    is not touched.
    /// 2. Otherwise the operating system store is used when it holds the master key, or when it
    ///    works: a throwaway value can be written, read back and removed.
    /// 3. Otherwise, on Unix, the local file is used. Elsewhere the vault cannot be used.
    ///
    /// A store that refuses access (locked, or a dismissed unlock prompt) while the vault holds
    /// secrets fails with `SecureStorageUnavailable`: the key may be behind the lock, so the vault
    /// does not switch to a file. `store` is `None` when the operating system store cannot be
    /// opened at all.
    pub fn select(
        directory: impl Into<PathBuf>,
        key_directory: impl Into<PathBuf>,
        store: Option<Arc<CredentialStore>>,
    ) -> Result<Self, VaultError> {
        let directory = directory.into();
        let key_directory = key_directory.into();
        #[cfg(unix)]
        {
            let file = KeyFile::new(&key_directory);
            if file.exists()? {
                return Ok(Self::from_source(KeySource::File(file), directory));
            }
        }
        if let Some(store) = store {
            let keyring = KeySource::Keyring {
                store: store.clone(),
                service: SERVICE_NAME.to_string(),
                account: MASTER_KEY_ACCOUNT.to_string(),
            };
            let vault = Self::from_source(keyring, &directory);
            match vault.keys.read() {
                Ok(Some(_)) => return Ok(vault),
                Ok(None) if keys::keyring_works(&store, SERVICE_NAME) => return Ok(vault),
                Ok(None) => {}
                Err(error) if vault.holds_secrets()? => return Err(error),
                Err(_) => {}
            }
        }
        Self::fallback(directory, key_directory)
    }

    /// Opens as [`Self::select`] does, on the operating system store of this platform.
    pub fn open_auto(
        directory: impl Into<PathBuf>,
        key_directory: impl Into<PathBuf>,
    ) -> Result<Self, VaultError> {
        Self::select(directory, key_directory, default_store().ok())
    }

    #[cfg(unix)]
    fn fallback(directory: PathBuf, key_directory: PathBuf) -> Result<Self, VaultError> {
        Ok(Self::with_key_file(directory, key_directory))
    }

    #[cfg(not(unix))]
    fn fallback(_directory: PathBuf, _key_directory: PathBuf) -> Result<Self, VaultError> {
        Err(VaultError::SecureStorageUnavailable)
    }

    fn build(store: Arc<CredentialStore>, service: &str, directory: impl Into<PathBuf>) -> Self {
        Self::from_source(
            KeySource::Keyring {
                store,
                service: service.to_string(),
                account: MASTER_KEY_ACCOUNT.to_string(),
            },
            directory,
        )
    }

    fn from_source(keys: KeySource, directory: impl Into<PathBuf>) -> Self {
        let directory = directory.into();
        Self {
            keys,
            index: CredentialIndex::new(&directory),
            document: DocumentFile::new(&directory),
            guard: Mutex::new(()),
        }
    }

    /// Where the master key of this vault lives.
    pub fn method(&self) -> VaultMethod {
        self.keys.method()
    }

    /// The state the interface shows. The vault is unrecoverable when it holds secrets and the
    /// master key is missing or does not open them; only a reset leads out of that state. The
    /// reply carries no secret and no key.
    pub fn status(&self) -> Result<VaultStatus, VaultError> {
        let _guard = self.lock();
        let unrecoverable = if self.holds_secrets()? {
            match self.keys.read()? {
                None => true,
                Some(bytes) => match MasterKey::from_stored(bytes) {
                    Ok(key) => match self.document.load(&key) {
                        Ok(_) => false,
                        Err(VaultError::CorruptStore) => true,
                        Err(error) => return Err(error),
                    },
                    Err(_) => true,
                },
            }
        } else {
            false
        };
        Ok(VaultStatus {
            method: self.method(),
            unrecoverable,
        })
    }

    /// Stores a new secret and returns its reference.
    ///
    /// Order of writes: the secret goes into the document first, then the reference into the
    /// index. If the index write fails, the secret is withdrawn from the document again. A crash
    /// between the two writes leaves a secret that no reference names. It is never configured, and
    /// `prune` removes it. A reference is never indexed without its secret.
    ///
    /// A new master key is created only for an empty vault, and only when the store is available.
    pub fn create(&self, secret: &SecretString) -> Result<CredentialReference, VaultError> {
        validate_secret(secret)?;
        let _guard = self.lock();
        let previous = self.index.load()?;
        let allow_new_key = previous.is_empty() && !self.document.exists()?;
        let reference = CredentialReference::generate();
        let key = self.master_key(allow_new_key)?;
        let mut document = self.document.load(&key)?.unwrap_or_default();
        document.insert(reference, copy_secret(secret));
        self.document.save(&key, &document)?;
        let mut references = previous;
        references.push(reference);
        if let Err(error) = self.index.save(&references) {
            document.remove(&reference);
            // Best effort. If this write also fails, the secret stays unnamed and is pruned later.
            let _ = self.document.save(&key, &document);
            return Err(error);
        }
        Ok(reference)
    }

    /// Replaces the secret behind an existing reference. Only the document changes, so the index
    /// is not written.
    pub fn replace(&self, reference: &str, secret: &SecretString) -> Result<(), VaultError> {
        let reference = CredentialReference::parse(reference)?;
        validate_secret(secret)?;
        let _guard = self.lock();
        if !self.index.load()?.contains(&reference) {
            return Err(VaultError::InvalidReference);
        }
        let key = self.master_key(false)?;
        let mut document = self.document.load(&key)?.unwrap_or_default();
        document.insert(reference, copy_secret(secret));
        self.document.save(&key, &document)
    }

    /// Returns the secret of a configured reference, or `None` when it is not configured. The
    /// secret is wrapped before it leaves this function.
    pub fn resolve(&self, reference: &str) -> Result<Option<SecretString>, VaultError> {
        let reference = CredentialReference::parse(reference)?;
        let _guard = self.lock();
        Ok(self
            .indexed_document(&reference)?
            .and_then(|document| document.get(&reference)))
    }

    /// Reports whether a reference is configured. A reference the index does not name, or a
    /// missing document, answers `false` without touching the operating system store. Otherwise
    /// the document is read, which needs the store to be unlocked.
    pub fn has(&self, reference: &str) -> Result<bool, VaultError> {
        let reference = CredentialReference::parse(reference)?;
        let _guard = self.lock();
        Ok(self
            .indexed_document(&reference)?
            .is_some_and(|document| document.contains(&reference)))
    }

    /// Reports whether the index names a reference and the document exists. This is the status the
    /// interface shows. It reads only the index file and the presence of the document, never the
    /// operating system store, so it answers while the store is locked and never prompts the user
    /// to unlock it. `true` does not prove that the document holds the secret; [`Self::has`] does.
    /// The two differ only after a crash between the writes of `create`, or after an edit made
    /// outside Lume.
    pub fn listed(&self, reference: &str) -> Result<bool, VaultError> {
        let reference = CredentialReference::parse(reference)?;
        let _guard = self.lock();
        Ok(self.index.load()?.contains(&reference) && self.document.exists()?)
    }

    /// Removes a secret and its index entry. The secret leaves the document first, so a failure
    /// keeps the reference indexed and the operation can be retried.
    pub fn delete(&self, reference: &str) -> Result<bool, VaultError> {
        let reference = CredentialReference::parse(reference)?;
        let _guard = self.lock();
        let mut references = self.index.load()?;
        let Some(position) = references
            .iter()
            .position(|candidate| *candidate == reference)
        else {
            return Ok(false);
        };
        self.edit_document(|document| document.remove(&reference))?;
        references.remove(position);
        self.index.save(&references)?;
        Ok(true)
    }

    /// Removes every secret whose reference is not in `allowed`, and every secret the index does
    /// not name, and returns how many references left the index. The document is rewritten first,
    /// then the index. The document is read even when nothing is stale, so that orphans are found;
    /// on a locked store this fails without changing anything.
    pub fn prune(&self, allowed: &[&str]) -> Result<usize, VaultError> {
        let allowed = allowed
            .iter()
            .map(|value| CredentialReference::parse(value))
            .collect::<Result<HashSet<_>, _>>()?;
        let _guard = self.lock();
        let (kept, stale): (Vec<_>, Vec<_>) = self
            .index
            .load()?
            .into_iter()
            .partition(|reference| allowed.contains(reference));
        let keep: HashSet<CredentialReference> = kept.iter().copied().collect();
        self.edit_document(|document| document.retain(&keep))?;
        if !stale.is_empty() {
            self.index.save(&kept)?;
        }
        Ok(stale.len())
    }

    /// Clears the vault: the document, the index and the master key. It is the only way back after
    /// a lost key, and the caller must ask the user first.
    ///
    /// The key source is checked first. A key that is missing is the case a reset exists for. A
    /// locked or unavailable operating system store fails with `SecureStorageUnavailable` and
    /// nothing changes; no key is created. A key file is removed without being read, so a file
    /// refused for its permissions can still be cleared.
    pub fn reset(&self) -> Result<(), VaultError> {
        let _guard = self.lock();
        self.keys.check_removable()?;
        self.document.remove()?;
        self.index.save(&[])?;
        self.keys.remove()
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.guard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the vault holds anything a lost key would make unreadable: a reference in the
    /// index, or the encrypted document.
    fn holds_secrets(&self) -> Result<bool, VaultError> {
        Ok(!self.index.load()?.is_empty() || self.document.exists()?)
    }

    /// The document, when the index names the reference and the document exists. Otherwise the
    /// reference is not configured, and the operating system store is not touched.
    fn indexed_document(
        &self,
        reference: &CredentialReference,
    ) -> Result<Option<SecretDocument>, VaultError> {
        if !self.index.load()?.contains(reference) || !self.document.exists()? {
            return Ok(None);
        }
        let key = self.master_key(false)?;
        self.document.load(&key)
    }

    /// Reads the master key from its source. A key is created only when
    /// `allow_new` is set, which is when the vault holds nothing yet. When secrets exist and the
    /// key is gone, the vault reports it. A new key could not open the old secrets, and creating
    /// one would hide the loss.
    fn master_key(&self, allow_new: bool) -> Result<MasterKey, VaultError> {
        match self.keys.read()? {
            Some(bytes) => MasterKey::from_stored(bytes),
            None if allow_new => {
                let key = MasterKey::generate()?;
                self.keys.write(&key.expose()[..])?;
                Ok(key)
            }
            None => Err(VaultError::MasterKeyMissing),
        }
    }

    /// Rewrites the document when `edit` changes it. Nothing is read or written when the document
    /// does not exist, and nothing is written when `edit` changes nothing.
    fn edit_document(
        &self,
        edit: impl FnOnce(&mut SecretDocument) -> bool,
    ) -> Result<(), VaultError> {
        if !self.document.exists()? {
            return Ok(());
        }
        let key = self.master_key(false)?;
        let Some(mut document) = self.document.load(&key)? else {
            return Ok(());
        };
        if edit(&mut document) {
            self.document.save(&key, &document)?;
        }
        Ok(())
    }
}

/// A secret must not be empty, and one larger than the whole document can never be stored. The
/// bound is enforced again while the document is encoded, because escaping can grow the bytes.
fn validate_secret(secret: &SecretString) -> Result<(), VaultError> {
    let length = secret.expose_secret().len();
    if length == 0 || length > MAX_DOCUMENT_BYTES {
        return Err(VaultError::InvalidSecret);
    }
    Ok(())
}

fn copy_secret(secret: &SecretString) -> SecretString {
    SecretString::from(secret.expose_secret().to_owned())
}
