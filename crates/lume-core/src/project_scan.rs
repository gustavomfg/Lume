//! What the project index derives from the name and the text of a file: its language and classification, its text units,
//! the stack its manifests name, and the line of a search match. The rules do no I/O.

use icu_normalizer::DecomposingNormalizer;

use crate::code_intelligence::{DiscoveryFileClassification, StackEvidenceCategory as Category};
use crate::limits::project_index::{
    MAXIMUM_EXCERPT_CHARACTERS, MAXIMUM_UNIT_CHARACTERS, UNIT_LINES,
};
use crate::symbol_scan::ScanLanguage;

/// The language of files with no known extension.
pub const PLAIN_TEXT: &str = "Texto";

/// What the name of a file says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileKind {
    pub language: &'static str,
    pub classification: DiscoveryFileClassification,
    /// The language of the symbol scanner, for the files it reads.
    pub scan: Option<ScanLanguage>,
    /// With its dot, in lower case; empty when the name has none.
    pub extension: String,
}

pub fn file_kind(path: &str) -> FileKind {
    use DiscoveryFileClassification::{Configuration, Documentation, Source, Unknown};
    let script = |markup| ScanLanguage::Script { markup };
    let base = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let extension = match base.rfind('.') {
        Some(index) if index > 0 => base[index..].to_string(),
        _ => String::new(),
    };
    let (language, classification, scan) = match extension.as_str() {
        ".rs" => ("Rust", Source, Some(ScanLanguage::Rust)),
        ".ts" | ".mts" | ".cts" => ("TypeScript", Source, Some(script(false))),
        ".tsx" => ("TypeScript", Source, Some(script(true))),
        ".js" | ".mjs" | ".cjs" => ("JavaScript", Source, Some(script(false))),
        ".jsx" => ("JavaScript", Source, Some(script(true))),
        ".py" | ".pyi" => ("Python", Source, Some(ScanLanguage::Python)),
        ".go" => ("Go", Source, None),
        ".java" => ("Java", Source, None),
        ".kt" | ".kts" => ("Kotlin", Source, None),
        ".c" | ".h" => ("C", Source, None),
        ".cc" | ".cpp" | ".cxx" | ".hpp" | ".hh" => ("C++", Source, None),
        ".cs" => ("C#", Source, None),
        ".rb" => ("Ruby", Source, None),
        ".php" => ("PHP", Source, None),
        ".swift" => ("Swift", Source, None),
        ".dart" => ("Dart", Source, None),
        ".vue" => ("Vue", Source, None),
        ".svelte" => ("Svelte", Source, None),
        ".sql" => ("SQL", Source, None),
        ".sh" | ".bash" | ".zsh" | ".fish" | ".ps1" => ("Shell", Source, None),
        ".html" | ".htm" => ("HTML", Source, None),
        ".css" | ".scss" | ".sass" | ".less" => ("CSS", Source, None),
        ".md" | ".mdx" | ".markdown" => ("Markdown", Documentation, None),
        ".rst" | ".adoc" | ".txt" => (PLAIN_TEXT, Documentation, None),
        ".json" | ".jsonc" | ".json5" => ("JSON", Configuration, None),
        ".toml" => ("TOML", Configuration, None),
        ".yaml" | ".yml" => ("YAML", Configuration, None),
        ".xml" => ("XML", Configuration, None),
        ".ini" | ".cfg" | ".conf" | ".properties" => (PLAIN_TEXT, Configuration, None),
        _ => (PLAIN_TEXT, Unknown, None),
    };
    FileKind {
        language,
        classification,
        scan,
        extension,
    }
}

/// A piece of a file that one search match is found in. The lines are one-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextUnit {
    pub start_line: i64,
    pub end_line: i64,
    pub end_column: i64,
    pub text: String,
}

/// Cuts a file into units of `UNIT_LINES` lines, or fewer when they pass `MAXIMUM_UNIT_CHARACTERS`. A line longer than a
/// unit is cut into units of its own, so all of it can be found. A unit with only white space is dropped.
pub fn text_units(text: &str) -> Vec<TextUnit> {
    let mut units = Vec::new();
    let mut open: Option<(TextUnit, usize)> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index as i64 + 1;
        let length = line.chars().count();
        if let Some((unit, characters)) = &open
            && (number - unit.start_line >= UNIT_LINES as i64
                || characters + length + 1 > MAXIMUM_UNIT_CHARACTERS)
        {
            units.extend(open.take().map(|(unit, _)| unit));
        }
        if length > MAXIMUM_UNIT_CHARACTERS {
            units.extend(long_line(line, number));
            continue;
        }
        match &mut open {
            Some((unit, characters)) => {
                unit.text.push('\n');
                unit.text.push_str(line);
                unit.end_line = number;
                unit.end_column = length as i64 + 1;
                *characters += length + 1;
            }
            None => {
                open = Some((
                    TextUnit {
                        start_line: number,
                        end_line: number,
                        end_column: length as i64 + 1,
                        text: line.to_string(),
                    },
                    length,
                ));
            }
        }
    }
    units.extend(open.map(|(unit, _)| unit));
    units.retain(|unit| !unit.text.trim().is_empty());
    units
}

