//! The vault reset clears the secrets and the master key, and nothing else. The vault keeps its master key in a local
//! file inside the scratch directory, so no test touches the operating system credential store or the real key folder.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::credentials::{self, OPENROUTER_REFERENCE, VaultPaths};
use lume_app::error::CommandError;
use lume_core::ai::provider_key::{ProviderKeyInput, ProviderKeyProvider, VaultMethod};
use lume_secrets::{KEY_FILE, ProviderCredentialVault};

const KEY: &str = "sk-or-v1-0123456789abcdef";

fn open(scratch: &Scratch) -> Persistence {
    bootstrap::open(&scratch.path().join("data")).expect("the shell opens")
}

fn vault(paths: &VaultPaths) -> ProviderCredentialVault {
    ProviderCredentialVault::with_key_file(&paths.documents, &paths.keys)
}

fn save_key(persistence: &Persistence, paths: &VaultPaths) {
    let input = ProviderKeyInput {
        provider: ProviderKeyProvider::OpenRouter,
        key: KEY.to_string(),
    };
    let status = credentials::save(&persistence.store, || Ok(vault(paths)), input)
        .expect("the key is saved");
    assert!(status.configured);
}

#[test]
fn the_key_folder_of_a_data_directory_stays_inside_it() {
    let scratch = Scratch::new("vault-paths");
    let persistence = open(&scratch);
    let paths = VaultPaths::of(&persistence);
    assert_eq!(paths.keys, scratch.path().join("data").join("vault"));
    assert_ne!(
        paths.keys, paths.documents,
        "the key is apart from the secrets"
    );
    assert_eq!(
        credentials::user_key_directory(Some("/dados".into()), Some("/home/ana".into())),
        Some("/dados/lume-vault".into())
    );
    assert_eq!(
        credentials::user_key_directory(Some("relativo".into()), Some("/home/ana".into())),
        Some("/home/ana/.local/share/lume-vault".into())
    );
    assert_eq!(credentials::user_key_directory(None, None), None);
}

#[test]
fn reset_clears_the_secrets_and_the_key_and_keeps_projects_and_settings() {
    let scratch = Scratch::new("vault-reset");
    let persistence = open(&scratch);
    let paths = VaultPaths::of(&persistence);
    let project = scratch.path().join("app");
    std::fs::create_dir_all(&project).expect("the folder is created");
    let project = project.to_string_lossy().into_owned();
    {
        let store = persistence.store.lock().expect("store");
        store
            .workspaces()
            .touch(&project)
            .expect("the project is saved");
        store
            .settings()
            .set(&BTreeMap::from([("theme".to_string(), "dark".to_string())]))
            .expect("a setting is saved");
    }
    save_key(&persistence, &paths);
    assert!(paths.keys.join(KEY_FILE).exists());

    // The key file is lost: the secrets can no longer be opened.
    std::fs::remove_file(paths.keys.join(KEY_FILE)).expect("the key is removed");
    let status = credentials::vault_status(&vault(&paths)).expect("status");
    assert_eq!(status.method, VaultMethod::LocalFile);
    assert!(status.unrecoverable);
    let refused = credentials::status(
        &persistence.store,
        || Ok(vault(&paths)),
        ProviderKeyProvider::OpenRouter,
    );
    assert_eq!(refused, Err(CommandError::VaultUnrecoverable));

    let status = credentials::reset_vault(&persistence.store, &vault(&paths)).expect("reset");
    assert!(!status.unrecoverable);

    let store = persistence.store.lock().expect("store");
    let projects: Vec<String> = store
        .workspaces()
        .list()
        .expect("projects")
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(projects, vec![project], "the project is kept");
    assert_eq!(
        store.settings().value("theme").expect("setting"),
        Some("dark".to_string()),
        "the settings are kept"
    );
    assert_eq!(
        store
            .settings()
            .value(OPENROUTER_REFERENCE)
            .expect("reference"),
        Some(String::new()),
        "the reference to the lost secret is cleared"
    );
    drop(store);
    assert!(!paths.documents.join("provider-credentials.enc").exists());

    // After the reset, a key is saved the normal way.
    save_key(&persistence, &paths);
    let status = credentials::status(
        &persistence.store,
        || Ok(vault(&paths)),
        ProviderKeyProvider::OpenRouter,
    )
    .expect("status");
    assert!(status.configured);
}
