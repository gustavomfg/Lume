# ADR 0002: Envelope encryption for provider credentials

- **Status:** Accepted.
- **Validation:** the operating system round trip (Linux, Windows, macOS) is defined in
  `.github/workflows/keyring-round-trip.yml`; see [Validation](#validation).

## Context

The first proposal kept each provider secret as its own entry of the operating system credential
store, with no application-encrypted form. Two limits make that design unsafe to ship:

- **Windows.** Credential Manager limits a credential blob to 2,560 bytes. The `keyring` crate
  writes passwords as UTF-16, so a secret of about 1,280 characters already exceeds the limit.
- **Linux.** The Secret Service round trip could not be verified on the development machine, whose
  wallet was locked. A store that requires an unlocked collection for every read cannot hold the
  secret bodies without a test of the unlocked path on each platform.

## Decision

The operating system store keeps one 32-byte master key. Provider secrets live in one encrypted
file, `provider-credentials.enc`, and the references live in a plain index, `provider-credential-index.json`.
Both files sit in the vault directory with mode 0600, in a directory with mode 0700.

### Cipher and key

- **Cipher.** XChaCha20-Poly1305 from `chacha20poly1305` 0.11.0 (RustCrypto, `Apache-2.0 OR MIT`,
  MSRV 1.85). The crate was published on 2026-06-28, is not yanked, and is the newest stable
  version. Its 192-bit nonce is drawn at random for every write, so no counter is kept. Its pure
  Rust implementation does not depend on the CPU's AES instructions, so the behavior is the same
  on the three platforms. The `zeroize` feature is enabled, so the cipher state holding the key is
  zeroed when it is dropped.
- **Key.** The master key is 32 bytes from the operating system random source (`getrandom`). It is
  stored with `set_secret` as raw bytes. It is wrapped in `secrecy::SecretBox`, and its `Debug`
  output is redacted. A stored key of any other length is corrupt.
- **Sealed layout.** One version byte, the 24-byte nonce, then the ciphertext and its 16-byte tag.
- **Associated data.** The purpose string `lume/provider-credentials`, followed by the format
  version byte. A changed version, a changed purpose, or bytes read as another file fail
  authentication and are reported as `corrupt-store`. A test seals with another version in the
  associated data and checks that the file does not open.

### Documents

- **Secret document.** The plaintext is the JSON object `{"version":1,"secrets":{"<reference>":"<secret>"}}`,
  bounded at 1 MiB. The references are canonical lowercase UUIDs.
- **Index.** `{"version":1,"references":[...]}`, bounded at 1 MiB. It holds no secret material.

### Configured references

A reference is **configured** only when the index names it and the secret document holds its
secret. Every other state is treated as **not configured**:

- the index names the reference but the document does not hold its secret: `resolve` returns
  nothing and `has` is `false`;
- the document holds a secret the index does not name (an orphan): it is never returned, and
  `prune` removes it;
- the document does not exist: nothing is configured, and the store is not read.

`has` reads the index on every call. It reads the document, which needs the store unlocked and the
master key present, only when the index names the reference and the document exists. This replaces
the earlier rule that `has` reads only the index. The renderer still learns only configured or not
configured.

### Order of writes

- **create.** A master key is created only for an empty vault (no index and no document), and only
  when the store answers. Then the secret is written to the document, and the reference is appended
  to the index. If the index write fails, the secret is removed from the document again. A crash
  between the two writes leaves a secret that no reference names. It is not configured, and
  `prune` removes it. A reference is never indexed without a secret the vault wrote.
- **replace.** Only the document changes. The index must already name the reference.
- **delete.** The secret leaves the document first, then the reference leaves the index. A failure
  in between keeps the reference indexed, so the delete can be retried.
- **prune.** The document is rewritten first, to drop stale and orphan secrets. Then the index drops
  the stale references. The document is read even when nothing is stale, so that orphans are found.
  On a locked store, prune fails and changes nothing.
- **reset.** The store is checked first. An absent or a present master key both allow the reset. A
  locked or unavailable store fails with `secure-storage-unavailable`, and nothing changes. Otherwise the
  document is removed, the index is emptied, and the master key is deleted, in that order.

### Lost key, locked store, and reset

- **Lost key.** If the index or the document holds anything and the master key is gone, the vault
  reports `master-key-missing` and never creates a key. A new key could not open the old secrets,
  and creating one would hide the loss.
- **Locked or unavailable store.** The vault reports `secure-storage-unavailable`. It never creates a
  key in that state, so a locked empty vault stays empty.
- **Reset (confirmed decision 5).** Reset is explicit and triggered by the user. The
  interface offers it only after `master-key-missing`, which is the case where the entry is absent.
  It is never offered after `secure-storage-unavailable`, because that state means the store is
  locked, and a reset there would look like a recovery when it is not.

### Size

The secret is bounded at 1 MiB, the same bound as the whole document.

### Zeroing, stated precisely

- The decrypted buffer returned by `envelope::open` is a `Zeroizing<Vec<u8>>`. Its `Drop` zeroes the
  bytes (`zeroize` 1.9.1, `impl Drop for Zeroizing`), and it is dropped at the end of the document
  load.
- Encoding writes into a buffer created with the bound as its capacity. A write past the bound fails,
  so the buffer is never reallocated, and no earlier copy of the plaintext is left in a freed
  allocation. `serde_json` writes the escaped string straight into that writer.
- Decoding copies each secret into an exact-size string and zeroes the decoded copy.
- **Residue, not zeroed:** `serde_json`'s decoder keeps unescaped text in a scratch buffer
  (`read.rs`, `scratch.push`). A secret that contains characters JSON escapes (quotes, backslashes,
  control characters) passes through that buffer, and the crate does not zero it. The same applies
  to error paths of the decoder. Provider keys rarely contain those characters, and the file is
  authenticated before decoding, so the residue needs a process memory read to be exposed. Removing
  it would mean a different document encoding, which this decision does not make.

## Consequences

- The Windows limit no longer applies to the store, which holds 32 bytes. The document is bounded
  at 1 MiB, and the bound is enforced by the encoder.
- One more file is part of the vault's state. A damaged file fails closed as `corrupt-store`.
- Losing the master key makes the stored secrets unreadable. Reset is the only way back, and the
  keys must be entered again.
- `has` may ask the user to unlock the store, once the index names a reference and its document
  exists.
- The residue in the decoder's scratch buffer is accepted and stated above.

## Validation

- **Envelope unit tests (6):** round trip under the same key only, every byte authenticated, the
  format version in the associated data, a new nonce on every seal, key length, redacted `Debug`.
- **Vault tests on an in-memory store (28):** create and resolve with ciphertext only in the file,
  a three-kilobyte round trip, replace, delete, retry after a rejected removal, prune, malformed
  references, unindexed references, empty vault, size bounds, escaping refused with the index kept,
  invalid index, failed write leaves no reference and a retry reuses the key, private permissions,
  symlink refusal for the index and the document, tampered document, replaced key, lost key,
  locked store, locked empty vault creates no key, divergence in both directions, missing document
  without a key, and reset in its three cases.
- **Operating system round trip (ignored by default):** `keyring-round-trip.yml` runs a 3 KB secret
  through the real store on Linux (under a private session bus, with a Secret Service daemon and an
  unlocked collection that holds no real secret), Windows and macOS. The test uses its own service
  name, so it never reads or removes the master key of the installed application.
  **Result on commit `10e8eb0` (run 43794363520):** `ubuntu-24.04`, `windows-latest` and `macos-latest` pass
  the unit tests and the round trip. The Linux job had failed on the previous run (43661858148, commit
  `d3eae4e`) with `SecureStorageUnavailable`. The daemon received an empty password without a line feed and
  asked for it through a prompt. The fix is in `58c1f8d`.
- **Dependency policy:** `cargo deny 0.20.2` passes `advisories`, `bans`, `licenses` and `sources`.
  The advisories it ignores are listed in `deny.toml`, with the reason and the upstream crate for
  each. `cargo audit 0.23.0` finds no vulnerability. It reports six warnings: five unmaintained
  crates, which the policy also lists, and `glib` 0.18.5 (RUSTSEC-2024-0429, unsound). That one is
  reached only through the GTK 0.18 bindings that Tauri 2 requires on Linux, and cargo-deny does not
  report unsound advisories by default.

## Amendment: the master key in a local file (2026-12-16)

**Context.** A Linux system without a working Secret Service (GNOME Keyring removed, KWallet without
its Secret Service interface, or a desktop with neither) could not save any provider key: the store
did not open and every save failed with `secure-storage-unavailable`. A system whose keyring was
removed after a key was saved was worse: the document remained, the master key was gone, every read
failed with `master-key-missing`, and no screen offered the reset of decision 5.

**Decision.** The master key gets a second place, chosen without asking the user
(`ProviderCredentialVault::select`). The envelope, the documents and the order of writes above do
not change.

1. A key file in the key folder is used whenever it exists; the operating system store is not
   touched.
2. Otherwise the operating system store is used when it holds the master key, or when it works: a
   random throwaway value is written, read back and removed under the account `probe-v1`.
3. Otherwise, on Unix, the local file is used. On Windows nothing changes: the vault reports
   `secure-storage-unavailable`.
4. A store that refuses access while the vault holds secrets fails with `secure-storage-unavailable`
   and is not replaced by a file, because the key may be behind the lock.

The local file (`lume-secrets/src/key_file.rs`) holds the 32 raw key bytes. Its folder is
`$XDG_DATA_HOME/lume-vault/` (by default `~/.local/share/lume-vault/`), apart from the data folder,
so that a copy of the database and the document never carries the key. `~/.config` is avoided
because dotfiles there are often versioned. With `--data-dir` (`LUME_DATA_DIR`) the folder is
`<data-dir>/vault/`, so a test run never uses the real key. The folder is created with mode 0700
and the file with mode 0600, each with that mode from the start. The key is written to a temporary
file that is synced, then hard-linked into place, which never replaces an existing key, and the
folder is synced. Before a read, the folder and the file must be owned by the effective user, have
no group or other permission bits, and not be symbolic links (`O_NOFOLLOW`); otherwise the vault
reports `insecure-key-file` and does not use the file. A reset removes the file without reading it.

**State and reset.** `vault_status` returns `{ method: "keyring" | "local-file", unrecoverable }`
and nothing else. The vault is unrecoverable when the index or the document holds anything and the
key is missing, has the wrong length, or does not open the document. This replaces the second half
of decision 5 for the interface: Ajustes shows the card "Não consigo abrir as chaves guardadas,
provavelmente o chaveiro anterior foi removido." and the line Cofre, both with a reset confirmed in
place. `vault_reset` clears the document, the index, the master key and the saved key reference;
projects, conversations and settings are not touched. It still refuses a locked store.

**Consequences.** The local file protects against accidental leaks and other users of the machine,
not against a program that runs under the same account; the key field says so, and advises a
spending limit on the provider key. The key is zeroed in memory (`Zeroizing`, `SecretBox`) and never
reaches a log, an error, the interface or a command reply. There is still no plaintext fallback.

**Validation.** `crates/lume-secrets/tests/key_file.rs` (round trip, modes, the key kept apart,
refusal of open permissions and of symbolic links, the choice and its stickiness, a locked store,
the unrecoverable states, reset of an open file) and `crates/lume-app/tests/vault_reset.rs` (reset
keeps projects and settings, the key folder of `--data-dir`). Not validated: a real Secret Service
without a default collection, KWallet, and macOS without a usable Keychain.

## References

- `crates/lume-secrets/src/envelope.rs`, `document.rs`, `vault.rs`, `file.rs`.
- `.github/workflows/keyring-round-trip.yml`, `.github/workflows/rust-audit.yml`, `deny.toml`.
