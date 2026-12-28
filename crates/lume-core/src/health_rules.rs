//! The rules of "Saúde do projeto". They read facts that Lume already holds (the project index, the suggestions, the
//! validation runs) and do no I/O.
//!
//! Each rule makes one check of one category and says what the check is based on: enough data to conclude, data that only
//! supports part of a conclusion, or no data. A rule never reads the lack of data as a good result, and no rule gives a
//! grade. The rules are listed in `docs/project-health.md`.

use std::collections::HashSet;

use crate::ai::context::Exclusion;
use crate::code_intelligence::{DiscoveryExclusion, DiscoveryFileClassification};
use crate::engineering_intelligence::{
    EngineeringEvidenceSource as Source, EngineeringEvidenceValidity as Validity,
    EngineeringHealthCategory as Category, EngineeringSignalSeverity as Severity,
    HealthAssessmentStatus,
};
use crate::limits::engineering_intelligence::MAX_EVIDENCE_PER_SIGNAL;
use crate::limits::project_health::{LARGE_SOURCE_BYTES, MAXIMUM_SUBJECT_CHARACTERS};
use crate::project_scan::file_kind;
use crate::suggestions::{Suggestion, SuggestionCategory, SuggestionSeverity};
use crate::validation_run::{ValidationKind, ValidationRunStatus};

/// The version of these rules. A change to what a rule concludes changes it, and evaluations of two versions are not
/// compared.
pub const POLICY_VERSION: i64 = 3;

const TESTS_MISSING: &str = "tests-missing";
const CI_MISSING: &str = "ci-missing";
const LARGE_FILES: &str = "large-source-files";
const FAILED_PREFIX: &str = "validation-failed-";
const SUGGESTIONS_PREFIX: &str = "open-suggestions-";

/// How much a signal loses of its confidence when the evidence is older than the project.
const STALE_PENALTY: i64 = 30;

const NOT_INDEXED: &str = "Sem dados: o projeto ainda não foi indexado.";

/// What the rules read.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// `None` when the project was never indexed.
    pub index: Option<IndexFacts>,
    /// The suggestions of the project in every status.
    pub suggestions: Vec<Suggestion>,
    /// Whether the project has more suggestions than the ones here.
    pub more_suggestions: bool,
    /// The last run of each kind that passed or failed.
    pub validations: Vec<ValidationFact>,
}

#[derive(Debug, Clone, Default)]
pub struct IndexFacts {
    pub run_id: String,
    /// Whether the last run ended and reached every file.
    pub complete: bool,
    /// What the project has now and the index does not. `None` when it could not be compared.
    pub drift: Option<Drift>,
    /// Whether the recorded evidence of the run was marked stale.
    pub marked_stale: bool,
    pub files: Vec<IndexedFact>,
    /// The files left out, without the sensitive ones.
    pub excluded: Vec<DiscoveryExclusion>,
    /// Whether the text of the index has a Rust test module.
    pub inline_tests: bool,
}

/// How many files changed since they were indexed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Drift {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

impl Drift {
    pub fn total(self) -> usize {
        self.added + self.changed + self.removed
    }
}

#[derive(Debug, Clone, Default)]
pub struct IndexedFact {
    pub path: String,
    pub bytes: i64,
    pub failed: bool,
}

#[derive(Debug, Clone)]
pub struct ValidationFact {
    pub run_id: String,
    pub kind: ValidationKind,
    /// `Passed` or `Failed`; a run with another status says nothing about the project.
    pub status: ValidationRunStatus,
    pub exit_code: Option<i64>,
    /// Whether the project changed after the run.
    pub stale: bool,
}

/// What a check is based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Concluded,
    /// The data supports a problem that was found, but not that there is none.
    Limited,
    NoData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The kind of the signal the check can give.
    pub kind: String,
    pub category: Category,
    pub basis: Basis,
    /// How the check was decided, for the person.
    pub explanation: String,
    pub source: Source,
    pub run_id: Option<String>,
    pub validity: Validity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingEvidence {
    pub source: Source,
    pub source_id: String,
    pub path: Option<String>,
    pub detail: String,
}

/// A problem a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: String,
    pub category: Category,
    pub title: String,
    pub description: String,
    pub severity: Severity,
    /// The quality of the evidence, from 0 to 100. It is not a probability and not a model's confidence.
    pub confidence: i64,
    /// How many things the signal counts. The evidence names at most `MAX_EVIDENCE_PER_SIGNAL` of them.
    pub count: usize,
    pub run_id: Option<String>,
    pub validity: Validity,
    pub evidence: Vec<FindingEvidence>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assessment {
    pub checks: Vec<Check>,
    pub findings: Vec<Finding>,
    /// The kinds of signal that the facts show to be gone.
    pub cleared: Vec<String>,
}

