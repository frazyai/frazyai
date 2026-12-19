// SPDX-License-Identifier: AGPL-3.0-only
//! The hub as something the system runs: started at log-in, and again after a crash. How Windows should do that (its
//! list of startup apps, or a scheduled task) is decided on a real PC (ROADMAP → 1e, part 4).

/// Start the service now.
pub fn start(name: &str) -> Result<(), String> {
    Err(format!(
        "can't start {name}: Frazy's hub doesn't start at log-in on Windows yet"
    ))
}
