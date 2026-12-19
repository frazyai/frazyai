// SPDX-License-Identifier: AGPL-3.0-only
//! The app's settings, `settings.json` in the data folder. Only the hub writes it; the app reads and changes
//! settings through the hub. As with ChatRecall's own settings file: keys this version doesn't know are kept,
//! and a damaged file stops the hub with a message and is never rewritten.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

pub const FILE_NAME: &str = "settings.json";
pub const KEEP_RUNNING: &str = "keep_running";
pub const IDLE_MINUTES: &str = "engine_idle_minutes";
pub const DEFAULT_IDLE_MINUTES: u64 = 10;
/// A day: longer than that is "never".
pub const MAX_IDLE_MINUTES: u64 = 24 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Keep the hub running when the window is closed.
    pub keep_running: bool,
    /// Unload the engine after this many minutes without a reply; `None`: never.
    pub idle_minutes: Option<u64>,
    path: PathBuf,
    /// The file as read, so keys from a newer version survive a change made here.
    file: Map<String, Value>,
}

impl Settings {
    /// Read `settings.json` in `folder`; no file means the defaults.
    pub fn load(folder: &Path) -> Result<Settings, String> {
        let path = folder.join(FILE_NAME);
        let mut s = Settings {
            keep_running: false,
            idle_minutes: Some(DEFAULT_IDLE_MINUTES),
            path,
            file: Map::new(),
        };
        let text = match std::fs::read_to_string(&s.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(s),
            Err(e) => return Err(format!("can't read {}: {e}", s.path.display())),
        };
        let damaged = |why: String| {
            format!(
                "{} is damaged ({why}). Fix it, or delete it to go back to the default settings.",
                s.path.display()
            )
        };
        let file: Map<String, Value> =
            serde_json::from_str(&text).map_err(|e| damaged(e.to_string()))?;
        let known: Map<String, Value> = file
            .iter()
            .filter(|(k, _)| [KEEP_RUNNING, IDLE_MINUTES].contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let (keep, idle) = s.read(&known).map_err(damaged)?;
        (s.keep_running, s.idle_minutes, s.file) = (keep, idle, file);
        Ok(s)
    }

    /// The values `changes` would give, checked; anything not named stays as it is.
    fn read(&self, changes: &Map<String, Value>) -> Result<(bool, Option<u64>), String> {
        let (mut keep, mut idle) = (self.keep_running, self.idle_minutes);
        for (k, v) in changes {
            match (k.as_str(), v) {
                (KEEP_RUNNING, Value::Bool(b)) => keep = *b,
                (KEEP_RUNNING, _) => return Err(format!("`{KEEP_RUNNING}` must be true or false")),
                (IDLE_MINUTES, Value::Null) => idle = None,
                (IDLE_MINUTES, v) => {
                    idle = Some(
                        v.as_u64()
                            .filter(|n| (1..=MAX_IDLE_MINUTES).contains(n))
                            .ok_or(format!(
                                "`{IDLE_MINUTES}` must be a whole number from 1 to {MAX_IDLE_MINUTES}, or null for never"
                            ))?,
                    )
                }
                _ => return Err(format!("there is no setting `{k}`")),
            }
        }
        Ok((keep, idle))
    }

    /// Check and save `changes` (all of them or none).
    pub fn change(&mut self, changes: &Map<String, Value>) -> Result<(), ChangeError> {
        let (keep, idle) = self.read(changes).map_err(ChangeError::Invalid)?;
        let mut file = self.file.clone();
        for (k, v) in changes {
            file.insert(k.clone(), v.clone());
        }
        // Written beside the file, then renamed over it: a crash leaves the old file or the new one.
        let temp = self.path.with_extension("json.new");
        let text = serde_json::to_string_pretty(&file).unwrap_or_default() + "\n";
        std::fs::File::create(&temp)
            .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
            .and_then(|()| std::fs::rename(&temp, &self.path))
            .map_err(|e| ChangeError::NotSaved(format!("couldn't save the settings: {e}")))?;
        (self.keep_running, self.idle_minutes, self.file) = (keep, idle, file);
        Ok(())
    }

    pub fn idle(&self) -> Option<Duration> {
        self.idle_minutes.map(|m| Duration::from_secs(m * 60))
    }

    pub fn to_json(&self) -> Value {
        json!({ KEEP_RUNNING: self.keep_running, IDLE_MINUTES: self.idle_minutes })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChangeError {
    Invalid(String),
    NotSaved(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn defaults_changes_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(dir.path()).unwrap();
        assert!(!s.keep_running);
        assert_eq!(s.idle_minutes, Some(10));
        assert!(
            !dir.path().join(FILE_NAME).exists(),
            "reading writes nothing"
        );

        std::fs::write(dir.path().join(FILE_NAME), r#"{"from_the_future": [1]}"#).unwrap();
        let mut s = Settings::load(dir.path()).unwrap();
        s.change(&map(json!({ KEEP_RUNNING: true, IDLE_MINUTES: null })))
            .unwrap();
        let again = Settings::load(dir.path()).unwrap();
        assert!(again.keep_running);
        assert_eq!(again.idle_minutes, None);
        assert_eq!(again.file["from_the_future"], json!([1]));
    }

    #[test]
    fn a_bad_change_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(dir.path()).unwrap();
        for bad in [
            json!({ KEEP_RUNNING: "yes" }),
            json!({ KEEP_RUNNING: true, IDLE_MINUTES: 0 }),
            json!({ IDLE_MINUTES: 1441 }),
            json!({ IDLE_MINUTES: 2.5 }),
            json!({ "colour": "blue" }),
        ] {
            assert!(matches!(s.change(&map(bad)), Err(ChangeError::Invalid(_))));
        }
        assert!(!s.keep_running);
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        for text in ["{half", "[]", r#"{"keep_running": "maybe"}"#] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(FILE_NAME);
            std::fs::write(&path, text).unwrap();
            assert!(Settings::load(dir.path()).unwrap_err().contains("damaged"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }
}
