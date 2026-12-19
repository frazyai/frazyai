// SPDX-License-Identifier: AGPL-3.0-only
//! Keeping a hub that can't run from being started over and over. macOS starts a Login Item's hub again whenever it
//! fails, for ever. So when starting again can't help, that hub ends as if all were well and leaves the reason in
//! `run/problem.txt`, for the app to show. That goes for anything that stops it from starting (a damaged settings
//! file, say), and for [`MAX_CRASHES`] crashes in a row, with less than [`IN_A_ROW_MS`] from one start to the next.
use std::fs;
use std::path::Path;

pub const PROBLEM_FILE: &str = "problem.txt";
/// Present while a hub runs: the one before crashed if a new hub finds it. `CRASHES STARTED_AT_MS`.
const RUNNING_FILE: &str = "running";
pub const MAX_CRASHES: u32 = 5;
const IN_A_ROW_MS: i64 = 120_000;

/// Note that a hub is starting. Returns how many crashed in a row before it.
pub fn begin(runtime: &Path, now_ms: i64) -> u32 {
    let path = runtime.join(RUNNING_FILE);
    // Present but unreadable still means the last hub crashed.
    let crashes = match fs::read_to_string(&path) {
        Err(_) => 0,
        Ok(text) => {
            let mut parts = text.split_whitespace();
            let count = parts.next().and_then(|c| c.parse::<u32>().ok());
            let started = parts.next().and_then(|s| s.parse::<i64>().ok());
            match (count, started) {
                (Some(c), Some(s)) if (0..IN_A_ROW_MS).contains(&(now_ms - s)) => {
                    c.saturating_add(1)
                }
                _ => 1,
            }
        }
    };
    let _ = fs::write(path, format!("{crashes} {now_ms}\n"));
    crashes
}

/// The hub ended in good order (or refused to start): not a crash.
pub fn end(runtime: &Path) {
    let _ = fs::remove_file(runtime.join(RUNNING_FILE));
}

pub fn set_problem(runtime: &Path, problem: &str) {
    let _ = fs::write(runtime.join(PROBLEM_FILE), problem);
}

pub fn clear_problem(runtime: &Path) {
    let _ = fs::remove_file(runtime.join(PROBLEM_FILE));
}

/// Why the last hub couldn't start, if it couldn't.
pub fn problem(runtime: &Path) -> Option<String> {
    fs::read_to_string(runtime.join(PROBLEM_FILE))
        .ok()
        .filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crashes_in_a_row_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let t = 1_700_000_000_000;
        assert_eq!(begin(dir.path(), t), 0);
        assert_eq!(begin(dir.path(), t + 10_000), 1);
        assert_eq!(begin(dir.path(), t + 20_000), 2);
        // That one ran for an hour before it crashed: the count starts over.
        assert_eq!(begin(dir.path(), t + 3_600_000), 1);
        end(dir.path());
        assert_eq!(begin(dir.path(), t + 3_601_000), 0);
        fs::write(dir.path().join(RUNNING_FILE), "??").unwrap();
        assert_eq!(begin(dir.path(), t), 1);
    }
}
