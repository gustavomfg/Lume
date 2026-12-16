//! Which project files may be sent to a provider as context, and how much of them. Port of the path rules of
//! `electron/semantic-index/SemanticPrivacyPolicy.ts` (`isPotentiallySensitivePath`) and of the ignored directories of
//! `electron/workspaces/WorkspacePathPolicy.ts`.
//!
//! One deliberate difference from the TypeScript rules, recorded in `docs/status.md`: a file whose whole name is a
//! sensitive extension, such as `.pem`, is sensitive here. The TypeScript check reads such a name as a dotfile with no
//! extension and lets it through.
//!
//! The rules do no I/O. The app layer lists the candidates and reads only the files that `select` includes.
//!
//! The budget follows the model: the files and the tree may take `FILES_SHARE_PERCENT` of the model's context, estimated
//! at `BYTES_PER_TOKEN` bytes per token, and never more than `MAXIMUM_REQUEST_CONTEXT_BYTES`. Without a choice of files,
//! the candidates are every file of the project that may be sent, in the order of `prioritize`.

use crate::limits::provider_context as limits;

/// Directory names that are never sent. A match on any segment of the path excludes the file, as in the TypeScript rule.
pub const IGNORED_DIRECTORIES: &[&str] = &[
    ".git",
    "node_modules",
    "dist",
    "release",
    "out",
    "coverage",
    ".nocturne",
    ".next",
    ".turbo",
    ".cache",
    ".parcel-cache",
    ".pytest_cache",
    ".venv",
    "venv",
    "target",
    "build",
    "vendor",
    "bower_components",
    "__pycache__",
    ".mypy_cache",
    ".tox",
    ".gradle",
    ".dart_tool",
    ".svelte-kit",
    ".nuxt",
    ".output",
    "Pods",
];

/// Extensions of files that are not text worth sending: images, media, fonts, archives, compiled code, documents.
const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "icns", "tif", "tiff", "svg", "psd", "avif",
    "heic", "mp3", "wav", "ogg", "flac", "mp4", "mov", "avi", "mkv", "webm", "woff", "woff2",
    "ttf", "otf", "eot", "zip", "gz", "tgz", "bz2", "xz", "7z", "rar", "tar", "jar", "war",
    "class", "exe", "dll", "so", "dylib", "a", "o", "obj", "lib", "bin", "wasm", "pdf", "doc",
    "docx", "xls", "xlsx", "ppt", "pptx", "sqlite", "sqlite3", "db", "pyc", "pyo", "rlib", "pdb",
    "dmg", "iso", "apk", "ipa",
];

/// Lock files: generated, usually large, and repeated by the manifests that are sent.
const LOCK_FILES: &[&str] = &[
    "cargo.lock",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lockb",
    "poetry.lock",
    "pipfile.lock",
    "gemfile.lock",
    "composer.lock",
    "go.sum",
    "flake.lock",
    "packages.lock.json",
    "podfile.lock",
    "pubspec.lock",
    "mix.lock",
    "uv.lock",
];

/// Manifests and the README: the first files of the automatic order.
const MANIFESTS: &[&str] = &[
    "cargo.toml",
    "package.json",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "requirements.txt",
    "go.mod",
    "gemfile",
    "composer.json",
    "cmakelists.txt",
    "makefile",
    "deno.json",
    "tsconfig.json",
    "pubspec.yaml",
    "package.swift",
    "mix.exs",
    "build.sbt",
    "rust-toolchain.toml",
];

/// Names of entry points: the second tier of the automatic order.
const ENTRY_POINTS: &[&str] = &[
    "main.rs",
    "lib.rs",
    "main.py",
    "__main__.py",
    "app.py",
    "manage.py",
    "index.js",
    "index.ts",
    "index.jsx",
    "index.tsx",
    "index.mjs",
    "main.js",
    "main.ts",
    "main.tsx",
    "server.js",
    "server.ts",
    "app.js",
    "app.ts",
    "app.tsx",
    "app.jsx",
    "app.vue",
    "main.go",
    "main.java",
    "application.java",
    "program.cs",
    "main.c",
    "main.cpp",
    "main.kt",
    "main.dart",
    "main.swift",
    "main.rb",
    "index.php",
];

const IGNORED_PREFIX: &str = ".nocturne-rollback-";

const SENSITIVE_NAMES: &[&str] = &[
    ".env",
    ".env.local",
    ".env.development",
    ".env.production",
    "credentials.json",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
];

const SENSITIVE_PARTS: &[&str] = &["secret", "credential", "token"];

const SENSITIVE_EXTENSIONS: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".crt", ".cer"];

/// Whether any segment of the relative path is an ignored directory.
pub fn is_ignored_relative_path(relative: &str) -> bool {
    normalize(relative).split('/').any(|segment| {
        IGNORED_DIRECTORIES.contains(&segment) || segment.starts_with(IGNORED_PREFIX)
    })
}

