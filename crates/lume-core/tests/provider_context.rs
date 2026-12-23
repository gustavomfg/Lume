//! The rules that decide which project files a provider call may carry. The TypeScript rules are the reference for each
//! case; the one difference (a file named exactly after a sensitive extension) is tested on its own.

use lume_core::ai::context::{
    ContextFile, Exclusion, ProjectFile, budget_bytes, estimate_tokens, is_ignored_relative_path,
    is_inside_project, is_potentially_sensitive_path, prioritize, select, skipped_kind,
};
use lume_core::limits::provider_context as limits;

/// A budget large enough for the cases that do not test the budget.
const BUDGET: u64 = 1024 * 1024;

fn file(path: &str, bytes: u64) -> ContextFile {
    ContextFile {
        relative_path: path.to_string(),
        bytes,
    }
}

#[test]
fn a_path_through_an_ignored_directory_is_ignored_on_any_segment() {
    for path in [
        ".git/config",
        "node_modules/left-pad/index.js",
        "packages/app/dist/bundle.js",
        "src/build/out.js",
        ".nocturne/state.json",
        ".nocturne-rollback-42/snapshot",
        "crates/app/target/debug/app",
        "web/.next/cache.json",
        "services/.venv/lib/site.py",
        "a\\node_modules\\x.js",
    ] {
        assert!(is_ignored_relative_path(path), "{path} is ignored");
    }
}

#[test]
fn a_name_that_only_contains_an_ignored_word_is_not_ignored() {
    for path in [
        "src/main.rs",
        "docs/build-notes.md",
        "crates/outside/lib.rs",
        "release-notes.md",
    ] {
        assert!(!is_ignored_relative_path(path), "{path} is not ignored");
    }
}

#[test]
fn the_fixed_secret_names_are_sensitive_whatever_their_case_or_folder() {
    for path in [
        ".env",
        "config/.env.local",
        "deploy/.env.production",
        "credentials.json",
        "SECRETS.YAML",
        "ops/secrets.yml",
        "app/secrets.json",
    ] {
        assert!(is_potentially_sensitive_path(path), "{path} is sensitive");
    }
}

#[test]
fn a_name_that_contains_secret_credential_or_token_is_sensitive() {
    for path in [
        "secret-notes.md",
        "api_credentials.txt",
        "auth/token.ts",
        "docs/tokens-guide.md",
        "CredentialStore.rs",
    ] {
        assert!(is_potentially_sensitive_path(path), "{path} is sensitive");
    }
}

#[test]
fn a_sensitive_extension_is_sensitive_including_a_file_named_after_it() {
    for path in [
        "server.key",
        "cert.PEM",
        "a/b.p12",
        "keystore.pfx",
        "root.crt",
        "root.cer",
        "x.pem",
    ] {
        assert!(is_potentially_sensitive_path(path), "{path} is sensitive");
    }
    // The divergence from the TypeScript rule: a file named exactly after an extension is sensitive here.
    assert!(is_potentially_sensitive_path(".pem"));
    assert!(is_potentially_sensitive_path(".key"));
}

#[test]
fn ordinary_source_and_text_files_are_not_sensitive() {
    for path in [
        "src/main.rs",
        "README.md",
        "keyboard.rs",
        "docs/keys-overview.md",
        "package.json",
        ".gitignore",
    ] {
        assert!(
            !is_potentially_sensitive_path(path),
            "{path} is not sensitive"
        );
    }
}

#[test]
fn a_backslash_path_is_read_as_its_slash_form() {
    assert!(is_potentially_sensitive_path("config\\.env"));
    assert!(is_ignored_relative_path("src\\node_modules\\x.js"));
}

#[test]
fn a_path_must_name_a_place_inside_the_project() {
    assert!(is_inside_project("src/main.rs"));
    for path in [
        "",
        "/etc/passwd",
        "../secret.txt",
        "src/../../x",
        "C:/Users/x",
        "src//x",
        "a\\..\\b",
    ] {
        assert!(!is_inside_project(path), "{path:?} is outside the project");
    }
}

