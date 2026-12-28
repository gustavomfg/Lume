//! "Saúde do projeto": an evaluation the person starts, made of what Lume already holds of an authorized project (its index,
//! its suggestions and its validation runs). The rules are in `lume_core::health_rules`.
//!
//! Nothing is sent to a provider and no command runs. The only read of the project is its listing, with the rules of the
//! index: names, sizes and times are compared with the index to know what is stale, and no file of the project is opened
//! except its `.gitignore` files. The listing is made outside the store's lock; the facts are read and the evaluation is
//! saved under one lock, after the project is checked again.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lume_core::ai::context::Exclusion;
use lume_core::code_intelligence::{ProjectIndexFileState, ProjectIndexRunStatus};
use lume_core::engineering_intelligence::{
    ENGINEERING_HEALTH_CATEGORIES, EngineeringEvidence, EngineeringEvidenceValidity,
    EngineeringHealthCategory, EngineeringHealthSnapshot, EngineeringInsight, EngineeringMetric,
    EngineeringMetricValue, EngineeringSignal, EngineeringSignalSnapshotState,
    EngineeringSignalSource, EngineeringSignalStatus, EngineeringSourceRuns,
    HealthAssessmentStatus, HealthCategoryResult, HealthEvidenceCoverage,
};
use lume_core::health_rules::{
    self, Assessment, Basis, Check, Drift, Facts, Finding, IndexFacts, IndexedFact, InsightDraft,
    POLICY_VERSION, ValidationFact,
};
use lume_core::limits::project_health::HISTORY;
use lume_core::limits::project_index::MAXIMUM_FILES;
use lume_core::project_health::{
    CategoryView, Evaluation, EvidenceView, HealthReport, HealthRequest, HistoryEntry, InsightView,
    OutdatedReason, ResolveInsightRequest, SignalView, changes, open_states, state_text,
};
use lume_core::semantic_index::SemanticSearchFilters;
use lume_core::validation_run::{ValidationKind, ValidationRunStatus};
use lume_core::workspace_evidence::{EvidenceKind, Validity};
use lume_db::health_store::HealthEvaluation;
use lume_db::repositories::engineering_intelligence::EvaluationOptions;
use lume_db::store::Store;
use tauri::State;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::bootstrap::Persistence;
use crate::commands::{blocking, lock};
use crate::context_files::{WindowEntry, walk_within};
use crate::error::CommandError;
use crate::project_index::{candidates, is_allowed, now_iso, persistence, sha256_hex};
use crate::services::authorized_workspace;
use crate::suggestion_analysis::LISTED_SUGGESTIONS;
use crate::workspace_scope::default_blocked_roots;

/// The kinds of validation, in the order the snapshot names their runs.
const VALIDATION_KINDS: [ValidationKind; 5] = [
    ValidationKind::Typecheck,
    ValidationKind::Lint,
    ValidationKind::Test,
    ValidationKind::Build,
    ValidationKind::Smoke,
];

/// Evaluates an authorized project, saves the evaluation and returns the new report. An evaluation that finds the same
/// state as the last one keeps that one. It is refused while the project is being indexed.
pub fn evaluate(
    store: &Mutex<Store>,
    blocked: &[PathBuf],
    workspace: &str,
) -> Result<HealthReport, CommandError> {
    {
        let guard = lock(store)?;
        authorized_workspace(&guard, blocked, workspace)?;
        refuse_while_indexing(&guard, workspace)?;
    }
    let walk = walk_within(Path::new(workspace), MAXIMUM_FILES, &|| false)?
        .ok_or(CommandError::Internal)?;
    let (present, _) = candidates(walk);

    let guard = lock(store)?;
    // The project may have been removed, or the data replaced by an import, while it was listed.
    authorized_workspace(&guard, blocked, workspace)?;
    refuse_while_indexing(&guard, workspace)?;
    let facts = gather(&guard, workspace, &present)?;
    let evaluation = Builder::new(&guard, workspace, &facts)?.build()?;
    guard
        .save_health_evaluation(&evaluation)
        .map_err(persistence)?;
    report_of(&guard, workspace)
}

/// The report of an authorized project, from what is stored.
pub fn report(
    store: &Store,
    blocked: &[PathBuf],
    workspace: &str,
) -> Result<HealthReport, CommandError> {
    authorized_workspace(store, blocked, workspace)?;
    report_of(store, workspace)
}

