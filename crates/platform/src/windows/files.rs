// SPDX-License-Identifier: AGPL-3.0-only
//! Files and folders that only the user's account can read, and where an app keeps its data.
//!
//! Files take their permissions from the folder they are in, so it's the folder that is made private. As everywhere on
//! Windows, the system itself and the computer's administrators can read it too.
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::security::{self, ADMINISTRATORS, SYSTEM, What};

/// Where an app called `name` keeps its data for this user. "Local": it isn't copied to other computers of a company
/// network.
pub fn data_folder(name: &str, home: &Path) -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("AppData").join("Local"))
        .join(name)
}

/// Make `path` (and its parents) if it isn't there, readable only by the user. One that others can read is closed to
/// them; one that belongs to somebody else is refused.
pub fn private_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    let me = security::me()?;
    // What an administrator makes can belong to all of them.
    let owner = security::access(What::Path(path))?.owner;
    if owner != me && owner != ADMINISTRATORS {
        return Err(io::Error::other("it belongs to another user"));
    }
    if !is_private(path)? {
        // Full access for three, also to everything made inside.
        let three = [&me, SYSTEM, ADMINISTRATORS].map(|who| format!("(A;OICI;FA;;;{who})"));
        security::set_access(path, &format!("D:P{}", three.concat()))?;
    }
    Ok(())
}

/// Files these options create can only be read by the user: here that comes with the folder.
pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}

/// From now on, every file this process makes can only be read by the user: here that comes with the folder.
pub fn make_everything_private() {}

/// Is this file or folder the user's own, and closed to everybody else?
pub fn is_private(path: &Path) -> io::Result<bool> {
    let me = security::me()?;
    let ours = |who: &String| [&me, SYSTEM, ADMINISTRATORS].contains(&who.as_str());
    let access = security::access(What::Path(path))?;
    Ok(ours(&access.owner) && access.allowed.iter().all(ours))
}

/// The full path of something that exists, with links resolved. Written the usual way (`C:\…`) and not as `\\?\C:\…`,
/// which many programs don't take.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = path.canonicalize()?;
    let usual = real.to_str().and_then(|p| {
        let p = p.strip_prefix(r"\\?\")?;
        match p.strip_prefix(r"UNC\") {
            Some(share) => Some(format!(r"\\{share}")),
            None => (p.as_bytes().get(1) == Some(&b':')).then(|| p.to_string()),
        }
    });
    Ok(usual.map_or(real, PathBuf::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_and_files_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a").join("b");
        private_folder(&folder).unwrap();
        assert!(is_private(&folder).unwrap());
        let file = folder.join("f");
        fs::write(&file, "x").unwrap();
        // Open it to everybody, as a folder elsewhere on a disk may be.
        security::set_access(&folder, "D:P(A;OICI;FA;;;WD)").unwrap();
        assert!(!is_private(&folder).unwrap() && !is_private(&file).unwrap());
        private_folder(&folder).unwrap();
        assert!(is_private(&folder).unwrap());
        assert!(is_private(&file).unwrap(), "also what was in it");
        let later = folder.join("g");
        fs::write(&later, "x").unwrap();
        assert!(is_private(&later).unwrap());
        assert!(private_folder(&file).is_err());
    }

    #[test]
    fn the_systems_folder_is_somebody_elses() {
        let windows = std::env::var_os("SystemRoot").unwrap();
        assert!(private_folder(Path::new(&windows)).is_err());
    }

    #[test]
    fn real_paths_look_as_usual() {
        let dir = tempfile::tempdir().unwrap();
        let real = real_path(dir.path()).unwrap();
        assert!(real.is_dir() && !real.to_str().unwrap().starts_with(r"\\"));
    }
}
