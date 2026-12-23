//! Runtime behaviour of `Database`: startup checks, permissions, recovery points and maintenance.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use lume_core::limits::DATABASE_SCHEMA_VERSION;
use lume_db::migrations::APPLICATION_ID;
use lume_db::runtime::{DATABASE_FILE_NAME, Database, RECOVERY_RETENTION};
use lume_db::schema;
use rusqlite::Connection;

mod common;
use common::scratch;

const SCHEMA: u32 = DATABASE_SCHEMA_VERSION as u32;
const QUICK_CHECK_KEY: &str = "maintenance.lastQuickCheck";

fn file_user_version(path: &Path) -> u32 {
    let conn = Connection::open(path).expect("open for inspection");
    schema::user_version(&conn).expect("user version")
}

fn names_matching(dir: &Path, prefix: &str, suffix: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("directory")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(prefix) && name.ends_with(suffix))
        .collect();
    names.sort();
    names
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn fresh_database_opens_at_latest_schema_with_private_files() {
    let dir = scratch("fresh");
    let db = Database::open_runtime(&dir).expect("open");
    assert_eq!(schema::user_version(db.connection()).unwrap(), SCHEMA);
    db.close().expect("close");

    let path = dir.join(DATABASE_FILE_NAME);
    assert_eq!(file_user_version(&path), SCHEMA);
    #[cfg(unix)]
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn newer_schema_is_refused_without_touching_the_file() {
    let dir = scratch("newer");
    let path = dir.join(DATABASE_FILE_NAME);
    Connection::open(&path)
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA application_id = {APPLICATION_ID}; PRAGMA user_version = {};",
            SCHEMA + 1
        ))
        .unwrap();

    let Err(error) = Database::open_runtime(&dir) else {
        panic!("a newer schema must be refused");
    };
    assert_eq!(
        error.to_string(),
        format!(
            "Este banco usa o schema {}, mas esta versão do Lume suporta até o schema {SCHEMA}. Atualize o aplicativo antes de abrir estes dados.",
            SCHEMA + 1
        )
    );
    assert_eq!(file_user_version(&path), SCHEMA + 1);
    assert!(names_matching(&dir, "lume.db.backup-", ".db").is_empty());
}

#[test]
fn a_database_of_another_application_is_refused_without_touching_the_file() {
    let dir = scratch("foreign");
    let path = dir.join(DATABASE_FILE_NAME);
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE other (id INTEGER); PRAGMA user_version = 1;")
        .unwrap();
    let before = fs::read(&path).unwrap();

    let Err(error) = Database::open_runtime(&dir) else {
        panic!("a database without the Lume mark must be refused");
    };

    assert!(
        error
            .to_string()
            .contains("não é um banco de dados do Lume"),
        "{error}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn recovery_snapshots_are_private_and_limited_to_the_newest_points() {
    let dir = scratch("recovery");
    let db = Database::open_runtime(&dir).expect("open");
    for _ in 0..(RECOVERY_RETENTION + 1) {
        db.create_recovery_snapshot(RECOVERY_RETENTION)
            .expect("snapshot");
        // Snapshot names carry millisecond timestamps; keep them distinct.
        thread::sleep(Duration::from_millis(3));
    }

    let backups_dir = dir.join("backups");
    let snapshots = names_matching(&backups_dir, "lume-before-restore-", ".db");
    assert_eq!(snapshots.len(), RECOVERY_RETENTION);
    #[cfg(unix)]
    {
        assert_eq!(mode(&backups_dir), 0o700);
        for name in &snapshots {
            assert_eq!(mode(&backups_dir.join(name)), 0o600);
        }
    }
}

#[test]
fn integrity_check_is_recorded_and_repeated_only_after_seven_days() {
    let dir = scratch("quick-check");
    let read_stamp = |db: &Database| -> String {
        db.connection()
            .query_row(
                "SELECT value FROM settings WHERE key = ?",
                [QUICK_CHECK_KEY],
                |row| row.get(0),
            )
            .unwrap()
    };

    let db = Database::open_runtime(&dir).expect("first open");
    let first = read_stamp(&db);
    db.close().expect("close");
    assert_eq!(
        first.len(),
        24,
        "ISO-8601 with millisecond precision: {first}"
    );
    assert!(first.ends_with('Z'));

    // A stamp older than seven days triggers a new check on the next open.
    Connection::open(dir.join(DATABASE_FILE_NAME))
        .unwrap()
        .execute(
            "UPDATE settings SET value = '2001-01-01T00:00:00.000Z' WHERE key = ?",
            [QUICK_CHECK_KEY],
        )
        .unwrap();
    let db = Database::open_runtime(&dir).expect("open after stale stamp");
    let refreshed = read_stamp(&db);
    db.close().expect("close");
    assert_ne!(refreshed, "2001-01-01T00:00:00.000Z");

    // A recent stamp is left alone.
    let db = Database::open_runtime(&dir).expect("open within interval");
    assert_eq!(read_stamp(&db), refreshed);
    db.close().expect("close");
}
