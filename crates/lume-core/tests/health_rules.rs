//! The rules of "Saúde do projeto": what each one finds, when it has no data, and what a stale or partial index allows.

use lume_core::code_intelligence::DiscoveryExclusion;
use lume_core::engineering_intelligence::{
    ENGINEERING_HEALTH_CATEGORIES, EngineeringEvidenceValidity as Validity,
    EngineeringHealthCategory as Category, EngineeringSignalSeverity as Severity,
    HealthAssessmentStatus as Status,
};
use lume_core::health_rules::{
    Assessment, Basis, Check, Drift, Facts, Finding, IndexFacts, IndexedFact, ValidationFact,
    assess, category_status, insights, is_test_path,
};
use lume_core::limits::project_health::LARGE_SOURCE_BYTES;
use lume_core::suggestions::Suggestion;
use lume_core::validation_run::{ValidationKind, ValidationRunStatus};
use serde_json::json;

/// A project with everything the rules look for.
const HEALTHY: &[&str] = &[
    "README.md",
    "LICENSE",
    "Cargo.toml",
    "src/lib.rs",
    "tests/lib.rs",
    ".github/workflows/ci.yml",
];

fn index(paths: &[&str]) -> IndexFacts {
    IndexFacts {
        run_id: "run-1".to_string(),
        complete: true,
        drift: Some(Drift::default()),
        files: paths
            .iter()
            .map(|path| IndexedFact {
                path: path.to_string(),
                bytes: 100,
                failed: false,
            })
            .collect(),
        excluded: vec![excluded("Cargo.lock", "generated")],
        ..IndexFacts::default()
    }
}

fn excluded(path: &str, reason: &str) -> DiscoveryExclusion {
    DiscoveryExclusion {
        relative_path: path.to_string(),
        reason: reason.to_string(),
    }
}

fn of_index(index: IndexFacts) -> Assessment {
    assess(&Facts {
        index: Some(index),
        ..Facts::default()
    })
}

fn check<'a>(assessment: &'a Assessment, kind: &str) -> &'a Check {
    let mut found = assessment.checks.iter().filter(|check| check.kind == kind);
    let check = found.next().unwrap_or_else(|| panic!("no check {kind}"));
    assert!(found.next().is_none(), "{kind} is checked once");
    check
}

fn finding<'a>(assessment: &'a Assessment, kind: &str) -> Option<&'a Finding> {
    assessment.findings.iter().find(|item| item.kind == kind)
}

fn is_cleared(assessment: &Assessment, kind: &str) -> bool {
    assessment.cleared.iter().any(|item| item == kind)
}

fn status(assessment: &Assessment, category: Category) -> Status {
    let checks: Vec<_> = assessment
        .checks
        .iter()
        .filter(|check| check.category == category)
        .collect();
    category_status(&checks)
}

fn suggestion(category: &str, severity: &str, status: &str) -> Suggestion {
    serde_json::from_value(json!({
        "id": format!("{category}-{severity}-{status}"), "workspaceId": "/w", "conversationId": "c",
        "title": "Um título", "description": "d", "reasoning": "r", "category": category,
        "severity": severity, "affectedFiles": ["src/lib.rs"], "proposedChanges": "",
        "expectedBenefits": [], "complexity": "low", "risk": "low", "evidence": [],
        "confidence": 60, "source": "s", "responsible": "r", "createdAt": "", "updatedAt": "",
        "status": status, "history": []
    }))
    .unwrap()
}

fn validation(kind: ValidationKind, status: ValidationRunStatus, stale: bool) -> Facts {
    Facts {
        validations: vec![ValidationFact {
            run_id: "v-1".to_string(),
            kind,
            status,
            exit_code: Some(101),
            stale,
        }],
        ..Facts::default()
    }
}

