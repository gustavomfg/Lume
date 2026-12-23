//! The master key in a local file, for systems without an operating system credential store.
//!
//! The file holds the 32 raw bytes of the master key and nothing else. It lives in its own folder, apart from the
//! encrypted document and from the database, so that a copy of the data folder never carries the key that opens it.
//! The folder is created with mode 0700 and the file with mode 0600: both are created with those modes, so there is no
//! moment when they are open to other users. The file is written to a temporary file that is synced and then linked
//! into place. A link never replaces an existing file, so a master key is never overwritten.
//!
//! Before the key is read, the folder and the file must belong to the current user, must not be symbolic links, and
//! must not be readable or writable by anyone else. Any other state is refused with `InsecureKeyFile`, and the key is
//! not used. The key bytes are zeroed when they are dropped, and no error carries them or the path.
//!
//! This protects against accidental leaks (backups of the data folder, synced dotfiles) and against other users of the
//! machine. It does not protect against a program that runs under the same account.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::VaultError;
use crate::envelope::KEY_BYTES;

/// The name of the key file inside its folder.
pub const KEY_FILE: &str = "master.key";

/// The bits a private folder or file must not have: any access by the group or by others.
const OPEN_BITS: u32 = 0o077;

/// The master key file in `directory`.
pub(crate) struct KeyFile {
    directory: PathBuf,
}

impl KeyFile {
    pub(crate) fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn path(&self) -> PathBuf {
        self.directory.join(KEY_FILE)
    }

    /// Whether a key file is present. A symbolic link counts as present, so that it is refused when it is read
    /// instead of being taken for an empty vault.
    pub(crate) fn exists(&self) -> Result<bool, VaultError> {
        match fs::symlink_metadata(self.path()) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(VaultError::ReadFailed),
        }
    }

    /// Reads the key. A missing folder or file is `Ok(None)`. Open permissions, another owner or a symbolic link
    /// are refused before a byte is read.
    pub(crate) fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        if !check_directory(&self.directory)? {
            return Ok(None);
        }
        let mut file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(self.path())
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.raw_os_error() == Some(libc::ELOOP) => {
                return Err(VaultError::InsecureKeyFile);
            }
            Err(_) => return Err(VaultError::ReadFailed),
        };
        let metadata = file.metadata().map_err(|_| VaultError::ReadFailed)?;
        if !metadata.is_file() || !private_to_user(&metadata) {
            return Err(VaultError::InsecureKeyFile);
        }
        if metadata.len() != KEY_BYTES as u64 {
            return Err(VaultError::CorruptStore);
        }
        let mut bytes = Zeroizing::new(vec![0_u8; KEY_BYTES]);
        file.read_exact(&mut bytes)
            .map_err(|_| VaultError::ReadFailed)?;
        Ok(Some(bytes))
    }

    /// Writes a new key. The folder is created private when it is missing, and checked when it exists. An existing
    /// key file is never replaced: the write fails instead.
    pub(crate) fn create(&self, key: &[u8]) -> Result<(), VaultError> {
        prepare_directory(&self.directory)?;
        let target = self.path();
        let temporary = self
            .directory
            .join(format!(".{KEY_FILE}.{}.tmp", Uuid::new_v4()));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&temporary)?;
            file.write_all(key)?;
            file.sync_all()?;
            drop(file);
            fs::hard_link(&temporary, &target)
        })();
        let _ = fs::remove_file(&temporary);
        sync_directory(&self.directory);
        result.map_err(|_| VaultError::WriteFailed)
    }

    /// Removes the key file. The file is never read first, so a file with open permissions can still be removed. A
    /// symbolic link is removed itself, never its target. A missing file is not an error. The folder stays.
    pub(crate) fn remove(&self) -> Result<(), VaultError> {
        match fs::symlink_metadata(&self.directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(VaultError::InsecureKeyFile);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(VaultError::WriteFailed),
        }
        match fs::remove_file(self.path()) {
            Ok(()) => {
                sync_directory(&self.directory);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(VaultError::WriteFailed),
        }
    }
}

/// Checks the key folder. `Ok(false)` when it does not exist. A symbolic link, another owner or open permissions
/// are refused.
fn check_directory(directory: &Path) -> Result<bool, VaultError> {
    let metadata = match fs::symlink_metadata(directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(VaultError::ReadFailed),
    };
    if !metadata.is_dir() || !private_to_user(&metadata) {
        return Err(VaultError::InsecureKeyFile);
    }
    Ok(true)
}

/// Creates the key folder with mode 0700, its parents with the default mode, and checks a folder that already exists.
fn prepare_directory(directory: &Path) -> Result<(), VaultError> {
    if let Some(parent) = directory.parent() {
        fs::create_dir_all(parent).map_err(|_| VaultError::WriteFailed)?;
    }
    match fs::DirBuilder::new().mode(0o700).create(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(VaultError::WriteFailed),
    }
    if check_directory(directory)? {
        Ok(())
    } else {
        Err(VaultError::WriteFailed)
    }
}

/// Whether the entry belongs to the current user and no one else may read or write it.
fn private_to_user(metadata: &fs::Metadata) -> bool {
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    let user = unsafe { libc::geteuid() };
    metadata.uid() == user && metadata.mode() & OPEN_BITS == 0
}

fn sync_directory(directory: &Path) {
    if let Ok(handle) = File::open(directory) {
        let _ = handle.sync_all();
    }
}