/// Whether the file's content must not leave the machine. The check is on the lowercase base name: a fixed name, a part
/// of the name, or a sensitive extension.
pub fn is_potentially_sensitive_path(relative: &str) -> bool {
    let normalized = normalize(relative);
    let base = normalized
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    SENSITIVE_NAMES.contains(&base.as_str())
        || SENSITIVE_PARTS.iter().any(|part| base.contains(part))
        || SENSITIVE_EXTENSIONS
            .iter()
            .any(|extension| base.ends_with(extension))
}

/// Whether the path names a place inside the project: relative, with no `..` segment and no empty segment.
pub fn is_inside_project(relative: &str) -> bool {
    let normalized = normalize(relative);
    !normalized.is_empty()
        && !normalized.starts_with('/')
        && !normalized.contains(':')
        && normalized
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "..")
}

fn normalize(relative: &str) -> String {
    relative.replace('\\', "/")
}

/// A file the caller lists as a candidate for the context, with its size in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFile {
    pub relative_path: String,
    pub bytes: u64,
}

/// Why a candidate is not sent. The codes are stable, and they name no content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exclusion {
    OutsideProject,
    Ignored,
    Sensitive,
    TooLarge,
    OverBudget,
    /// A lock file, a minified file, a source map or a generated file.
    Generated,
    /// An image, a font, an archive, a compiled or another binary file, by its extension.
    Binary,
    /// The file could not be read as UTF-8 text when it was read.
    NotText,
}

impl Exclusion {
    pub fn code(self) -> &'static str {
        match self {
            Self::OutsideProject => "outside-project",
            Self::Ignored => "ignored",
            Self::Sensitive => "sensitive",
            Self::TooLarge => "too-large",
            Self::OverBudget => "over-budget",
            Self::Generated => "generated",
            Self::Binary => "binary",
            Self::NotText => "not-text",
        }
    }
}

/// The files that will be sent, in the order given, and the ones that will not, with the reason of each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub included: Vec<String>,
    pub excluded: Vec<(String, Exclusion)>,
    pub bytes: u64,
}

/// The bytes the files may take for a model with `model_tokens` of context (the default when unknown), after the tree's
/// `tree_bytes`: `FILES_SHARE_PERCENT` of the context at `BYTES_PER_TOKEN`, minus the tree, within the absolute cap.
pub fn budget_bytes(model_tokens: Option<u64>, tree_bytes: u64) -> u64 {
    let tokens = model_tokens
        .filter(|tokens| *tokens > 0)
        .unwrap_or(limits::DEFAULT_MODEL_CONTEXT_TOKENS);
    let share = tokens
        .saturating_mul(limits::FILES_SHARE_PERCENT)
        .saturating_mul(limits::BYTES_PER_TOKEN)
        / 100;
    share
        .min(limits::MAXIMUM_REQUEST_CONTEXT_BYTES)
        .saturating_sub(tree_bytes)
}

/// The estimate of tokens for a number of bytes, rounded up.
pub fn estimate_tokens(bytes: u64) -> u64 {
    bytes.div_ceil(limits::BYTES_PER_TOKEN)
}

/// Why the automatic context skips a file that may be sent: a generated file or a binary one, by its name. A person's own
/// choice may still name a generated file; a binary one is skipped in both.
pub fn skipped_kind(relative: &str) -> Option<Exclusion> {
    let base = base_name(relative);
    let extension = base
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or("");
    if !extension.is_empty() && BINARY_EXTENSIONS.contains(&extension) {
        return Some(Exclusion::Binary);
    }
    if LOCK_FILES.contains(&base.as_str())
        || base.ends_with(".lock")
        || base.ends_with(".min.js")
        || base.ends_with(".min.css")
        || base.ends_with(".map")
        || base.ends_with(".min.mjs")
        || base.ends_with(".bundle.js")
        || base.contains(".generated.")
        || base.ends_with(".pb.go")
        || base.ends_with("_pb2.py")
        || base.ends_with(".g.dart")
        || base.ends_with(".designer.cs")
    {
        return Some(Exclusion::Generated);
    }
    None
}

fn base_name(relative: &str) -> String {
    normalize(relative)
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// A file of the project for the automatic order: its path, size and time of last change (seconds, 0 when unknown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: String,
    pub bytes: u64,
    pub modified: u64,
}