/// Marks an open insight as resolved and returns the new report. It opens again only if its problem goes away and returns.
pub fn resolve_insight(
    store: &Store,
    blocked: &[PathBuf],
    request: &ResolveInsightRequest,
) -> Result<HealthReport, CommandError> {
    authorized_workspace(store, blocked, &request.workspace)?;
    let resolved = store
        .engineering_intelligence()
        .resolve_insight(&request.workspace, &request.insight_id, &now_iso())
        .map_err(persistence)?;
    if !resolved {
        return Err(CommandError::UnknownInsight);
    }
    report_of(store, &request.workspace)
}

fn refuse_while_indexing(store: &Store, workspace: &str) -> Result<(), CommandError> {
    let run = store
        .project_index()
        .latest_run(workspace)
        .map_err(persistence)?;
    let running = run.is_some_and(|run| {
        matches!(
            run.status,
            ProjectIndexRunStatus::Queued | ProjectIndexRunStatus::Running
        )
    });
    if running {
        return Err(CommandError::IndexBusy);
    }
    Ok(())
}

// The facts the rules read.

/// Reads the facts of a project. `present` is what the project has now.
fn gather(store: &Store, workspace: &str, present: &[WindowEntry]) -> Result<Facts, CommandError> {
    let mut facts = stored_facts(store, workspace, present)?;
    facts.index = index_facts(store, workspace, present)?;
    Ok(facts)
}

/// The facts that need no index: the suggestions, and the validation runs with whether `present` changed after them.
fn stored_facts(
    store: &Store,
    workspace: &str,
    present: &[WindowEntry],
) -> Result<Facts, CommandError> {
    let suggestions = store
        .suggestions()
        .for_workspace(workspace, LISTED_SUGGESTIONS)
        .map_err(persistence)?;
    Ok(Facts {
        index: None,
        more_suggestions: suggestions.len() as i64 >= LISTED_SUGGESTIONS,
        suggestions,
        validations: validation_facts(store, workspace, present)?,
    })
}

fn index_facts(
    store: &Store,
    workspace: &str,
    present: &[WindowEntry],
) -> Result<Option<IndexFacts>, CommandError> {
    let index = store.project_index();
    let Some(run) = index.latest_run(workspace).map_err(persistence)? else {
        return Ok(None);
    };
    let files = index.list_files(workspace, None).map_err(persistence)?;
    let known: HashMap<&str, (i64, i64, bool)> = files
        .iter()
        .map(|file| {
            let seconds = (file.mtime_ms / 1000.0).floor() as i64;
            let failed = file.state == ProjectIndexFileState::Failed;
            (file.relative_path.as_str(), (file.size, seconds, failed))
        })
        .collect();
    let drift = drift_of(&known, present);
    let mut excluded = index.list_exclusions(workspace).map_err(persistence)?;
    excluded.retain(|item| {
        item.reason != Exclusion::Sensitive.code() && is_allowed(&item.relative_path)
    });
    let inline_tests = !store
        .semantic_index()
        .search_lexical(
            workspace,
            "cfg test",
            &SemanticSearchFilters::default(),
            Some(1),
        )
        .map_err(persistence)?
        .is_empty();
    Ok(Some(IndexFacts {
        marked_stale: is_stale(store, EvidenceKind::ProjectIndex, &run.id)?,
        run_id: run.id,
        // A completed run has a note only when it did not reach every file.
        complete: run.status == ProjectIndexRunStatus::Completed && run.error.is_none(),
        drift: Some(drift),
        files: files
            .into_iter()
            .filter(|file| !file.excluded && is_allowed(&file.relative_path))
            .map(|file| IndexedFact {
                failed: file.state == ProjectIndexFileState::Failed,
                path: file.relative_path,
                bytes: file.size,
            })
            .collect(),
        excluded,
        inline_tests,
    }))
}

