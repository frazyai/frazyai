// SPDX-License-Identifier: AGPL-3.0-only
//! Everything that differs between operating systems. The engine and the hub call this and hold no system-specific
//! code themselves (`scripts/check-platform.sh` checks that in CI). macOS and Linux; Windows comes next (ROADMAP → 1e).
//!
//! - [`ipc`]: the private connection between the app and the hub
//! - [`files`]: files and folders only the user can read, and where an app keeps its data
//! - [`process`]: stopping processes politely or not, and being asked to stop
//! - [`guard`]: noticing that the hub or the engine has died
//! - [`memory`]: how much there is, for checking that a model fits
//! - [`service`]: the hub as something the system starts at log-in
pub mod files;
pub mod guard;
pub mod ipc;
pub mod memory;
pub mod process;
pub mod service;

use std::io::{self, Read};

/// `n` random bytes from the system, in hexadecimal.
pub fn random_hex(n: usize) -> io::Result<String> {
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The time here, like `2026-12-19 14:05:09`, for logs.
pub fn local_time() -> String {
    let mut out = [0u8; 32];
    let n = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        let format = c"%Y-%m-%d %H:%M:%S";
        libc::strftime(out.as_mut_ptr().cast(), out.len(), format.as_ptr(), &tm)
    };
    String::from_utf8_lossy(&out[..n]).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn random_and_time() {
        let (a, b) = (
            super::random_hex(16).unwrap(),
            super::random_hex(16).unwrap(),
        );
        assert!(a.len() == 32 && a != b);
        assert_eq!(super::local_time().len(), 19);
    }
}
