// SPDX-License-Identifier: AGPL-3.0-only
//! Files and folders that only the user's account can read, and where an app keeps its data.
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Where an app called `name` keeps its data for this user.
pub fn data_folder(name: &str, home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support").join(name);
    }
    // The XDG rules: a relative path in the variable is to be ignored.
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
        .join(name.to_lowercase())
}

/// Make `path` (and its parents) if it isn't there, readable only by the user. One that others can read is closed to
/// them; one that belongs to somebody else is refused.
pub fn private_folder(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let meta = fs::metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::other("not a folder"));
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::other("it belongs to another user"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Files these options create can only be read by the user.
pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}

/// From now on, every file this process makes can only be read by the user, also the archive's.
pub fn make_everything_private() {
    unsafe { libc::umask(0o077) };
}

/// Is this file or folder the user's own, and closed to everybody else?
pub fn is_private(path: &Path) -> io::Result<bool> {
    let meta = fs::metadata(path)?;
    Ok(meta.uid() == unsafe { libc::geteuid() } && meta.permissions().mode() & 0o077 == 0)
}

/// The full path of something that exists, with symlinks resolved.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_files_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a/b");
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        private_folder(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        private_folder(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
        let file = folder.join("f");
        private(OpenOptions::new().write(true).create(true))
            .open(&file)
            .unwrap();
        assert_eq!(mode(&file), 0o600);
        assert!(is_private(&file).unwrap() && is_private(&folder).unwrap());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(!is_private(&file).unwrap());
        assert!(private_folder(&file).is_err());
    }

    #[test]
    fn the_root_folder_is_somebody_elses() {
        if unsafe { libc::geteuid() } != 0 {
            assert!(private_folder(Path::new("/")).is_err());
        }
    }
}
