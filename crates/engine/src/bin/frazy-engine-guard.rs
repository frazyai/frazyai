// SPDX-License-Identifier: AGPL-3.0-only
//! frazy-engine-guard --parent PID --pidfile PATH -- /path/to/llama-server ARGS...
//!
//! Sits between the hub and `llama-server`, so that the server never outlives the hub: it starts the server, then waits
//! for whichever comes first: the hub ending (for any reason, `kill -9` included), the server ending, or being asked to
//! stop. When the hub or a request ends things, it asks the server to stop, and kills it after a grace period. How it
//! notices is in `frazy_platform::guard`.
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use frazy_platform::guard::{self, Event};
use frazy_platform::process;

const GRACE: Duration = Duration::from_secs(4);

fn main() -> ExitCode {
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

    guard::prepare();
    let mut cmd = Command::new(server);
    let mut child = match guard::server_command(cmd.args(server_args)).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("frazy-engine-guard: cannot start {server}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Some(p) = &pidfile {
        let _ = std::fs::write(p, child.id().to_string());
    }

    let code = match guard::wait(parent, child.id()) {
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
