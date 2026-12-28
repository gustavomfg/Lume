# Database

Lume keeps its data in one SQLite file, `lume.db`, in the data folder of the application
(`io.github.gustavomfg.lume`). The code is in `crates/lume-db`.

## Schema

The schema is `src/migrations/0001_baseline.sql`. It is version 1.

- Every ordinary table is `STRICT`: a value of the wrong type is refused, not converted.
- A closed set of values (a role, a status, a severity) is a `CHECK`, so the file cannot hold a value the code does not
  know.
- Every foreign key is enforced, and every one has an index, so removing a parent does not scan its children.
- Conversations, artifacts, suggestions and the free-form memory name their project by path, without a foreign key.
  Removing a project from the list keeps them.
- `PRAGMA application_id` is `LUME` in ASCII. `PRAGMA user_version` is the schema version.
- Credentials are never in the database. A provider row holds an opaque reference to the vault.

## Opening

1. A file with a version and without the `LUME` mark is refused, and so is a version newer than the build. Neither file
   is changed.
2. The pragmas are applied: foreign keys, WAL, full synchronisation, a busy timeout.
3. An older database is copied first (`lume.db.backup-<ms>.db`, the last three are kept) and then upgraded. All pending
   steps, the mark and the version are one transaction.
4. `PRAGMA quick_check` runs once a week.

On Unix the files have mode `0600` and the folder `0700`.

## Backup file

Ajustes › Dados exports and imports the data as one JSON file (`lume-app/src/data_backup.rs` over
`repositories/backup.rs`). The shell opens the file dialogs. The window has no dialog permission and receives file names
only, never a path.

- The export holds projects, conversations, messages, artifacts, memories, suggestions, provider definitions, the model
  catalog and bindings, and the user settings. It does not hold the provider key or the vault, any `maintenance.*` setting
  (consents, context selections), the journal of proposed changes, the indexes, or project files. The file is not
  encrypted. It is written atomically with mode `0600`, and never inside the data folder.
- The file is limited to 64 MiB in both directions (`limits::data_backup`).
- An import is read and checked before anything is shown: the schema version, the exact shape, and every row, by importing
  it into an empty database in memory. A document with a `maintenance.*` setting is refused, because it could grant a
  consent.
- The checked content stays in the main process, one at a time, until it is confirmed, replaced or cancelled. The
  confirmation names the preview, so a file that changes after the preview has no effect.
- The confirmation makes a local copy, then replaces the data in one transaction. The references to the vault stay. Every
  project becomes unauthorized and without consent until its folder is chosen again.

## Local copies and a damaged database

"Criar cópia agora" and every import write `backups/lume-before-restore-<time>.db`; the newest five are kept. `recovery.rs`
lists these and the copies made before an upgrade, and offers only those that pass `quick_check` with a supported version.

When the database is damaged at the start (`is_recoverable_corruption`), the shell opens the window without persistence
(`lume-app/src/startup_recovery.rs`). Only `recovery_status`, `data_copies_list` and `recovery_restore` run; every other
command returns `database-damaged`. The person chooses a copy and confirms it. The damaged files move to
`database-corrupt-<time>/`, the copy loses the authorizations and the consents before it is installed, and the application
opens without a restart. Any other failure to open still stops the start.

A copy cannot be restored from Ajustes while the database is healthy.

## Changing the schema

1. Add `src/migrations/000N_<name>.sql`. Never edit a released file.
2. List it in `STEPS` (`src/migrations/mod.rs`) and raise `DATABASE_SCHEMA_VERSION` in `lume-core/src/limits.rs`. The
   build fails when the two disagree.
3. Test the upgrade from the previous version with rows in it. The tests of `migrations/mod.rs` already refuse a table
   that is not strict and a foreign key without an index.
4. If a table goes into the backup, add it to `repositories/backup.rs`.

## Databases of earlier builds

Lume 0.1.0 was published before this schema, under another name and in another data folder. That data is not read or
converted, and nothing deletes it.
