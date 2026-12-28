//! The backup file, the import in two steps and the local copies, without the system dialogs: each test calls the functions
//! that the commands call once a file is chosen.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::Scratch;
use lume_app::bootstrap::{self, Persistence};
use lume_app::credentials::OPENROUTER_REFERENCE;
use lume_app::data_backup::{
    PendingImport, confirm_import, create_copy, export_document, list_copies, prepare_import,
    read_backup, write_backup,
};
use lume_app::error::CommandError;
use lume_app::{consent, services};
use lume_core::ai::consent::ProjectConsentRequest;
use lume_core::data_backup::DatabaseCopyKind;
use lume_core::limits::data_backup::MAXIMUM_FILE_BYTES;
use serde_json::{Value, json};

struct Shell {
    scratch: Scratch,
    persistence: Persistence,
    project: String,
}

/// A shell with one authorized project that has a conversation, a consent, a key reference and a theme.
fn shell(name: &str) -> Shell {
    let scratch = Scratch::new(name);
    let project = scratch.path().join("app");
    fs::create_dir(&project).expect("the project folder");
    let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
    {
        let store = persistence.store.lock().expect("store");
        services::workspace_add(&store, &[], &project).expect("the project is added");
        store
            .create_conversation(project.to_str().expect("path"))
            .expect("a conversation");
        store
            .settings()
            .set(&BTreeMap::from([
                ("theme".to_string(), "light".to_string()),
                (OPENROUTER_REFERENCE.to_string(), "reference".to_string()),
            ]))
            .expect("settings");
    }
    let project = project.to_string_lossy().into_owned();
    consent::grant(&persistence.store, request(&project)).expect("consent");
    Shell {
        scratch,
        persistence,
        project,
    }
}

fn request(project: &str) -> ProjectConsentRequest {
    ProjectConsentRequest {
        workspace: project.to_string(),
    }
}

fn exported(persistence: &Persistence) -> Vec<u8> {
    export_document(&persistence.store).expect("export").0
}

/// The data of the shell as an export shows it, without the clock.
fn state(persistence: &Persistence) -> Value {
    let mut document: Value = serde_json::from_slice(&exported(persistence)).expect("json");
    document
        .as_object_mut()
        .expect("object")
        .remove("exportedAt");
    document
}

fn edited(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut document: Value = serde_json::from_slice(bytes).expect("json");
    edit(&mut document);
    serde_json::to_vec(&document).expect("bytes")
}

fn copies(persistence: &Persistence) -> usize {
    list_copies(&persistence.data_directory).len()
}

