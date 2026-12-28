//! The checks "Validar" can run, and the contracts of that area between the window and the shell.
//!
//! The list is fixed here: a check is a program and its arguments, written in this file. The window names a check by its
//! identifier and nothing else, so no text of a model, a project or the window becomes part of a command. The manifests of
//! the project only decide which checks are offered.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::limits::validation_run::MAXIMUM_SCRIPT_CHARACTERS;
use crate::process_output::plain_line;
use crate::validation_run::{ValidationKind, ValidationRun, ValidationRunStatus};

pub const CARGO_MANIFEST: &str = "Cargo.toml";
pub const NODE_MANIFEST: &str = "package.json";

/// The files that configure pytest, and the section that does it. A file with no section configures it by existing.
const PYTEST_CONFIGURATIONS: &[(&str, Option<&str>)] = &[
    ("pytest.ini", None),
    ("pyproject.toml", Some("[tool.pytest")),
    ("setup.cfg", Some("[tool:pytest]")),
    ("tox.ini", Some("[pytest]")),
];

/// The script `npm init` writes. It only fails, so it is not a test.
const NODE_TEST_PLACEHOLDER: &str = "no test specified";

/// The identifier of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckId {
    CargoCheck,
    CargoTest,
    CargoClippy,
    NpmTest,
    NpmLint,
    NpmBuild,
    NpmTypecheck,
    Pytest,
}

impl CheckId {
    pub const ALL: [Self; 8] = [
        Self::CargoCheck,
        Self::CargoTest,
        Self::CargoClippy,
        Self::NpmTest,
        Self::NpmLint,
        Self::NpmBuild,
        Self::NpmTypecheck,
        Self::Pytest,
    ];

    /// The name of the program. The shell finds it outside the project.
    pub fn program(self) -> &'static str {
        match self {
            Self::CargoCheck | Self::CargoTest | Self::CargoClippy => "cargo",
            Self::NpmTest | Self::NpmLint | Self::NpmBuild | Self::NpmTypecheck => "npm",
            Self::Pytest => "pytest",
        }
    }

    pub fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::CargoCheck => &["check"],
            Self::CargoTest => &["test"],
            Self::CargoClippy => &["clippy"],
            Self::NpmTest => &["run", "test"],
            Self::NpmLint => &["run", "lint"],
            Self::NpmBuild => &["run", "build"],
            Self::NpmTypecheck => &["run", "typecheck"],
            Self::Pytest => &[],
        }
    }

    pub fn kind(self) -> ValidationKind {
        match self {
            Self::CargoCheck | Self::NpmTypecheck => ValidationKind::Typecheck,
            Self::CargoClippy | Self::NpmLint => ValidationKind::Lint,
            Self::CargoTest | Self::NpmTest | Self::Pytest => ValidationKind::Test,
            Self::NpmBuild => ValidationKind::Build,
        }
    }

    /// The command as it is shown and as it runs.
    pub fn command_line(self) -> String {
        command_line(self.program(), self.arguments())
    }

    /// The script of `package.json` the check runs.
    fn node_script(self) -> Option<&'static str> {
        match self {
            Self::NpmTest | Self::NpmLint | Self::NpmBuild | Self::NpmTypecheck => {
                self.arguments().last().copied()
            }
            _ => None,
        }
    }
}

/// A program and its arguments in one line, to show.
pub fn command_line(program: &str, arguments: &[impl AsRef<str>]) -> String {
    let mut line = program.to_string();
    for argument in arguments {
        line.push(' ');
        line.push_str(argument.as_ref());
    }
    line
}

/// A check the manifests of a project offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedCheck {
    pub id: CheckId,
    /// What the project's script runs, to show before it runs. It is text of the project, never part of the command.
    pub script: Option<String>,
}

/// The checks of a project. `read` returns the text of a manifest in the root of the project, or `None` when there is none.
pub fn offered_checks(read: impl Fn(&str) -> Option<String>) -> Vec<OfferedCheck> {
    let cargo = read(CARGO_MANIFEST).is_some();
    let scripts = read(NODE_MANIFEST).and_then(|text| node_scripts(&text));
    let pytest = PYTEST_CONFIGURATIONS.iter().any(|(name, section)| {
        read(name).is_some_and(|text| match section {
            Some(section) => text.lines().any(|line| line.trim().starts_with(section)),
            None => true,
        })
    });
    CheckId::ALL
        .into_iter()
        .filter_map(|id| {
            let script = match id.node_script() {
                Some(name) => Some(node_script(scripts.as_ref()?, name)?),
                None => None,
            };
            let offered = match id.program() {
                "cargo" => cargo,
                "pytest" => pytest,
                _ => true,
            };
            offered.then_some(OfferedCheck { id, script })
        })
        .collect()
}

fn node_scripts(text: &str) -> Option<Value> {
    let mut manifest: Value =
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text)).ok()?;
    manifest.get_mut("scripts").map(Value::take)
}

fn node_script(scripts: &Value, name: &str) -> Option<String> {
    let script = scripts.get(name)?.as_str()?;
    let shown: String = plain_line(script)
        .trim()
        .chars()
        .take(MAXIMUM_SCRIPT_CHARACTERS)
        .collect();
    (!shown.is_empty() && !shown.contains(NODE_TEST_PLACEHOLDER)).then_some(shown)
}

/// A request about the checks of one project.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ValidationRequest {
    pub workspace: String,
}

/// The start of a check: the project and the identifier. Any other field is refused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ValidationStartRequest {
    pub workspace: String,
    pub check: CheckId,
}

/// A check as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckView {
    pub id: CheckId,
    pub command: String,
    pub kind: ValidationKind,
    pub script: Option<String>,
    /// Whether the program was found outside the project.
    pub program_found: bool,
}

/// The run that is going on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningCheck {
    pub check: CheckId,
    /// Whether it is a run of the project that was asked about.
    pub this_project: bool,
}

/// "Validar" for one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationOverview {
    /// Whether this system lets the shell end a whole process tree. Without it nothing runs.
    pub supported: bool,
    pub time_limit_minutes: u64,
    pub checks: Vec<CheckView>,
    pub running: Option<RunningCheck>,
    /// The latest runs, newest first.
    pub runs: Vec<ValidationRun>,
}

/// The last event of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ValidationEvent {
    /// The run ended and is recorded.
    Finished { status: ValidationRunStatus },
    /// The end of the run could not be recorded.
    Failed { message: String },
}

/// What was going on when the application stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InterruptedKind {
    Validation,
    Index,
    Other,
}

/// An operation the last run of the application left unfinished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedView {
    pub workspace: String,
    pub kind: InterruptedKind,
    pub detected_at: String,
}

/// The interrupted operations found by this start of the application.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedReport {
    pub operations: Vec<InterruptedView>,
    /// How many executions still wait for a decision about their changes.
    pub pending_decisions: usize,
}
