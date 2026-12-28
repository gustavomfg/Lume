# Compatibility

[Português do Brasil](compatibility.pt-BR.md)

## Platforms

| Platform | Minimum | Installer | Webview |
| --- | --- | --- | --- |
| Windows | Windows 10, x64 | NSIS | WebView2 runtime (part of Windows 10 1803 and later) |
| macOS | 10.15 (Catalina) | `.dmg`, Apple silicon and Intel | WKWebView |
| Linux | Ubuntu 22.04 or equivalent, x86_64 | `.deb`, AppImage, `tar.gz` | WebKitGTK 4.1 |

The minimums are project decisions. CI builds and tests on current GitHub runners, not on the oldest version of each
system, and no CI job opens a window. The window has been used on Linux only.

## AI provider

OpenRouter, over HTTPS, with your own key. There is no support for local models or for another provider yet.

## File rollback

"Desfazer" in Construir and Documentar uses the rollback worker ([contract](native-rollback-v1.md),
[backends](rust-native-rollback-backends.md)), which keeps the replaced file in the project instead of writing over it.

| Where | Protected undo |
| --- | --- |
| Linux, portable `tar.gz` or built from source, project on local tmpfs, ext4 or Btrfs | Yes |
| Linux, `.deb` or AppImage | No: the worker is not in these packages yet |
| Linux, another filesystem | No |
| macOS and Windows | No: the backends exist and pass their tests in CI, but the application does not offer them yet |

Where it is not available, the application says so and offers the undo without protection as a separate choice.

## Development

Rust 1.97.1 with `wasm32-unknown-unknown`, trunk 0.22.1, Node.js 24 and npm 11.
