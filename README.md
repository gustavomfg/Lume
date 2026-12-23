# Lume

[Português do Brasil](README.pt-BR.md)

Lume is a local desktop engineering workspace. It coordinates you, an AI provider you choose, and the state of a real
software project. You ask; the assistant explains and proposes; nothing is written to your project until you approve it.

It is free software (see [LICENSE](LICENSE)), it needs no vendor account beyond your own provider key, and it is a beta.

## What it does

- **Revisar.** Ask about a project. Up to three agents answer, each with its own instruction and model. Answers are drawn as
  Markdown without HTML. Concrete problems are kept in Sugestões, with the evidence the shell found on disk.
- **Construir and Documentar.** An answer can propose file changes. Each one waits until you approve it, and an applied
  change can be undone. Documentar accepts Markdown files only.
- **Ajustes.** The provider key, each project's permission and model, the agents, the theme.

What leaves your machine: with your consent per project, the names and sizes of its files and the text of the files chosen
as context go to OpenRouter with your question. Files that look sensitive and files your `.gitignore` excludes are never
sent. The interface shows the plan before you ask.

What it does not do yet: other providers or local models, commands or tools run by the assistant, listing the saved
conversations, and updating itself.

## Install

> **The installers are not signed by the operating system.** Windows and macOS warn before the first start. Check the SHA256
> of the file first: it is the only proof that the file is the one the project built.

The files come from the [releases page](https://github.com/gustavomfg/Lume/releases) or from a run of the
`build-installers` workflow. The published 0.1.0 has files and an application under an earlier name; the names below apply
from the next version on.

```bash
sha256sum --ignore-missing -c SHA256SUMS      # Linux
shasum -a 256 --ignore-missing -c SHA256SUMS  # macOS
```

```powershell
Get-FileHash .\Lume_<version>_x64-setup.exe -Algorithm SHA256   # Windows: compare with SHA256SUMS
```

| System | File | How |
| --- | --- | --- |
| Debian, Ubuntu 22.04 or later | `Lume_<version>_amd64.deb` | `sudo apt install ./Lume_<version>_amd64.deb` |
| Other Linux | `Lume_<version>_linux-x86_64.tar.gz` | Install `webkit2gtk-4.1` and `gtk3`, extract, run `./lume` |
| Other Linux | `Lume_<version>_amd64.AppImage` | `chmod +x`, then run. Slow on systems where its WebKit has no acceleration |
| Windows 10 or later | `Lume_<version>_x64-setup.exe` | SmartScreen: **More info**, then **Run anyway** |
| macOS 10.15 or later | `.dmg`, `aarch64` or `x64` | Drag to Applications, right-click, **Open** |

If macOS still refuses: `xattr -dr com.apple.quarantine /Applications/Lume.app`.

## Build from source

You need Rust (pinned in `rust-toolchain.toml`), trunk 0.22.1, Node.js 24 with npm 11 and, on Linux, the Tauri system
packages: `build-essential`, `libssl-dev`, `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libxdo-dev`, `librsvg2-dev`,
`libayatana-appindicator3-dev`.

```bash
cargo install --locked trunk@0.22.1
npm ci
node scripts/run-rust-shell.mjs dev --data-dir <empty temporary folder>
```

More in [Running the shell locally](docs/rust-shell.md). The checks a change must pass are in
[CONTRIBUTING.md](CONTRIBUTING.md).

## How it is built

| Path | Responsibility |
| --- | --- |
| `crates/lume-app` | Tauri 2 shell: commands, access checks, provider transport, file changes |
| `crates/lume-ui` | Interface: Leptos, WebAssembly |
| `crates/lume-core` | Contracts, rules and limits, without I/O |
| `crates/lume-db` | SQLite: schema, repositories, backup, recovery |
| `crates/lume-secrets` | Encrypted credential vault |
| `crates/lume-native` | File rollback worker, not used by the shell yet |

Provider keys are encrypted on disk under a master key kept by the operating system, or in a private file on a Unix system
without a working keyring. They never reach the interface or the logs. The database is not encrypted; on Unix only your
user can read it, and on Windows it has the permissions of its folder.

## Documentation

[Index](docs/README.md) · [Architecture](docs/architecture.md) · [Database](docs/database.md) ·
[Compatibility](docs/compatibility.md) · [Status and security reviews](docs/status.md) · [Security policy](SECURITY.md) ·
[Changelog](CHANGELOG.md)
