// SPDX-License-Identifier: AGPL-3.0-only
//! Where the hub keeps its data, and the folders it must never touch.
//!
//! The data folder holds the archive (`chatrecall.db`, so ChatRecall's own CLI can open it with `--db`), the
//! hub's socket, its single-instance lock and the engine's runtime files. ChatRecall's own data folder is
//! refused: moving an existing ChatRecall archive into Frazy is an explicit step the app offers (Step 3), never
//! something the hub does by being pointed there. Development builds default to a sandbox folder.
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use chatrecall_core::paths::{self, DATABASE_FILENAME};
use chatrecall_core::settings;

pub const SOCKET_NAME: &str = "hub.sock";
pub const LOCK_NAME: &str = "hub.lock";
pub const RUNTIME_DIR: &str = "run";
/// Overrides the data folder (as `--data-folder` does).
pub const ENV_HOME: &str = "FRAZY_HOME";

/// macOS limits a socket's path (`sun_path`) to 104 bytes, including the final NUL.
const MAX_SOCKET_PATH: usize = 103;

#[derive(Debug, Clone)]
pub struct DataFolder {
    pub path: PathBuf,
}

impl DataFolder {
    pub fn archive(&self) -> PathBuf {
        self.path.join(DATABASE_FILENAME)
    }
    pub fn socket(&self) -> PathBuf {
        self.path.join(SOCKET_NAME)
    }
    pub fn lock(&self) -> PathBuf {
        self.path.join(LOCK_NAME)
    }
    pub fn runtime(&self) -> PathBuf {
        self.path.join(RUNTIME_DIR)
    }
}

/// The default: the app's own folder in a release build, a sandbox under the temp folder in a development build.
pub fn default_folder() -> PathBuf {
    if cfg!(debug_assertions) {
        std::env::temp_dir().join("frazy-dev").join("home")
    } else {
        paths::home_dir()
            .join("Library")
            .join("Application Support")
            .join("Frazy")
    }
}

/// ChatRecall's real data folders on this Mac: its default one and the one its settings file names, if any.
pub fn chatrecall_folders() -> Vec<PathBuf> {
    let no_env = |_: &str| None;
    let mut folders = vec![paths::default_home("darwin", &no_env, &paths::home_dir())];
    if let Ok(s) = settings::load(&settings::default_settings_path())
        && let Some(f) = s.data_folder
    {
        folders.push(f);
    }
    folders
}

/// `path` made absolute with `.` and `..` removed and symlinks resolved as far as the folders exist.
pub fn resolved(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut clean = PathBuf::new();
    for c in absolute.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    // Resolve the longest part that exists, and keep the rest as it is.
    let mut existing = clean.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(name) => rest.push(name.to_os_string()),
            None => break,
        }
        if !existing.pop() {
            break;
        }
    }
    let mut out = existing.canonicalize().unwrap_or(existing);
    for name in rest.into_iter().rev() {
        out.push(name);
    }
    out
}

/// Choose the data folder: `flag`, else `FRAZY_HOME`, else [`default_folder`]. Refuses ChatRecall's folders
/// (`protected`) and any folder inside or around them, then makes the folder (readable only by its owner).
pub fn prepare(flag: Option<&Path>, protected: &[PathBuf]) -> Result<DataFolder, String> {
    let chosen = match flag {
        Some(f) => f.to_path_buf(),
        None => std::env::var_os(ENV_HOME)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_folder),
    };
    let path = resolved(&paths::expanduser(&chosen));
    for p in protected {
        let p = resolved(p);
        if path.starts_with(&p) || p.starts_with(&path) {
            return Err(format!(
                "{} is ChatRecall's data folder (or holds it). Frazy keeps its own folder; moving a ChatRecall \
                 archive into it is a separate, explicit step.",
                path.display()
            ));
        }
    }
    let socket_len = path.join(SOCKET_NAME).as_os_str().len();
    if socket_len > MAX_SOCKET_PATH {
        return Err(format!(
            "{} is too long a path for the hub's socket ({socket_len} bytes; macOS allows {MAX_SOCKET_PATH}).",
            path.display()
        ));
    }
    make_private_dir(&path).map_err(|e| format!("can't make {}: {e}", path.display()))?;
    make_private_dir(&path.join(RUNTIME_DIR))
        .map_err(|e| format!("can't make the runtime folder: {e}"))?;
    Ok(DataFolder { path })
}

fn make_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let meta = fs::metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::other("not a folder"));
    }
    // A folder that already existed keeps its permissions unless they let others in.
    if meta.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_chatrecall_folders_and_their_parents() {
        let dir = tempfile::tempdir().unwrap();
        let chatrecall = dir.path().join("ChatRecall");
        fs::create_dir_all(&chatrecall).unwrap();
        let protected = vec![chatrecall.clone()];
        for bad in [
            chatrecall.clone(),
            chatrecall.join("inside"),
            dir.path().to_path_buf(),
            chatrecall.join("..").join("ChatRecall"),
        ] {
            assert!(prepare(Some(&bad), &protected).is_err(), "{bad:?}");
        }
        let ok = prepare(Some(&dir.path().join("Frazy")), &protected).unwrap();
        assert!(ok.path.ends_with("Frazy"));
        let mode = fs::metadata(&ok.path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        assert!(ok.runtime().is_dir());
    }

    #[test]
    fn the_real_chatrecall_folder_is_always_protected() {
        let folders = chatrecall_folders();
        assert!(folders[0].ends_with("Library/Application Support/ChatRecall"));
        assert!(prepare(Some(&folders[0]), &folders).is_err());
    }

    #[test]
    fn a_too_long_folder_is_refused_before_anything_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let long = dir.path().join("x".repeat(120));
        assert!(prepare(Some(&long), &[]).unwrap_err().contains("too long"));
        assert!(!long.exists());
    }
}
