// SPDX-License-Identifier: AGPL-3.0-only
//! How much memory the GPU may use: Metal's `recommendedMaxWorkingSetSize`, read through the
//! Objective-C runtime so no extra crate is needed. This is the limit `llama.cpp` itself plans against.
use std::ffi::{c_char, c_void};

#[link(name = "Metal", kind = "framework")]
extern "C" {
    fn MTLCreateSystemDefaultDevice() -> *mut c_void;
}
#[link(name = "objc")]
extern "C" {
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn objc_release(obj: *mut c_void);
}

/// Bytes, or `None` when there is no Metal device.
pub fn recommended_max_working_set() -> Option<u64> {
    unsafe {
        let dev = MTLCreateSystemDefaultDevice();
        if dev.is_null() {
            return None;
        }
        let send: extern "C" fn(*mut c_void, *mut c_void) -> u64 =
            std::mem::transmute(objc_msgSend as *const ());
        let v = send(
            dev,
            sel_registerName(c"recommendedMaxWorkingSetSize".as_ptr()),
        );
        objc_release(dev);
        Some(v)
    }
}

pub fn total_ram() -> u64 {
    sysctl_u64(c"hw.memsize").unwrap_or(0)
}

/// Memory the system could hand out now without swapping: free + inactive + purgeable + speculative pages.
pub fn available_ram() -> Option<u64> {
    let out = std::process::Command::new("vm_stat").output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let page: u64 = s
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let mut pages = 0;
    for line in s.lines() {
        let l = line.trim_start();
        if [
            "Pages free:",
            "Pages inactive:",
            "Pages purgeable:",
            "Pages speculative:",
        ]
        .iter()
        .any(|p| l.starts_with(p))
        {
            pages += l
                .rsplit(' ')
                .next()?
                .trim_end_matches('.')
                .parse::<u64>()
                .ok()?;
        }
    }
    Some(pages * page)
}

fn sysctl_u64(name: &std::ffi::CStr) -> Option<u64> {
    let mut v: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    let r = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut v as *mut u64 as *mut _,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0).then_some(v)
}