/// What two or more findings say together, with what to do first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsightDraft {
    pub kind: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
    pub action: &'static str,
    /// The kinds of the findings it comes from.
    pub signals: Vec<String>,
}

pub fn assess(facts: &Facts) -> Assessment {
    let mut assessment = Assessment::default();
    index_rules(facts.index.as_ref(), &mut assessment);
    for (kind, rule) in VALIDATIONS {
        validation_rule(facts, *kind, rule, &mut assessment);
    }
    for (category, words) in SUGGESTIONS {
        suggestions_rule(facts, *category, words, &mut assessment);
    }
    assessment
}

/// The status of a category: assessed when every check could conclude, partial when some data is missing or limited, and
/// not assessed when no check had data.
pub fn category_status(checks: &[&Check]) -> HealthAssessmentStatus {
    let is = |basis: Basis| move |check: &&Check| check.basis == basis;
    if checks.iter().all(is(Basis::NoData)) {
        HealthAssessmentStatus::NotAssessed
    } else if checks.iter().all(is(Basis::Concluded)) {
        HealthAssessmentStatus::Assessed
    } else {
        HealthAssessmentStatus::Partial
    }
}

impl Assessment {
    fn no_data(&mut self, kind: impl Into<String>, category: Category, source: Source, why: &str) {
        self.checks.push(Check {
            kind: kind.into(),
            category,
            basis: Basis::NoData,
            explanation: why.to_string(),
            source,
            run_id: None,
            validity: Validity::Unknown,
        });
    }

    /// Records a problem, with its check.
    fn found(&mut self, basis: Basis, mut finding: Finding) {
        if finding.validity == Validity::Stale {
            finding.confidence -= STALE_PENALTY;
        }
        finding.evidence.truncate(MAX_EVIDENCE_PER_SIGNAL as usize);
        self.checks.push(Check {
            kind: finding.kind.clone(),
            category: finding.category,
            basis,
            explanation: format!("Sinal: {}", finding.title),
            source: finding
                .evidence
                .first()
                .map_or(Source::LocalMetric, |e| e.source),
            run_id: finding.run_id.clone(),
            validity: finding.validity,
        });
        self.findings.push(finding);
    }
}

// The rules over the project index.

fn index_rules(index: Option<&IndexFacts>, out: &mut Assessment) {
    let Some(index) = index else {
        for (kind, category) in INDEX_KINDS {
            out.no_data(*kind, *category, Source::ProjectIndexRun, NOT_INDEXED);
        }
        return;
    };
    let known = known_paths(index);
    outdated_index(index, out);
    failed_files(index, out);
    large_files(index, out);
    tests(index, out);
    for rule in PRESENCE {
        presence(index, rule, &known, out);
    }
    locks(index, &known, out);
}

const INDEX_KINDS: &[(&str, Category)] = &[
    ("index-outdated", Category::DeveloperExperience),
    ("index-failures", Category::DeveloperExperience),
    (LARGE_FILES, Category::Architecture),
    (TESTS_MISSING, Category::Testing),
    ("readme-missing", Category::Documentation),
    ("license-missing", Category::Documentation),
    (CI_MISSING, Category::Release),
    ("lock-missing", Category::Dependencies),
];

impl IndexFacts {
    fn is_current(&self) -> bool {
        !self.marked_stale && self.drift.is_some_and(|drift| drift.total() == 0)
    }

    /// Whether what the index shows is all there is to see now.
    fn is_reliable(&self) -> bool {
        self.complete && self.is_current()
    }

    /// Whether a file that is not in the index is not in the project.
    fn shows_absence(&self) -> bool {
        self.complete && !self.marked_stale && self.drift.is_some_and(|drift| drift.added == 0)
    }

    fn basis(&self) -> Basis {
        if self.is_reliable() {
            Basis::Concluded
        } else {
            Basis::Limited
        }
    }

    fn validity(&self) -> Validity {
        match self.drift {
            _ if self.marked_stale => Validity::Stale,
            None => Validity::Unknown,
            Some(drift) if drift.total() == 0 => Validity::Current,
            Some(_) => Validity::Stale,
        }
    }

