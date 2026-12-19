// SPDX-License-Identifier: AGPL-3.0-only
//! How much memory there is for a model, in bytes.
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub fn total() -> u64 {
    status().map_or(0, |s| s.ullTotalPhys)
}

/// What the system could hand out now without swapping.
pub fn available() -> Option<u64> {
    status().map(|s| s.ullAvailPhys)
}

/// Not known here yet: a graphics card has memory of its own, and reading how much comes with trying real cards
/// (ROADMAP → 1e). The fit check then counts on ordinary memory only.
pub fn for_gpu() -> Option<u64> {
    None
}

fn status() -> Option<MEMORYSTATUSEX> {
    let mut s: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    s.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut s) } != 0).then_some(s)
}
