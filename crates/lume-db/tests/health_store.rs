//! The save of an evaluation of "Saúde do projeto" as one unit of work.

use lume_core::engineering_intelligence::{
    ENGINEERING_HEALTH_CATEGORIES, EngineeringEvidence, EngineeringEvidenceSource,
    EngineeringHealthCategory, EngineeringHealthSnapshot, EngineeringInsight, EngineeringSignal,
    EngineeringSignalSeverity, EngineeringSignalSource, EngineeringSignalStatus,
    EngineeringSourceRuns, HealthAssessmentStatus, HealthCategoryResult, HealthEvidenceCoverage,
};
use lume_db::health_store::HealthEvaluation;
use lume_db::repositories::engineering_intelligence::EvaluationOptions;
use lume_db::store::Store;

mod common;
use common::scratch;

const AT: &str = "2026-12-28T12:00:00.000Z";
const WORKSPACE: &str = "/work/health";
const ACTIVE: Option<EngineeringSignalStatus> = Some(EngineeringSignalStatus::Active);

fn store(name: &str) -> Store {
    let store = Store::open(&scratch(name)).expect("open");
    store.workspaces().touch(WORKSPACE).expect("workspace");
    store
}

fn evidence() -> Vec<EngineeringEvidence> {
    vec![EngineeringEvidence {
        id: "evidence-1".to_string(),
        source: EngineeringEvidenceSource::LocalMetric,
        source_id: "metric".to_string(),
        relative_path: None,
        source_hash: None,
        run_id: None,
        location: None,
        validity: None,
        detail: "Um fato.".to_string(),
        observed_at: AT.to_string(),
    }]
}

fn evaluation(state: char) -> HealthEvaluation {
    let signal = EngineeringSignal {
        id: "signal-1".to_string(),
        workspace: WORKSPACE.to_string(),
        category: EngineeringHealthCategory::Testing,
        kind: "kind".to_string(),
        title: "Sinal".to_string(),
        description: "Descrição.".to_string(),
        severity: EngineeringSignalSeverity::Low,
        confidence: 80,
        evidence: evidence(),
        metric: None,
        source: EngineeringSignalSource::Deterministic,
        policy_version: 3,
        detected_at: AT.to_string(),
        fingerprint: "a".repeat(64),
        status: EngineeringSignalStatus::Active,
        first_seen_at: AT.to_string(),
        last_seen_at: AT.to_string(),
        resolved_at: None,
    };
    let insight = EngineeringInsight {
        id: "insight-1".to_string(),
        workspace: WORKSPACE.to_string(),
        fingerprint: "b".repeat(64),
        title: "Ponto".to_string(),
        explanation: "Explicação.".to_string(),
        related_signal_ids: vec![signal.id.clone()],
        evidence: evidence(),
        suggested_action: None,
        confidence: 80,
        status: EngineeringSignalStatus::Active,
        created_at: AT.to_string(),
        updated_at: AT.to_string(),
        last_seen_at: AT.to_string(),
    };
    let categories = ENGINEERING_HEALTH_CATEGORIES
        .into_iter()
        .map(|category| HealthCategoryResult {
            category,
            status: HealthAssessmentStatus::Partial,
            score: None,
            coverage: HealthEvidenceCoverage {
                available: 1,
                expected: Some(2),
                percent: Some(50.0),
            },
            signal_ids: Vec::new(),
            evidence: Vec::new(),
            evaluated_at: AT.to_string(),
        })
        .collect();
    HealthEvaluation {
        signals: vec![signal],
        snapshot: EngineeringHealthSnapshot {
            id: format!("snapshot-{state}"),
            workspace: WORKSPACE.to_string(),
            policy_version: 3,
            evaluated_at: AT.to_string(),
            previous_snapshot_id: None,
            sources: EngineeringSourceRuns {
                project_index_run_id: None,
                semantic_index_run_id: None,
                validation_run_ids: Vec::new(),
                execution_ids: Vec::new(),
                change_set_ids: Vec::new(),
            },
            categories,
            signal_fingerprints: vec!["a".repeat(64)],
            signal_states: Vec::new(),
            state_fingerprint: state.to_string().repeat(64),
        },
        options: EvaluationOptions::default(),
        insights: vec![insight],
    }
}

#[test]
fn a_refused_insight_leaves_nothing_of_the_evaluation() {
    let store = store("health-refused");
    let mut refused = evaluation('1');
    refused.insights[0].title = " ".to_string();
    assert!(store.save_health_evaluation(&refused).is_err());
    let saved = store.engineering_intelligence();
    assert!(saved.latest_snapshot(WORKSPACE).unwrap().is_none());
    assert!(
        saved
            .list_signals(WORKSPACE, None, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_insight_is_resolved_with_its_signal() {
    let store = store("health-resolved");
    store.save_health_evaluation(&evaluation('1')).unwrap();
    let saved = store.engineering_intelligence();
    assert_eq!(
        saved.list_insights(WORKSPACE, ACTIVE, None).unwrap().len(),
        1
    );

    let mut next = evaluation('2');
    next.options.resolve_signal_fingerprints = vec![next.signals[0].fingerprint.clone()];
    next.signals.clear();
    next.insights.clear();
    store.save_health_evaluation(&next).unwrap();
    assert!(
        saved
            .list_insights(WORKSPACE, ACTIVE, None)
            .unwrap()
            .is_empty()
    );
}
