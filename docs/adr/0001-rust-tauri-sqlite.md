# ADR 0001: Rust, Tauri, Leptos and SQLite

- **Status:** Accepted.

## Context

Lume is a local desktop application that reads a project, keeps its history and talks to an AI provider with a key the
person owns. It needs a small privileged part that can be reviewed, an interface that holds no privilege, and local data
that survives a crash. It must not depend on an AI vendor.

## Decision

- **Shell:** Tauri 2, in Rust. It is the only part that reads the disk, opens the network or touches a credential.
- **Interface:** Leptos, client-side rendered and compiled to WebAssembly. It calls named commands and nothing else.
- **Persistence:** SQLite through `rusqlite`, with the library compiled in.
- **Contracts:** one crate without I/O (`lume-core`) that both the shell and the interface compile, so a contract cannot
  differ between the two sides.
- **Credentials:** an encrypted vault, decided in [ADR 0002](0002-envelope-provider-credentials.md).

Platform floors: Windows 10 (x64), macOS 10.15 and Ubuntu 22.04 with WebKitGTK 4.1
([compatibility](../compatibility.md)).

## Consequences

- The window uses the webview of the system, so three engines draw the interface. CI checks it in Chromium only.
- Tauri embeds the interface in the binary. The proof that an installed binary is the project's is a signature; the
  installers have none from the operating system yet.
- Node.js runs the launcher and the browser checks. It is not part of the product.

## Open

- Who holds the private key of the updater, and the operating-system certificates.
