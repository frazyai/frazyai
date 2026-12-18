// SPDX-License-Identifier: AGPL-3.0-only
//! Timing marks for the F0b comparison: each app appends `name epoch_ms` lines to
//! `$TMPDIR/frazy-f0b/<app>.marks`, and the measuring script reads them against the launch time.
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn mark(app: &str, name: &str) {
    let dir = std::env::temp_dir().join("frazy-f0b");
    let _ = std::fs::create_dir_all(&dir);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{app}.marks")))
    {
        let _ = writeln!(f, "{name} {ms}");
    }
}