/// Compares the indexed files (size, seconds of the last change, and whether they failed) with the ones of the project.
/// A failed file has no size in the index, so it is not called changed.
fn drift_of(known: &HashMap<&str, (i64, i64, bool)>, present: &[WindowEntry]) -> Drift {
    let mut drift = Drift::default();
    let mut seen = 0;
    for entry in present {
        match known.get(entry.path.as_str()) {
            None => drift.added += 1,
            Some((size, seconds, failed)) => {
                seen += 1;
                let same = *size == entry.bytes as i64 && *seconds == entry.modified as i64;
                if !failed && !same {
                    drift.changed += 1;
                }
            }
        }
    }
    drift.removed = known.len() - seen;
    drift
}

/// The last run of each kind that passed or failed, among the recent ones.
fn validation_facts(
    store: &Store,
    workspace: &str,
    present: &[WindowEntry],
) -> Result<Vec<ValidationFact>, CommandError> {
    let runs = store
        .validation_runs()
        .list(workspace, None)
        .map_err(persistence)?;
    let last_change = present.iter().map(|entry| entry.modified as i64).max();
    let mut facts = Vec::new();
    for kind in VALIDATION_KINDS {
        let conclusive = runs.iter().find(|run| {
            run.kind == kind
                && matches!(
                    run.status,
                    ValidationRunStatus::Passed | ValidationRunStatus::Failed
                )
        });
        let Some(run) = conclusive else { continue };
        let started = OffsetDateTime::parse(&run.started_at, &Rfc3339)
            .ok()
            .map(OffsetDateTime::unix_timestamp);
        let changed_after = match (started, last_change) {
            (Some(started), Some(change)) => change > started,
            (None, _) => true,
            (_, None) => false,
        };
        facts.push(ValidationFact {
            stale: changed_after || is_stale(store, EvidenceKind::Validation, &run.id)?,
            run_id: run.id.clone(),
            kind,
            status: run.status,
            exit_code: run.exit_code,
        });
    }
    Ok(facts)
}

/// Whether the recorded evidence of a run was marked stale.
fn is_stale(store: &Store, kind: EvidenceKind, id: &str) -> Result<bool, CommandError> {
    let manifest = store
        .workspace_evidence()
        .by_source(kind, id)
        .map_err(persistence)?;
    Ok(manifest.is_some_and(|manifest| manifest.validity == Validity::Stale))
}

// The evaluation to save.

/// The fingerprint of a signal or an insight: one per rule and project, so it is followed from one evaluation to the next.
fn fingerprint(kind: &str) -> String {
    sha256_hex(format!("project-health:{kind}").as_bytes())
}

struct Builder<'a> {
    store: &'a Store,
    workspace: &'a str,
    facts: &'a Facts,
    assessment: Assessment,
    latest: Option<EngineeringHealthSnapshot>,
    now: String,
}

impl<'a> Builder<'a> {
    fn new(store: &'a Store, workspace: &'a str, facts: &'a Facts) -> Result<Self, CommandError> {
        let latest = store
            .engineering_intelligence()
            .latest_snapshot(workspace)
            .map_err(persistence)?;
        Ok(Self {
            store,
            workspace,
            facts,
            assessment: health_rules::assess(facts),
            now: time_after(
                latest
                    .as_ref()
                    .map(|snapshot| snapshot.evaluated_at.as_str()),
            ),
            latest,
        })
    }

    fn build(self) -> Result<HealthEvaluation, CommandError> {
        let repository = self.store.engineering_intelligence();
        // The row of each signal before this evaluation: it keeps its identity, and says whether it was gone.
        let mut before = HashMap::new();
        for finding in &self.assessment.findings {
            let row = repository
                .get_signal(self.workspace, &fingerprint(&finding.kind))
                .map_err(persistence)?;
            if let Some(row) = row {
                before.insert(finding.kind.clone(), row);
            }
        }
        let signals: Vec<EngineeringSignal> = self
            .assessment
            .findings
            .iter()
            .map(|finding| self.signal(finding, before.get(&finding.kind)))
            .collect();
        let active = repository
            .list_signals(self.workspace, Some(EngineeringSignalStatus::Active), None)
            .map_err(persistence)?;
        let (snapshot, options) = self.snapshot(&signals, &active);
        let insights = self.insights(&signals, &before)?;
        Ok(HealthEvaluation {
            signals,
            snapshot,
            options,
            insights,
        })
    }