#[test]
fn a_selection_keeps_the_order_and_excludes_each_file_with_its_reason() {
    let selection = select(
        &[
            file("src/main.rs", 1_000),
            file(".env", 10),
            file("node_modules/x.js", 10),
            file("../outside.txt", 10),
            file("docs/readme.md", 500),
        ],
        BUDGET,
    );

    assert_eq!(selection.included, vec!["src/main.rs", "docs/readme.md"]);
    assert_eq!(selection.bytes, 1_500);
    assert_eq!(
        selection.excluded,
        vec![
            (".env".to_string(), Exclusion::Sensitive),
            ("node_modules/x.js".to_string(), Exclusion::Ignored),
            ("../outside.txt".to_string(), Exclusion::OutsideProject),
        ]
    );
}

#[test]
fn a_sensitive_file_is_never_included_whatever_its_size() {
    let selection = select(&[file("credentials.json", 1)], BUDGET);
    assert!(selection.included.is_empty());
    assert_eq!(
        selection.excluded,
        vec![("credentials.json".to_string(), Exclusion::Sensitive)]
    );
}

#[test]
fn a_file_over_the_per_file_cap_is_excluded_and_does_not_use_the_budget() {
    let too_large = limits::MAXIMUM_FILE_BYTES + 1;
    let selection = select(&[file("big.rs", too_large), file("small.rs", 100)], BUDGET);

    assert_eq!(
        selection.excluded,
        vec![("big.rs".to_string(), Exclusion::TooLarge)]
    );
    assert_eq!(selection.included, vec!["small.rs"]);
    assert_eq!(selection.bytes, 100);
}

#[test]
fn the_selection_never_passes_the_budget_and_fills_it_with_later_smaller_files() {
    let cap = limits::MAXIMUM_FILE_BYTES;
    let budget = 3 * cap - 10;
    let files = vec![
        file("a.rs", cap),
        file("b.rs", cap),
        file("c.rs", cap),
        file("e.rs", cap - 15),
        file("f.rs", 5),
    ];
    let selection = select(&files, budget);

    // c.rs needs ten bytes more than what is left; e.rs fits, and the five bytes left take f.rs.
    assert!(selection.bytes <= budget);
    assert_eq!(selection.included, vec!["a.rs", "b.rs", "e.rs", "f.rs"]);
    assert_eq!(selection.bytes, budget);
    assert_eq!(
        selection.excluded,
        vec![("c.rs".to_string(), Exclusion::OverBudget)],
    );
}

#[test]
fn the_budget_follows_the_model_context_and_never_passes_two_mebibytes() {
    // 60% of the context, at four bytes per token.
    assert_eq!(budget_bytes(Some(100_000), 0), 240_000);
    assert_eq!(budget_bytes(Some(8_000), 0), 19_200);
    // An unknown model is taken as 32k tokens.
    assert_eq!(budget_bytes(None, 0), 32_000 * 60 * 4 / 100);
    assert_eq!(budget_bytes(Some(0), 0), budget_bytes(None, 0));
    // The tree is paid from the same share.
    assert_eq!(budget_bytes(Some(100_000), 40_000), 200_000);
    assert_eq!(budget_bytes(Some(1_000), 1_000_000), 0);
    // A model of a million tokens, or more, stops at the absolute cap.
    assert_eq!(budget_bytes(Some(1_000_000), 0), 2 * 1024 * 1024);
    assert_eq!(
        budget_bytes(Some(u64::MAX), 0),
        limits::MAXIMUM_REQUEST_CONTEXT_BYTES
    );
    assert_eq!(
        budget_bytes(Some(10_000_000), 100),
        limits::MAXIMUM_REQUEST_CONTEXT_BYTES - 100
    );

    // A selection under the budget of a small model stays under it, whatever the files.
    let files: Vec<ContextFile> = (0..200)
        .map(|index| file(&format!("src/f{index}.rs"), 4_000))
        .collect();
    let small = select(&files, budget_bytes(Some(8_000), 0));
    assert!(small.bytes <= 19_200);
    assert_eq!(small.included.len(), 4);
    let huge = select(&files, budget_bytes(Some(10_000_000), 0));
    assert!(huge.bytes <= limits::MAXIMUM_REQUEST_CONTEXT_BYTES);
    assert_eq!(estimate_tokens(4_001), 1_001);
}