    /// Why the index does not support a conclusion.
    fn caveat(&self) -> &'static str {
        if !self.complete {
            "a última indexação não alcançou todos os arquivos"
        } else if self.drift.is_none() && !self.marked_stale {
            "não foi possível comparar o índice com o projeto"
        } else {
            "o projeto mudou depois da indexação"
        }
    }

    fn check(&self, kind: &str, category: Category, basis: Basis, words: &str) -> Check {
        let explanation = if basis == Basis::Limited {
            format!("{words} Não é conclusivo: {}.", self.caveat())
        } else {
            words.to_string()
        };
        Check {
            kind: kind.to_string(),
            category,
            basis,
            explanation,
            source: Source::ProjectIndexRun,
            run_id: Some(self.run_id.clone()),
            validity: self.validity(),
        }
    }

    fn run_evidence(&self, detail: String) -> FindingEvidence {
        FindingEvidence {
            source: Source::ProjectIndexRun,
            source_id: self.run_id.clone(),
            path: None,
            detail,
        }
    }

    fn file_evidence(&self, path: &str, detail: String) -> FindingEvidence {
        FindingEvidence {
            source: Source::ProjectIndexFile,
            source_id: self.run_id.clone(),
            path: Some(path.to_string()),
            detail,
        }
    }

    fn finding(
        &self,
        kind: &str,
        category: Category,
        severity: Severity,
        confidence: i64,
    ) -> Finding {
        Finding {
            kind: kind.to_string(),
            category,
            title: String::new(),
            description: String::new(),
            severity,
            confidence,
            count: 1,
            run_id: Some(self.run_id.clone()),
            validity: self.validity(),
            evidence: Vec::new(),
        }
    }
}

/// The paths the last run saw: the files of the index, and the ones it left out by name or size.
fn known_paths(index: &IndexFacts) -> HashSet<String> {
    let files = index.files.iter().map(|file| &file.path);
    let excluded = index.excluded.iter().map(|item| &item.relative_path);
    files
        .chain(excluded)
        .map(|path| path.to_lowercase())
        .collect()
}

fn outdated_index(index: &IndexFacts, out: &mut Assessment) {
    let (kind, category) = INDEX_KINDS[0];
    let Some(drift) = index.drift else {
        let words = "O índice não pôde ser comparado com o projeto.";
        out.checks
            .push(index.check(kind, category, Basis::Limited, words));
        return;
    };
    if index.is_reliable() {
        let words = "O índice acompanha o projeto: nenhum arquivo mudou depois da indexação.";
        out.checks
            .push(index.check(kind, category, Basis::Concluded, words));
        out.cleared.push(kind.to_string());
        return;
    }
    let detail = if drift.total() == 0 && !index.complete {
        "A última indexação não alcançou todos os arquivos.".to_string()
    } else if drift.total() == 0 {
        "A última indexação foi marcada como desatualizada.".to_string()
    } else {
        format!(
            "Arquivos desde a indexação: novos: {}, alterados: {}, removidos: {}.",
            drift.added, drift.changed, drift.removed
        )
    };
    let finding = Finding {
        title: "O índice não acompanha o projeto".to_string(),
        description: "Os sinais que vêm do índice podem estar atrasados ou incompletos. Indexe o projeto de novo e avalie outra vez.".to_string(),
        // The comparison itself was made now.
        validity: Validity::Current,
        evidence: vec![index.run_evidence(detail)],
        ..index.finding(kind, category, Severity::Info, 95)
    };
    out.found(Basis::Concluded, finding);
}

fn failed_files(index: &IndexFacts, out: &mut Assessment) {
    let (kind, category) = INDEX_KINDS[1];
    let failed: Vec<&IndexedFact> = index.files.iter().filter(|file| file.failed).collect();
    if failed.is_empty() {
        let words = "Nenhum arquivo falhou na indexação.";
        out.checks
            .push(index.check(kind, category, index.basis(), words));
        if index.is_reliable() {
            out.cleared.push(kind.to_string());
        }
        return;
    }
    let count = failed.len();
    let finding = Finding {
        title: counted(count, "arquivo não pôde ser lido", "arquivos não puderam ser lidos"),
        description: "O Lume não conseguiu ler estes arquivos ao indexar, então nenhuma verificação os considera. Confira as permissões deles.".to_string(),
        count,
        evidence: failed
            .iter()
            .take(MAX_EVIDENCE_PER_SIGNAL as usize)
            .map(|file| index.file_evidence(&file.path, "Falhou na indexação.".to_string()))
            .collect(),
        ..index.finding(kind, category, Severity::Low, 95)
    };
    out.found(index.basis(), finding);
}

fn is_source(path: &str) -> bool {
    file_kind(path).classification == DiscoveryFileClassification::Source
}