    fn signal(&self, finding: &Finding, before: Option<&EngineeringSignal>) -> EngineeringSignal {
        EngineeringSignal {
            id: before.map_or_else(|| Uuid::new_v4().to_string(), |signal| signal.id.clone()),
            workspace: self.workspace.to_string(),
            category: finding.category,
            kind: finding.kind.clone(),
            title: finding.title.clone(),
            description: finding.description.clone(),
            severity: finding.severity,
            confidence: finding.confidence,
            evidence: self.evidence(finding),
            metric: Some(EngineeringMetric {
                name: "items".to_string(),
                value: EngineeringMetricValue::Number(finding.count as f64),
                unit: None,
            }),
            source: EngineeringSignalSource::Deterministic,
            policy_version: POLICY_VERSION,
            detected_at: self.now.clone(),
            fingerprint: fingerprint(&finding.kind),
            status: EngineeringSignalStatus::Active,
            first_seen_at: self.now.clone(),
            last_seen_at: self.now.clone(),
            resolved_at: None,
        }
    }

    fn evidence(&self, finding: &Finding) -> Vec<EngineeringEvidence> {
        finding
            .evidence
            .iter()
            .enumerate()
            .map(|(index, item)| EngineeringEvidence {
                id: format!("{}-{index}", finding.kind),
                source: item.source,
                source_id: item.source_id.clone(),
                // A suggestion names its files freely: a path the rules refuse is not kept.
                relative_path: item.path.clone().filter(|path| is_allowed(path)),
                source_hash: None,
                run_id: finding.run_id.clone(),
                location: None,
                validity: Some(finding.validity),
                detail: item.detail.clone(),
                observed_at: self.now.clone(),
            })
            .collect()
    }

    fn category(
        &self,
        category: EngineeringHealthCategory,
        signals: &[EngineeringSignal],
    ) -> HealthCategoryResult {
        let checks: Vec<&Check> = self
            .assessment
            .checks
            .iter()
            .filter(|check| check.category == category)
            .collect();
        let expected = checks.len() as i64;
        let available = checks
            .iter()
            .filter(|check| check.basis != Basis::NoData)
            .count() as i64;
        HealthCategoryResult {
            category,
            status: health_rules::category_status(&checks),
            // The local data does not support a grade.
            score: None,
            coverage: HealthEvidenceCoverage {
                available,
                expected: Some(expected),
                percent: (expected > 0).then(|| available as f64 * 100.0 / expected as f64),
            },
            signal_ids: signals
                .iter()
                .filter(|signal| signal.category == category)
                .map(|signal| signal.id.clone())
                .collect(),
            evidence: checks.iter().map(|check| self.check(check)).collect(),
            evaluated_at: self.now.clone(),
        }
    }

    /// A check as the evidence of its category: how it was decided, and from which run.
    fn check(&self, check: &Check) -> EngineeringEvidence {
        EngineeringEvidence {
            id: check.kind.clone(),
            source: check.source,
            source_id: check.kind.clone(),
            relative_path: None,
            source_hash: None,
            run_id: check.run_id.clone(),
            location: None,
            validity: Some(check.validity),
            detail: check.explanation.clone(),
            observed_at: self.now.clone(),
        }
    }

