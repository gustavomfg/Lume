# Running the shell locally

The shell (`crates/lume-app`) shows the interface (`crates/lume-ui`, compiled to WebAssembly by trunk) in a Tauri window.

## Requirements

- Rust 1.97.1; `rust-toolchain.toml` pins it with the `wasm32-unknown-unknown` target.
- trunk 0.22.1: `cargo install --locked trunk@0.22.1`.
- Node.js 24 and npm 11, for the launcher and the browser checks.
- On Linux: `build-essential`, `libssl-dev`, `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libxdo-dev`, `librsvg2-dev` and
  `libayatana-appindicator3-dev`, or the same packages of your distribution.

## Two modes

```sh
node scripts/run-rust-shell.mjs dev            # debug shell, interface served by trunk
node scripts/run-rust-shell.mjs release        # release shell, interface embedded in the binary
node scripts/run-rust-shell.mjs dev --check    # prints the plan and checks the tools; starts nothing
```

**dev** starts `trunk serve --port 1420`, waits for the page, and runs `cargo run -p lume-app`. `cargo run` alone does not
start trunk, and the window has nothing to load.

**release** runs `trunk build --release` and then `cargo run -p lume-app --release --features custom-protocol`. The feature
embeds `crates/lume-ui/dist` when the shell is compiled, so build the interface again after changing it.

> **Never point the shell at a data folder that holds real data.** Without `--data-dir <absolute path>` it uses the folder
> of the installed application, for example `~/.local/share/io.github.gustavomfg.lume` on Linux. For a test, pass an empty
> temporary folder. The vault's key file then stays in that folder too.

## The glass layer

The glass is a layer of the page, on while `<html data-glass="on">`, the committed default in `crates/lume-ui/index.html`.
The window itself is opaque. With `off`, or with `prefers-reduced-transparency`, the panes take solid colours. To compare
the cost in a real window:

```sh
node scripts/set-glass.mjs off
node scripts/run-rust-shell.mjs dev --data-dir <empty temporary folder>
pidstat -u -p "$(pgrep -f WebKitWebProcess | head -n 1)" 1 30
node scripts/set-glass.mjs on      # restore before committing: a test fails while it is off
```

The heaviest rule is the blur of the content panel (`shell.css`, `.content`). Its cost was not measured on any webview.

## Window

The window is opaque, in `WINDOW_BACKGROUND`, and not smaller than `MIN_WINDOW_WIDTH` x `MIN_WINDOW_HEIGHT`
(`crates/lume-app/src/window.rs`). `scripts/check-shell-ui.mjs` reads the two sizes and lays the interface out at them.

## What is checked, and what is not

| Checked | Where |
| --- | --- |
| Build, tests, and the release shell with the interface embedded | CI on Linux, Windows and macOS |
| Permission files, Content-Security-Policy and interface in Chromium with a mocked shell, launcher tests | CI on Linux |
| The keyring round trip | `keyring-round-trip.yml`, on the three systems |
| A real window | By hand, on Linux with WebKitGTK only |

No CI job opens a window. Not checked: WebView2, WKWebView, the navigation policy in a running webview, and the minimum
size as the window manager applies it.

## Known approximations

- **Access check.** The rule is `access(R_OK | X_OK)`. The standard library has no such call, so the shell lists the folder
  and looks up its `.` entry. The tests do not cover ACLs, other users or access through groups.
- **Home folder.** The shell reads `HOME`, or `USERPROFILE` on Windows. If `HOME` is unset on Unix, the home folder is not
  among the refused roots.
- **File permissions on Windows.** No ACL is applied; see [the analysis](rust-windows-file-permissions.md).
- **Mock.** The browser checks answer `invoke` with the shape of the pinned Tauri version. A test fails when that version
  changes, not when the shape does.

The updater is described in [shell-updater.md](shell-updater.md).
