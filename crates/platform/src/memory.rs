// SPDX-License-Identifier: AGPL-3.0-only
//! How much memory there is for a model, in bytes.
pub use system::{available, for_gpu, total};

#[cfg(target_os = "linux")]
mod system {
    pub fn total() -> u64 {
        meminfo("MemTotal:").unwrap_or(0)
    }

    /// What the system could hand out now without swapping.
    pub fn available() -> Option<u64> {
        meminfo("MemAvailable:")
    }

    /// Not known here yet: a graphics card has memory of its own, and reading how much comes with trying real cards
    /// (ROADMAP → 1e). The fit check then counts on ordinary memory only.
    pub fn for_gpu() -> Option<u64> {
        None
    }

    fn meminfo(name: &str) -> Option<u64> {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
        Some(kib * 1024)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, c_void};

    #[link(name = "Metal", kind = "framework")]
    unsafe extern "C" {
        fn MTLCreateSystemDefaultDevice() -> *mut c_void;
    }
    #[link(name = "objc")]
    unsafe extern "C" {
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        fn objc_release(obj: *mut c_void);
    }

    /// How much the GPU may use of it: Metal's `recommendedMaxWorkingSetSize`, the limit `llama.cpp` itself plans
    /// against, read through the Objective-C runtime so no extra crate is needed. `None` without a Metal device.
    pub fn for_gpu() -> Option<u64> {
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

    pub fn total() -> u64 {
        sysctl_u64(c"hw.memsize").unwrap_or(0)
    }

    /// What the system could hand out now without swapping: free + inactive + purgeable + speculative pages.
    pub fn available() -> Option<u64> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_make_sense() {
        let gib = 1 << 30;
        assert!(total() > gib, "{}", total());
        let free = available().unwrap();
        assert!(free > 0 && free <= total(), "{free} of {}", total());
        assert!(for_gpu().is_none_or(|g| g > gib / 2 && g <= total()));
    }
}