    /// The snapshot, and the signals that this evaluation resolves. `active` are the signals open before it.
    fn snapshot(
        &self,
        signals: &[EngineeringSignal],
        active: &[EngineeringSignal],
    ) -> (EngineeringHealthSnapshot, EvaluationOptions) {
        let categories: Vec<_> = ENGINEERING_HEALTH_CATEGORIES
            .into_iter()
            .map(|category| self.category(category, signals))
            .collect();
        let found: HashSet<&str> = signals
            .iter()
            .map(|signal| signal.fingerprint.as_str())
            .collect();
        let cleared: HashSet<String> = self
            .assessment
            .cleared
            .iter()
            .map(|kind| fingerprint(kind))
            .collect();
        let is_assessed = |category| {
            categories.iter().any(|item| {
                item.category == category && item.status == HealthAssessmentStatus::Assessed
            })
        };
        let mut states: Vec<_> = signals.iter().map(state_of).collect();
        let mut resolved = Vec::new();
        for signal in active {
            if found.contains(signal.fingerprint.as_str()) {
                continue;
            }
            let mut state = state_of(signal);
            // A signal of other rules is not kept open: nothing would ever close it.
            if cleared.contains(&signal.fingerprint)
                || signal.policy_version != POLICY_VERSION
                || is_assessed(signal.category)
            {
                state.status = EngineeringSignalStatus::Resolved;
                resolved.push(signal.fingerprint.clone());
            }
            states.push(state);
        }
        let mut snapshot = EngineeringHealthSnapshot {
            id: Uuid::new_v4().to_string(),
            workspace: self.workspace.to_string(),
            policy_version: POLICY_VERSION,
            evaluated_at: self.now.clone(),
            previous_snapshot_id: self.latest.as_ref().map(|latest| latest.id.clone()),
            sources: sources_of(self.facts),
            categories,
            signal_fingerprints: signals
                .iter()
                .map(|signal| signal.fingerprint.clone())
                .collect(),
            signal_states: states,
            state_fingerprint: String::new(),
        };
        snapshot.state_fingerprint = self.state_fingerprint(&snapshot);
        let options = EvaluationOptions {
            skip_category_resolution: Vec::new(),
            resolve_signal_fingerprints: resolved,
        };
        (snapshot, options)
    }

    /// The store keeps one snapshot of each fingerprint. The same state as the last evaluation has its fingerprint, so it is
    /// not saved twice. A state that comes back after another one is new: its fingerprint also depends on the one before it.
    fn state_fingerprint(&self, snapshot: &EngineeringHealthSnapshot) -> String {
        let text = state_text(snapshot);
        match &self.latest {
            Some(latest) if state_text(latest) == text => latest.state_fingerprint.clone(),
            Some(latest) => sha256_hex(format!("{}\n{text}", latest.id).as_bytes()),
            None => sha256_hex(text.as_bytes()),
        }
    }

    fn insights(
        &self,
        signals: &[EngineeringSignal],
        before: &HashMap<String, EngineeringSignal>,
    ) -> Result<Vec<EngineeringInsight>, CommandError> {
        let known = self
            .store
            .engineering_intelligence()
            .list_insights(self.workspace, None, None)
            .map_err(persistence)?;
        let returned = |kind: &String| {
            before
                .get(kind)
                .is_some_and(|signal| signal.status == EngineeringSignalStatus::Resolved)
        };
        Ok(health_rules::insights(&self.assessment.findings)
            .into_iter()
            .filter(|draft| {
                let closed = known.iter().any(|insight| {
                    insight.fingerprint == fingerprint(draft.kind)
                        && insight.status == EngineeringSignalStatus::Resolved
                });
                !closed || draft.signals.iter().any(returned)
            })
            .map(|draft| self.insight(&draft, signals))
            .collect())
    }

    fn insight(&self, draft: &InsightDraft, signals: &[EngineeringSignal]) -> EngineeringInsight {
        let related: Vec<&EngineeringSignal> = signals
            .iter()
            .filter(|signal| draft.signals.contains(&signal.kind))
            .collect();
        let confidence = related.iter().map(|signal| signal.confidence).min();
        EngineeringInsight {
            id: Uuid::new_v4().to_string(),
            workspace: self.workspace.to_string(),
            fingerprint: fingerprint(draft.kind),
            title: draft.title.to_string(),
            explanation: draft.explanation.to_string(),
            related_signal_ids: related.iter().map(|signal| signal.id.clone()).collect(),
            // One item of each signal: the signal holds the others.
            evidence: related
                .iter()
                .filter_map(|signal| signal.evidence.first().cloned())
                .collect(),
            suggested_action: Some(draft.action.to_string()),
            confidence: confidence.unwrap_or(0),
            status: EngineeringSignalStatus::Active,
            created_at: self.now.clone(),
            updated_at: self.now.clone(),
            last_seen_at: self.now.clone(),
        }
    }
}

fn state_of(signal: &EngineeringSignal) -> EngineeringSignalSnapshotState {
    EngineeringSignalSnapshotState {
        fingerprint: signal.fingerprint.clone(),
        category: signal.category,
        severity: signal.severity,
        status: EngineeringSignalStatus::Active,
    }
}

