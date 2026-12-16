//! The local master key file and the automatic choice of the key source. Unix only: the file backend relies on POSIX
//! modes and owners.
#![cfg(unix)]

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::Arc;

use keyring_core::CredentialStore;
use noct_secrets::{
    KEY_FILE, MASTER_KEY_ACCOUNT, ProviderCredentialVault, SERVICE_NAME, VaultError, VaultMethod,
};
use secrecy::{ExposeSecret, SecretString};
use support::{MemoryStore, scratch};

const KNOWN_SECRET: &str = "sk-or-v1-arquivo-local-7f3a9c";
const DOCUMENT_FILE: &str = "provider-credentials.enc";

fn secret(value: &str) -> SecretString {
    SecretString::from(value.to_string())
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

fn store(memory: &Arc<MemoryStore>) -> Option<Arc<CredentialStore>> {
    Some(memory.clone())
}

#[test]
fn the_file_backend_seals_and_opens_with_a_private_key_kept_apart() {
    let root = scratch("key-file-roundtrip");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let vault = ProviderCredentialVault::with_key_file(&documents, &keys);
    assert_eq!(vault.method(), VaultMethod::LocalFile);
    assert!(!keys.exists(), "no key is written before the first secret");

    let reference = vault.create(&secret(KNOWN_SECRET)).expect("create");

    let reopened = ProviderCredentialVault::with_key_file(&documents, &keys);
    let resolved = reopened
        .resolve(&reference.to_string())
        .expect("resolve")
        .expect("the secret exists");
    assert_eq!(resolved.expose_secret(), KNOWN_SECRET);

    let key_path = keys.join(KEY_FILE);
    assert_eq!(mode(&keys), 0o700);
    assert_eq!(mode(&key_path), 0o600);
    let key = fs::read(&key_path).expect("key file");
    assert_eq!(key.len(), 32);
    assert!(
        !documents.join(KEY_FILE).exists(),
        "the key never sits beside the encrypted document"
    );
    let sealed = fs::read(documents.join(DOCUMENT_FILE)).expect("document");
    assert!(
        !sealed
            .windows(KNOWN_SECRET.len())
            .any(|window| window == KNOWN_SECRET.as_bytes()),
        "the document holds ciphertext only"
    );
    assert!(
        !sealed.windows(key.len()).any(|window| window == key),
        "the document never holds the key"
    );
    let leftovers: Vec<_> = fs::read_dir(&keys)
        .expect("key folder")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(leftovers, vec![std::ffi::OsString::from(KEY_FILE)]);
}

#[test]
fn a_key_file_open_to_others_is_refused_and_not_used() {
    let root = scratch("key-file-open-file");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let vault = ProviderCredentialVault::with_key_file(&documents, &keys);
    let reference = vault.create(&secret(KNOWN_SECRET)).expect("create");
    let key_path = keys.join(KEY_FILE);

    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644)).expect("chmod");
    assert_eq!(
        vault
            .resolve(&reference.to_string())
            .map(|found| found.is_some()),
        Err(VaultError::InsecureKeyFile)
    );
    assert_eq!(vault.status(), Err(VaultError::InsecureKeyFile));

    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).expect("chmod");
    fs::set_permissions(&keys, fs::Permissions::from_mode(0o755)).expect("chmod");
    assert_eq!(
        vault
            .resolve(&reference.to_string())
            .map(|found| found.is_some()),
        Err(VaultError::InsecureKeyFile)
    );

    fs::set_permissions(&keys, fs::Permissions::from_mode(0o700)).expect("chmod");
    assert!(
        vault
            .resolve(&reference.to_string())
            .expect("resolve")
            .is_some(),
        "private again, the key opens the secrets"
    );
}

#[test]
fn a_symbolic_link_in_place_of_the_key_is_refused() {
    let root = scratch("key-file-symlink");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let vault = ProviderCredentialVault::with_key_file(&documents, &keys);
    let reference = vault.create(&secret(KNOWN_SECRET)).expect("create");
    let key_path = keys.join(KEY_FILE);
    let elsewhere = root.join("elsewhere.key");
    fs::rename(&key_path, &elsewhere).expect("move the key");
    symlink(&elsewhere, &key_path).expect("symlink");

    assert_eq!(
        vault
            .resolve(&reference.to_string())
            .map(|found| found.is_some()),
        Err(VaultError::InsecureKeyFile)
    );

    let linked_folder = root.join("linked-vault");
    symlink(&keys, &linked_folder).expect("symlink folder");
    let through_link = ProviderCredentialVault::with_key_file(&documents, &linked_folder);
    assert_eq!(
        through_link
            .resolve(&reference.to_string())
            .map(|found| found.is_some()),
        Err(VaultError::InsecureKeyFile)
    );
}