/// Whether the file holds code that tests could cover, and not markup, styles, queries or scripts of the shell.
fn is_testable(path: &str) -> bool {
    is_source(path) && !matches!(file_kind(path).language, "HTML" | "CSS" | "SQL" | "Shell")
}

fn large_files(index: &IndexFacts, out: &mut Assessment) {
    let (kind, category) = INDEX_KINDS[2];
    let too_large = index
        .excluded
        .iter()
        .filter(|item| item.reason == Exclusion::TooLarge.code())
        .map(|item| (item.relative_path.as_str(), None));
    let sources: Vec<(&str, Option<i64>)> = index
        .files
        .iter()
        .filter(|file| !file.failed)
        .map(|file| (file.path.as_str(), Some(file.bytes)))
        .chain(too_large)
        .filter(|(path, _)| is_source(path))
        .collect();
    if sources.is_empty() {
        let why = "Sem dados: o índice não tem arquivos de código.";
        out.no_data(kind, category, Source::ProjectIndexRun, why);
        return;
    }
    let mut large: Vec<_> = sources
        .iter()
        .filter(|(_, bytes)| bytes.is_none_or(|bytes| bytes > LARGE_SOURCE_BYTES))
        .collect();
    let limit = LARGE_SOURCE_BYTES / 1024;
    if large.is_empty() {
        let words = format!(
            "Nenhum dos {} arquivos de código passa de {limit} KiB. Só o tamanho foi verificado, não a estrutura.",
            sources.len()
        );
        out.checks
            .push(index.check(kind, category, index.basis(), &words));
        if index.is_reliable() {
            out.cleared.push(kind.to_string());
        }
        return;
    }
    large.sort_by_key(|(path, bytes)| (std::cmp::Reverse(bytes.unwrap_or(i64::MAX)), *path));
    let count = large.len();
    let finding = Finding {
        title: counted(
            count,
            "arquivo de código muito grande",
            "arquivos de código muito grandes",
        ),
        description: format!(
            "Arquivos de código com mais de {limit} KiB são difíceis de revisar e de mudar com segurança. Dados ou código gerado podem ser um motivo legítimo."
        ),
        count,
        evidence: large
            .iter()
            .take(MAX_EVIDENCE_PER_SIGNAL as usize)
            .map(|(path, bytes)| {
                let detail = match bytes {
                    Some(bytes) => format!("{} KiB.", bytes / 1024),
                    None => "Passa do limite de tamanho do índice.".to_string(),
                };
                index.file_evidence(path, detail)
            })
            .collect(),
        ..index.finding(kind, category, Severity::Low, 95)
    };
    out.found(index.basis(), finding);
}

/// Whether the name of a file, or a folder on its way, is one that test tools use.
pub fn is_test_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    let (folders, base) = lower.rsplit_once('/').unwrap_or(("", &lower));
    let folder = folders.split('/').any(|name| {
        matches!(
            name,
            "test" | "tests" | "__tests__" | "spec" | "specs" | "e2e" | "cypress"
        )
    });
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    let original = path.rsplit('/').next().unwrap_or(path);
    let original = original.split('.').next().unwrap_or(original);
    folder
        || matches!(stem, "test" | "tests")
        || stem.starts_with("test_")
        || [".test", ".spec", "_test", "_tests", "_spec", "-test"]
            .iter()
            .any(|end| stem.ends_with(end))
        // `ParserTest.java`, `ParserTests.cs`: the capital keeps `latest.java` out.
        || original.ends_with("Test")
        || original.ends_with("Tests")
}

fn tests(index: &IndexFacts, out: &mut Assessment) {
    let (kind, category) = INDEX_KINDS[3];
    let code: Vec<&str> = index
        .files
        .iter()
        .filter(|file| !file.failed && is_testable(&file.path))
        .map(|file| file.path.as_str())
        .collect();
    if code.is_empty() {
        let why = "Sem dados: o índice não tem arquivos de código que testes cobririam.";
        out.no_data(kind, category, Source::ProjectIndexRun, why);
        return;
    }
    let count = code.iter().filter(|path| is_test_path(path)).count();
    if count > 0 || index.inline_tests {
        let words = if count > 0 {
            format!(
                "{} no índice. A existência não diz se passam nem o que cobrem.",
                counted(count, "arquivo de teste", "arquivos de teste")
            )
        } else {
            "Há testes dentro dos arquivos Rust. A existência não diz se passam nem o que cobrem."
                .to_string()
        };
        out.checks
            .push(index.check(kind, category, index.basis(), &words));
        if index.is_reliable() {
            out.cleared.push(kind.to_string());
        }
        return;
    }
    if !index.shows_absence() {
        let words = "Nenhum arquivo de teste foi encontrado no índice.";
        out.checks
            .push(index.check(kind, category, Basis::Limited, words));
        return;
    }
    let files = counted(code.len(), "arquivo de código", "arquivos de código");
    let finding = Finding {
        title: "Nenhum arquivo de teste encontrado".to_string(),
        description: "Nenhum arquivo do índice tem nome ou pasta de teste conhecidos. Testes com outro nome, ou fora do projeto, não são reconhecidos.".to_string(),
        evidence: vec![index.run_evidence(format!("{files} no índice, nenhum de teste."))],
        ..index.finding(kind, category, Severity::Medium, 60)
    };
    out.found(index.basis(), finding);
}