#[test]
fn a_project_without_data_has_no_assessed_category_and_no_signal() {
    let assessment = assess(&Facts::default());
    assert!(assessment.findings.is_empty());
    for category in ENGINEERING_HEALTH_CATEGORIES {
        assert_eq!(
            status(&assessment, category),
            Status::NotAssessed,
            "{category:?}"
        );
    }
    for check in &assessment.checks {
        assert_eq!(check.basis, Basis::NoData, "{}", check.kind);
        assert!(check.explanation.starts_with("Sem dados"), "{}", check.kind);
        assert!(
            check.kind.starts_with("open-suggestions-") || !is_cleared(&assessment, &check.kind),
            "the lack of data clears nothing"
        );
    }
}

#[test]
fn a_complete_project_gives_no_index_signal_and_missing_data_keeps_categories_partial() {
    let assessment = of_index(index(HEALTHY));
    assert!(assessment.findings.is_empty(), "{:?}", assessment.findings);
    assert!(is_cleared(&assessment, "tests-missing"));
    // No validation run and no suggestion: the index alone does not assess these.
    assert_eq!(status(&assessment, Category::Release), Status::Partial);
    assert_eq!(status(&assessment, Category::Testing), Status::Partial);
    assert_eq!(status(&assessment, Category::Security), Status::NotAssessed);

    let mut facts = validation(ValidationKind::Build, ValidationRunStatus::Passed, false);
    facts.index = Some(index(HEALTHY));
    assert_eq!(status(&assess(&facts), Category::Release), Status::Assessed);
}

#[test]
fn what_is_missing_is_found_only_in_a_complete_and_current_listing() {
    let bare = || IndexFacts {
        excluded: Vec::new(),
        ..index(&["Cargo.toml", "src/lib.rs"])
    };
    let kinds = [
        ("tests-missing", Severity::Medium),
        ("readme-missing", Severity::Low),
        ("license-missing", Severity::Info),
        ("ci-missing", Severity::Low),
        ("lock-missing", Severity::Low),
    ];
    let assessment = of_index(bare());
    for (kind, severity) in kinds {
        let found = finding(&assessment, kind).unwrap_or_else(|| panic!("{kind} is found"));
        assert_eq!(found.severity, severity, "{kind}");
        assert_eq!(found.validity, Validity::Current);
        assert!(!found.evidence.is_empty());
    }
    let lock = &finding(&assessment, "lock-missing").unwrap().evidence[0];
    assert_eq!(lock.path.as_deref(), Some("Cargo.toml"));

    let added = Drift {
        added: 1,
        ..Drift::default()
    };
    for partial in [
        IndexFacts {
            complete: false,
            ..bare()
        },
        IndexFacts {
            drift: Some(added),
            ..bare()
        },
        IndexFacts {
            drift: None,
            ..bare()
        },
        IndexFacts {
            marked_stale: true,
            ..bare()
        },
    ] {
        let assessment = of_index(partial);
        for (kind, _) in kinds {
            assert!(
                finding(&assessment, kind).is_none(),
                "{kind} is not concluded"
            );
            assert!(!is_cleared(&assessment, kind));
            let check = check(&assessment, kind);
            assert_eq!(check.basis, Basis::Limited);
            assert!(check.explanation.contains("Não é conclusivo"));
        }
    }
}

#[test]
fn a_stale_index_lowers_the_confidence_and_clears_nothing() {
    let mut stale = index(&["src/lib.rs", "README.md"]);
    stale.files[0].bytes = LARGE_SOURCE_BYTES + 1;
    let current = of_index(stale.clone());
    stale.drift = Some(Drift {
        changed: 2,
        ..Drift::default()
    });
    let assessment = of_index(stale);

    let outdated = finding(&assessment, "index-outdated").expect("the drift is a signal");
    assert_eq!(outdated.severity, Severity::Info);
    assert!(outdated.evidence[0].detail.contains("alterados: 2"));
    let large = finding(&assessment, "large-source-files").unwrap();
    assert_eq!(large.validity, Validity::Stale);
    let before = finding(&current, "large-source-files").unwrap();
    assert!(large.confidence < before.confidence);
    assert_eq!(check(&assessment, "readme-missing").basis, Basis::Limited);
    assert!(!is_cleared(&assessment, "readme-missing"));
}

