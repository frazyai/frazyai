// SPDX-License-Identifier: AGPL-3.0-only
//! macOS and Linux.
pub mod files;
pub mod guard;
pub mod ipc;
pub mod memory;
pub mod process;
pub mod service;

use std::io::{self, Read};

pub(crate) fn random(bytes: &mut [u8]) -> io::Result<()> {
    std::fs::File::open("/dev/urandom")?.read_exact(bytes)
}

pub(crate) fn local_time() -> String {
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