fn long_line(line: &str, number: i64) -> Vec<TextUnit> {
    let characters: Vec<char> = line.chars().collect();
    characters
        .chunks(MAXIMUM_UNIT_CHARACTERS)
        .map(|piece| TextUnit {
            start_line: number,
            end_line: number,
            end_column: characters.len() as i64 + 1,
            text: piece.iter().collect(),
        })
        .collect()
}

/// The line of a unit that matches a query best, counted from zero, and its text cut to `MAXIMUM_EXCERPT_CHARACTERS`. The
/// line with the most words of the query wins, and the first of them on a tie.
pub fn locate(unit: &str, query: &str) -> (i64, String) {
    let query = folded(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    // The index splits a word at its punctuation, so a line that has only the parts still counts, for less.
    let parts: Vec<&str> = query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    let mut best = (0, 0, "");
    for (index, line) in unit.lines().enumerate() {
        let text = folded(line);
        let count = |items: &[&str]| items.iter().filter(|item| text.contains(**item)).count();
        let score = count(&words) * (parts.len() + 1) + count(&parts);
        if score > best.0 || (best.2.is_empty() && !line.trim().is_empty()) {
            best = (score, index, line);
        }
    }
    let first = words.iter().chain(&parts).find_map(|word| {
        let lower = best.2.to_lowercase();
        lower.find(word).map(|index| lower[..index].chars().count())
    });
    (best.1 as i64, excerpt(best.2, first.unwrap_or(0)))
}

/// Lower case without accents, as the index compares words.
fn folded(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    DecomposingNormalizer::new_nfd()
        .normalize(text)
        .chars()
        .filter(|character| !('\u{300}'..='\u{36f}').contains(character))
        .collect::<String>()
        .to_lowercase()
}

/// A line without its indentation, cut around the character `at` when it is long.
fn excerpt(line: &str, at: usize) -> String {
    let trimmed = line.trim();
    let characters: Vec<char> = trimmed.chars().collect();
    if characters.len() <= MAXIMUM_EXCERPT_CHARACTERS {
        return trimmed.to_string();
    }
    let indent = line.chars().count() - line.trim_start().chars().count();
    let room = MAXIMUM_EXCERPT_CHARACTERS - 2;
    let start = at
        .saturating_sub(indent + room / 4)
        .min(characters.len() - room);
    let end = (start + room).min(characters.len());
    let mut text: String = characters[start..end].iter().collect();
    if start > 0 {
        text.insert(0, '…');
    }
    if end < characters.len() {
        text.push('…');
    }
    text
}

/// Something a manifest names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFinding {
    pub category: Category,
    pub value: &'static str,
    /// One-based.
    pub line: i64,
}

/// The dependencies worth naming, by the name the manifest gives them.
const NODE_PACKAGES: &[(&str, Category, &str)] = &[
    ("typescript", Category::Typecheck, "TypeScript"),
    ("react", Category::Framework, "React"),
    ("next", Category::Framework, "Next.js"),
    ("vue", Category::Framework, "Vue"),
    ("nuxt", Category::Framework, "Nuxt"),
    ("svelte", Category::Framework, "Svelte"),
    ("@angular/core", Category::Framework, "Angular"),
    ("express", Category::Framework, "Express"),
    ("fastify", Category::Framework, "Fastify"),
    ("@nestjs/core", Category::Framework, "NestJS"),
    ("electron", Category::Runtime, "Electron"),
    ("vite", Category::Bundler, "Vite"),
    ("webpack", Category::Bundler, "webpack"),
    ("esbuild", Category::Bundler, "esbuild"),
    ("rollup", Category::Bundler, "Rollup"),
    ("eslint", Category::Lint, "ESLint"),
    ("prettier", Category::Lint, "Prettier"),
    ("@biomejs/biome", Category::Lint, "Biome"),
    ("jest", Category::Test, "Jest"),
    ("vitest", Category::Test, "Vitest"),
    ("mocha", Category::Test, "Mocha"),
    ("playwright", Category::Test, "Playwright"),
    ("@playwright/test", Category::Test, "Playwright"),
];
const RUST_CRATES: &[(&str, Category, &str)] = &[
    ("tauri", Category::Framework, "Tauri"),
    ("leptos", Category::Framework, "Leptos"),
    ("yew", Category::Framework, "Yew"),
    ("axum", Category::Framework, "Axum"),
    ("actix-web", Category::Framework, "Actix Web"),
    ("rocket", Category::Framework, "Rocket"),
    ("bevy", Category::Framework, "Bevy"),
    ("tokio", Category::Runtime, "Tokio"),
    ("criterion", Category::Test, "Criterion"),
];
const PYTHON_PACKAGES: &[(&str, Category, &str)] = &[
    ("django", Category::Framework, "Django"),
    ("flask", Category::Framework, "Flask"),
    ("fastapi", Category::Framework, "FastAPI"),
    ("pytest", Category::Test, "pytest"),
    ("ruff", Category::Lint, "Ruff"),
    ("mypy", Category::Typecheck, "mypy"),
];