#[test]
fn large_files_are_listed_from_the_largest_and_within_the_bound() {
    let mut facts = index(&[]);
    facts.files = (0..30)
        .map(|number| IndexedFact {
            path: format!("src/f{number}.rs"),
            bytes: LARGE_SOURCE_BYTES + number,
            failed: false,
        })
        .chain([
            IndexedFact {
                path: "a.rs".to_string(),
                bytes: LARGE_SOURCE_BYTES,
                failed: false,
            },
            IndexedFact {
                path: "dados.json".to_string(),
                bytes: 200 * 1024,
                failed: false,
            },
        ])
        .collect();
    facts.excluded = vec![
        excluded("src/enorme.rs", "too-large"),
        excluded("dump.json", "too-large"),
        excluded("src/gerado.rs", "generated"),
    ];
    let assessment = of_index(facts);
    let large = finding(&assessment, "large-source-files").unwrap();
    assert_eq!((large.count, large.evidence.len()), (30, 20));
    assert_eq!(large.evidence[0].path.as_deref(), Some("src/enorme.rs"));
    assert_eq!(large.evidence[1].path.as_deref(), Some("src/f29.rs"));
}

#[test]
fn a_project_without_code_or_manifest_has_no_data_for_their_rules() {
    let mut docs = index(&["README.md", "index.html"]);
    docs.excluded.clear();
    let assessment = of_index(docs);
    assert_eq!(check(&assessment, "tests-missing").basis, Basis::NoData);
    assert_eq!(check(&assessment, "lock-missing").basis, Basis::NoData);
    let assessment = of_index(index(&["README.md"]));
    assert_eq!(
        check(&assessment, "large-source-files").basis,
        Basis::NoData
    );
}

#[test]
fn files_that_failed_are_named_and_not_counted_as_code() {
    let mut facts = index(HEALTHY);
    facts.files.push(IndexedFact {
        path: "src/fechado.rs".to_string(),
        bytes: 0,
        failed: true,
    });
    let assessment = of_index(facts);
    let failed = finding(&assessment, "index-failures").unwrap();
    assert_eq!(failed.evidence[0].path.as_deref(), Some("src/fechado.rs"));
    assert!(
        check(&assessment, "large-source-files")
            .explanation
            .contains("2 arquivos")
    );
}

#[test]
fn a_lock_in_the_folder_or_above_it_serves_a_manifest() {
    let facts = |lock: &str| IndexFacts {
        excluded: vec![excluded(lock, "generated")],
        ..index(&["crates/a/Cargo.toml"])
    };
    for lock in ["Cargo.lock", "crates/Cargo.lock", "crates/a/Cargo.lock"] {
        assert!(
            finding(&of_index(facts(lock)), "lock-missing").is_none(),
            "{lock}"
        );
    }
    for lock in ["crates/b/Cargo.lock", "yarn.lock"] {
        assert!(
            finding(&of_index(facts(lock)), "lock-missing").is_some(),
            "{lock}"
        );
    }
}

#[test]
fn test_names_are_recognized() {
    for path in [
        "tests/a.rs",
        "src/__tests__/a.ts",
        "a.test.ts",
        "b/a.spec.js",
        "pkg/a_test.go",
        "test_a.py",
        "ParserTest.java",
        "x/ParserTests.cs",
        "tests.py",
    ] {
        assert!(is_test_path(path), "{path}");
    }
    for path in [
        "src/latest.rs",
        "src/contest.js",
        "attestation/a.ts",
        "src/testing.rs",
    ] {
        assert!(!is_test_path(path), "{path}");
    }
    let inline = IndexFacts {
        inline_tests: true,
        ..index(&["src/lib.rs"])
    };
    assert!(finding(&of_index(inline), "tests-missing").is_none());
}

