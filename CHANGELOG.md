# Changelog

## Unreleased

## 0.2.0 (pre-release)

### Added

- **Agents.** Each mode has an agent with an editable instruction and model, and up to three agents answer one question in
  parallel.
- **Context.** Every file that fits the model is sent by default, after the consent of the project; sensitive and ignored
  files are never sent.
- **Vault without a system keyring.** On a system without a credential store, the master key can stay in a local file.

### Changed

- **Name.** The product, its crates, binary, installers, data folder and vault are named Lume. The application identifier is
  `io.github.gustavomfg.lume`. An installed 0.1.0 is not replaced: Lume installs beside it, with an empty data folder, and
  asks for the provider key again.
- **Database.** The schema starts again at version 1, in one file: strict tables, closed sets checked by SQLite, an index
  for every foreign key, and a mark that identifies the file as a Lume database. Data and backups of earlier builds are not
  read.

### Removed

- The C++ rollback worker and the documents and images of the previous product.

## 0.1.0 (pre-release)

- **Shell.** Tauri 2. The window reaches native code only through declared commands, granted to the main window alone. The
  webview has a strict Content-Security-Policy, and a release build has no page menu, reload shortcut or inspector.
- **Interface.** Leptos compiled to WebAssembly: Revisar, Construir, Documentar and Ajustes, the project sidebar, light and
  dark themes, and the glass layer.
- **Credentials.** Provider keys live in an encrypted vault whose master key is in the operating system's credential store.
- **Provider.** OpenRouter, behind a network policy (HTTPS only, no redirects, every resolved address checked, bounded time
  and size) and a consent per project.
- **Changes.** The assistant proposes file changes; each one is approved, rejected or undone by the person. The path rules
  refuse anything outside the project, Git and CI files, self-running files, device names and encoded paths.
- **Installers.** Unsigned `.deb`, AppImage, `tar.gz`, NSIS and `.dmg`, with a `SHA256SUMS` file.
