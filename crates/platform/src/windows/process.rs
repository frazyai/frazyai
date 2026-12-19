// SPDX-License-Identifier: AGPL-3.0-only
//! Stopping other processes, and being asked to stop.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WAIT_TIMEOUT, WPARAM};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
};

use super::{check, wide};

/// Windows can't ask a program without a window to stop, so this ends it at once. Only used for `llama-server`, which
/// holds nothing that could be lost. (The hub is asked through its API.)
pub fn ask_to_stop(pid: u32) {
    kill(pid);
}

/// Stop a process at once.
pub fn kill(pid: u32) {
    if let Ok(p) = open(pid, PROCESS_TERMINATE) {
        unsafe { TerminateProcess(p.as_raw_handle(), 1) };
    }
}

fn open(pid: u32, access: u32) -> io::Result<OwnedHandle> {
    let p = unsafe { OpenProcess(access, 0, pid) };
    if p.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(p) })
}

/// Is `pid` running a program called `name` (without `.exe`)? Pids are used again, so look before stopping one from a
/// note.
pub fn is_running(pid: u32, name: &str) -> bool {
    let Ok(p) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) else {
        return false;
    };
    // A process that has ended can still be opened for as long as somebody holds it.
    if unsafe { WaitForSingleObject(p.as_raw_handle(), 0) } != WAIT_TIMEOUT {
        return false;
    }
    let mut path = vec![0u16; 32 << 10];
    let mut len = path.len() as u32;
    let found = unsafe {
        QueryFullProcessImageNameW(
            p.as_raw_handle(),
            PROCESS_NAME_WIN32,
            path.as_mut_ptr(),
            &mut len,
        )
    };
    if check(found).is_err() {
        return false;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]);
    Path::new(&path)
        .file_stem()
        .is_some_and(|f| f.eq_ignore_ascii_case(name))
}

/// Start `command` apart from this process: what stops this one from a terminal doesn't stop it. Without a window.
pub fn apart(command: &mut Command) -> &mut Command {
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
}

/// Start `command` without a window of its own: `llama-server` is a console program, and would open one.
pub fn without_window(command: &mut Command) -> &mut Command {
    command.creation_flags(CREATE_NO_WINDOW)
}

/// The ways the system or the user asks a program to stop: at log-out or shutdown, with Ctrl-C, by closing a terminal.
///
/// At log-out Windows only tells programs that have a window, so this makes one that is never shown. Windows goes on
/// as soon as a program has answered, and after about five seconds without waiting for it; so this answers by
/// ending: whoever waits here ends the process when it's done.
pub struct StopRequests(Receiver<&'static str>);

/// The class of the window that is never shown.
pub const WINDOW_CLASS: &str = "FrazyStopRequests";

static TELL: OnceLock<Sender<&'static str>> = OnceLock::new();

impl StopRequests {
    /// Take these requests over from here on. Once per process.
    pub fn take_over() -> StopRequests {
        let (tell, told) = mpsc::channel();
        let _ = TELL.set(tell);
        unsafe { SetConsoleCtrlHandler(Some(on_console), 1) };
        let (ready, is_ready) = mpsc::channel();
        std::thread::spawn(move || {
            let made = unsafe { hidden_window() };
            let _ = ready.send(());
            if made {
                unsafe { pump() }
            }
        });
        let _ = is_ready.recv();
        StopRequests(told)
    }

    /// Wait for one, and say which, for the log.
    pub fn wait(&self) -> String {
        match self.0.recv() {
            Ok(why) => why.into(),
            // Can't happen: the sender is never dropped. Waiting is what was asked for.
            Err(_) => wait_for_the_end(),
        }
    }
}

fn tell(why: &'static str) {
    if let Some(t) = TELL.get() {
        let _ = t.send(why);
    }
}

fn wait_for_the_end() -> ! {
    loop {
        std::thread::park();
    }
}

unsafe fn hidden_window() -> bool {
    let name = wide(WINDOW_CLASS);
    unsafe {
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(on_message);
        class.lpszClassName = name.as_ptr();
        RegisterClassW(&class);
        let (none, no_menu) = (std::ptr::null_mut(), std::ptr::null_mut());
        // Not a "message-only" window: those aren't told about a log-out.
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            none,
            no_menu,
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        !window.is_null()
    }
}

unsafe fn pump() {
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}

unsafe extern "system" fn on_message(w: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => 1, // go ahead
        // 0: the log-out was called off.
        WM_ENDSESSION if wp != 0 => {
            tell("log-out");
            wait_for_the_end()
        }
        WM_ENDSESSION => 0,
        _ => unsafe { DefWindowProcW(w, message, wp, lp) },
    }
}

unsafe extern "system" fn on_console(event: u32) -> i32 {
    match event {
        CTRL_C_EVENT | CTRL_BREAK_EVENT => tell("interrupted"),
        _ => {
            tell("the terminal was closed");
            wait_for_the_end() // returning would end the process at once
        }
    }
    1
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::process::{Child, Stdio};

    pub fn long_running() -> Child {
        Command::new("ping")
            .args(["-n", "1000", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn finds_a_process_by_name_and_stops_it() {
        let mut c = long_running();
        assert!(is_running(c.id(), "ping"));
        assert!(!is_running(c.id(), "llama-server"));
        ask_to_stop(c.id());
        c.wait().unwrap();
        assert!(!is_running(c.id(), "ping"));
    }
}
