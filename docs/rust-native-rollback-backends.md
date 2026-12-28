# Rollback backends

`crates/lume-native` implements the [rollback contract](native-rollback-v1.md) for Linux, macOS (local APFS) and Windows
(local fixed NTFS). Each backend fails closed on any other filesystem. The shell starts the worker on Linux only.

## Layout

- `operation.rs`: the state machine of the protocol, the same on every system. It checks the bindings before every command
  and revokes the operation after any failure.
- `platform/linux.rs`, `platform/macos.rs`, `platform/windows.rs`: the system calls, with the same items in each.
- `tests/rollback_protocol.rs` and `tests/rollback_binary.rs`: the scenarios, on real files in a scratch directory.
- On any other system, `lib.rs` answers `ERR\tUNSUPPORTED` until `CLOSE`.

## Backends

| Area | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Lookup | `openat2`, beneath the root, no links, no other mount | `openat` per component with `O_NOFOLLOW`, no other device | `NtCreateFile` relative to a retained handle, no reparse point |
| Staging | `O_TMPFILE`, no name | Named file, selected only by its descriptor | Named file, selected only by its handle |
| Displacement | `renameat2`, `RENAME_NOREPLACE` | `renameatx_np`, `RENAME_EXCL` | `NtSetInformationFile`, no replacement |
| Publication | `linkat` through `/proc/self/fd` | `fclonefileat`, checked by bytes and mode | Exclusive rename of the staged handle |
| Durability | `fsync` | `F_FULLFSYNC` | `FlushFileBuffers`; no directory flush |

- macOS compares the protected names without ASCII case.
- Windows accepts only a writable regular file, and publishes it as `0666`.
- `windows-sys` is a dependency of this crate only, for the Windows target only. The NT structures are declared in
  `platform/windows.rs`.
- An empty name (`parent/`) and a mode with a character that is not a digit are refused.

## Checked

The protocol and binary tests run in `rust-shell-validation.yml` on Linux, macOS (APFS) and Windows (NTFS), in the
temporary folder of the runner. They have not run on a person's own volume.

`crates/lume-app/tests/protected_undo.rs` runs the shell's undo with the real worker on Linux: the restore, an edit before and
during the operation, a replaced folder, a worker that is missing, killed or hangs, and the shutdown.

## Packaging

The shell looks for `rollback-boundary` (`rollback-boundary.exe` on Windows) only in the folder of its own executable.

- `scripts/run-rust-shell.mjs` builds it before the shell, with the same profile.
- The portable Linux package holds it beside `lume`.
- The `.deb`, the AppImage, the NSIS installer, the `.dmg` and the updater artifacts of `shell-release.yml` do not hold it yet.
  There "Desfazer" says that its protection is not available, and offers the undo without it.

## Open

1. Flush the directory on Windows after a rename?
2. Put the worker in the installers. In Tauri this is `bundle.externalBin`, which needs the binary built for each target and
   named with its target triple before the bundle step, in `build-installers.yml` and `shell-release.yml`; then check that it is
   beside the installed executable on each system.
3. Offer the worker on macOS and Windows (`OFFERED` in `rollback_worker.rs`), after a restore on a real APFS and NTFS volume.
   On macOS the worker must also be signed with the application when the application is signed. On Windows the client also needs
   the holder worker (`BIND`) that names the identity of a folder, and has none yet.
