// SPDX-License-Identifier: AGPL-3.0-only
//! The reply being written, kept on disk until it's saved, so that a hub that crashes loses none of it.
//!
//! A reply is saved in the archive when it ends. Until then its text is also appended to `run/reply.draft`: a line
//! of JSON saying which chat and message it answers, then the text. A finished reply removes the file; one that is
//! found later (the hub was killed) is saved as a stopped reply and then removed. It holds chat text, so only its
//! owner can read it, and it never outlives its chat.
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE_NAME: &str = "reply.draft";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub chat_id: i64,
    /// The message this answers. Once something follows that message, the draft is out of date.
    pub user_message_id: i64,
    pub model: String,
}

pub struct Draft {
    file: File,
}

fn path(runtime: &Path) -> PathBuf {
    runtime.join(FILE_NAME)
}

impl Draft {
    pub fn start(runtime: &Path, head: &Head) -> io::Result<Draft> {
        let mut file = File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path(runtime))?;
        let mut line = serde_json::to_vec(head)?;
        line.push(b'\n');
        file.write_all(&line)?;
        Ok(Draft { file })
    }

    /// Handed to the system at once (not buffered here), so it survives the hub being killed.
    pub fn add(&mut self, text: &str) -> io::Result<()> {
        self.file.write_all(text.as_bytes())
    }
}

pub fn remove(runtime: &Path) {
    let _ = fs::remove_file(path(runtime));
}

/// A draft left behind, if any. One whose first line was never finished holds no text: it's removed.
pub fn left_behind(runtime: &Path) -> Option<(Head, String)> {
    let bytes = fs::read(path(runtime)).ok()?;
    let found = bytes.iter().position(|b| *b == b'\n').and_then(|end| {
        let head = serde_json::from_slice(&bytes[..end]).ok()?;
        let text = &bytes[end + 1..];
        // The last character may have been cut in the middle.
        let whole = match std::str::from_utf8(text) {
            Ok(t) => t,
            Err(e) => std::str::from_utf8(&text[..e.valid_up_to()]).unwrap_or_default(),
        };
        Some((head, whole.to_string()))
    });
    if found.is_none() {
        remove(runtime);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_draft_is_private_and_reads_back_even_when_cut() {
        let dir = tempfile::tempdir().unwrap();
        assert!(left_behind(dir.path()).is_none());
        let head = Head {
            chat_id: 3,
            user_message_id: 9,
            model: "m".into(),
        };
        let mut d = Draft::start(dir.path(), &head).unwrap();
        d.add("Two lines\nand an é").unwrap();
        let file = path(dir.path());
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let cut = fs::metadata(&file).unwrap().len() - 1; // half of the é
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_len(cut)
            .unwrap();
        let (h, text) = left_behind(dir.path()).unwrap();
        assert_eq!((h, text.as_str()), (head, "Two lines\nand an "));
        fs::write(&file, "{\"chat_id\":").unwrap();
        assert!(left_behind(dir.path()).is_none());
        assert!(!file.exists());
    }
}