/// A file that a project is expected to have.
struct Presence {
    kind: &'static str,
    category: Category,
    severity: Severity,
    is: fn(&str) -> bool,
    found: &'static str,
    title: &'static str,
    description: &'static str,
    looked_for: &'static str,
}

const PRESENCE: &[Presence] = &[
    Presence {
        kind: "readme-missing",
        category: Category::Documentation,
        severity: Severity::Low,
        is: |path| is_root_name(path, &["readme"]),
        found: "Há um README na raiz do projeto.",
        title: "Nenhum README na raiz",
        description: "Um README diz o que é o projeto e como começar a usá-lo.",
        looked_for: "README, com qualquer extensão, na raiz",
    },
    Presence {
        kind: "license-missing",
        category: Category::Documentation,
        severity: Severity::Info,
        is: |path| {
            is_root_name(path, &["license", "licence", "copying", "unlicense"])
                || path.starts_with("licenses/")
        },
        found: "Há um arquivo de licença.",
        title: "Nenhum arquivo de licença",
        description: "Sem uma licença, outras pessoas não sabem o que podem fazer com o código. Um projeto privado pode não precisar dela.",
        looked_for: "LICENSE, LICENCE, COPYING ou UNLICENSE na raiz, ou a pasta LICENSES",
    },
    Presence {
        kind: CI_MISSING,
        category: Category::Release,
        severity: Severity::Low,
        is: is_ci_file,
        found: "Há uma configuração de integração contínua. O resultado das execuções não é conhecido.",
        title: "Nenhuma integração contínua encontrada",
        description: "Sem ela, as verificações dependem de alguém lembrar de rodá-las. Um serviço configurado fora do projeto não é visto aqui.",
        looked_for: "GitHub Actions, GitLab CI, CircleCI, Azure Pipelines, Jenkins, Travis, Bitbucket, Drone ou Woodpecker",
    },
];

/// Whether a lower-case path is a root file with one of these names, with any extension or suffix (`LICENSE-MIT`).
fn is_root_name(path: &str, names: &[&str]) -> bool {
    !path.contains('/')
        && names.iter().any(|name| {
            path.strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '-', '_']))
        })
}

fn is_ci_file(path: &str) -> bool {
    let is_yaml = path.ends_with(".yml") || path.ends_with(".yaml");
    let in_folder = [
        ".github/workflows/",
        ".gitea/workflows/",
        ".forgejo/workflows/",
        ".woodpecker/",
    ];
    (is_yaml && in_folder.iter().any(|folder| path.starts_with(folder)))
        || matches!(
            path,
            ".gitlab-ci.yml"
                | ".circleci/config.yml"
                | "azure-pipelines.yml"
                | "jenkinsfile"
                | ".travis.yml"
                | "bitbucket-pipelines.yml"
                | ".drone.yml"
                | ".woodpecker.yml"
                | ".woodpecker.yaml"
        )
}

fn presence(index: &IndexFacts, rule: &Presence, known: &HashSet<String>, out: &mut Assessment) {
    let (kind, category) = (rule.kind, rule.category);
    if known.is_empty() {
        let why = "Sem dados: o índice não tem arquivos.";
        out.no_data(kind, category, Source::ProjectIndexRun, why);
    } else if known.iter().any(|path| (rule.is)(path)) {
        out.checks
            .push(index.check(kind, category, index.basis(), rule.found));
        if index.is_reliable() {
            out.cleared.push(kind.to_string());
        }
    } else if index.shows_absence() {
        let detail = format!("Procurado no índice: {}.", rule.looked_for);
        let finding = Finding {
            title: rule.title.to_string(),
            description: rule.description.to_string(),
            evidence: vec![index.run_evidence(detail)],
            ..index.finding(kind, category, rule.severity, 80)
        };
        out.found(index.basis(), finding);
    } else {
        let words = format!("{} no índice.", rule.title);
        out.checks
            .push(index.check(kind, category, Basis::Limited, &words));
    }
}

