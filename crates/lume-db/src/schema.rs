//! Read-only probes of a database file.

use rusqlite::{Connection, OptionalExtension};

use crate::Result;

pub fn user_version(conn: &Connection) -> Result<u32> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(u32::try_from(version).unwrap_or(0))
}

/// `PRAGMA application_id`: zero in a file that no application has marked.
pub fn application_id(conn: &Connection) -> Result<i32> {
    Ok(conn.pragma_query_value(None, "application_id", |row| row.get(0))?)
}

/// `PRAGMA quick_check` first row: `"ok"` for a healthy database.
pub fn quick_check(conn: &Connection) -> Result<String> {
    let result = conn
        .query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))
        .optional()?;
    Ok(result.unwrap_or_default())
}
