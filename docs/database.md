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

`recovery.rs` lists the copies that can replace a damaged file, checks them, and moves the damaged files to a quarantine
folder before it installs one. `repositories/backup.rs` exports and imports the data as JSON. Both are tested, and the
interface has no screen for them yet.

On Unix the files have mode `0600` and the folder `0700`.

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