/// The lock files that go with a manifest. `requirements.txt` and `pyproject.toml` are left out: the first may pin the
/// versions itself, and the second often holds only the settings of tools.
const LOCKS: &[(&str, &[&str])] = &[
    ("cargo.toml", &["cargo.lock"]),
    (
        "package.json",
        &[
            "package-lock.json",
            "npm-shrinkwrap.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lockb",
            "bun.lock",
        ],
    ),
    ("go.mod", &["go.sum"]),
    ("composer.json", &["composer.lock"]),
    ("gemfile", &["gemfile.lock"]),
    ("pubspec.yaml", &["pubspec.lock"]),
];

/// Whether the folder of the manifest, or one above it, has one of the locks: a workspace keeps one lock at its root.
fn has_lock(manifest: &str, locks: &[&str], known: &HashSet<String>) -> bool {
    let mut folder = manifest.rsplit_once('/').map(|(folder, _)| folder);
    loop {
        let found = locks.iter().any(|lock| match folder {
            Some(folder) => known.contains(&format!("{folder}/{lock}")),
            None => known.contains(*lock),
        });
        match folder {
            _ if found => return true,
            None => return false,
            Some(path) => folder = path.rsplit_once('/').map(|(parent, _)| parent),
        }
    }
}

fn locks(index: &IndexFacts, known: &HashSet<String>, out: &mut Assessment) {
    let (kind, category) = INDEX_KINDS[7];
    let mut manifests = 0;
    let mut missing: Vec<(&str, &str)> = Vec::new();
    for file in &index.files {
        let lower = file.path.to_lowercase();
        let base = lower.rsplit('/').next().unwrap_or(&lower);
        let Some((_, locks)) = LOCKS.iter().find(|(name, _)| *name == base) else {
            continue;
        };
        manifests += 1;
        if !has_lock(&lower, locks, known) {
            missing.push((&file.path, locks[0]));
        }
    }
    if manifests == 0 {
        let why = "Sem dados: nenhum manifesto de dependências conhecido no índice.";
        out.no_data(kind, category, Source::ProjectIndexRun, why);
        return;
    }
    if missing.is_empty() {
        let words = format!(
            "{} com arquivo de trava. As versões e as vulnerabilidades não foram verificadas.",
            counted(manifests, "manifesto", "manifestos")
        );
        out.checks
            .push(index.check(kind, category, index.basis(), &words));
        if index.is_reliable() {
            out.cleared.push(kind.to_string());
        }
        return;
    }
    if !index.shows_absence() {
        let words = "Há manifesto sem arquivo de trava no índice.";
        out.checks
            .push(index.check(kind, category, Basis::Limited, words));
        return;
    }
    let count = missing.len();
    let finding = Finding {
        title: counted(count, "manifesto sem arquivo de trava", "manifestos sem arquivo de trava"),
        description: "Sem a trava, duas instalações podem trazer versões diferentes. Uma biblioteca, ou um manifesto sem dependências, pode não ter trava de propósito.".to_string(),
        count,
        evidence: missing
            .iter()
            .take(MAX_EVIDENCE_PER_SIGNAL as usize)
            .map(|(path, lock)| {
                let detail = format!("Sem {lock} ou equivalente nesta pasta ou acima dela.");
                index.file_evidence(path, detail)
            })
            .collect(),
        ..index.finding(kind, category, Severity::Low, 70)
    };
    out.found(index.basis(), finding);
}

// The rules over the validation runs.

struct ValidationRule {
    category: Category,
    code: &'static str,
    words: &'static str,
    severity: Severity,
    /// Whether a project with no run of this kind lacks data. A smoke run is not expected of every project.
    expected: bool,
}

const VALIDATIONS: &[(ValidationKind, ValidationRule)] = &[
    (
        ValidationKind::Test,
        ValidationRule {
            category: Category::Testing,
            code: "test",
            words: "testes",
            severity: Severity::High,
            expected: true,
        },
    ),
    (
        ValidationKind::Smoke,
        ValidationRule {
            category: Category::Testing,
            code: "smoke",
            words: "teste rápido",
            severity: Severity::High,
            expected: false,
        },
    ),
    (
        ValidationKind::Typecheck,
        ValidationRule {
            category: Category::DeveloperExperience,
            code: "typecheck",
            words: "checagem de tipos",
            severity: Severity::Medium,
            expected: true,
        },
    ),
    (
        ValidationKind::Lint,
        ValidationRule {
            category: Category::DeveloperExperience,
            code: "lint",
            words: "lint",
            severity: Severity::Medium,
            expected: true,
        },
    ),
    (
        ValidationKind::Build,
        ValidationRule {
            category: Category::Release,
            code: "build",
            words: "build",
            severity: Severity::High,
            expected: true,
        },
    ),
];

