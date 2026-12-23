//! Owns the SQLite connection and its startup/shutdown invariants.
//!
//! Opening checks that the file is a Lume database of a supported version, applies the pragmas, copies the file
//! before a schema upgrade, runs the pending migrations and the scheduled integrity check. Closing refreshes the
//! statistics and checkpoints the write-ahead log.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use lume_core::limits::DATABASE_SCHEMA_VERSION;
use rusqlite::backup::Progress;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Duration, OffsetDateTime};

use crate::diagnostics::{DiagnosticSink, StandardErrorSink};
use crate::observer::{Measurement, OperationObserver};
use crate::statistics::{self, StatisticsOutcome};
use crate::{Error, Result, migrations, schema};

pub const DATABASE_FILE_NAME: &str = "lume.db";
pub(crate) const MIGRATION_BACKUP_PREFIX: &str = "lume.db.backup-";
const MIGRATION_BACKUP_RETENTION: usize = 3;
pub(crate) const RECOVERY_DIRECTORY: &str = "backups";
pub(crate) const RECOVERY_PREFIX: &str = "lume-before-restore-";
/// Retention used by the recovery point taken before a restore.
pub const RECOVERY_RETENTION: usize = 5;
const QUICK_CHECK_KEY: &str = "maintenance.lastQuickCheck";
const QUICK_CHECK_INTERVAL: Duration = Duration::days(7);
const SUPPORTED_SCHEMA: u32 = DATABASE_SCHEMA_VERSION as u32;

/// Pragmas applied to every connection. Foreign keys stay on, so no row outlives its parent.
/// `synchronous = FULL` gives commit-time durability in WAL mode.
const CONNECTION_PRAGMAS: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA foreign_keys = ON;
    PRAGMA busy_timeout = 5000;
    PRAGMA synchronous = FULL;
    PRAGMA temp_store = MEMORY;
";

/// How long the background statistics analysis waits for a lock that the application's writes hold.
pub const DEFAULT_STATISTICS_BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Options of [`Database::open_runtime_with`]. The defaults are the application's.
#[derive(Debug, Clone)]
pub struct OpenOptions {
    /// How long the background statistics analysis waits for a lock before it fails.
    pub statistics_busy_timeout: std::time::Duration,
    /// Receives the warnings of the persistence layer, such as a failed statistics analysis.
    pub diagnostics: Arc<dyn DiagnosticSink>,
    /// Receives every operation measured with [`Database::measure`]. Empty by default.
    pub operation_observer: Option<Arc<dyn OperationObserver>>,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            statistics_busy_timeout: DEFAULT_STATISTICS_BUSY_TIMEOUT,
            diagnostics: Arc::new(StandardErrorSink),
            operation_observer: None,
        }
    }
}

/// An open, migrated Lume database.
pub struct Database {
    data_directory: PathBuf,
    path: PathBuf,
    connection: Connection,
    diagnostics: Arc<dyn DiagnosticSink>,
    operation_observer: Option<Arc<dyn OperationObserver>>,
    /// The statistics analysis that `open` started, until it is waited for.
    statistics: Option<JoinHandle<StatisticsOutcome>>,
}

impl Database {
    /// Runtime-level open: migrates `lume.db` inside `data_directory` to the supported
    /// schema and runs the startup maintenance. It does **not** reconcile interrupted
    /// operations; application code opens the database through [`Store::open_with`], which does.
    /// Fails without modifying the file when it is not a Lume database or was written by a newer version.
    pub fn open_runtime(data_directory: &Path) -> Result<Self> {
        Self::open_runtime_with(data_directory, OpenOptions::default())
    }

