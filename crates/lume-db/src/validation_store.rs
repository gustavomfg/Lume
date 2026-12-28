//! The records of a check run by "Validar". A run spans four tables (the execution, its command, the validation run and the
//! link between them), so its start and its end are one unit of work each, and they never disagree.
//!
//! The schema gives every execution a conversation. A check belongs to none, so each project has one conversation that only
//! holds these executions. It has no message and is not listed (see `Conversations::page_after`).

use lume_core::agent::AgentMode;
use lume_core::change_control::{
    ExecutionCommandRecord, ExecutionCommandSource, ExecutionCommandStatus, ExecutionDecision,
    ExecutionErrorRecord, ExecutionErrorStage, ExecutionRecord, ExecutionStatus,
    ExecutionValidationLink, ExecutionValidationPhase,
};
use lume_core::limits::validation_run::RUNS_WITH_OUTPUT;
use lume_core::validation_run::{ValidationRun, ValidationRunStatus};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::clock::iso_now;
use crate::repositories::execution_evidence::ExecutionEvidence;
use crate::repositories::executions::Executions;
use crate::repositories::validation_runs::ValidationRuns;
use crate::store::Store;
use crate::{Result, transaction};

/// The title of the conversation that holds the checks of a project.
pub const VALIDATION_CONVERSATION_TITLE: &str = "Validações do projeto";
/// The most characters of the output the command record keeps. The validation run keeps the rest.
const COMMAND_SUMMARY_CHARACTERS: usize = 2_000;

impl Store {
    /// Records a check that is about to start, and returns the run with the execution it belongs to.
    pub fn start_validation(&self, run: ValidationRun) -> Result<ValidationRun> {
        transaction::run(self.connection(), |conn| {
            let execution_id = Uuid::new_v4().to_string();
            Executions::new(conn).create(&ExecutionRecord {
                id: execution_id.clone(),
                workspace: run.workspace.clone(),
                conversation_id: validation_conversation(conn, &run.workspace)?,
                prompt: format!("Validação: {} {}", run.command, run.args.join(" ")),
                mode: AgentMode::Build,
                status: ExecutionStatus::Validating,
                decision: ExecutionDecision::Pending,
                retry_of: None,
                started_at: run.started_at.clone(),
                finished_at: None,
                error: None,
            })?;
            let run = ValidationRun {
                execution_id: Some(execution_id.clone()),
                ..run
            };
            ValidationRuns::new(conn).create(&run)?;
            let evidence = ExecutionEvidence::new(conn);
            evidence.create_command(&command(&run, &execution_id))?;
            evidence.link_validation(&ExecutionValidationLink {
                execution_id,
                change_id: None,
                validation_id: run.id.clone(),
                // A check reads the files as they are, with every change the person approved.
                phase: ExecutionValidationPhase::AfterDecision,
            })?;
            Ok(run)
        })
    }

    /// Records how a check ended. A run whose project was removed meanwhile has no record left, and nothing is written.
    pub fn finish_validation(&self, run: &ValidationRun) -> Result<()> {
        transaction::run(self.connection(), |conn| {
            let executions = Executions::new(conn);
            let Some(id) = run.execution_id.as_deref() else {
                return Ok(());
            };
            let Some(current) = executions.get(id, Some(&run.workspace))? else {
                return Ok(());
            };
            executions.update(&ExecutionRecord {
                status: execution_status(run.status),
                finished_at: run.completed_at.clone(),
                error: run.error.clone(),
                ..current.execution
            })?;
            let evidence = ExecutionEvidence::new(conn);
            evidence.update_command(&command(run, id))?;
            if let Some(message) = &run.error {
                evidence.create_error(&ExecutionErrorRecord {
                    id: Uuid::new_v4().to_string(),
                    execution_id: id.to_string(),
                    stage: ExecutionErrorStage::Validation,
                    message: message.clone(),
                    path: None,
                    created_at: iso_now()?,
                })?;
            }
            ValidationRuns::new(conn).update(run)?;
            drop_old_outputs(conn, &run.workspace)
        })
    }
}

fn validation_conversation(conn: &Connection, workspace: &str) -> Result<String> {
    let found = conn
        .query_row(
            "SELECT id FROM conversations c WHERE workspace=?1 AND title=?2 \
             AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id=c.id) LIMIT 1",
            params![workspace, VALIDATION_CONVERSATION_TITLE],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = found {
        return Ok(id);
    }
    let (id, now) = (Uuid::new_v4().to_string(), iso_now()?);
    conn.execute(
        "INSERT INTO conversations(id,title,workspace,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",
        params![id, VALIDATION_CONVERSATION_TITLE, workspace, now],
    )?;
    Ok(id)
}

/// The command of a run. It has the identifier of the run, so the end finds what the start wrote.
fn command(run: &ValidationRun, execution_id: &str) -> ExecutionCommandRecord {
    ExecutionCommandRecord {
        id: run.id.clone(),
        execution_id: execution_id.to_string(),
        command: run.command.clone(),
        args: run.args.clone(),
        source: ExecutionCommandSource::Validation,
        status: command_status(run.status),
        exit_code: run.exit_code,
        duration_ms: run.duration_ms,
        output_summary: last_characters(&run.output_summary, COMMAND_SUMMARY_CHARACTERS),
        started_at: run.started_at.clone(),
        finished_at: run.completed_at.clone(),
    }
}

fn execution_status(status: ValidationRunStatus) -> ExecutionStatus {
    match status {
        ValidationRunStatus::Queued | ValidationRunStatus::Running => ExecutionStatus::Validating,
        ValidationRunStatus::Passed => ExecutionStatus::Completed,
        ValidationRunStatus::Failed | ValidationRunStatus::Blocked => ExecutionStatus::Failed,
        ValidationRunStatus::Cancelled => ExecutionStatus::Cancelled,
    }
}

fn command_status(status: ValidationRunStatus) -> ExecutionCommandStatus {
    match status {
        ValidationRunStatus::Queued | ValidationRunStatus::Running => {
            ExecutionCommandStatus::Running
        }
        ValidationRunStatus::Passed => ExecutionCommandStatus::Passed,
        ValidationRunStatus::Failed | ValidationRunStatus::Blocked => {
            ExecutionCommandStatus::Failed
        }
        ValidationRunStatus::Cancelled => ExecutionCommandStatus::Cancelled,
    }
}

fn last_characters(text: &str, count: usize) -> String {
    let start = text
        .char_indices()
        .rev()
        .take(count)
        .last()
        .map_or(0, |(index, _)| index);
    text[start..].to_string()
}

fn drop_old_outputs(conn: &Connection, workspace: &str) -> Result<()> {
    conn.execute(
        "UPDATE validation_runs SET output_summary='' \
         WHERE workspace=?1 AND output_summary<>'' AND id NOT IN \
             (SELECT id FROM validation_runs WHERE workspace=?1 ORDER BY started_at DESC, id DESC LIMIT ?2)",
        params![workspace, RUNS_WITH_OUTPUT as i64],
    )?;
    Ok(())
}
