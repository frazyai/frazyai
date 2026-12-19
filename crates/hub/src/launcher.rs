// SPDX-License-Identifier: AGPL-3.0-only
//! The app's side of having a hub: find the one that runs, start one if none does, replace one left over from before
//! an update, and come back after the hub restarts.
//!
//! Only an older hub is replaced. An app that meets a newer hub is itself the old one (it was updated while open), so
//! it asks to be restarted instead.
use std::cmp::Ordering;
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::client::Client;
use crate::folder::DataFolder;
use crate::starts;

#[derive(Debug, Clone)]
pub enum Start {
    /// Run this `frazy-hub` for as long as the window is open. `args` go before `--data-folder` and `--for-window`.
    Program { hub: PathBuf, args: Vec<OsString> },
    /// Have launchd start the hub that is registered as a Login Item, e.g. `gui/501/ai.frazy.hub`.
    LoginItem { job: String },
}

#[derive(Debug, Clone)]
pub struct Launcher {
    pub folder: DataFolder,
    pub start: Start,
    /// The app's version, the same as that of the hub inside it.
    pub version: String,
    /// How long to wait for a hub to start, and for an old one to stop.
    pub patience: Duration,
}

#[derive(Debug)]
pub enum Status {
    /// Connected, with the window counted as open.
    Connected(Client),
    /// The hub went away; connecting again.
    Lost,
    /// No hub, and trying again won't help: show this to the user.
    Failed(String),
}

/// Losing the hub more often than this within [`LOSS_WINDOW`] is a problem to show, not to retry.
const MAX_LOSSES: usize = 5;
const LOSS_WINDOW: Duration = Duration::from_secs(60);
const ASK_LAUNCHD_AGAIN: Duration = Duration::from_millis(500);

impl Launcher {
    pub fn new(folder: DataFolder, start: Start) -> Launcher {
        Launcher {
            folder,
            start,
            version: crate::hub::VERSION.into(),
            patience: Duration::from_secs(15),
        }
    }