/// The automatic order of the candidates: the README and the manifests, then the entry points, then the files the
/// question names, then the `RECENT_FILES` most recently changed, then the rest from the smallest. Within the first three
/// tiers a shallower path comes first. The order is the same for the same files and question.
pub fn prioritize(files: &[ProjectFile], question: &str) -> Vec<ContextFile> {
    let question = question.to_lowercase();
    let depth = |path: &str| path.matches('/').count();
    let mut tiers: [Vec<&ProjectFile>; 4] = Default::default();
    let mut rest: Vec<&ProjectFile> = Vec::new();
    for file in files {
        let base = base_name(&file.path);
        let tier = if base.starts_with("readme")
            || MANIFESTS.contains(&base.as_str())
            || base.ends_with(".csproj")
        {
            Some(0)
        } else if ENTRY_POINTS.contains(&base.as_str()) {
            Some(1)
        } else if is_named_in(&question, &file.path, &base) {
            Some(2)
        } else {
            None
        };
        match tier {
            Some(tier) => tiers[tier].push(file),
            None => rest.push(file),
        }
    }
    for tier in tiers.iter_mut().take(3) {
        tier.sort_by(|left, right| {
            depth(&left.path)
                .cmp(&depth(&right.path))
                .then(left.path.cmp(&right.path))
        });
    }
    rest.sort_by(|left, right| {
        right
            .modified
            .cmp(&left.modified)
            .then(left.path.cmp(&right.path))
    });
    let recent_count = rest
        .iter()
        .take(limits::RECENT_FILES)
        .filter(|file| file.modified > 0)
        .count();
    let mut remaining = rest.split_off(recent_count);
    tiers[3] = rest;
    remaining.sort_by(|left, right| {
        left.bytes
            .cmp(&right.bytes)
            .then(left.path.cmp(&right.path))
    });
    tiers
        .iter()
        .flatten()
        .chain(remaining.iter())
        .map(|file| ContextFile {
            relative_path: file.path.clone(),
            bytes: file.bytes,
        })
        .collect()
}

/// Whether the question names the file: its whole path, or its name with an extension as a word of its own.
fn is_named_in(question: &str, path: &str, base: &str) -> bool {
    if question.is_empty() {
        return false;
    }
    if question.contains(&path.to_lowercase()) {
        return true;
    }
    if base.len() < 3 || !base.contains('.') {
        return false;
    }
    question.match_indices(base).any(|(start, _)| {
        let before = question[..start].chars().next_back();
        let after = question[start + base.len()..].chars().next();
        let boundary = |character: Option<char>| {
            character.is_none_or(|value| {
                !(value.is_alphanumeric() || value == '_' || value == '-' || value == '.')
            })
        };
        boundary(before) && boundary(after)
    })
}

/// Selects the files for the context within `budget` bytes. The order of the candidates is kept, so the caller decides
/// which files come first. A file that is outside the project, ignored, sensitive, binary, or larger than one file may
/// be is excluded and does not count against the budget. A file that does not fit what is left of the budget is excluded
/// as over budget, and the later, smaller files may still fit.
pub fn select(candidates: &[ContextFile], budget: u64) -> Selection {
    let mut selection = Selection::default();
    for candidate in candidates {
        let path = candidate.relative_path.clone();
        let exclusion = if !is_inside_project(&path) {
            Some(Exclusion::OutsideProject)
        } else if is_ignored_relative_path(&path) {
            Some(Exclusion::Ignored)
        } else if is_potentially_sensitive_path(&path) {
            Some(Exclusion::Sensitive)
        } else if skipped_kind(&path) == Some(Exclusion::Binary) {
            Some(Exclusion::Binary)
        } else if candidate.bytes > limits::MAXIMUM_FILE_BYTES {
            Some(Exclusion::TooLarge)
        } else if selection.bytes + candidate.bytes > budget {
            Some(Exclusion::OverBudget)
        } else {
            None
        };
        match exclusion {
            Some(reason) => selection.excluded.push((path, reason)),
            None => {
                selection.bytes += candidate.bytes;
                selection.included.push(path);
            }
        }
    }
    selection
}

/// Whether a project file may be sent: inside the project, not ignored and not sensitive. The window shows the others as
/// blocked, and a saved selection may not name them.
pub fn is_sendable_path(relative: &str) -> bool {
    is_inside_project(relative)
        && !is_ignored_relative_path(relative)
        && !is_potentially_sensitive_path(relative)
}

/// One entry of the project tree: a file with its size. No content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    pub bytes: u64,
}

/// The tree as a call carries it: one line per sendable file, `path (N B)`, at most `MAXIMUM_TREE_ENTRIES` lines.
pub fn tree_text(entries: &[TreeEntry]) -> String {
    let mut text = String::new();
    for entry in entries
        .iter()
        .filter(|entry| is_sendable_path(&entry.path))
        .take(limits::MAXIMUM_TREE_ENTRIES)
    {
        text.push_str(&format!("{} ({} B)\n", entry.path, entry.bytes));
    }
    text
}

/// The text of a file with its line numbers, `   12| line`, so the model can name the lines it cites.
pub fn numbered(text: &str) -> String {
    let mut numbered = String::with_capacity(text.len() + text.len() / 8);
    for (index, line) in text.lines().enumerate() {
        numbered.push_str(&format!("{:>5}| {line}\n", index + 1));
    }
    numbered
}