    /// Opens the database with the given options. See [`Database::open_runtime`].
    pub fn open_runtime_with(data_directory: &Path, options: OpenOptions) -> Result<Self> {
        let path = data_directory.join(DATABASE_FILE_NAME);
        restrict_if_present(&path)?;
        let mut connection = Connection::open(&path)?;
        restrict_if_present(&path)?;

        let schema_version = schema::user_version(&connection)?;
        if schema_version > 0 && schema::application_id(&connection)? != migrations::APPLICATION_ID
        {
            return Err(Error::Message(
                "O arquivo lume.db desta pasta não é um banco de dados do Lume. Nada foi alterado."
                    .to_string(),
            ));
        }
        if schema_version > SUPPORTED_SCHEMA {
            return Err(Error::Message(format!(
                "Este banco usa o schema {schema_version}, mas esta versão do Lume suporta até o schema {SUPPORTED_SCHEMA}. Atualize o aplicativo antes de abrir estes dados."
            )));
        }

        connection.execute_batch(CONNECTION_PRAGMAS)?;
        restrict_database_files(&path)?;

        if schema_version > 0 && schema_version < SUPPORTED_SCHEMA && path.exists() {
            create_migration_backup(&connection, &path)?;
        }

        migrations::migrate_latest(&mut connection, schema_version).map_err(|error| {
            Error::Message(format!(
                "A migração do banco falhou e foi revertida integralmente: {error}"
            ))
        })?;
        restrict_database_files(&path)?;

        let mut database = Self {
            data_directory: data_directory.to_path_buf(),
            path,
            connection,
            diagnostics: options.diagnostics,
            operation_observer: options.operation_observer,
            statistics: None,
        };
        database.run_scheduled_integrity_check()?;
        // Off the open path: the analysis runs on its own connection and is waited for at close.
        database.statistics = statistics::start_if_needed(
            &database.connection,
            &database.path,
            options.statistics_busy_timeout,
            Arc::clone(&database.diagnostics),
        );
        Ok(database)
    }

    /// Whether the statistics analysis started by `open` has not been waited for yet.
    pub fn statistics_pending(&self) -> bool {
        self.statistics.is_some()
    }

    /// Waits for the statistics analysis started by `open`, if it is still pending. A failure is not an
    /// error of the database: the analysis logs it, and it is reported here as `Failed`.
    pub fn wait_for_statistics(&mut self) -> StatisticsOutcome {
        let Some(handle) = self.statistics.take() else {
            return StatisticsOutcome::NotNeeded;
        };
        handle
            .join()
            .unwrap_or_else(|_| statistics::background_panicked(self.diagnostics.as_ref()))
    }

    pub fn data_directory(&self) -> &Path {
        &self.data_directory
    }

    /// The sink that receives the warnings of this database.
    pub fn diagnostics(&self) -> &dyn DiagnosticSink {
        self.diagnostics.as_ref()
    }

    /// Runs `callback` as the named operation. When it ends, the operation is reported to the
    /// observer and the warning policy (a failure, or at least [`crate::observer::SLOW_OPERATION_MS`]
    /// milliseconds). The result of `callback` is returned unchanged; a panic in `callback` is
    /// reported as a failure and then propagates. Neither the observer nor the sink can change the
    /// result. The names are those of [`crate::observer::CATALOG`].
    pub fn measure<T>(
        &self,
        operation: &'static str,
        callback: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let mut measurement = Measurement::start(
            operation,
            self.operation_observer.as_deref(),
            self.diagnostics.as_ref(),
        );
        let result = callback();
        measurement.failed = result.is_err();
        result
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Copies the live database to `backups/lume-before-restore-<timestamp>.db` and
    /// keeps the newest `retain` (at least one) recovery points.
    ///
    /// Blocking: callers on an interactive path must run this off the UI thread.
    pub fn create_recovery_snapshot(&self, retain: usize) -> Result<PathBuf> {
        let directory = self.data_directory.join(RECOVERY_DIRECTORY);
        create_private_directory(&directory)?;
        let timestamp = OffsetDateTime::now_utc()
            .format(&format_description!(
                "[year]-[month]-[day]T[hour]-[minute]-[second]-[subsecond digits:3]Z"
            ))
            .map_err(|error| Error::Message(error.to_string()))?;
        let destination = directory.join(format!("{RECOVERY_PREFIX}{timestamp}.db"));

        let result = (|| -> Result<()> {
            self.connection
                .backup("main", &destination, None::<fn(Progress)>)?;
            restrict_path(&destination)?;
            prune_matching(&directory, RECOVERY_PREFIX, ".db", retain.max(1))?;
            Ok(())
        })();

        if let Err(error) = result {
            let _ = fs::remove_file(&destination);
            return Err(Error::Message(format!(
                "Não foi possível criar o ponto de recuperação: {error}"
            )));
        }
        Ok(destination)
    }

    /// Waits for a pending statistics analysis, refreshes the statistics of `semantic_units` when they
    /// need it, then runs `PRAGMA optimize`, checkpoints the WAL and closes the connection. A statistics
    /// failure is logged and the rest still runs. The refresh comes before `PRAGMA optimize`, which
    /// would otherwise store sampled estimates for the table.
    pub fn close(mut self) -> Result<()> {
        self.wait_for_statistics();
        statistics::refresh_if_needed(&self.connection, self.diagnostics.as_ref(), "on close");
        let steps = final_steps(&self.connection);
        // The optimize is reported first when both fail, because it ran first.
        steps.optimize?;
        steps.checkpoint?;
        self.connection
            .close()
            .map_err(|(_, error)| Error::Sqlite(error))?;
        restrict_database_files(&self.path)?;
        Ok(())
    }

    /// Runs `quick_check` at most once every seven days. A corrupted database is
    /// reported and left untouched so the user can restore a backup.
    fn run_scheduled_integrity_check(&self) -> Result<()> {
        let stored: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM settings WHERE key=?",
                [QUICK_CHECK_KEY],
                |row| row.get(0),
            )
            .optional()?;
        let recently_checked = stored
            .as_deref()
            .and_then(|value| OffsetDateTime::parse(value, &Rfc3339).ok())
            .is_some_and(|last_check| {
                OffsetDateTime::now_utc() - last_check < QUICK_CHECK_INTERVAL
            });
        if recently_checked {
            return Ok(());
        }

        let integrity = schema::quick_check(&self.connection)?;
        if integrity != "ok" {
            return Err(Error::Message(format!(
                "Banco de dados corrompido ({integrity}). Preserve o arquivo e restaure um backup."
            )));
        }
        self.connection.execute(
            "INSERT INTO settings(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            (QUICK_CHECK_KEY, crate::clock::iso_now()?),
        )?;
        Ok(())
    }
}