fn validation_rule(
    facts: &Facts,
    kind: ValidationKind,
    rule: &ValidationRule,
    out: &mut Assessment,
) {
    let signal = format!("{FAILED_PREFIX}{}", rule.code);
    let fact = facts.validations.iter().find(|fact| fact.kind == kind);
    let Some(fact) = fact else {
        if rule.expected {
            let why = format!(
                "Sem dados: nenhuma execução de {} concluída foi registrada.",
                rule.words
            );
            out.no_data(signal, rule.category, Source::ValidationRun, &why);
        }
        return;
    };
    let (basis, validity) = if fact.stale {
        (Basis::Limited, Validity::Stale)
    } else {
        (Basis::Concluded, Validity::Current)
    };
    if fact.status == ValidationRunStatus::Passed {
        let mut explanation = format!("A última execução de {} passou.", rule.words);
        if fact.stale {
            explanation.push_str(" Não é conclusivo: o projeto mudou depois dela.");
        }
        out.cleared.push(signal.clone());
        out.checks.push(Check {
            kind: signal,
            category: rule.category,
            basis,
            explanation,
            source: Source::ValidationRun,
            run_id: Some(fact.run_id.clone()),
            validity,
        });
        return;
    }
    let code = fact
        .exit_code
        .map_or(String::new(), |code| format!(" com código {code}"));
    let after = if fact.stale {
        " O projeto mudou depois dela."
    } else {
        ""
    };
    let finding = Finding {
        kind: signal,
        category: rule.category,
        title: format!("A última execução de {} falhou", rule.words),
        description: format!("É o resultado da última execução registrada pelo Lume.{after}"),
        severity: rule.severity,
        confidence: 95,
        count: 1,
        run_id: Some(fact.run_id.clone()),
        validity,
        evidence: vec![FindingEvidence {
            source: Source::ValidationRun,
            source_id: fact.run_id.clone(),
            path: None,
            detail: format!("Terminou em falha{code}."),
        }],
    };
    out.found(basis, finding);
}

// The rules over the suggestions.

struct SuggestionWords {
    category: Category,
    words: &'static str,
}

/// The health category that counts the suggestions of each category.
const SUGGESTIONS: &[(SuggestionCategory, SuggestionWords)] = &[
    (
        SuggestionCategory::Architecture,
        SuggestionWords {
            category: Category::Architecture,
            words: "arquitetura",
        },
    ),
    (
        SuggestionCategory::Cleanup,
        SuggestionWords {
            category: Category::Architecture,
            words: "limpeza",
        },
    ),
    (
        SuggestionCategory::Testing,
        SuggestionWords {
            category: Category::Testing,
            words: "testes",
        },
    ),
    (
        SuggestionCategory::Bug,
        SuggestionWords {
            category: Category::Testing,
            words: "defeitos",
        },
    ),
    (
        SuggestionCategory::Security,
        SuggestionWords {
            category: Category::Security,
            words: "segurança",
        },
    ),
    (
        SuggestionCategory::Documentation,
        SuggestionWords {
            category: Category::Documentation,
            words: "documentação",
        },
    ),
    (
        SuggestionCategory::Dependency,
        SuggestionWords {
            category: Category::Dependencies,
            words: "dependências",
        },
    ),
    (
        SuggestionCategory::Performance,
        SuggestionWords {
            category: Category::Performance,
            words: "desempenho",
        },
    ),
    (
        SuggestionCategory::Accessibility,
        SuggestionWords {
            category: Category::DeveloperExperience,
            words: "acessibilidade",
        },
    ),
];

