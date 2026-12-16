//! The path rules of the project tree and of the files read for a call: no link followed, ignored folders skipped,
//! sensitive files blocked and never read.

mod common;

use std::fs;

use std::collections::BTreeMap;

use noct_app::bootstrap;
use noct_app::consent;
use noct_app::context_files::{Sizing, gather, plan, read_project_text, walk};
use noct_core::ai::consent::{CONSENT_VERSION, ProjectConsentRequest};

#[test]
fn the_tree_skips_ignored_folders_and_links_and_blocks_sensitive_files() {
    let folder = common::Scratch::new("context-tree");
    let root = folder.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("node_modules/x")).unwrap();
    fs::write(root.join("src/lib.rs"), "fn a() {}\n").unwrap();
    fs::write(root.join("node_modules/x/i.js"), "x").unwrap();
    fs::write(root.join(".env"), "KEY=1").unwrap();
    fs::write(root.join("README.md"), "# r\n").unwrap();
    #[cfg(unix)]
    {
        let outside = common::Scratch::new("context-outside");
        fs::write(outside.path().join("secret.txt"), "fora").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), root.join("src/fora.txt"))
            .unwrap();
        assert_eq!(read_project_text(root, "src/fora.txt"), None);
        assert_eq!(read_project_text(root, "link/secret.txt"), None);
    }
    let walked = walk(root).expect("the tree is read");
    assert!(!walked.truncated);
    let paths: Vec<(&str, bool)> = walked
        .entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.blocked))
        .collect();
    assert_eq!(
        paths,
        [(".env", true), ("README.md", false), ("src/lib.rs", false)]
    );
    assert_eq!(read_project_text(root, ".env"), None);
    assert_eq!(read_project_text(root, "../x"), None);
    assert_eq!(
        read_project_text(root, "src/lib.rs").as_deref(),
        Some("fn a() {}\n")
    );
}

/// A project with code in folders, a `.gitignore`, sensitive files, dependencies, generated and binary files.
fn sample_project(root: &std::path::Path) {
    for folder in [
        "src/api",
        "node_modules/pkg",
        "secretos",
        "logs",
        "assets",
        "web",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::write(
        root.join(".gitignore"),
        "/secretos/\n*.log\nlocal-notes.md\n",
    )
    .unwrap();
    fs::write(root.join("web/.gitignore"), "draft.js\n").unwrap();
    fs::write(root.join("README.md"), "# projeto\n").unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    fs::write(root.join("Cargo.lock"), "# gerado\n").unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("src/api/handler.rs"), "pub fn handle() {}\n").unwrap();
    fs::write(root.join("src/api/big.rs"), "x".repeat(70 * 1024)).unwrap();
    fs::write(root.join("web/app.min.js"), "a").unwrap();
    fs::write(root.join("web/draft.js"), "rascunho").unwrap();
    fs::write(root.join("web/ok.js"), "ok").unwrap();
    fs::write(root.join("assets/logo.png"), [0_u8, 159, 146, 150]).unwrap();
    fs::write(root.join("node_modules/pkg/index.js"), "dep").unwrap();
    fs::write(root.join("secretos/plano.txt"), "ignorado pelo git").unwrap();
    fs::write(root.join("logs/run.log"), "log").unwrap();
    fs::write(root.join("local-notes.md"), "nota").unwrap();
    fs::write(root.join(".env"), "API_KEY=1").unwrap();
    fs::write(root.join("src/api/token_store.rs"), "sensitive by name").unwrap();
    fs::write(root.join("server.pem"), "-----BEGIN").unwrap();
}