fn sources_of(facts: &Facts) -> EngineeringSourceRuns {
    EngineeringSourceRuns {
        project_index_run_id: facts.index.as_ref().map(|index| index.run_id.clone()),
        semantic_index_run_id: None,
        validation_run_ids: facts
            .validations
            .iter()
            .map(|fact| fact.run_id.clone())
            .collect(),
        execution_ids: Vec::new(),
        change_set_ids: Vec::new(),
    }
}

/// Now, or one millisecond after `last` when the clock is not past it, so the newest evaluation is the last one.
fn time_after(last: Option<&str>) -> String {
    let now = now_iso();
    let Some(last) = last.filter(|last| *last >= now.as_str()) else {
        return now;
    };
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
    );
    OffsetDateTime::parse(last, &Rfc3339)
        .ok()
        .and_then(|last| (last + time::Duration::MILLISECOND).format(format).ok())
        .unwrap_or(now)
}

// The report.

fn report_of(store: &Store, workspace: &str) -> Result<HealthReport, CommandError> {
    let repository = store.engineering_intelligence();
    let snapshots = repository
        .list_snapshots(workspace, Some(HISTORY + 1))
        .map_err(persistence)?;
    let indexed = store
        .project_index()
        .latest_run(workspace)
        .map_err(persistence)?
        .is_some();
    let insights = repository
        .list_insights(workspace, Some(EngineeringSignalStatus::Active), None)
        .map_err(persistence)?;
    let Some(latest) = snapshots.first() else {
        return Ok(HealthReport {
            indexed,
            evaluation: None,
            signals: Vec::new(),
            insights: Vec::new(),
            changes: None,
            outdated: Vec::new(),
            history: Vec::new(),
        });
    };
    let previous = snapshots
        .iter()
        .find(|snapshot| Some(&snapshot.id) == latest.previous_snapshot_id.as_ref());
    // The titles of the signals of both evaluations, which are read once.
    let mut rows: HashMap<String, EngineeringSignal> = HashMap::new();
    for state in previous.into_iter().chain([latest]).flat_map(open_states) {
        if !rows.contains_key(&state.fingerprint)
            && let Some(signal) = repository
                .get_signal(workspace, &state.fingerprint)
                .map_err(persistence)?
        {
            rows.insert(state.fingerprint.clone(), signal);
        }
    }
    let title = |key: &str| rows.get(key).map(|signal| signal.title.clone());
    Ok(HealthReport {
        indexed,
        evaluation: Some(evaluation_of(latest)),
        signals: signals_of(latest, &rows),
        insights: insights
            .into_iter()
            .map(|insight| InsightView {
                id: insight.id,
                title: insight.title,
                explanation: insight.explanation,
                action: insight.suggested_action,
            })
            .collect(),
        changes: previous.map(|previous| changes(previous, latest, title)),
        outdated: outdated(store, workspace, latest)?,
        history: snapshots
            .iter()
            .take(HISTORY)
            .map(HistoryEntry::of)
            .collect(),
    })
}

fn evaluation_of(snapshot: &EngineeringHealthSnapshot) -> Evaluation {
    let open = |category| {
        open_states(snapshot)
            .filter(|state| state.category == category)
            .count()
    };
    Evaluation {
        evaluated_at: snapshot.evaluated_at.clone(),
        categories: snapshot
            .categories
            .iter()
            .map(|item| CategoryView {
                category: item.category,
                status: item.status,
                available: item.coverage.available,
                expected: item.coverage.expected.unwrap_or(item.coverage.available),
                signals: open(item.category),
                checks: item
                    .evidence
                    .iter()
                    .map(|check| check.detail.clone())
                    .collect(),
            })
            .collect(),
    }
}

fn signals_of(
    snapshot: &EngineeringHealthSnapshot,
    rows: &HashMap<String, EngineeringSignal>,
) -> Vec<SignalView> {
    let mut signals: Vec<SignalView> = open_states(snapshot)
        .filter_map(|state| rows.get(&state.fingerprint))
        .map(|signal| {
            let count = match &signal.metric {
                Some(EngineeringMetric {
                    value: EngineeringMetricValue::Number(count),
                    ..
                }) => *count as usize,
                _ => 0,
            };
            SignalView {
                title: signal.title.clone(),
                description: signal.description.clone(),
                category: signal.category,
                severity: signal.severity,
                confidence: signal.confidence,
                confirmed: snapshot.signal_fingerprints.contains(&signal.fingerprint),
                first_seen_at: signal.first_seen_at.clone(),
                hidden: count.saturating_sub(signal.evidence.len()),
                evidence: signal
                    .evidence
                    .iter()
                    .map(|item| EvidenceView {
                        path: item.relative_path.clone(),
                        detail: item.detail.clone(),
                        validity: item.validity,
                    })
                    .collect(),
            }
        })
        .collect();
    signals.sort_by_key(|signal| (std::cmp::Reverse(signal.severity as u8), !signal.confirmed));
    signals
}