/// What the two last steps of a close did. The checkpoint runs whatever the optimize did.
#[derive(Debug)]
pub(crate) struct FinalSteps {
    pub(crate) optimize: rusqlite::Result<()>,
    pub(crate) checkpoint: rusqlite::Result<WalCheckpoint>,
}

/// The row that `PRAGMA wal_checkpoint` returns: whether the checkpoint was blocked, the frames in the log,
/// and the frames copied into the database.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WalCheckpoint {
    pub(crate) busy: i64,
    pub(crate) log_frames: i64,
    pub(crate) checkpointed_frames: i64,
}

/// Runs `PRAGMA optimize`, then a passive WAL checkpoint. A failed optimize does not stop the checkpoint.
pub(crate) fn final_steps(connection: &Connection) -> FinalSteps {
    let optimize = connection.execute_batch("PRAGMA optimize;");
    let checkpoint = connection.query_row("PRAGMA wal_checkpoint(PASSIVE);", [], |row| {
        Ok(WalCheckpoint {
            busy: row.get(0)?,
            log_frames: row.get(1)?,
            checkpointed_frames: row.get(2)?,
        })
    });
    FinalSteps {
        optimize,
        checkpoint,
    }
}

/// Copies the database before a schema upgrade and verifies the copy. The copy is kept
/// only when it passes `quick_check`; at most `MIGRATION_BACKUP_RETENTION` are retained.
fn create_migration_backup(connection: &Connection, database_path: &Path) -> Result<()> {
    let integrity = schema::quick_check(connection)?;
    if integrity != "ok" {
        return Err(Error::Message(format!(
            "O banco atual falhou na verificação de integridade ({integrity}); a migração não foi iniciada."
        )));
    }
    let busy: i64 = connection
        .query_row("PRAGMA wal_checkpoint(FULL)", [], |row| row.get(0))
        .optional()?
        .unwrap_or(0);
    if busy != 0 {
        return Err(Error::Message(
            "O WAL está ocupado; a cópia pré-migração não foi concluída com segurança.".to_string(),
        ));
    }

    let directory = database_path.parent().unwrap_or(Path::new("."));
    let millis = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
    let backup_path = directory.join(format!("{MIGRATION_BACKUP_PREFIX}{millis}.db"));

    let copied = fs::copy(database_path, &backup_path).and_then(|_| restrict_path(&backup_path));
    if let Err(error) = copied {
        remove_backup(&backup_path);
        return Err(Error::Io(error));
    }

    let verified = (|| -> Result<()> {
        let backup = Connection::open_with_flags(&backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let backup_integrity = schema::quick_check(&backup)?;
        if backup_integrity != "ok" {
            return Err(Error::Message(backup_integrity));
        }
        Ok(())
    })();
    remove_sidecars(&backup_path);

    if let Err(error) = verified {
        remove_backup(&backup_path);
        return Err(Error::Message(format!(
            "Não foi possível verificar o backup pré-migração: {error}"
        )));
    }

    prune_matching(
        directory,
        MIGRATION_BACKUP_PREFIX,
        ".db",
        MIGRATION_BACKUP_RETENTION,
    )?;
    Ok(())
}

/// Keeps the `keep` lexicographically largest names that match `prefix` and `suffix`.
/// Timestamped names sort chronologically, so this keeps the newest files.
fn prune_matching(directory: &Path, prefix: &str, suffix: &str, keep: usize) -> Result<()> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(suffix) {
            names.push(name);
        }
    }
    names.sort_unstable_by(|left, right| right.cmp(left));
    for name in names.iter().skip(keep) {
        remove_file_if_present(&directory.join(name))?;
    }
    Ok(())
}

