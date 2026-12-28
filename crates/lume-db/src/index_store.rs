//! The writes of an indexing run that span the project index and the semantic index. Each one is a single unit of work, so
//! a file never has the symbols of one version and the text of another, and the two runs never disagree.

use lume_core::code_intelligence::{ProjectIndexFile, ProjectIndexRun};
use lume_core::semantic_index::SemanticIndexRun;

use crate::repositories::project_index::{PersistedFileAnalysis, ProjectIndex};
use crate::repositories::semantic_index::{PersistedSemanticUnit, SemanticIndex};
use crate::store::Store;
use crate::{Result, transaction};

/// One file to save.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexedFile {
    /// Its content was analysed: its symbols and its text units replace the previous ones.
    Analysed {
        analysis: PersistedFileAnalysis,
        units: Vec<PersistedSemanticUnit>,
    },
    /// Only its times or its mode changed: what was analysed stays.
    Touched(ProjectIndexFile),
}

impl Store {
    /// Records the start of a run in both indexes.
    pub fn start_index_runs(&self, run: &ProjectIndexRun, text: &SemanticIndexRun) -> Result<()> {
        transaction::run(self.connection(), |conn| {
            ProjectIndex::new(conn).create_run(run)?;
            SemanticIndex::new(conn).create_run(text)
        })
    }

    /// Updates both runs. Runs that end are recorded as workspace evidence.
    pub fn update_index_runs(&self, run: &ProjectIndexRun, text: &SemanticIndexRun) -> Result<()> {
        transaction::run(self.connection(), |conn| {
            ProjectIndex::new(conn).update_run(run)?;
            SemanticIndex::new(conn).update_run(text)
        })
    }

    /// Saves a batch of files. A failure saves none of them.
    pub fn save_indexed_files(&self, files: &[IndexedFile]) -> Result<()> {
        transaction::run(self.connection(), |conn| {
            let index = ProjectIndex::new(conn);
            let text = SemanticIndex::new(conn);
            for file in files {
                match file {
                    IndexedFile::Touched(file) => index.upsert_file(file)?,
                    IndexedFile::Analysed { analysis, units } => {
                        index.save_file_analysis(analysis)?;
                        let file = &analysis.file;
                        text.replace_file_units(&file.workspace, &file.relative_path, units)?;
                    }
                }
            }
            Ok(())
        })
    }
}
