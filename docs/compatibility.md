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

The rollback worker ([contract](native-rollback-v1.md), [backends](rust-native-rollback-backends.md)) supports local
tmpfs, ext4 and Btrfs on Linux, APFS on macOS and fixed NTFS on Windows, and answers `UNSUPPORTED` elsewhere. The
application does not start it yet. Undoing a change in Construir does not depend on it.

## Development

Rust 1.97.1 with `wasm32-unknown-unknown`, trunk 0.22.1, Node.js 24 and npm 11.
