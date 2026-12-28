//! The contracts of Ajustes › Dados: the backup document in numbers, the local recovery copies, and the state of a start
//! that found a damaged database. The interface receives file names to show, never a path, and it names a preview by the
//! identifier the shell gave it and a copy by the name the shell listed.

use serde::{Deserialize, Serialize};

/// How many records of each kind a backup holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BackupCounts {
    pub projects: u64,
    pub conversations: u64,
    pub messages: u64,
    pub artifacts: u64,
    /// The memories of the projects, with the free-form memory of each project.
    pub memories: u64,
    pub suggestions: u64,
    pub settings: u64,
}

/// The backup that was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BackupExport {
    pub file_name: String,
    pub bytes: u64,
    pub counts: BackupCounts,
}

/// A backup that was read and checked, and that is not imported yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BackupPreview {
    /// Names this preview. The confirmation carries it, so what is imported is what was shown.
    pub id: String,
    pub file_name: String,
    pub bytes: u64,
    /// When the backup was written, in the ISO 8601 form.
    pub exported_at: String,
    pub counts: BackupCounts,
}

/// Why a local copy of the database exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DatabaseCopyKind {
    /// Made on request, or before an import.
    Recovery,
    /// Made before an upgrade of the schema.
    Upgrade,
    /// Left by a restore that was interrupted.
    Interrupted,
}

/// A checked local copy that can replace the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DatabaseCopy {
    pub name: String,
    pub kind: DatabaseCopyKind,
    pub bytes: u64,
    /// When the copy was made, in the ISO 8601 form.
    pub modified_at: String,
}

/// Whether the shell started without its database, because the file is damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecoveryStatus {
    pub needed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shapes_are_camel_case_and_refuse_an_unknown_field() {
        let copy = DatabaseCopy {
            name: "lume-before-restore-1.db".to_string(),
            kind: DatabaseCopyKind::Recovery,
            bytes: 3,
            modified_at: "2026-01-01T00:00:00.000Z".to_string(),
        };
        assert_eq!(
            serde_json::to_value(&copy).expect("json"),
            serde_json::json!({
                "name": "lume-before-restore-1.db",
                "kind": "recovery",
                "bytes": 3,
                "modifiedAt": "2026-01-01T00:00:00.000Z"
            })
        );
        assert!(
            serde_json::from_str::<RecoveryStatus>(r#"{"needed":true,"path":"/x"}"#).is_err(),
            "a reply that carries more is refused"
        );
    }
}