/// What is newer than the last evaluation, from the stored data alone: the project is not listed to show the report.
fn outdated(
    store: &Store,
    workspace: &str,
    latest: &EngineeringHealthSnapshot,
) -> Result<Vec<OutdatedReason>, CommandError> {
    let facts = stored_facts(store, workspace, &[])?;
    let index_run = store
        .project_index()
        .latest_run(workspace)
        .map_err(persistence)?
        .map(|run| run.id);
    // The evaluation knew that a source was stale when one of its checks says so.
    let knew = |id: &str| {
        latest
            .categories
            .iter()
            .flat_map(|category| &category.evidence)
            .any(|item| {
                item.run_id.as_deref() == Some(id)
                    && item.validity != Some(EngineeringEvidenceValidity::Current)
            })
    };
    let mut reasons = Vec::new();
    let index_stale = match &index_run {
        Some(id) => is_stale(store, EvidenceKind::ProjectIndex, id)? && !knew(id),
        None => false,
    };
    if index_run != latest.sources.project_index_run_id || index_stale {
        reasons.push(OutdatedReason::Index);
    }
    let validation_stale = facts
        .validations
        .iter()
        .any(|fact| fact.stale && !knew(&fact.run_id));
    if sources_of(&facts).validation_run_ids != latest.sources.validation_run_ids
        || validation_stale
    {
        reasons.push(OutdatedReason::Validation);
    }
    if suggestions_changed(&facts, latest) {
        reasons.push(OutdatedReason::Suggestions);
    }
    Ok(reasons)
}

/// Whether the suggestions would give other signals now than in the last evaluation.
fn suggestions_changed(facts: &Facts, latest: &EngineeringHealthSnapshot) -> bool {
    let assessment = health_rules::assess(&Facts {
        suggestions: facts.suggestions.clone(),
        more_suggestions: facts.more_suggestions,
        ..Facts::default()
    });
    let is_open = |key: &str, severity| {
        open_states(latest).any(|state| state.fingerprint == key && state.severity == severity)
    };
    let appeared = assessment
        .findings
        .iter()
        .any(|finding| !is_open(&fingerprint(&finding.kind), finding.severity));
    let cleared = assessment.cleared.iter().any(|kind| {
        let key = fingerprint(kind);
        open_states(latest).any(|state| state.fingerprint == key)
    });
    appeared || cleared
}

/// The health report of a project. The argument is `{ workspace }`.
#[tauri::command]
pub async fn project_health_report(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<HealthReport, CommandError> {
    let request: HealthRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    blocking(move || {
        let guard = lock(&store)?;
        report(&guard, &default_blocked_roots(), &request.workspace)
    })
    .await
}

/// Evaluates a project and returns its new report. The argument is `{ workspace }`.
#[tauri::command]
pub async fn project_health_evaluate(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<HealthReport, CommandError> {
    let request: HealthRequest =
        serde_json::from_value(input).map_err(|_| CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    blocking(move || evaluate(&store, &default_blocked_roots(), &request.workspace)).await
}

/// Marks an insight as resolved and returns the new report. The argument is `{ workspace, insightId }`.
#[tauri::command]
pub async fn project_health_resolve_insight(
    state: State<'_, Persistence>,
    input: serde_json::Value,
) -> Result<HealthReport, CommandError> {
    let request = serde_json::from_value::<ResolveInsightRequest>(input)
        .ok()
        .filter(ResolveInsightRequest::is_valid)
        .ok_or(CommandError::InvalidInput)?;
    let store = Arc::clone(&state.store);
    blocking(move || {
        let guard = lock(&store)?;
        resolve_insight(&guard, &default_blocked_roots(), &request)
    })
    .await
}