#[test]
fn the_automatic_context_walks_folders_and_never_takes_sensitive_or_gitignored_files() {
    let folder = common::Scratch::new("context-auto");
    let root = folder.path();
    sample_project(root);
    let walked = walk(root).expect("the tree is read");
    let listed: Vec<&str> = walked
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    for hidden in [
        "secretos/plano.txt",
        "logs/run.log",
        "local-notes.md",
        "web/draft.js",
        "node_modules/pkg/index.js",
    ] {
        assert!(!listed.contains(&hidden), "{hidden} is not even listed");
    }
    assert!(
        walked.ignored >= 4,
        "the ignored entries are counted: {}",
        walked.ignored
    );

    let plan = plan(&walked, None, "", Sizing::default());
    for sensitive in [".env", "src/api/token_store.rs", "server.pem"] {
        assert!(
            !plan.included.iter().any(|path| path == sensitive),
            "{sensitive} never goes"
        );
        assert!(
            plan.left_out
                .iter()
                .any(|left| left.path == sensitive && left.reason == "sensitive"),
            "{sensitive} is listed as sensitive"
        );
    }
    assert_eq!(
        plan.included[..3],
        ["Cargo.toml", "README.md", "src/main.rs"],
        "manifests, then entry points"
    );
    // The rest follows by time of change, which the test does not control, so only the set is checked.
    let mut rest = plan.included[3..].to_vec();
    rest.sort();
    assert_eq!(
        rest,
        vec![
            ".gitignore",
            "src/api/handler.rs",
            "web/.gitignore",
            "web/ok.js"
        ],
        "the files inside the folders go too"
    );
    let reason = |path: &str| {
        plan.left_out
            .iter()
            .find(|left| left.path == path)
            .map(|left| left.reason)
    };
    assert_eq!(reason("Cargo.lock"), Some("generated"));
    assert_eq!(reason("web/app.min.js"), Some("generated"));
    assert_eq!(reason("assets/logo.png"), Some("binary"));
    assert_eq!(reason("src/api/big.rs"), Some("too-large"));
    assert_eq!(plan.exclusions.sensitive, 3);
    assert_eq!(plan.exclusions.too_large, 1);

    // The files sent are the plan's, read as text; the tree never names what the rules hide.
    let scratch = common::Scratch::new("context-auto-store");
    let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
    let workspace = root.to_string_lossy().into_owned();
    let store = persistence.store.lock().unwrap();
    store.workspaces().touch(&workspace).unwrap();
    let gathered = gather(&store, &[], &workspace, "", Sizing::default()).expect("gathered");
    assert_eq!(gathered.sent_paths(), plan.included);
    for hidden in [
        ".env",
        "secretos/",
        "draft.js",
        "token_store",
        "server.pem",
        "run.log",
        "node_modules",
    ] {
        assert!(
            !gathered.tree.contains(hidden),
            "{hidden} is not in the tree"
        );
        assert!(
            gathered
                .files
                .iter()
                .all(|(path, _)| !path.contains(hidden)),
            "{hidden} is not a file sent"
        );
    }
    // The content of what the rules hide never travels; the `.gitignore` itself may name it.
    for content in [
        "API_KEY",
        "ignorado pelo git",
        "rascunho",
        "sensitive by name",
        "BEGIN",
        "dep",
    ] {
        assert!(
            gathered
                .files
                .iter()
                .all(|(_, text)| !text.contains(content)),
            "{content} is not in a file sent"
        );
    }
}

#[test]
fn the_question_raises_the_files_it_names_and_the_budget_follows_the_model() {
    let folder = common::Scratch::new("context-budget");
    let root = folder.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("README.md"), "# r\n").unwrap();
    for index in 0..40 {
        fs::write(
            root.join(format!("src/m{index:02}.rs")),
            "y".repeat(10 * 1024),
        )
        .unwrap();
    }
    fs::write(root.join("src/target_file.rs"), "z".repeat(30 * 1024)).unwrap();
    let walked = walk(root).expect("the tree is read");

    let small = Sizing::of(&["x/small".to_string()], None, 1);
    assert_eq!(small.model_tokens, 32_000, "an unknown model counts as 32k");
    assert!(!small.known);
    let plan_small = plan(&walked, None, "veja src/target_file.rs", small);
    assert_eq!(plan_small.included[0], "README.md");
    assert_eq!(
        plan_small.included[1], "src/target_file.rs",
        "the named file comes right after the README"
    );
    assert!(plan_small.bytes <= 32_000 * 60 * 4 / 100);
    assert!(plan_small.tokens <= plan_small.budget_tokens + plan_small.tree_tokens);
    assert!(plan_small.exclusions.over_budget > 0);

    let catalog = vec![noct_core::ai::catalog::CatalogModel {
        id: "x/huge".to_string(),
        name: "Huge".to_string(),
        context_length: Some(2_000_000),
        free: false,
    }];
    let huge = Sizing::of(&["x/huge".to_string()], Some(&catalog), 3);
    assert!(huge.known);
    assert_eq!(huge.agents, 3);
    let plan_huge = plan(&walked, None, "", huge);
    assert_eq!(
        plan_huge.included.len(),
        42,
        "everything fits a large model"
    );
    assert!(plan_huge.bytes <= 2 * 1024 * 1024);
    assert_eq!(plan_huge.agents, 3);
}

#[test]
fn a_consent_to_an_earlier_version_asks_again() {
    let scratch = common::Scratch::new("consent-version");
    let persistence = bootstrap::open(&scratch.path().join("data")).expect("the shell opens");
    let project = scratch.path().join("p");
    fs::create_dir_all(&project).unwrap();
    let workspace = project.to_string_lossy().into_owned();
    {
        let store = persistence.store.lock().unwrap();
        store.workspaces().touch(&workspace).unwrap();
        store
            .settings()
            .set(&BTreeMap::from([(
                format!("{}{workspace}", consent::CONSENT_PREFIX),
                "openrouter-v2".to_string(),
            )]))
            .unwrap();
        assert!(
            !consent::is_granted(&store, &workspace).unwrap(),
            "version 2 no longer counts"
        );
    }
    let request = || ProjectConsentRequest {
        workspace: workspace.clone(),
    };
    assert!(
        consent::grant(&persistence.store, request())
            .unwrap()
            .granted
    );
    let store = persistence.store.lock().unwrap();
    assert!(consent::is_granted(&store, &workspace).unwrap());
    assert_eq!(
        store
            .settings()
            .value(&format!("{}{workspace}", consent::CONSENT_PREFIX))
            .unwrap()
            .as_deref(),
        Some(CONSENT_VERSION)
    );
}