#[test]
fn the_last_validation_decides_and_an_old_pass_is_not_conclusive() {
    let failed = assess(&validation(
        ValidationKind::Test,
        ValidationRunStatus::Failed,
        false,
    ));
    let signal = finding(&failed, "validation-failed-test").unwrap();
    assert_eq!(signal.severity, Severity::High);
    assert!(signal.evidence[0].detail.contains("101"));
    assert_eq!(signal.evidence[0].source_id, "v-1");

    let passed = assess(&validation(
        ValidationKind::Test,
        ValidationRunStatus::Passed,
        false,
    ));
    assert_eq!(
        check(&passed, "validation-failed-test").basis,
        Basis::Concluded
    );
    assert!(is_cleared(&passed, "validation-failed-test"));

    let old = assess(&validation(
        ValidationKind::Test,
        ValidationRunStatus::Passed,
        true,
    ));
    let check_of_old = check(&old, "validation-failed-test");
    assert_eq!(
        (check_of_old.basis, check_of_old.validity),
        (Basis::Limited, Validity::Stale)
    );

    let lint = assess(&validation(
        ValidationKind::Lint,
        ValidationRunStatus::Failed,
        true,
    ));
    let signal = finding(&lint, "validation-failed-lint").unwrap();
    assert_eq!((signal.severity, signal.confidence), (Severity::Medium, 65));
    // A smoke run is reported when there is one, and not missed when there is none.
    assert!(
        !lint
            .checks
            .iter()
            .any(|check| check.kind == "validation-failed-smoke")
    );
}

#[test]
fn only_open_and_serious_suggestions_are_signals_and_none_never_concludes() {
    let facts = |suggestions| Facts {
        suggestions,
        ..Facts::default()
    };
    let assessment = assess(&facts(vec![
        suggestion("security", "high", "new"),
        suggestion("security", "critical", "deferred"),
        suggestion("security", "critical", "resolved"),
        suggestion("security", "medium", "new"),
        suggestion("performance", "high", "rejected"),
        suggestion("bug", "high", "accepted"),
    ]));
    let security = finding(&assessment, "open-suggestions-security").unwrap();
    assert_eq!((security.count, security.severity), (2, Severity::Critical));
    assert!(security.evidence[0].detail.starts_with("Crítica"));
    assert_eq!(
        finding(&assessment, "open-suggestions-bug")
            .unwrap()
            .category,
        Category::Testing
    );
    assert!(finding(&assessment, "open-suggestions-performance").is_none());
    assert_eq!(status(&assessment, Category::Performance), Status::Partial);
    assert!(is_cleared(&assessment, "open-suggestions-performance"));

    let many = Facts {
        more_suggestions: true,
        ..facts(vec![suggestion("bug", "low", "new"); 30])
    };
    assert!(!is_cleared(&assess(&many), "open-suggestions-bug"));
    let many = assess(&facts(vec![suggestion("bug", "high", "new"); 30]));
    let bug = finding(&many, "open-suggestions-bug").unwrap();
    assert_eq!((bug.count, bug.evidence.len()), (30, 20));
}

#[test]
fn insights_need_two_signals_that_go_together() {
    let bare = of_index(index(&["src/lib.rs"]));
    let drafts = insights(&bare.findings);
    let kinds: Vec<_> = drafts.iter().map(|draft| draft.kind).collect();
    assert_eq!(kinds, ["changes-without-checks"]);
    assert_eq!(drafts[0].signals, ["tests-missing", "ci-missing"]);

    let mut facts = validation(ValidationKind::Build, ValidationRunStatus::Failed, false);
    assert!(insights(&assess(&facts).findings).is_empty());
    facts.suggestions = vec![suggestion("bug", "high", "new")];
    let drafts = insights(&assess(&facts).findings);
    assert_eq!(drafts[0].kind, "failures-with-open-suggestions");
}
