// SPDX-License-Identifier: AGPL-3.0-only
//! Windows 10 and later.
pub mod files;
pub mod guard;
pub mod ipc;
pub mod memory;
pub mod process;
mod security;
pub mod service;

use std::io;

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub(crate) fn random(bytes: &mut [u8]) -> io::Result<()> {
    let (p, len) = (bytes.as_mut_ptr(), bytes.len() as u32);
    let how = BCRYPT_USE_SYSTEM_PREFERRED_RNG;
    match unsafe { BCryptGenRandom(std::ptr::null_mut(), p, len, how) } {
        0 => Ok(()),
        e => Err(io::Error::other(format!("no random numbers ({e:#x})"))),
    }
}

pub(crate) fn local_time() -> String {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// What most Windows calls return: 0 is a failure, and the reason is the thread's last error.
fn check(ok: i32) -> io::Result<()> {
    match ok {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// Text as Windows calls take it: UTF-16 with a final zero.
fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain([0]).collect()
}
