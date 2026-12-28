# Architecture

Lume is one desktop process with a webview. The process is privileged; the webview is not.

```text
crates/lume-ui      interface: Leptos, WebAssembly, no privilege
      |  named Tauri commands, JSON contracts of lume-core
crates/lume-app     shell: commands, access checks, provider transport, file changes
      |
      +-- crates/lume-core      contracts, rules and limits; no I/O
      +-- crates/lume-db        SQLite, migrations, backup, recovery, file log
      +-- crates/lume-secrets   encrypted credential vault

crates/lume-native  rollback worker, a separate binary that the shell starts for "Desfazer" on Linux
```

## Boundaries

- **Window to shell.** Every command is declared in `command_names.rs` and granted to the `main` window in
  `capabilities/default.json`; `tests/capabilities.rs` compares the two. A command validates its input and returns a
  `CommandError` with a code and a fixed message.
- **Shell to disk.** `workspace_scope.rs` decides whether a project folder may be used.
  `lume_core::file_change::check_relative_path` decides which files a proposal may name. A file is written only after the
  person approves that change.
- **Shell to network.** `lume_core::ai::network` holds the approved endpoints and the address rules;
  `provider_transport.rs` applies them. OpenRouter is the only provider.
- **Shell to credentials.** The key is resolved in the shell and goes only into the request header.
- **Model output.** It is untrusted text: drawn as Markdown without HTML, and read into proposals and suggestions by
  validators that refuse what does not fit.

## Where things go

| Change | Crate |
| --- | --- |
| A rule, a limit or a contract | `lume-core` |
| A query or a table | `lume-db`, see [database.md](database.md) |
| A command, a provider, a disk or network access | `lume-app` |
| A screen | `lume-ui` |

## Decisions

- [ADR 0001: Rust, Tauri, Leptos and SQLite](adr/0001-rust-tauri-sqlite.md)
- [ADR 0002: encryption of provider credentials](adr/0002-envelope-provider-credentials.md)
