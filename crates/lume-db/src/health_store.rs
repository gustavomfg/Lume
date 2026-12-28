//! The save of an evaluation of "Saúde do projeto". The signals, the snapshot and the insights are one unit of work, so an
//! insight never names a signal that was not saved.

use std::collections::HashSet;

use lume_core::engineering_intelligence::{
    EngineeringHealthSnapshot, EngineeringInsight, EngineeringSignal, EngineeringSignalStatus,
};

use crate::repositories::engineering_intelligence::{EngineeringIntelligence, EvaluationOptions};
use crate::store::Store;
use crate::{Result, transaction};

/// What one evaluation writes.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthEvaluation {
    pub signals: Vec<EngineeringSignal>,
    pub snapshot: EngineeringHealthSnapshot,
    pub options: EvaluationOptions,
    /// The insights to open. One that the person resolved is left out by the caller, unless its problem came back.
    pub insights: Vec<EngineeringInsight>,
}

impl Store {
    /// Saves an evaluation and returns the stored snapshot, which is an earlier one when the state is the same. An open
    /// insight whose signals are no longer all active is resolved.
    pub fn save_health_evaluation(
        &self,
        evaluation: &HealthEvaluation,
    ) -> Result<EngineeringHealthSnapshot> {
        let HealthEvaluation {
            signals,
            snapshot,
            options,
            insights,
        } = evaluation;
        transaction::run(self.connection(), |conn| {
            let repository = EngineeringIntelligence::new(conn);
            let saved = repository.save_evaluation(signals, snapshot, options)?;
            for insight in insights {
                repository.save_insight(insight)?;
            }
            let active = Some(EngineeringSignalStatus::Active);
            let workspace = &snapshot.workspace;
            let open: HashSet<String> = repository
                .list_signals(workspace, active, None)?
                .into_iter()
                .map(|signal| signal.id)
                .collect();
            for insight in repository.list_insights(workspace, active, None)? {
                if !insight
                    .related_signal_ids
                    .iter()
                    .all(|id| open.contains(id))
                {
                    repository.resolve_insight(workspace, &insight.id, &snapshot.evaluated_at)?;
                }
            }
            Ok(saved)
        })
    }
}
