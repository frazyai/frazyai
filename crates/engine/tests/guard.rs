// SPDX-License-Identifier: AGPL-3.0-only
//! The real `frazy-engine-guard`, with `sleep` as the server: the server ends whenever the guard's parent does, and
//! only then. Windows has no guard program (`frazy_platform::guard`).
#![cfg(unix)]
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const GUARD: &str = env!("CARGO_BIN_EXE_frazy-engine-guard");

fn guard(pidfile: &Path, server: &[&str]) -> Child {
    Command::new(GUARD)
        .args(["--parent", &std::process::id().to_string(), "--pidfile"])
        .arg(pidfile)
        .arg("--")
        .args(server)
        .spawn()
        .unwrap()
}

fn wait(what: &str, limit: f64, mut ok: impl FnMut() -> bool) -> f64 {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed().as_secs_f64() < limit, "waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
    t.elapsed().as_secs_f64()
}

fn server_pid(pidfile: &Path) -> i32 {
    let mut pid = None;
    wait("the pidfile", 10.0, || {
        pid = std::fs::read_to_string(pidfile)
            .ok()
            .and_then(|t| t.parse().ok());
        pid.is_some()
    });
    pid.unwrap()
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

#[test]
fn the_server_goes_when_the_parent_is_killed() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    // A shell as the parent, so it can be killed.
    let mut parent = Command::new("sh")
        .arg("-c")
        .arg("\"$0\" --parent $$ --pidfile \"$1\" -- sleep 1000 & wait")
        .arg(GUARD)
        .arg(&pidfile)
        .spawn()
        .unwrap();
    let server = server_pid(&pidfile);
    assert!(alive(server));
    parent.kill().unwrap();
    parent.wait().unwrap();
    wait("the server to go", 2.0, || !alive(server));
    wait("the pidfile to go", 2.0, || !pidfile.exists());
}

#[test]
fn the_server_stays_when_only_the_thread_that_started_it_ends() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let path = pidfile.clone();
    let mut g = std::thread::spawn(move || guard(&path, &["sleep", "1000"]))
        .join()
        .unwrap();
    let server = server_pid(&pidfile);
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(server) && g.try_wait().unwrap().is_none());
    // Asked to stop, it takes the server with it.
    unsafe { libc::kill(g.id() as i32, libc::SIGTERM) };
    assert!(g.wait().unwrap().success());
    assert!(!alive(server) && !pidfile.exists());
}

#[test]
fn a_server_that_ignores_the_request_is_killed() {
    let dir = tempfile::tempdir().unwrap();
    let (pidfile, ready) = (dir.path().join("pid"), dir.path().join("ready"));
    let script = format!(
        "trap '' TERM; touch '{}'; while :; do sleep 0.1; done",
        ready.display()
    );
    let mut g = guard(&pidfile, &["sh", "-c", &script]);
    let server = server_pid(&pidfile);
    wait("the server to start", 10.0, || ready.exists());
    unsafe { libc::kill(g.id() as i32, libc::SIGTERM) };
    let took = wait("the guard to end", 8.0, || g.try_wait().unwrap().is_some());
    assert!(took > 3.5, "it had {took:.1} s to stop by itself");
    assert!(!alive(server));
}

#[test]
fn the_guard_ends_with_the_server_and_passes_its_code_on() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let mut g = guard(&pidfile, &["sh", "-c", "sleep 0.2; exit 7"]);
    assert_eq!(g.wait().unwrap().code(), Some(7));
    assert!(!pidfile.exists());
}

/// On macOS the server is left behind then, and the next engine start sweeps it (`engine::sweep_stale`).
#[test]
fn a_killed_guard_leaves_no_server_that_stays() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join(frazy_engine::engine::PIDFILE);
    // The sweep only touches a process that is called llama-server.
    let named = dir.path().join("llama-server");
    // Cargo puts examples in a folder next to the programs.
    std::fs::copy(Path::new(GUARD).with_file_name("examples/sleeper"), &named).unwrap();
    let mut g = guard(&pidfile, &[named.to_str().unwrap()]);
    let server = server_pid(&pidfile);
    wait("the server's own name", 10.0, || {
        frazy_platform::process::is_running(server as u32, "llama-server")
    });
    g.kill().unwrap();
    g.wait().unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(
            frazy_engine::engine::sweep_stale(dir.path()),
            Some(server as u32)
        );
    }
    wait("the server to go", 2.0, || !alive(server));
}
