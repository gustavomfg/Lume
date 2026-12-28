//! The contracts of "Saúde do projeto" between the window and the shell, and what is derived from stored evaluations: the
//! identity of a state and the change between two evaluations. The stored shapes are in `engineering_intelligence`, and
//! the rules in `health_rules`.
//!
//! No contract here has a score: the local data does not support one.

use serde::{Deserialize, Serialize};

use crate::engineering_intelligence::{
    EngineeringEvidenceValidity, EngineeringHealthCategory, EngineeringHealthSnapshot,
    EngineeringSignalSeverity, EngineeringSignalSnapshotState, EngineeringSignalStatus,
    HealthAssessmentStatus,
};
use crate::limits::project_health::MAXIMUM_IDENTIFIER_CHARACTERS;

/// A request about one project: its last evaluation, or a new one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct HealthRequest {
    pub workspace: String,
}

/// The person marks an insight of a project as resolved.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ResolveInsightRequest {
    pub workspace: String,
    pub insight_id: String,
}

impl ResolveInsightRequest {
    pub fn is_valid(&self) -> bool {
        let length = self.insight_id.chars().count();
        (1..=MAXIMUM_IDENTIFIER_CHARACTERS).contains(&length)
    }
}

/// What the window shows of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthReport {
    /// Whether the project was ever indexed.
    pub indexed: bool,
    /// The last evaluation. `None` before the first one.
    pub evaluation: Option<Evaluation>,
    /// The signals of the last evaluation, the most severe first.
    pub signals: Vec<SignalView>,
    /// The open insights.
    pub insights: Vec<InsightView>,
    /// `None` for the first evaluation.
    pub changes: Option<HealthChanges>,
    /// What is newer than the last evaluation.
    pub outdated: Vec<OutdatedReason>,
    /// The last evaluations, the newest first, at most `limits::project_health::HISTORY`.
    pub history: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluation {
    pub evaluated_at: String,
    pub categories: Vec<CategoryView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryView {
    pub category: EngineeringHealthCategory,
    pub status: HealthAssessmentStatus,
    /// How many of the checks had data, of how many.
    pub available: i64,
    pub expected: i64,
    pub signals: usize,
    /// How each check was decided.
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalView {
    pub title: String,
    pub description: String,
    pub category: EngineeringHealthCategory,
    pub severity: EngineeringSignalSeverity,
    pub confidence: i64,
    /// Whether the last evaluation found it. A signal from before stays open while the data cannot show that it is gone.
    pub confirmed: bool,
    pub first_seen_at: String,
    pub evidence: Vec<EvidenceView>,
    /// How many items the evidence does not name.
    pub hidden: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceView {
    pub path: Option<String>,
    pub detail: String,
    pub validity: Option<EngineeringEvidenceValidity>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightView {
    pub id: String,
    pub title: String,
    pub explanation: String,
    pub action: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutdatedReason {
    /// The project was indexed again, or its index was found to be stale.
    Index,
    /// A validation ended, or its evidence was found to be stale.
    Validation,
    /// The serious open suggestions are others.
    Suggestions,
}

/// The change from the previous evaluation to the last one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthChanges {
    /// False when the rules changed between the two; nothing else is said then.
    pub comparable: bool,
    /// The titles of the signals.
    pub appeared: Vec<String>,
    pub resolved: Vec<String>,
    pub severity_changed: Vec<String>,
    pub categories: Vec<CategoryChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryChange {
    pub category: EngineeringHealthCategory,
    pub from: HealthAssessmentStatus,
    pub to: HealthAssessmentStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub evaluated_at: String,
    pub signals: usize,
    /// How many of the signals are high or critical.
    pub severe: usize,
    pub not_assessed: usize,
}

impl HistoryEntry {
    pub fn of(snapshot: &EngineeringHealthSnapshot) -> Self {
        let open: Vec<_> = open_states(snapshot).collect();
        let severe = |state: &&&EngineeringSignalSnapshotState| {
            matches!(
                state.severity,
                EngineeringSignalSeverity::High | EngineeringSignalSeverity::Critical
            )
        };
        let categories = snapshot.categories.iter();
        Self {
            evaluated_at: snapshot.evaluated_at.clone(),
            signals: open.len(),
            severe: open.iter().filter(severe).count(),
            not_assessed: categories
                .filter(|category| category.status == HealthAssessmentStatus::NotAssessed)
                .count(),
        }
    }
}

/// The signals a snapshot leaves open.
pub fn open_states(
    snapshot: &EngineeringHealthSnapshot,
) -> impl Iterator<Item = &EngineeringSignalSnapshotState> {
    snapshot
        .signal_states
        .iter()
        .filter(|state| state.status == EngineeringSignalStatus::Active)
}

/// What makes two evaluations the same: the rules, the sources, how each check was decided and the open signals. Times and
/// identifiers of the evaluation are left out, and so are the signals it resolved, which the next one no longer names.
pub fn state_text(snapshot: &EngineeringHealthSnapshot) -> String {
    let categories: Vec<_> = snapshot
        .categories
        .iter()
        .map(|item| {
            let checks: Vec<_> = item
                .evidence
                .iter()
                .map(|evidence| (&evidence.source_id, evidence.validity, &evidence.detail))
                .collect();
            (item.category, item.status, item.coverage.available, checks)
        })
        .collect();
    let mut open: Vec<_> = open_states(snapshot)
        .map(|state| (&state.fingerprint, state.severity))
        .collect();
    open.sort_by_key(|(fingerprint, _)| *fingerprint);
    let mut found: Vec<_> = snapshot.signal_fingerprints.iter().collect();
    found.sort();
    serde_json::json!([
        snapshot.policy_version,
        snapshot.sources,
        categories,
        open,
        found
    ])
    .to_string()
}

/// The change between two evaluations. `title` names a signal by its fingerprint.
pub fn changes(
    previous: &EngineeringHealthSnapshot,
    latest: &EngineeringHealthSnapshot,
    title: impl Fn(&str) -> Option<String>,
) -> HealthChanges {
    if previous.policy_version != latest.policy_version {
        return HealthChanges::default();
    }
    let severity_in = |snapshot: &EngineeringHealthSnapshot, fingerprint: &str| {
        open_states(snapshot)
            .find(|state| state.fingerprint == fingerprint)
            .map(|state| state.severity)
    };
    let mut result = HealthChanges {
        comparable: true,
        ..HealthChanges::default()
    };
    for state in open_states(latest) {
        let list = match severity_in(previous, &state.fingerprint) {
            None => &mut result.appeared,
            Some(severity) if severity != state.severity => &mut result.severity_changed,
            Some(_) => continue,
        };
        list.extend(title(&state.fingerprint));
    }
    for state in open_states(previous) {
        if severity_in(latest, &state.fingerprint).is_none() {
            result.resolved.extend(title(&state.fingerprint));
        }
    }
    for now in &latest.categories {
        let before = previous
            .categories
            .iter()
            .find(|item| item.category == now.category);
        if let Some(before) = before.filter(|before| before.status != now.status) {
            result.categories.push(CategoryChange {
                category: now.category,
                from: before.status,
                to: now.status,
            });
        }
    }
    result
}
