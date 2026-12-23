//! The schema and its history. Each version is one SQL file, listed in [`STEPS`] in order; the position of a file is the
//! version it produces. A released file is never edited: a change of the schema is a new file at the end of the list.

use lume_core::limits::DATABASE_SCHEMA_VERSION;
use rusqlite::Connection;

use crate::Result;

/// `PRAGMA application_id` of a Lume database: the ASCII bytes `LUME`.
pub const APPLICATION_ID: i32 = 0x4C55_4D45;

const STEPS: &[&str] = &[include_str!("0001_baseline.sql")];

const _: () = assert!(
    STEPS.len() == DATABASE_SCHEMA_VERSION as usize,
    "DATABASE_SCHEMA_VERSION counts the files of STEPS"
);

/// Brings a database at version `current` to the version this build supports. Every pending step, the version and the
/// application id are written in one transaction, so a failure leaves the database as it was.
pub fn migrate_latest(conn: &mut Connection, current: u32) -> Result<()> {
    apply(conn, current, STEPS)
}

fn apply(conn: &mut Connection, current: u32, steps: &[&str]) -> Result<()> {
    let pending = steps.get(current as usize..).unwrap_or_default();
    if pending.is_empty() {
        return Ok(());
    }
    let transaction = conn.transaction()?;
    for step in pending {
        transaction.execute_batch(step)?;
    }
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", steps.len() as i64)?;
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{application_id, user_version};

    const FIRST: &str = "CREATE TABLE note (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;";
    const SECOND: &str = "ALTER TABLE note ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;";

    fn connection() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory database");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("foreign keys");
        conn
    }

    fn texts(conn: &Connection, sql: &str) -> Vec<String> {
        let mut statement = conn.prepare(sql).expect("prepare");
        statement
            .query_map([], |row| row.get(0))
            .expect("query")
            .collect::<rusqlite::Result<_>>()
            .expect("rows")
    }

    #[test]
    fn only_the_pending_steps_run_and_the_rows_are_kept() {
        let mut conn = connection();
        apply(&mut conn, 0, &[FIRST]).expect("first version");
        conn.execute("INSERT INTO note(body) VALUES('kept')", [])
            .expect("row");

        apply(&mut conn, 1, &[FIRST, SECOND]).expect("second version");

        assert_eq!(user_version(&conn).expect("version"), 2);
        assert_eq!(
            texts(&conn, "SELECT body FROM note WHERE pinned=0"),
            ["kept"]
        );
    }

    #[test]
    fn a_failed_step_leaves_the_database_as_it_was() {
        let mut conn = connection();
        apply(&mut conn, 0, &[FIRST]).expect("first version");

        let result = apply(&mut conn, 1, &[FIRST, SECOND, "CREATE TABLE note (id);"]);

        assert!(result.is_err());
        assert_eq!(user_version(&conn).expect("version"), 1);
        assert_eq!(
            texts(&conn, "SELECT name FROM pragma_table_info('note')"),
            ["id", "body"]
        );
    }

    #[test]
    fn the_schema_is_marked_as_lume_and_running_it_again_changes_nothing() {
        let mut conn = connection();
        migrate_latest(&mut conn, 0).expect("schema");
        migrate_latest(&mut conn, DATABASE_SCHEMA_VERSION as u32).expect("nothing pending");

        assert_eq!(application_id(&conn).expect("id"), APPLICATION_ID);
        assert_eq!(
            u64::from(user_version(&conn).expect("version")),
            DATABASE_SCHEMA_VERSION
        );
    }

    /// The full-text tables are virtual, and SQLite creates their shadow tables itself.
    #[test]
    fn every_ordinary_table_is_strict() {
        let mut conn = connection();
        migrate_latest(&mut conn, 0).expect("schema");

        let loose = texts(
            &conn,
            "SELECT name FROM pragma_table_list \
             WHERE schema='main' AND type='table' AND strict=0 AND name NOT LIKE 'sqlite_%'",
        );

        assert!(loose.is_empty(), "{loose:?}");
    }

    /// Without the index, deleting a parent row scans the whole child table.
    #[test]
    fn every_foreign_key_has_an_index_on_its_columns() {
        let mut conn = connection();
        migrate_latest(&mut conn, 0).expect("schema");

        let uncovered = texts(
            &conn,
            "WITH keys AS (
               SELECT t.name AS child, f.id AS key, COUNT(*) AS width, f.\"from\" AS single
               FROM pragma_table_list t, pragma_foreign_key_list(t.name) f
               WHERE t.schema='main' GROUP BY t.name, f.id
             )
             SELECT child || ':' || key FROM keys WHERE NOT EXISTS (
               SELECT 1 FROM pragma_index_list(keys.child) i WHERE keys.width = (
                 SELECT COUNT(*) FROM pragma_index_info(i.name) c
                 JOIN pragma_foreign_key_list(keys.child) f ON f.\"from\"=c.name AND f.id=keys.key
                 WHERE c.seqno < keys.width))",
        );

        assert!(uncovered.is_empty(), "{uncovered:?}");
    }

    #[test]
    fn a_value_outside_a_closed_set_or_of_the_wrong_type_is_refused() {
        let mut conn = connection();
        migrate_latest(&mut conn, 0).expect("schema");
        conn.execute_batch(
            "INSERT INTO conversations(id,title,workspace,created_at,updated_at)
             VALUES('c','t','/w','2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z');",
        )
        .expect("conversation");

        for refused in [
            "INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('m','c','robot','x','now')",
            "INSERT INTO messages(id,conversation_id,role,content,created_at) VALUES('m','missing','user','x','now')",
            "INSERT INTO workspaces(path,name,favorite,created_at,last_opened_at) VALUES('/w','w','yes','now','now')",
            "INSERT INTO workspaces(path,name,favorite,created_at,last_opened_at) VALUES('/w','w',2,'now','now')",
        ] {
            assert!(conn.execute(refused, []).is_err(), "{refused}");
        }
    }
}