    /// A client for a running hub of the app's own version, started or replaced first if need be.
    pub fn connect(&self) -> Result<Client, String> {
        let client = Client::new(self.folder.socket());
        let mut deadline = Instant::now() + self.patience;
        let mut started: Option<mpsc::Receiver<Option<i32>>> = None;
        let (mut asked_to_stop, mut exited) = (false, false);
        let mut asked_launchd = Instant::now();
        loop {
            match client.version() {
                Ok(theirs) => match compare(&theirs, &self.version) {
                    Some(Ordering::Equal) => return Ok(client),
                    Some(Ordering::Less) if started.is_some() => {
                        return Err(format!(
                            "the hub that was started is version {theirs}, but this is Frazy {}: install Frazy again",
                            self.version
                        ));
                    }
                    Some(Ordering::Less) => {
                        if !asked_to_stop && client.stop_hub().is_ok() {
                            asked_to_stop = true;
                            deadline = Instant::now() + self.patience;
                        }
                    }
                    Some(Ordering::Greater) | None => {
                        return Err(format!(
                            "Frazy was updated to {theirs} while this window was open: restart Frazy"
                        ));
                    }
                },
                Err(_) if started.is_none() => {
                    starts::clear_problem(&self.folder.runtime());
                    started = Some(self.start()?);
                    asked_launchd = Instant::now();
                }
                // While the old hub's process is still ending, launchd takes it for running and starts nothing, with
                // no error. Asking again does no harm if the new one is on its way.
                Err(_)
                    if matches!(self.start, Start::LoginItem { .. })
                        && asked_launchd.elapsed() > ASK_LAUNCHD_AGAIN =>
                {
                    self.start()?;
                    asked_launchd = Instant::now();
                }
                Err(_) => {}
            }
            if let Some(rx) = &started {
                if let Some(p) = starts::problem(&self.folder.runtime()) {
                    return Err(p);
                }
                if !exited && let Ok(code) = rx.try_recv() {
                    exited = true;
                    // "Another hub is running": the old one may still be closing, or a second window was quicker.
                    if code == Some(crate::hub::EXIT_ALREADY_RUNNING) {
                        (started, exited) = (None, false);
                    } else if client.version().is_err() {
                        return Err(starts::problem(&self.folder.runtime()).unwrap_or_else(|| {
                            "the hub stopped as soon as it was started".to_string()
                        }));
                    }
                }
            }
            if Instant::now() > deadline {
                return Err(if asked_to_stop && started.is_none() {
                    "the old hub didn't stop: restart the Mac, or try again in a moment".into()
                } else {
                    "the hub didn't start in time".into()
                });
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Keep a window's connection: connect, report, and connect again whenever the hub goes away. Ends when `on`
    /// returns false or after [`Status::Failed`]. Meant for a thread of its own.
    pub fn stay_connected(&self, mut on: impl FnMut(Status) -> bool) {
        let mut losses: Vec<Instant> = Vec::new();
        loop {
            // The hub may stop right between the two: then this counts as a loss like any other.
            let window = self.connect().map(|c| (c.clone(), c.open_window().ok()));
            match window {
                Err(problem) => {
                    on(Status::Failed(problem));
                    return;
                }
                Ok((client, Some(mut window))) => {
                    if !on(Status::Connected(client)) {
                        return;
                    }
                    window.wait_for_hub_to_stop();
                    if !on(Status::Lost) {
                        return;
                    }
                }
                Ok((_, None)) => std::thread::sleep(Duration::from_millis(100)),
            }
            losses.retain(|t| t.elapsed() < LOSS_WINDOW);
            losses.push(Instant::now());
            if losses.len() > MAX_LOSSES {
                on(Status::Failed(
                    "the hub keeps stopping: restart Frazy".into(),
                ));
                return;
            }
        }
    }

    /// Start a hub; the receiver hears how it ended, if it ends.
    fn start(&self) -> Result<mpsc::Receiver<Option<i32>>, String> {
        let (tx, rx) = mpsc::channel();
        match &self.start {
            Start::Program { hub, args } => {
                let mut child = Command::new(hub)
                    .args(args)
                    .arg("--data-folder")
                    .arg(&self.folder.path)
                    .arg("--for-window")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    // Its own process group: what stops the app from a terminal doesn't stop the hub mid-save.
                    .process_group(0)
                    .spawn()
                    .map_err(|e| format!("can't start {}: {e}", hub.display()))?;
                std::thread::spawn(move || {
                    let code = child.wait().ok().and_then(|s| s.code());
                    let _ = tx.send(code);
                });
            }
            Start::LoginItem { job } => {
                let out = Command::new("/bin/launchctl")
                    .args(["kickstart", job])
                    .output()
                    .map_err(|e| format!("can't run launchctl: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "macOS couldn't start Frazy's Login Item: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
        }
        Ok(rx)
    }
}

/// Compare versions like `1.2.3` and `1.2.3-alpha.4` (which comes before `1.2.3`). `None`: one of them isn't one.
fn compare(a: &str, b: &str) -> Option<Ordering> {
    fn parse(v: &str) -> Option<([u64; 3], Option<Vec<&str>>)> {
        let (numbers, pre) = match v.split_once('-') {
            Some((n, p)) => (n, Some(p.split('.').collect())),
            None => (v, None),
        };
        let n: Vec<u64> = numbers
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        Some((n.try_into().ok()?, pre))
    }
    let ((na, pa), (nb, pb)) = (parse(a)?, parse(b)?);
    Some(na.cmp(&nb).then_with(|| match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(&y) {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_in_order() {
        let in_order = [
            "0.0.1",
            "0.1.0-alpha",
            "0.1.0-alpha.2",
            "0.1.0-alpha.10",
            "0.1.0-beta.1",
            "0.1.0",
            "0.10.0",
            "1.0.0",
        ];
        for (i, a) in in_order.iter().enumerate() {
            for (j, b) in in_order.iter().enumerate() {
                assert_eq!(compare(a, b), Some(i.cmp(&j)), "{a} {b}");
            }
        }
        assert_eq!(compare("one", "1.0.0"), None);
        assert_eq!(compare("1.0", "1.0.0"), None);
    }
}
