# Protected rollback V1

This describes the implemented boundary, not a filesystem transaction or an OS
sandbox. It deliberately does **not** prove continuous membership in the current
workspace pathname tree. An acquired directory can be moved by another process;
an already-issued operation can affect that same directory before the loss is
observed. Once structural loss is known, no further workspace mutation is admitted.

## Availability

| Backend | V1 behavior |
| --- | --- |
| Linux, local tmpfs/ext4/Btrfs | Native capability-based operations; missing kernel/filesystem primitives fail closed |
| macOS, local APFS | FD-relative acquisition, FD-derived exclusive clone publication; other filesystems fail closed |
| Windows, local fixed NTFS | Handle-relative acquisition, displacement and exclusive publication; other volumes fail closed |
| Other filesystems/platforms | `UNSUPPORTED`; no copy/delete fallback |

These are feature restrictions, not certification of all filesystem versions or
all application target OS versions. Focused CI exercises Linux x64, macOS
arm64/APFS and Windows x64/NTFS; packaged validation is a separate gate.
The shell offers the worker on Linux only. The macOS and Windows backends exist, but no
restore was checked on a person's own APFS or NTFS volume, so the shell answers
`UNSUPPORTED` there without starting anything. Changes can still be proposed, approved
and inspected everywhere.
Restoring missing directory hierarchies, symlinks, special files, mount crossings,
special permission bits and files larger than 32 MiB is not supported.

## Native worker

