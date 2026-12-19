// SPDX-License-Identifier: AGPL-3.0-only
//! Everything that differs between operating systems. The engine and the hub call this and hold no system-specific
//! code themselves (`scripts/check-platform.sh` checks that in CI). `unix` is macOS and Linux, `windows` Windows; both
//! have the same modules, with the same functions in them:
//!
//! - [`ipc`]: the private connection between the app and the hub
//! - [`files`]: files and folders only the user can read, and where an app keeps its data
//! - [`process`]: stopping processes politely or not, and being asked to stop
//! - [`guard`]: no engine outlives the hub
//! - [`memory`]: how much there is, for checking that a model fits
//! - [`service`]: the hub as something the system starts at log-in
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

pub use system::{files, guard, ipc, memory, process, service};

/// `n` random bytes from the system, in hexadecimal.
pub fn random_hex(n: usize) -> std::io::Result<String> {
    let mut b = vec![0u8; n];
    system::random(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The time here, like `2026-12-19 14:05:09`, for logs.
pub fn local_time() -> String {
    system::local_time()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_and_time() {
        let (a, b) = (random_hex(16).unwrap(), random_hex(16).unwrap());
        assert!(a.len() == 32 && a != b);
        assert_eq!(local_time().len(), 19);
    }

    #[test]
    fn the_memory_numbers_make_sense() {
        let gib = 1 << 30;
        let total = memory::total();
        assert!(total > gib, "{total}");
        let free = memory::available().unwrap();
        assert!(free > 0 && free <= total, "{free} of {total}");
        assert!(memory::for_gpu().is_none_or(|g| g > gib / 2 && g <= total));
    }

    #[test]
    fn a_service_that_isnt_there_is_an_error() {
        assert!(service::start("ai.frazy.no-such-service").is_err());
    }
}