#[test]
fn generated_and_binary_files_are_recognized_by_name() {
    for path in [
        "Cargo.lock",
        "web/package-lock.json",
        "yarn.lock",
        "dist.min.js",
        "app.js.map",
        "api.pb.go",
        "x.generated.ts",
    ] {
        assert_eq!(skipped_kind(path), Some(Exclusion::Generated), "{path}");
    }
    for path in [
        "logo.png",
        "font.woff2",
        "lib.so",
        "data.sqlite",
        "doc.pdf",
        "icon.svg",
    ] {
        assert_eq!(skipped_kind(path), Some(Exclusion::Binary), "{path}");
    }
    for path in [
        "src/main.rs",
        "README.md",
        "Cargo.toml",
        "index.html",
        "styles.css",
    ] {
        assert_eq!(skipped_kind(path), None, "{path}");
    }
    let selection = select(
        &[
            file("logo.png", 10),
            file("vendor/x.go", 10),
            file("ok.rs", 10),
        ],
        BUDGET,
    );
    assert_eq!(selection.included, vec!["ok.rs"]);
    assert_eq!(
        selection.excluded,
        vec![
            ("logo.png".to_string(), Exclusion::Binary),
            ("vendor/x.go".to_string(), Exclusion::Ignored),
        ]
    );
}

fn project(path: &str, bytes: u64, modified: u64) -> ProjectFile {
    ProjectFile {
        path: path.to_string(),
        bytes,
        modified,
    }
}

#[test]
fn the_automatic_order_is_manifests_entry_points_named_recent_then_smallest() {
    let mut files = vec![
        project("src/zeta.rs", 50, 0),
        project("src/alpha.rs", 900, 0),
        project("src/beta.rs", 10, 0),
        project("src/handler.rs", 700, 0),
        project("src/recent.rs", 800, 5_000),
        project("src/main.rs", 300, 0),
        project("crates/app/Cargo.toml", 100, 0),
        project("Cargo.toml", 200, 0),
        project("README.md", 400, 0),
    ];
    files.reverse();
    let order: Vec<String> = prioritize(&files, "Por que o handler.rs falha?")
        .into_iter()
        .map(|file| file.relative_path)
        .collect();
    assert_eq!(
        order,
        vec![
            "Cargo.toml",
            "README.md",
            "crates/app/Cargo.toml",
            "src/main.rs",
            "src/handler.rs",
            "src/recent.rs",
            "src/beta.rs",
            "src/zeta.rs",
            "src/alpha.rs",
        ]
    );
    // A name inside another word is not a citation, and without a question nothing is raised for it.
    let plain: Vec<String> = prioritize(&files, "o myhandler.rsx")
        .into_iter()
        .map(|file| file.relative_path)
        .collect();
    assert_eq!(plain[4], "src/recent.rs");
}

#[test]
fn only_the_most_recent_files_are_raised() {
    let mut files: Vec<ProjectFile> = (0..(limits::RECENT_FILES as u64 + 5))
        .map(|index| project(&format!("src/f{index:02}.rs"), 1_000 - index, 10 + index))
        .collect();
    files.push(project("src/tiny.rs", 1, 0));
    let order = prioritize(&files, "");
    assert_eq!(
        order[0].relative_path,
        format!("src/f{:02}.rs", limits::RECENT_FILES + 4)
    );
    assert_eq!(order[limits::RECENT_FILES].relative_path, "src/tiny.rs");
}

#[test]
fn the_exclusion_codes_are_stable() {
    let codes = [
        Exclusion::OutsideProject,
        Exclusion::Ignored,
        Exclusion::Sensitive,
        Exclusion::TooLarge,
        Exclusion::OverBudget,
        Exclusion::Generated,
        Exclusion::Binary,
        Exclusion::NotText,
    ]
    .map(|reason| reason.code());
    assert_eq!(
        codes,
        [
            "outside-project",
            "ignored",
            "sensitive",
            "too-large",
            "over-budget",
            "generated",
            "binary",
            "not-text"
        ]
    );
}

#[test]
fn the_caps_are_the_documented_values() {
    assert_eq!(limits::MAXIMUM_REQUEST_CONTEXT_BYTES, 2 * 1024 * 1024);
    assert_eq!(limits::MAXIMUM_FILE_BYTES, 64 * 1024);
    assert_eq!(limits::DEFAULT_MODEL_CONTEXT_TOKENS, 32_000);
    assert_eq!(limits::FILES_SHARE_PERCENT, 60);
}
