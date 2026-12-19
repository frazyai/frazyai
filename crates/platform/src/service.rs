// SPDX-License-Identifier: AGPL-3.0-only
//! The hub as something the system runs: started at log-in, and again after a crash. A launchd agent on macOS (added by
//! the app, as a Login Item), a systemd user service on Linux.
use std::process::Command;

/// Start the service now. `name` is a launchd job (`gui/501/ai.frazy.hub`) or a systemd unit (`frazy-hub.service`).
/// Does nothing, without an error, if it runs already or is still stopping.
pub fn start(name: &str) -> Result<(), String> {
    let (program, args): (_, &[&str]) = if cfg!(target_os = "macos") {
        ("/bin/launchctl", &["kickstart", name])
    } else {
        ("systemctl", &["--user", "start", name])
    };
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!("the system couldn't start Frazy's hub: {why}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_service_that_isnt_there_is_an_error() {
        assert!(super::start("ai.frazy.no-such-service").is_err());
    }
}