The worker is the `lume-native` binary (`crates/lume-native`), with one backend per system
([backends](rust-native-rollback-backends.md)). The shell's client is `crates/lume-app/src/rollback_worker.rs`, and
"Desfazer" uses it through `protected_undo.rs` ([below](#desfazer-in-the-shell)).

Only the main process starts this trusted executable, without a shell and with an
empty environment. It is looked for only beside the application's own executable, as a
regular file. The renderer receives no native handle or generic filesystem
API. One worker owns one bounded rollback operation, including its root, current
parent, observed file, staged source and journal capabilities. Commands
are serialized. A lost response/transport or 15-second command deadline means
`UNKNOWN`; shutdown closes workers with a bounded one-second grace interval.
Shutdown also advances an in-memory admission epoch and disposes the service
owner. An undo request retains the epoch captured before it is queued. They cannot start a new helper after cleanup overtakes
them. The epoch is a lifecycle cutoff, not a persisted filesystem capability.

Linux root/parent acquisition uses `openat2` beneath/no-symlink/no-magic-link
constraints; parents additionally disallow mount crossings. Mutations use retained
directory descriptors and single entry names. Fresh pathname observations can
revoke authority but cannot replace retained capabilities. Root/parent substitution
therefore cannot redirect a mutation to a newly substituted directory.
The client holds the project folder open from before its authorization is checked until
the operation ends; native acquisition must match that still-retained object.
A replacement with identical AFTER bytes is not a newly authorized root. The
retained descriptor also prevents identity recycling during this preparation.

New content is written to an anonymous `O_TMPFILE` descriptor, not a named private
stage. Publication selects that descriptor through `/proc/self/fd` and `linkat`;
this descriptor reference is not a reusable project pathname. No named-source
fallback or privileged `AT_EMPTY_PATH` fallback exists. Existing targets are
displaced with `renameat2(RENAME_NOREPLACE)` and inspected; publication is exclusive.
Displacement is **not** source-inode compare-and-swap. If a competing entry wins
that race, it is retained and the operation conflicts rather than publishing
BEFORE or deleting the competitor. Nothing is restored/truncated/chmodded in place.

## Retention, outcomes and recovery

macOS walks components with `openat(O_NOFOLLOW)` through retained directory FDs,
rejects symlinks and device crossings, and requires local APFS. An exclusively
created diagnostic stage name exists, but publication selects **only its retained
FD** through `fclonefileat(..., CLONE_NOOWNERCOPY)`. The result is a controlled
derivation with a new inode, not a relink of the staged inode. Rebinding the source
name cannot choose the publication source. `renameatx_np(RENAME_EXCL)` displaces
AFTER without replacing an existing retention entry; as on Linux this is not
source-inode CAS. There is no pathname-source clone/copy fallback.

The named-source private-directory strategy rejected during research is not used:
randomness, permissions, hashes and post-checks do not grant source authority.
macOS stage artifacts are deliberately retained after publication or failure.
There is no name-based unlink, compensation or automatic cleanup. This costs up
to another 32 MiB of logical staged content per restored file (APFS physical
allocation may be shared). The journal records source identity and its diagnostic
entry label when staging is confirmed. A crash before that confirmation can leave
an unrecorded artifact; preserve it for manual recovery, not automatic deletion.
Clone return plus content/mode verification does not prove perpetual output
custody: a peer can subsequently replace the destination or modify a held inode.

Windows uses component-by-component `NtCreateFile` rooted at a retained drive/
directory handle, rejects reparse traversal and publishes/displaces through
`NtSetInformationFile(FileRenameInformation)` with replacement disabled. These
Native API entry points are resolved from the system ntdll, with no pathname
fallback. Separate read-only custody workers keep roots alive through async
preparation; IDs alone are not custody. Handles allow delete sharing: no universal
pinning is claimed. NTFS can refuse parent rename while regular data handles are
open; a metadata-only parent with an absent leaf can still be moved. Both the
refusal and the successful junction substitution are tested separately, rather
than treating refusal as proof that every structural attack executed.
Staging has an exclusive diagnostic name, but rename selects
the retained source HANDLE, never that name. Unpublished artifacts are retained;
there is no delete-on-close/name-based compensation. Windows mode support is
limited to writable regular content (mode 0666); unsupported permissions
fail before displacement. File flush acknowledgment is not namespace/power-loss
certification.

Displaced entries stay in their acquired parent as
`.lume-rollback-<operation>-<file>.after`. This avoids cross-volume copy/delete
and preserves external hardlink aliases. They are left out of the project walk that the index, the
context tree and the chat context share, and no change may name one. They are not automatically deleted
on success or failure. No automatic retention/GC policy is introduced here.

An ordered `steps.jsonl` and diagnostic `operation.json` live in
`<data folder>/rollback/<operation>` (folders 0700, files 0600), separate from project paths.
The operation records intent before displacement/publication, verification after
each file, retained entry labels and the observed outcome. A failed journal write
prevents the next mutation. Snapshot writes can be incomplete on crash; the
append journal is retained. File/directory fsync acknowledgments are not a
power-loss certification.
On macOS the worker asks the drive to flush with `F_FULLFSYNC`, which `fsync` does not do.
The append log stores compact per-step observations, not repeated cumulative
snapshots. Entries are limited to 64 KiB and the diagnostic snapshot to 1 MiB;
exceeding a journal budget aborts further mutations rather than dropping evidence.

No automatic compensation or destructive pathname cleanup runs. `CONFLICT`,
`REVOKED`, `UNSUPPORTED` and `UNKNOWN` are never a success. Each journal step names
the operation, the change and the retained entry, and holds no file content. The step
`restored` describes filesystem verification only. The state of the change is in
`file-changes.json`, and saving it can still fail, in which case the change stays
applied with an unknown result.
An intent without confirmation means **possibly executed**, not "not executed".

Restart does not replay a worker, numeric descriptor, file identity or path.
There is no reconciliation at startup: an interrupted undo is shown as unknown. The journal and retained
bytes are evidence for manual reconciliation, not reusable authority. JSON content
backup does not include these rollback bytes or operational journals.

## "Desfazer" in the shell

One operation undoes one change, with these commands: `INIT`, `JOURNAL` (started), `OPEN`, `STAGE`, `JOURNAL`
(displace-intent), `DISPLACE`, `JOURNAL` (publish-intent), `PUBLISH`, `JOURNAL` (restored), `CLOSE`. The undo of a change that
created its file sends no `STAGE`: `PUBLISH` then verifies the absence, and the file stays as the displaced entry instead of
being deleted.

- Before a worker starts, the shell checks the project, the path and that the file holds what the approval wrote. A file that
  changed is refused there (`change-conflict`). The worker repeats the check on the object it holds.
- `file-changes.json` says "unknown" and names the retained file before the worker starts, and is corrected when the end is
  known. A shell that stops in between leaves "unknown".
- `file_change_undo` answers with the change: `undone`, or still `applied` with `undo` (`outcome` and `moved`). The outcomes are
  `workerMissing`, `unsupported`, `conflict`, `revoked` and `unknown`. `moved` says whether the approved file left its place:
  `no`, `possibly` or `yes`. Construir and Documentar show both, and the place of every retained file, also after the undo.
- An attempt that could not run and certainly moved nothing (`workerMissing`, `unsupported`, or `unknown` before `DISPLACE`)
  makes "Desfazer sem proteção" available (`file_change_undo_unprotected`). It is the undo from before the worker: it checks
  the file and writes over it, or removes a created file, so an edit made between the two is lost. The person chooses it; the
  shell refuses it in every other case, and nothing falls back to it.
- A file with special permission bits and a path through a `.lume` folder are `unsupported` for the worker.
- When the application closes, no new worker starts, the running one has one second to finish, and then it is killed.

Limits: after an unknown result that did restore the file, the change stays applied and a new undo is a conflict, because
nothing compares the file with the earlier version. The operation journals and the retained files have no automatic cleanup.

## Threat-model limits

Project-path substitution and ordinary non-cooperative concurrency are covered
within the supported operations. There is no guarantee of global atomicity,
continuous current-path membership, immutable future bytes, or control over
another process's existing writable descriptors/hardlink aliases. Main-process
compromise, tampering with private application/checkpoint state, hostile procfs or
filesystem/kernel behavior and privileged adversaries are outside this boundary.
The macOS private-named-source strategy rejected during research is not used.

Tests exercise supported real-filesystem restoration, source-name substitution,
collisions, revocation, hardlink preservation and uncertain interruption on each
backend. A passing unsupported-backend test is not working rollback certification.
Real-platform source tests and packaged-worker launch checks remain separate;
unsupported operations must never silently fall back.
For targeted local filesystem verification, set `LUME_NATIVE_TEST_ROOT` to an
explicitly created disposable directory and run the native tests. Fixtures
are created beneath it; no existing files are used as rollback targets.