pub(crate) fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn remove_file_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Removes the `-wal` and `-shm` companions of a backup. Errors are ignored so the
/// original failure is the one reported.
fn remove_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let _ = remove_file_if_present(&sidecar(path, suffix));
    }
}

fn remove_backup(path: &Path) {
    let _ = remove_file_if_present(path);
    remove_sidecars(path);
}

pub(crate) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn restrict_database_files(path: &Path) -> io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        restrict_if_present(&sidecar(path, suffix))?;
    }
    Ok(())
}

/// Owner read/write only. On platforms without POSIX modes this is a no-op.
fn restrict_path(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn restrict_if_present(path: &Path) -> io::Result<()> {
    match restrict_path(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_checkpoint_runs_when_the_optimize_fails() {
        let directory =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/lume-db-final-steps");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("directory");
        let connection = Connection::open(directory.join(DATABASE_FILE_NAME)).expect("open");
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL; \
                 CREATE TABLE semantic_units(id TEXT PRIMARY KEY, workspace TEXT NOT NULL);",
            )
            .expect("schema");
        connection
            .execute(
                "WITH RECURSIVE numbers(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM numbers WHERE i < ?1) \
                 INSERT INTO semantic_units(id, workspace) SELECT 'unit-' || i, '/work/a' FROM numbers",
                [statistics::LARGE_ROWS],
            )
            .expect("rows");
        // Read-only from here. PRAGMA optimize has statistics to write for the table, and cannot write them.
        connection
            .pragma_update(None, "query_only", true)
            .expect("query only");

        let steps = final_steps(&connection);

        let optimize = steps
            .optimize
            .expect_err("PRAGMA optimize cannot write in a read-only connection");
        assert!(optimize.to_string().contains("readonly"), "{optimize}");
        let checkpoint = steps
            .checkpoint
            .expect("the checkpoint runs after the failed optimize");
        assert_eq!(checkpoint.busy, 0, "{checkpoint:?}");
        assert!(
            checkpoint.log_frames > 0,
            "the rows are still in the log: {checkpoint:?}"
        );
        assert_eq!(
            checkpoint.checkpointed_frames, checkpoint.log_frames,
            "every frame of the log is copied: {checkpoint:?}"
        );
    }

    #[test]
    fn the_copy_before_an_upgrade_is_verified_private_and_limited_to_three() {
        let directory =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/lume-db-upgrade-copy");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("directory");
        for stamp in [1_600_000_000_000_u64, 1_650_000_000_000, 1_660_000_000_000] {
            fs::write(
                directory.join(format!("{MIGRATION_BACKUP_PREFIX}{stamp}.db")),
                b"older",
            )
            .expect("older copy");
        }
        let path = directory.join(DATABASE_FILE_NAME);
        let connection = Connection::open(&path).expect("open");
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL; CREATE TABLE note (body TEXT) STRICT; \
                 INSERT INTO note VALUES('kept'); PRAGMA user_version = 7;",
            )
            .expect("content");

        create_migration_backup(&connection, &path).expect("copy");

        let mut copies: Vec<PathBuf> = fs::read_dir(&directory)
            .expect("entries")
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.to_string_lossy().contains(MIGRATION_BACKUP_PREFIX))
            .collect();
        copies.sort();
        assert_eq!(copies.len(), MIGRATION_BACKUP_RETENTION, "{copies:?}");
        assert!(!copies[0].to_string_lossy().contains("1600000000000"));
        let newest = copies.last().expect("the new copy");
        let copy = Connection::open(newest).expect("open the copy");
        assert_eq!(schema::user_version(&copy).expect("version"), 7);
        let body: String = copy
            .query_row("SELECT body FROM note", [], |row| row.get(0))
            .expect("row");
        assert_eq!(body, "kept");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(newest).expect("metadata").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
