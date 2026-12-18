// SPDX-License-Identifier: AGPL-3.0-only
//! frazy-engine-guard --parent PID --pidfile PATH -- /path/to/llama-server ARGS...
//!
//! macOS has no "kill my child when I die" flag (Linux's PR_SET_PDEATHSIG). This tiny helper sits
//! between the app and `llama-server`: it starts the server, then waits on kqueue for whichever comes
//! first — the app exiting (for any reason, `kill -9` included), the server exiting, or a SIGTERM/SIGINT
//! asking it to stop. When the app or a signal ends things, it stops the server (SIGTERM, then SIGKILL
//! after a grace period) and exits. It never outlives both.
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const GRACE: Duration = Duration::from_secs(4);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (mut parent, mut pidfile, mut rest) = (None::<i32>, None::<String>, None::<Vec<String>>);
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--parent" => {
                parent = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 2;
            }
            "--pidfile" => {
                pidfile = args.get(i + 1).cloned();
                i += 2;
            }
            "--" => {
                rest = Some(args[i + 1..].to_vec());
                break;
            }
            other => {
                eprintln!("frazy-engine-guard: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }
    let (Some(parent), Some(rest)) = (parent, rest) else {
        eprintln!("usage: frazy-engine-guard --parent PID [--pidfile PATH] -- SERVER ARGS...");
        return ExitCode::from(2);
    };
    let Some((server, server_args)) = rest.split_first() else {
        return ExitCode::from(2);
    };

    unsafe {
        // A blocked-signal mask is inherited across exec. Apps often start us from a thread that
        // blocks signals (a GCD worker in the SwiftUI app did), which left llama-server deaf to SIGTERM.
        let mut empty: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut empty);
        libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
        // Receive SIGTERM/SIGINT through kqueue instead of dying from them.
        libc::signal(libc::SIGTERM, libc::SIG_IGN);
        libc::signal(libc::SIGINT, libc::SIG_IGN);
    }

    let mut cmd = Command::new(server);
    cmd.args(server_args);
    // "Ignored" is inherited across exec too: give the server default SIGTERM/SIGINT handling back.
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("frazy-engine-guard: cannot start {server}: {e}");
            return ExitCode::from(1);
        }
    };
    let cpid = child.id() as i32;
    if let Some(p) = &pidfile {
        let _ = std::fs::write(p, cpid.to_string());
    }

    let reason = unsafe { wait_for_event(parent, cpid) };
    let code = match reason {
        Event::ServerExited => {
            let st = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
            ExitCode::from(st as u8)
        }
        Event::ParentExited | Event::Signal => {
            unsafe { libc::kill(cpid, libc::SIGTERM) };
            let t0 = Instant::now();
            loop {
                if let Ok(Some(_)) = child.try_wait() {
                    break;
                }
                if t0.elapsed() > GRACE {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            ExitCode::SUCCESS
        }
    };
    if let Some(p) = &pidfile {
        let _ = std::fs::remove_file(p);
    }
    code
}

enum Event {
    ParentExited,
    ServerExited,
    Signal,
}

unsafe fn wait_for_event(parent: i32, child: i32) -> Event {
    let kq = libc::kqueue();
    if kq < 0 {
        // Without kqueue, fall back to polling the parent.
        loop {
            if libc::getppid() != parent || libc::kill(parent, 0) != 0 {
                return Event::ParentExited;
            }
            let mut st = 0;
            if libc::waitpid(child, &mut st, libc::WNOHANG) == child {
                return Event::ServerExited;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let ev = |ident: usize, filter: i16, fflags: u32| libc::kevent {
        ident,
        filter,
        flags: libc::EV_ADD | libc::EV_ENABLE | libc::EV_ONESHOT,
        fflags,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    let changes = [
        ev(parent as usize, libc::EVFILT_PROC, libc::NOTE_EXIT),
        ev(child as usize, libc::EVFILT_PROC, libc::NOTE_EXIT),
        ev(libc::SIGTERM as usize, libc::EVFILT_SIGNAL, 0),
        ev(libc::SIGINT as usize, libc::EVFILT_SIGNAL, 0),
    ];
    // Register each one on its own, so a parent that is already gone (ESRCH) is seen at once.
    for (i, c) in changes.iter().enumerate() {
        if libc::kevent(kq, c, 1, std::ptr::null_mut(), 0, std::ptr::null()) < 0 {
            match i {
                0 => return Event::ParentExited,
                1 => return Event::ServerExited,
                _ => {}
            }
        }
    }
    // The parent may have died before we registered: then we were re-parented to launchd.
    if libc::getppid() != parent {
        return Event::ParentExited;
    }
    loop {
        let mut out: libc::kevent = std::mem::zeroed();
        let n = libc::kevent(kq, std::ptr::null(), 0, &mut out, 1, std::ptr::null());
        if n <= 0 {
            continue;
        }
        match out.filter {
            libc::EVFILT_SIGNAL => return Event::Signal,
            libc::EVFILT_PROC if out.ident == parent as usize => return Event::ParentExited,
            libc::EVFILT_PROC => return Event::ServerExited,
            _ => {}
        }
    }
}
