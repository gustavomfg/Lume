# Lume identity migration

## NOCT to Lume (2026-12-22)

The public name is Lume and the GitHub repository is `gustavomfg/Lume`. GitHub redirects the old `gustavomfg/NOCT`
addresses, which the published 0.1.0 build has in its updater configuration; do not create another repository with that name.

Changed: the interface, its messages, the window title, the documentation, the updater endpoint and the example desktop entry.

Kept until a release validates the upgrade on each system: the Tauri `productName` (`NOCT`, which names the installed app,
`NOCT.app` and the installer files), the portable archive name, the `noct` binary, the `noct-*` crates, `NOCT_DATA_DIR` and
the app ID. The README captures still show the old name and need to be taken again.

Rollback: rename the repository back to `NOCT` and revert the commits; no user data is involved.

## Nocturne to NOCT

Keep package name nocturne-studio, app ID com.nocturne.codex, current user-data directory Nocturne Studio, legacy directory Nocturne Codex, database, IPC, protocol, artifact names and updater signing identifiers. These preserve installed data and update compatibility. GitHub publish target is NOCT. Public productName and generated Windows/macOS executable bundle names follow NOCT; artifact download filenames remain stable. Installed Windows/macOS upgrade behavior still needs platform validation before a new release. Existing releases and image assets retain historical names.

Historical release notes, screenshots and archived plans may retain earlier branding.

The Rust product keeps the app ID `com.nocturne.codex` as the Tauri `identifier`: it names the data folder and the
credential store's service (`crates/noct-app/tests/installers.rs` locks both). Tauri derives the data folder from the
identifier, so it is not the Electron folder `Nocturne Studio`; data of the Electron product is not opened
automatically. When changing visible branding, update the interface check (`scripts/check-shell-ui.mjs`) and the README
captures in the same change.