/// Whether `manifest_stack` reads a file with this name.
pub fn is_manifest(path: &str) -> bool {
    matches!(
        path.rsplit('/').next().unwrap_or(path),
        "package.json" | "Cargo.toml" | "pyproject.toml" | "requirements.txt" | "go.mod"
    )
}

/// What a manifest says about the stack of its project. A name is looked for where the manifest declares its
/// dependencies, line by line, except in `package.json`, which must be valid JSON. The result has no repeated value.
pub fn manifest_stack(path: &str, text: &str) -> Vec<StackFinding> {
    let mut findings = match path.rsplit('/').next().unwrap_or(path) {
        "package.json" => package_json(text),
        "Cargo.toml" => {
            let mut found = vec![finding(Category::PackageManager, "Cargo", 1)];
            found.extend(toml_dependencies(text));
            found
        }
        "pyproject.toml" | "requirements.txt" => {
            let mut found = vec![finding(Category::Runtime, "Python", 1)];
            found.extend(python_dependencies(text));
            found
        }
        "go.mod" => vec![finding(Category::Runtime, "Go", 1)],
        _ => Vec::new(),
    };
    let mut seen: Vec<&str> = Vec::new();
    findings.retain(|item| {
        let new = !seen.contains(&item.value);
        seen.push(item.value);
        new
    });
    findings
}

fn finding(category: Category, value: &'static str, line: i64) -> StackFinding {
    StackFinding {
        category,
        value,
        line,
    }
}

fn package_json(text: &str) -> Vec<StackFinding> {
    let Ok(serde_json::Value::Object(manifest)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    let line_of = |needle: &str| {
        let quoted = format!("\"{needle}\"");
        text.lines()
            .position(|line| line.contains(&quoted))
            .map_or(1, |index| index as i64 + 1)
    };
    let mut findings = vec![finding(Category::Runtime, "Node.js", 1)];
    if let Some(manager) = manifest.get("packageManager").and_then(|v| v.as_str()) {
        let name = manager.split('@').next().unwrap_or_default();
        if let Some(value) = ["npm", "pnpm", "yarn", "bun"]
            .into_iter()
            .find(|known| *known == name)
        {
            findings.push(finding(
                Category::PackageManager,
                value,
                line_of("packageManager"),
            ));
        }
    }
    for section in ["dependencies", "devDependencies"] {
        let Some(serde_json::Value::Object(entries)) = manifest.get(section) else {
            continue;
        };
        for (package, category, value) in NODE_PACKAGES {
            if entries.contains_key(*package) {
                findings.push(finding(*category, value, line_of(package)));
            }
        }
    }
    findings
}

/// The dependencies of a `Cargo.toml`: the keys of its dependency tables, and the tables of one dependency.
fn toml_dependencies(text: &str) -> Vec<StackFinding> {
    let mut findings = Vec::new();
    let mut inside = false;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        let name = if let Some(table) = line.strip_prefix('[') {
            let table = table.trim_end_matches(']');
            inside = table.ends_with("dependencies");
            table
                .rsplit_once("dependencies.")
                .map(|(_, name)| name)
                .unwrap_or_default()
        } else if inside {
            line.split(['=', '.', ' ']).next().unwrap_or_default()
        } else {
            continue;
        };
        findings.extend(known(RUST_CRATES, name.trim_matches('"'), index));
    }
    findings
}

/// The packages of a `requirements.txt`, or of the lists and tables of a `pyproject.toml`. A line counts when it starts
/// with the name of a package, after quotes and spaces.
fn python_dependencies(text: &str) -> Vec<StackFinding> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let name = line.trim_start_matches([' ', '\t', '"', '\'']);
            let end = name
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')))
                .unwrap_or(name.len());
            known(PYTHON_PACKAGES, &name[..end].to_ascii_lowercase(), index)
        })
        .collect()
}

fn known(
    table: &[(&str, Category, &'static str)],
    name: &str,
    index: usize,
) -> Option<StackFinding> {
    table
        .iter()
        .find(|(package, _, _)| *package == name)
        .map(|(_, category, value)| finding(*category, value, index as i64 + 1))
}