#[test]
fn an_export_is_written_private_and_whole_without_the_key_and_the_consents() {
    let shell = shell("backup-export");
    let destination = shell.scratch.path().join("meu backup.json");

    let (bytes, counts) = export_document(&shell.persistence.store).expect("export");
    write_backup(&shell.persistence.data_directory, &destination, &bytes).expect("written");

    assert_eq!((counts.projects, counts.conversations), (1, 1));
    let text = fs::read_to_string(&destination).expect("the backup");
    assert!(!text.contains("maintenance."), "no runtime setting leaves");
    assert!(!text.contains("credential_ref"));
    assert_eq!(read_backup(&destination).expect("read"), bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&destination)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_backup_is_never_written_inside_the_data_folder() {
    let shell = shell("backup-destination");
    let data = &shell.persistence.data_directory;
    let database = fs::read(data.join("lume.db")).expect("database");

    for destination in [data.join("lume.db"), data.join("backups").join("x.json")] {
        fs::create_dir_all(destination.parent().expect("parent")).expect("folder");
        assert_eq!(
            write_backup(data, &destination, b"{}"),
            Err(CommandError::BackupDestination)
        );
    }
    assert_eq!(fs::read(data.join("lume.db")).expect("database"), database);
}

/// The invariant of the project: a restored project is unauthorized until its folder is chosen again.
#[test]
fn an_imported_project_stays_unauthorized_until_its_folder_is_chosen_again() {
    let shell = shell("backup-unauthorized");
    let store = &shell.persistence.store;
    // The document claims an authorization; the import ignores it.
    let bytes = edited(&exported(&shell.persistence), |document| {
        document["workspaces"][0]["authorized"] = json!(1);
    });
    let pending = PendingImport::default();
    let id = pending.hold(prepare_import(&bytes).expect("a valid backup"));

    let counts = confirm_import(&shell.persistence, &pending, &id).expect("import");

    assert_eq!((counts.projects, counts.conversations), (1, 1));
    {
        let store = store.lock().expect("store");
        assert!(!services::workspace_rows(&store).expect("rows")[0].authorized);
        assert_eq!(
            services::conversation_create(&store, &[], &shell.project).map(|_| ()),
            Err(CommandError::UnknownWorkspace)
        );
        assert_eq!(
            store.settings().value(OPENROUTER_REFERENCE).expect("value"),
            Some("reference".to_string()),
            "the key saved on this computer is still found"
        );
        // Choosing the folder again authorizes the project, and its history is still there.
        let project = services::workspace_add(&store, &[], Path::new(&shell.project))
            .expect("the folder is chosen again");
        assert!(project.authorized);
        assert_eq!(store.conversations().list().expect("list").len(), 1);
    }
    let status = consent::status(store, request(&shell.project)).expect("status");
    assert!(!status.granted, "the consent must be given again");
}

#[test]
fn an_import_replaces_the_data_and_leaves_a_copy_of_what_was_there() {
    let shell = shell("backup-import");
    let bytes = exported(&shell.persistence);
    let before = state(&shell.persistence);
    {
        let store = shell.persistence.store.lock().expect("store");
        store
            .create_conversation(&shell.project)
            .expect("another conversation");
        store
            .settings()
            .set(&BTreeMap::from([("theme".to_string(), "dark".to_string())]))
            .expect("theme");
    }
    let pending = PendingImport::default();
    let id = pending.hold(prepare_import(&bytes).expect("a valid backup"));
    assert_eq!(copies(&shell.persistence), 0, "a preview writes nothing");

    confirm_import(&shell.persistence, &pending, &id).expect("import");

    let mut expected = before;
    expected["workspaces"][0]["authorized"] = json!(0);
    assert_eq!(state(&shell.persistence), expected);
    assert_eq!(copies(&shell.persistence), 1);
}

#[test]
fn an_invalid_file_is_refused_before_a_preview() {
    let shell = shell("backup-invalid");
    let bytes = exported(&shell.persistence);
    let before = state(&shell.persistence);
    let invalid = [
        b"not json".to_vec(),
        bytes[..bytes.len() - 1].to_vec(),
        edited(&bytes, |d| d["extra"] = json!(1)),
        edited(&bytes, |d| d["exportedAt"] = json!("ontem")),
        edited(&bytes, |d| d["messages"] = json!(["texto solto"])),
        edited(&bytes, |d| d["settings"]["theme"] = json!(1)),
        edited(&bytes, |d| {
            d["settings"][format!("{}/w", consent::CONSENT_PREFIX)] = json!("openrouter-v3");
        }),
        edited(&bytes, |d| {
            let repeated = d["conversations"][0].clone();
            d["conversations"]
                .as_array_mut()
                .expect("list")
                .push(repeated);
        }),
        edited(&bytes, |d| {
            d.as_object_mut().expect("object").remove("workspaces");
        }),
    ];
    for (index, bytes) in invalid.iter().enumerate() {
        assert_eq!(
            prepare_import(bytes).map(|_| ()),
            Err(CommandError::BackupInvalid),
            "document {index}"
        );
    }
    let newer = edited(&bytes, |d| d["schemaVersion"] = json!(99));
    assert_eq!(
        prepare_import(&newer).map(|_| ()),
        Err(CommandError::BackupVersion)
    );
    assert_eq!(state(&shell.persistence), before);
    assert_eq!(copies(&shell.persistence), 0);
}

#[test]
fn a_file_over_the_limit_or_that_is_not_a_file_is_refused() {
    let scratch = Scratch::new("backup-size");
    let large = scratch.path().join("large.json");
    fs::File::create(&large)
        .and_then(|file| file.set_len(MAXIMUM_FILE_BYTES + 1))
        .expect("a sparse file");

    assert_eq!(read_backup(&large), Err(CommandError::BackupTooLarge));
    assert_eq!(read_backup(scratch.path()), Err(CommandError::BackupFile));
    assert_eq!(
        read_backup(&scratch.path().join("missing.json")),
        Err(CommandError::BackupFile)
    );
}

/// The confirmation imports what was previewed: only the last preview counts, once, and a cancel drops it.
#[test]
fn a_confirmation_names_the_preview_that_is_held() {
    let shell = shell("backup-pending");
    let bytes = exported(&shell.persistence);
    let before = state(&shell.persistence);
    let pending = PendingImport::default();
    let gone = Err(CommandError::BackupPreviewGone);
    let confirm = |id: &str| confirm_import(&shell.persistence, &pending, id).map(|_| ());

    let first = pending.hold(prepare_import(&bytes).expect("valid"));
    let second = pending.hold(prepare_import(&bytes).expect("valid"));
    assert_eq!(confirm(&first), gone, "a replaced preview");
    pending.clear();
    assert_eq!(confirm(&second), gone, "a cancelled preview");
    assert_eq!(state(&shell.persistence), before);
    assert_eq!(copies(&shell.persistence), 0);

    let third = pending.hold(prepare_import(&bytes).expect("valid"));
    assert_eq!(confirm(&third), Ok(()));
    assert_eq!(confirm(&third), gone, "a preview is imported once");
}

#[test]
fn copies_are_listed_by_name_and_only_the_newest_are_kept() {
    let shell = shell("backup-copies");

    for _ in 0..6 {
        create_copy(&shell.persistence).expect("a copy");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let copies = list_copies(&shell.persistence.data_directory);
    assert_eq!(copies.len(), 5);
    for copy in &copies {
        assert_eq!(copy.kind, DatabaseCopyKind::Recovery);
        assert!(copy.bytes > 0);
        assert!(!copy.name.contains(['/', '\\']), "{}", copy.name);
    }
}
