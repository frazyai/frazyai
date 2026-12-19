// SPDX-License-Identifier: AGPL-3.0-only
//! Stopping other processes, politely or not, and being asked to stop.
use std::process::Command;

/// Ask a process to stop in good order (SIGTERM).
pub fn ask_to_stop(pid: u32) {
    send(pid, libc::SIGTERM);
}

/// Stop a process at once (SIGKILL).
pub fn kill(pid: u32) {
    send(pid, libc::SIGKILL);
}

fn send(pid: u32, signal: i32) {
    // 0 and negative numbers mean whole groups of processes.
    if let Ok(pid @ 1..) = i32::try_from(pid) {
        unsafe { libc::kill(pid, signal) };
    }
}

/// Is `pid` running a program called `name`? Pids are used again, so look before stopping one from a note.
pub fn is_running(pid: u32, name: &str) -> bool {
    let found = if cfg!(target_os = "linux") {
        // The kernel keeps the first 15 bytes of the name.
        std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()
    } else {
        Command::new("ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let found = found.unwrap_or_default();
    let found = found.trim().rsplit('/').next().unwrap_or_default();
    !found.is_empty() && (found == name || (found.len() == 15 && name.starts_with(found)))
}

/// Start `command` apart from this process: what stops this one from a terminal doesn't stop it.
pub fn apart(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt;
    command.process_group(0)
}

/// Start `command` without a window of its own. Only Windows would open one.
pub fn without_window(command: &mut Command) -> &mut Command {
    command
}

/// The ways the system or the user asks a program to stop: at log-out, with Ctrl-C, by closing a terminal.
pub struct StopRequests(libc::sigset_t);

impl StopRequests {
    /// Take these requests over from here on. Call it before starting any thread: threads inherit it.
    pub fn take_over() -> StopRequests {
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&mut set, s);
            }
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
            StopRequests(set)
        }
    }

    /// Wait for one, and say which, for the log.
    pub fn wait(&self) -> String {
        let mut signal = 0;
        unsafe { libc::sigwait(&self.0, &mut signal) };
        format!("signal {signal}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_process_by_name_and_stops_it() {
        let mut c = Command::new("sleep").arg("1000").spawn().unwrap();
        assert!(is_running(c.id(), "sleep"));
        assert!(!is_running(c.id(), "llama-server"));
        ask_to_stop(c.id());
        assert_eq!(c.wait().unwrap().code(), None);
        assert!(!is_running(c.id(), "sleep"));
    }
}
