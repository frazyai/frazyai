// SPDX-License-Identifier: AGPL-3.0-only
//! No `llama-server` outlives the hub: a small program, `frazy-engine-guard`, sits between the two. It notices at once
//! when either has ended, however it ended, or when it's asked to stop.
//!
//! macOS has no "stop when my parent dies" flag, so the guard waits on kqueue. Linux has one (`PR_SET_PDEATHSIG`), but
//! it reacts to the end of the *thread* that started the process, and the hub starts the engine from a short-lived
//! one. So there the guard waits too, on pidfds, and only uses the flag for `llama-server`, which it starts from its
//! main thread: that covers the guard itself being killed.
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};

use super::process;

/// The program to start `llama-server` through, from the engine's folder.
pub const PROGRAM: Option<&str> = Some("frazy-engine-guard");

/// Held by whoever started a process that must not outlive it. Here the guard program sees to that.
pub struct Tied;

pub fn tie(_child: &Child) -> std::io::Result<Tied> {
    Ok(Tied)
}

const GRACE: Duration = Duration::from_secs(4);

/// The whole `frazy-engine-guard` program:
///
///   frazy-engine-guard --parent PID --pidfile PATH -- /path/to/llama-server ARGS...
///
/// It starts the server, then waits for whichever comes first: the hub ending (for any reason, `kill -9` included), the
/// server ending, or being asked to stop. When the hub or a request ends things, it asks the server to stop, and kills
/// it after a grace period.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (mut parent, mut pidfile, mut rest) = (None::<u32>, None::<String>, None::<Vec<String>>);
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

    prepare();
    let mut cmd = Command::new(server);
    let mut child = match server_command(cmd.args(server_args)).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("frazy-engine-guard: cannot start {server}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(p) = &pidfile {
        let _ = std::fs::write(p, child.id().to_string());
    }

    let code = match wait(parent, child.id()) {
        Event::ServerExited => {
            let st = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
            ExitCode::from(st as u8)
        }
        Event::ParentExited | Event::AskedToStop => {
            process::ask_to_stop(child.id());
            let t0 = Instant::now();
            while !matches!(child.try_wait(), Ok(Some(_))) {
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

#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    ParentExited,
    ServerExited,
    AskedToStop,
}

/// Call first: from here on, being asked to stop is an [`Event`] instead of the end of the guard.
fn prepare() {
    unsafe {
        // A blocked-signal mask is inherited across exec, and the hub blocks these.
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        if cfg!(target_os = "linux") {
            // signalfd reads signals that are blocked.
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGINT);
        } else {
            // kqueue sees signals that are ignored.
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
            libc::signal(libc::SIGINT, libc::SIG_IGN);
        }
        libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
    }
}

/// Give the server ordinary signal handling back (what [`prepare`] did is inherited).
fn server_command(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt;
    unsafe {
        command.pre_exec(|| {
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            #[cfg(target_os = "linux")]
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        })
    }
}

/// Wait for whichever comes first. `parent` started this process, and this process started `server`.
fn wait(parent: u32, server: u32) -> Event {
    let (parent, server) = (parent as i32, server as i32);
    unsafe { wait_in_kernel(parent, server) }.unwrap_or_else(|| poll(parent, server))
}

/// For a system without the calls above (Linux before 5.3): look five times a second.
fn poll(parent: i32, server: i32) -> Event {
    loop {
        if unsafe { libc::getppid() } != parent {
            return Event::ParentExited;
        }
        let mut status: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT; // the guard collects its exit code later
        let r = unsafe { libc::waitid(libc::P_PID, server as _, &mut status, options) };
        if r != 0 || unsafe { status.si_pid() } == server {
            return Event::ServerExited;
        }
        let mut pending: libc::sigset_t = unsafe { std::mem::zeroed() };
        unsafe { libc::sigpending(&mut pending) };
        if [libc::SIGTERM, libc::SIGINT]
            .iter()
            .any(|s| unsafe { libc::sigismember(&pending, *s) } == 1)
        {
            return Event::AskedToStop;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(target_os = "linux")]
unsafe fn wait_in_kernel(parent: i32, server: i32) -> Option<Event> {
    unsafe {
        let open = |pid: i32| libc::syscall(libc::SYS_pidfd_open, pid, 0) as i32;
        let gone = || *libc::__errno_location() == libc::ESRCH;
        let parent_fd = open(parent);
        if parent_fd < 0 {
            return gone().then_some(Event::ParentExited);
        }
        let server_fd = open(server);
        if server_fd < 0 {
            return gone().then_some(Event::ServerExited);
        }
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        let signal_fd = libc::signalfd(-1, &set, libc::SFD_CLOEXEC);
        if signal_fd < 0 {
            return None;
        }
        // The parent may have died before its pidfd was opened, and the number been given to another process.
        if libc::getppid() != parent {
            return Some(Event::ParentExited);
        }
        let wait = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut fds = [wait(parent_fd), wait(server_fd), wait(signal_fd)];
        loop {
            libc::poll(fds.as_mut_ptr(), 3, -1);
            if fds[2].revents != 0 {
                return Some(Event::AskedToStop);
            } else if fds[0].revents != 0 {
                return Some(Event::ParentExited);
            } else if fds[1].revents != 0 {
                return Some(Event::ServerExited);
            }
        }
    }
}

#[cfg(target_os = "macos")]
unsafe fn wait_in_kernel(parent: i32, server: i32) -> Option<Event> {
    unsafe {
        let kq = libc::kqueue();
        if kq < 0 {
            return None;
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
            ev(server as usize, libc::EVFILT_PROC, libc::NOTE_EXIT),
            ev(libc::SIGTERM as usize, libc::EVFILT_SIGNAL, 0),
            ev(libc::SIGINT as usize, libc::EVFILT_SIGNAL, 0),
        ];
        // Register each one on its own, so a parent that is already gone (ESRCH) is seen at once.
        for (i, c) in changes.iter().enumerate() {
            if libc::kevent(kq, c, 1, std::ptr::null_mut(), 0, std::ptr::null()) < 0 {
                match i {
                    0 => return Some(Event::ParentExited),
                    1 => return Some(Event::ServerExited),
                    _ => {}
                }
            }
        }
        // The parent may have died before we registered: then we were re-parented to launchd.
        if libc::getppid() != parent {
            return Some(Event::ParentExited);
        }
        loop {
            let mut out: libc::kevent = std::mem::zeroed();
            if libc::kevent(kq, std::ptr::null(), 0, &mut out, 1, std::ptr::null()) <= 0 {
                continue;
            }
            match out.filter {
                libc::EVFILT_SIGNAL => return Some(Event::AskedToStop),
                libc::EVFILT_PROC if out.ident == parent as usize => {
                    return Some(Event::ParentExited);
                }
                libc::EVFILT_PROC => return Some(Event::ServerExited),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_now_and_then_works_too() {
        let parent = unsafe { libc::getppid() };
        let mut server = Command::new("sh").args(["-c", "exit 7"]).spawn().unwrap();
        assert_eq!(poll(parent, server.id() as i32), Event::ServerExited);
        // Its exit code is still there for the guard.
        assert_eq!(server.wait().unwrap().code(), Some(7));
        let mut server = Command::new("sleep").arg("60").spawn().unwrap();
        assert_eq!(poll(parent + 1, server.id() as i32), Event::ParentExited);
        server.kill().unwrap();
        server.wait().unwrap();
    }
}