/// Suggestions are what a model or the person noticed. An open one supports a problem; none open does not show that there is
/// no problem, so the check is never more than limited.
fn suggestions_rule(
    facts: &Facts,
    category: SuggestionCategory,
    rule: &SuggestionWords,
    out: &mut Assessment,
) {
    let signal = format!("{SUGGESTIONS_PREFIX}{}", category.as_str());
    let all: Vec<&Suggestion> = facts
        .suggestions
        .iter()
        .filter(|item| item.category == category)
        .collect();
    let mut open: Vec<&Suggestion> = all
        .iter()
        .copied()
        .filter(|item| item.status.is_active())
        .filter(|item| {
            matches!(
                item.severity,
                SuggestionSeverity::High | SuggestionSeverity::Critical
            )
        })
        .collect();
    if open.is_empty() && !facts.more_suggestions {
        out.cleared.push(signal.clone());
    }
    if all.is_empty() {
        let why = format!(
            "Sem dados: nenhuma sugestão de {} foi registrada. Isso não mostra que não há problemas.",
            rule.words
        );
        out.no_data(signal, rule.category, Source::LocalMetric, &why);
        return;
    }
    if open.is_empty() {
        out.checks.push(Check {
            kind: signal,
            category: rule.category,
            basis: Basis::Limited,
            explanation: format!(
                "Nenhuma sugestão alta ou crítica de {} aberta (registradas: {}). Sugestões não cobrem o projeto inteiro.",
                rule.words,
                all.len()
            ),
            source: Source::LocalMetric,
            run_id: None,
            validity: Validity::Unknown,
        });
        return;
    }
    let is_critical = |item: &Suggestion| item.severity == SuggestionSeverity::Critical;
    open.sort_by_key(|item| !is_critical(item));
    let critical = open.iter().filter(|item| is_critical(item)).count();
    let count = open.len();
    let finding = Finding {
        kind: signal,
        category: rule.category,
        title: format!(
            "{} de {}",
            counted(count, "sugestão grave aberta", "sugestões graves abertas"),
            rule.words
        ),
        description: format!(
            "Ainda não resolvidas nem recusadas em Sugestões: críticas {critical}, altas {}. Elas vêm de uma análise ou de você, e o Lume não as confirmou no código.",
            count - critical
        ),
        severity: if critical > 0 {
            Severity::Critical
        } else {
            Severity::High
        },
        confidence: 60,
        count,
        run_id: None,
        validity: Validity::Unknown,
        evidence: open
            .iter()
            .take(MAX_EVIDENCE_PER_SIGNAL as usize)
            .map(|item| suggestion_evidence(item, is_critical(item)))
            .collect(),
    };
    out.found(Basis::Limited, finding);
}

fn suggestion_evidence(item: &Suggestion, critical: bool) -> FindingEvidence {
    let title: String = item
        .title
        .chars()
        .take(MAXIMUM_SUBJECT_CHARACTERS)
        .collect();
    FindingEvidence {
        source: Source::LocalMetric,
        source_id: item.id.clone(),
        path: item.affected_files.first().cloned(),
        detail: format!("{}: {title}", if critical { "Crítica" } else { "Alta" }),
    }
}

/// What the findings say together. A single finding gives no insight: its own description is enough.
pub fn insights(findings: &[Finding]) -> Vec<InsightDraft> {
    let has = |kind: &str| findings.iter().any(|finding| finding.kind == kind);
    let starting = |prefix: &str| -> Vec<String> {
        findings
            .iter()
            .map(|finding| finding.kind.clone())
            .filter(|kind| kind.starts_with(prefix))
            .collect()
    };
    let mut drafts = Vec::new();
    let (failed, open) = (starting(FAILED_PREFIX), starting(SUGGESTIONS_PREFIX));
    if !failed.is_empty() && !open.is_empty() {
        drafts.push(InsightDraft {
            kind: "failures-with-open-suggestions",
            title: "Há validação falhando e sugestões graves abertas",
            explanation: "Corrigir as sugestões com a validação falhando deixa difícil saber o que cada mudança causou.",
            action: "Comece pela validação que falha. Depois trate as sugestões, uma de cada vez.",
            signals: failed.into_iter().chain(open).collect(),
        });
    }
    if has(TESTS_MISSING) && has(CI_MISSING) {
        drafts.push(InsightDraft {
            kind: "changes-without-checks",
            title: "As mudanças não têm verificação automática",
            explanation: "O índice não mostra testes nem integração contínua, então um erro novo depende de alguém notar.",
            action: "Escreva um primeiro teste do caminho principal e rode-o na integração contínua.",
            signals: vec![TESTS_MISSING.to_string(), CI_MISSING.to_string()],
        });
    }
    if has(TESTS_MISSING) && has(LARGE_FILES) {
        drafts.push(InsightDraft {
            kind: "large-files-without-tests",
            title: "Arquivos muito grandes sem testes",
            explanation: "Dividir um arquivo grande sem testes pode mudar o comportamento sem que ninguém perceba.",
            action: "Antes de dividir o maior arquivo, cubra com testes o que ele faz hoje.",
            signals: vec![TESTS_MISSING.to_string(), LARGE_FILES.to_string()],
        });
    }
    drafts
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}
