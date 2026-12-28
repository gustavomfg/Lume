//! The protected undo of an applied change: how an attempt may end, what it leaves in the project, and when the undo
//! without the worker may be offered. The worker and its client are in `lume-native` and `lume-app`
//! (docs/native-rollback-v1.md).

use serde::{Deserialize, Serialize};

/// Start of the names a protected undo keeps in the project. They stay out of the index and of the context.
pub const RETAINED_PREFIX: &str = ".lume-rollback-";
const RETAINED_ENDING: &str = ".after";
/// The most bytes of the original name kept in a retained name, so the whole name fits the 255 bytes of a file name.
const MAXIMUM_LEAF_BYTES: usize = 160;
/// The most retained files one change names. The journals of the data folder keep every one.
pub const MAXIMUM_RETAINED: usize = 20;
/// A folder the worker refuses at any depth, besides the ones no change may reach.
const WORKER_REFUSED_FOLDER: &str = ".lume";

/// Why a protected undo did not undo the change. None of these is a success.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UndoOutcome {
    /// The worker is not beside the application, or could not be started.
    WorkerMissing,
    /// The system, the filesystem or the file is outside what the worker supports.
    Unsupported,
    /// The file or its folder is not what the approval left.
    Conflict,
    /// The project folder or the operation lost its authority while the undo ran.
    Revoked,
    /// An answer was lost or late. The change may have been undone.
    Unknown,
}

/// Whether the attempt moved the approved file aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UndoMoved {
    No,
    Possibly,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoAttempt {
    pub outcome: UndoOutcome,
    pub moved: UndoMoved,
}

impl UndoAttempt {
    /// An attempt that ended before the worker was asked to move anything.
    pub fn untouched(outcome: UndoOutcome) -> Self {
        Self {
            outcome,
            moved: UndoMoved::No,
        }
    }

    /// Whether the person may choose the undo without the worker. A conflict or a lost folder is never a reason for it.
    pub fn allows_unprotected(self) -> bool {
        self.moved == UndoMoved::No
            && matches!(
                self.outcome,
                UndoOutcome::WorkerMissing | UndoOutcome::Unsupported | UndoOutcome::Unknown
            )
    }
}

/// Whether a file name is one that a protected undo keeps.
pub fn is_retained_name(name: &str) -> bool {
    name.get(..RETAINED_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(RETAINED_PREFIX))
}

/// The name the approved file `leaf` is kept under by the operation `operation`, in the same folder.
pub fn retained_name(operation: &str, leaf: &str) -> String {
    let mut end = leaf.len().min(MAXIMUM_LEAF_BYTES);
    while !leaf.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{RETAINED_PREFIX}{operation}-{}{RETAINED_ENDING}",
        &leaf[..end]
    )
}

/// Whether the worker accepts the names of a path that a change may have.
pub fn worker_accepts(names: &[String]) -> bool {
    !names
        .iter()
        .any(|name| name.eq_ignore_ascii_case(WORKER_REFUSED_FOLDER))
}
