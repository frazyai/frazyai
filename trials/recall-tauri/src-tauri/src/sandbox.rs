// SPDX-License-Identifier: AGPL-3.0-only
//! Keep the trial away from the user's real archive.
use chatrecall_core::database;
use chatrecall_core::datafolder::InUse;
use chatrecall_core::paths::DATABASE_FILENAME;
use chatrecall_core::rusqlite::Connection;
use std::path::{Path, PathBuf};

/// The made-up archive's data folder.
pub fn sandbox_home() -> PathBuf {
    std::env::temp_dir().join("frazy-f0c").join("home")
}

/// ChatRecall's default data folder on macOS: never opened by this trial.
pub fn real_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/ChatRecall")
}

fn canonical(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// The archive file may be opened only if it sits inside the sandbox and not in the real folder.
pub fn check(db: &Path) -> Result<PathBuf, String> {
    let folder = db.parent().ok_or("archive path has no folder")?;
    let (folder, sandbox, real) = (
        canonical(folder),
        canonical(&sandbox_home()),
        canonical(&real_home()),
    );
    if folder.starts_with(&real) {
        return Err(format!(
            "refusing the real ChatRecall archive folder {}",
            real.display()
        ));
    }
    if !folder.starts_with(&sandbox) {
        return Err(format!(
            "refusing {}: the trial only opens archives under {}",
            folder.display(),
            sandbox.display()
        ));
    }
    Ok(folder.join(db.file_name().ok_or("archive path has no file name")?))
}

pub struct Archive {
    pub conn: Connection,
    pub path: PathBuf,
    _in_use: Option<InUse>,
}

/// Open (creating if needed) the sandbox archive, with CHATRECALL_HOME pointed at it as well.
pub fn open() -> Result<Archive, String> {
    let home = sandbox_home();
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    std::env::set_var("CHATRECALL_HOME", &home);
    let path = check(&home.join(DATABASE_FILENAME))?;
    let (conn, in_use) =
        database::open_archive(&path.to_string_lossy()).map_err(|e| e.to_string())?;
    Ok(Archive {
        conn,
        path,
        _in_use: in_use,
    })
}

/// Delete the sandbox archive (to seed it afresh). Only ever touches the sandbox folder.
pub fn reset() -> Result<(), String> {
    let home = sandbox_home();
    check(&home.join(DATABASE_FILENAME))?;
    if home.exists() {
        std::fs::remove_dir_all(&home).map_err(|e| e.to_string())?;
    }
    Ok(())
}