#[test]
fn the_choice_follows_the_store_and_sticks_to_an_existing_key() {
    let root = scratch("key-source-choice");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");

    // No store at all: the local file.
    let vault = ProviderCredentialVault::select(&documents, &keys, None).expect("select");
    assert_eq!(vault.method(), VaultMethod::LocalFile);

    // A working store: the store, and the probe leaves nothing behind.
    let memory = MemoryStore::new();
    let vault = ProviderCredentialVault::select(&documents, &keys, store(&memory)).expect("select");
    assert_eq!(vault.method(), VaultMethod::Keyring);
    assert_eq!(memory.secret_count(), 0, "the probe value is removed");

    // A store that refuses access while the vault is empty: the local file.
    memory.lock(true);
    let vault = ProviderCredentialVault::select(&documents, &keys, store(&memory)).expect("select");
    assert_eq!(vault.method(), VaultMethod::LocalFile);

    // Once a key file exists, it is used even when the store works again.
    vault.create(&secret(KNOWN_SECRET)).expect("create");
    memory.lock(false);
    let vault = ProviderCredentialVault::select(&documents, &keys, store(&memory)).expect("select");
    assert_eq!(vault.method(), VaultMethod::LocalFile);
    assert_eq!(memory.secret_count(), 0, "the store is not touched");
}

#[test]
fn a_key_in_the_store_keeps_the_store_and_a_locked_store_is_not_replaced() {
    let root = scratch("key-source-store-key");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let memory = MemoryStore::new();
    ProviderCredentialVault::with_store(memory.clone(), &documents)
        .create(&secret(KNOWN_SECRET))
        .expect("create");
    assert!(memory.stored(SERVICE_NAME, MASTER_KEY_ACCOUNT).is_some());

    let vault = ProviderCredentialVault::select(&documents, &keys, store(&memory)).expect("select");
    assert_eq!(vault.method(), VaultMethod::Keyring);

    // Locked with secrets in the vault: the key may be behind the lock, so no file is made.
    memory.lock(true);
    assert_eq!(
        ProviderCredentialVault::select(&documents, &keys, store(&memory))
            .map(|vault| vault.method()),
        Err(VaultError::SecureStorageUnavailable)
    );
    assert!(!keys.exists());

    // The keyring works but lost the key: the keyring stays the source, and the vault is unrecoverable.
    memory.lock(false);
    memory.forget(SERVICE_NAME, MASTER_KEY_ACCOUNT);
    let vault = ProviderCredentialVault::select(&documents, &keys, store(&memory)).expect("select");
    let status = vault.status().expect("status");
    assert_eq!(status.method, VaultMethod::Keyring);
    assert!(status.unrecoverable);
}

#[test]
fn a_lost_key_makes_the_vault_unrecoverable_until_it_is_reset() {
    let root = scratch("key-source-unrecoverable");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let old_keyring = MemoryStore::new();
    ProviderCredentialVault::with_store(old_keyring.clone(), &documents)
        .create(&secret(KNOWN_SECRET))
        .expect("create");

    // The keyring that held the key is gone: no store, secrets left behind.
    let vault = ProviderCredentialVault::select(&documents, &keys, None).expect("select");
    let status = vault.status().expect("status");
    assert_eq!(status.method, VaultMethod::LocalFile);
    assert!(status.unrecoverable);
    assert_eq!(
        vault.create(&secret("sk-or-v1-nova")).map(|_| ()),
        Err(VaultError::MasterKeyMissing),
        "a new key is never made over secrets it cannot open"
    );

    vault.reset().expect("reset");
    assert!(!vault.status().expect("status").unrecoverable);
    assert!(!documents.join(DOCUMENT_FILE).exists());
    let reference = vault
        .create(&secret("sk-or-v1-nova"))
        .expect("create after reset");
    assert!(
        vault
            .resolve(&reference.to_string())
            .expect("resolve")
            .is_some()
    );

    // Another key in the store that does not open the document is unrecoverable too.
    let other = MemoryStore::new();
    let other_documents = root.join("other");
    ProviderCredentialVault::with_store(other.clone(), &other_documents)
        .create(&secret(KNOWN_SECRET))
        .expect("create");
    other.put(SERVICE_NAME, MASTER_KEY_ACCOUNT, &[7_u8; 32]);
    let status = ProviderCredentialVault::with_store(other, &other_documents)
        .status()
        .expect("status");
    assert!(status.unrecoverable);
}

#[test]
fn reset_removes_the_key_file_even_when_it_is_open_to_others() {
    let root = scratch("key-file-reset");
    let documents = root.join("provider-credentials");
    let keys = root.join("vault");
    let vault = ProviderCredentialVault::with_key_file(&documents, &keys);
    vault.create(&secret(KNOWN_SECRET)).expect("create");
    fs::set_permissions(keys.join(KEY_FILE), fs::Permissions::from_mode(0o644)).expect("chmod");

    vault.reset().expect("reset");

    assert!(!keys.join(KEY_FILE).exists());
    assert!(!documents.join(DOCUMENT_FILE).exists());
    assert!(keys.exists(), "the private folder stays");
}
