// SPDX-License-Identifier: AGPL-3.0-only
//! Shared by the tests that start an engine the way the app does. What each system needs for that is here.
#![allow(dead_code)] // each test file uses some of it
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::Child;

use frazy_platform::process;

/// An engine folder with a stand-in `llama-server` (`examples/fake-llama-server.rs`) and guard, and a model file.
pub fn stand_in_engine(dir: &Path) -> (PathBuf, PathBuf) {
    let engine_dir = dir.join("engine");
    std::fs::create_dir(&engine_dir).unwrap();
    // Cargo puts examples in a folder next to the programs.
    let fake = Path::new(env!("CARGO_BIN_EXE_frazy-hub"))
        .with_file_name(format!("examples/fake-llama-server{EXE_SUFFIX}"));
    assert!(fake.is_file(), "cargo test builds {}", fake.display());
    let server = engine_dir.join(format!("llama-server{EXE_SUFFIX}"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(fake, server).unwrap();
    #[cfg(windows)]
    std::fs::copy(fake, server).unwrap();
    #[cfg(unix)]
    stand_in_guard(&engine_dir);
    let model = dir.join("stand-in.gguf");
    std::fs::write(&model, b"").unwrap();
    (engine_dir, model)
}

#[cfg(unix)]
fn stand_in_guard(engine_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // The real guard's command line: --parent PID --pidfile FILE -- SERVER ARGS
    let guard = engine_dir.join("frazy-engine-guard");
    std::fs::write(
        &guard,
        "#!/bin/sh\necho $$ > \"$4\"\nshift 5\nexec \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&guard, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The pid in an engine's pidfile.
pub fn engine_pid(home: &Path) -> u32 {
    let text = std::fs::read_to_string(home.join("run").join("llama-server.pid")).unwrap();
    text.trim().parse().unwrap()
}

pub fn engine_runs(pid: u32) -> bool {
    process::is_running(pid, "llama-server")
}

/// Tell a hub what the system tells it at log-out. The hub's log then says [`LOGGED_OUT`].
#[cfg(unix)]
pub fn log_out(hub: &Child) {
    unsafe { libc::kill(hub.id() as i32, libc::SIGTERM) };
}
#[cfg(unix)]
pub const LOGGED_OUT: &str = "stopping (signal 15)";

#[cfg(windows)]
pub fn log_out(hub: &Child) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let class: Vec<u16> = process::WINDOW_CLASS.encode_utf16().chain([0]).collect();
    let none = std::ptr::null_mut();
    let mut window = none;
    unsafe {
        loop {
            window = FindWindowExW(none, window, class.as_ptr(), std::ptr::null());
            assert!(!window.is_null(), "the hub has a hidden window");
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if pid == hub.id() {
                break;
            }
        }
        let mut agreed = 0;
        let (ask, wait) = (WM_QUERYENDSESSION, SMTO_NORMAL);
        assert!(SendMessageTimeoutW(window, ask, 0, 0, wait, 5000, &mut agreed) != 0);
        assert_eq!(agreed, 1);
        // The hub answers this one by ending, so don't wait for an answer.
        assert!(PostMessageW(window, WM_ENDSESSION, 1, 0) != 0);
    }
}
#[cfg(windows)]
pub const LOGGED_OUT: &str = "stopping (log-out)";
