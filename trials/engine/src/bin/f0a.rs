// SPDX-License-Identifier: AGPL-3.0-only
//! F0a trial runner.
//!
//!   f0a fit MODEL CTX            memory-fit check, without loading
//!   f0a chat MODEL PROMPT        start, stream a reply, stop
//!   f0a soak MODEL ROUNDS        start → stream → cancel midway → check idle → short reply → stop, repeated
//!   f0a crash MODEL ROUNDS       kill -9 the app while the server runs; the server must disappear
//!   f0a guard-kill MODEL         kill -9 the guard itself; the next start must sweep the orphan
//!   f0a measure MODEL CTX [fit-on]  load with --fit off (or let llama.cpp fit it) and measure (startup, memory, speed) against the fit check
//!
//! Environment: FRAZY_SERVER_DIR (default: vendor/b13368 next to Cargo.toml),
//! FRAZY_RUNTIME (default: $TMPDIR/frazy-engine-trial).
use frazy_engine_trial::engine::{Engine, EngineConfig};
use frazy_engine_trial::fit::{self, MIB};
use frazy_engine_trial::metal;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cmd = a.get(1).map(String::as_str).unwrap_or("");
    let model = a.get(2).map(PathBuf::from);
    let r = match (cmd, model) {
        ("fit", Some(m)) => fit_cmd(&m, arg_u64(&a, 3, 4096)),
        ("chat", Some(m)) => chat_cmd(
            &m,
            a.get(3)
                .map(String::as_str)
                .unwrap_or("Write a haiku about rivers."),
        ),
        ("soak", Some(m)) => soak(&m, arg_u64(&a, 3, 50) as usize),
        ("crash", Some(m)) => crash(&m, arg_u64(&a, 3, 10) as usize),
        ("guard-kill", Some(m)) => guard_kill(&m),
        ("measure", Some(m)) => measure(
            &m,
            arg_u64(&a, 3, 4096),
            a.get(4).map(String::as_str) == Some("fit-on"),
        ),
        ("hold", Some(m)) => hold(&m),
        _ => {
            eprintln!("usage: f0a fit|chat|soak|crash|guard-kill|measure MODEL [ARG]");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

type R = Result<(), Box<dyn std::error::Error>>;

fn arg_u64(a: &[String], i: usize, d: u64) -> u64 {
    a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d)
}

fn config(model: &std::path::Path, ctx: u32, extra: &[&str]) -> EngineConfig {
    let server_dir = std::env::var_os("FRAZY_SERVER_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor/b13368"));
    let runtime_dir = std::env::var_os("FRAZY_RUNTIME")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("frazy-engine-trial"));
    let guard = std::env::current_exe()
        .unwrap()
        .with_file_name("frazy-engine-guard");
    EngineConfig {
        server_dir,
        guard: Some(guard),
        model: model.to_path_buf(),
        ctx,
        extra_args: extra.iter().map(|s| s.to_string()).collect(),
        runtime_dir,
        ready_timeout: Duration::from_secs(120),
    }
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Every llama-server process on the machine (to prove none is left behind).
fn llama_servers() -> Vec<i32> {
    let out = Command::new("pgrep")
        .args(["-x", "llama-server"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect()
}

fn footprint_mib(pid: i32) -> Option<f64> {
    let out = Command::new("footprint")
        .arg(pid.to_string())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s
        .lines()
        .find(|l| l.trim_start().starts_with("phys_footprint:"))?;
    let mut it = line.split_whitespace().skip(1);
    let n: f64 = it.next()?.parse().ok()?;
    Some(match it.next()? {
        "KB" => n / 1024.0,
        "MB" => n,
        "GB" => n * 1024.0,
        _ => n,
    })
}

fn used_mib() -> f64 {
    (metal::total_ram() - metal::available_ram().unwrap_or(0)) as f64 / MIB
}

fn swap_used_mib() -> f64 {
    let out = Command::new("sysctl")
        .args(["-n", "vm.swapusage"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    s.split("used = ")
        .nth(1)
        .and_then(|r| r.split('M').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0.0)
}

fn stats(name: &str, v: &mut [f64], unit: &str) {
    if v.is_empty() {
        return;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    println!(
        "{name:<22} median {:>8.1} {unit}  p95 {:>8.1}  max {:>8.1}  (n={})",
        p(0.5),
        p(0.95),
        p(1.0),
        v.len()
    );
}

fn fit_cmd(model: &std::path::Path, ctx: u64) -> R {
    let e = fit::estimate(model, ctx)?;
    println!("model        {} ({})", model.display(), e.arch);
    println!("context      {} (trained: {:?})", e.ctx, e.ctx_train);
    println!(
        "estimate     weights {:.0} + KV {:.0} + compute {:.0} = {:.0} MiB",
        e.weights as f64 / MIB,
        e.kv as f64 / MIB,
        e.compute as f64 / MIB,
        e.total as f64 / MIB
    );
    println!(
        "GPU limit    {:.0} MiB (RAM {:.0} MiB, free now {:?} MiB)",
        e.limit as f64 / MIB,
        e.ram as f64 / MIB,
        e.available_now.map(|a| (a as f64 / MIB).round())
    );
    println!(
        "verdict      {:?}; largest context that fits: {}",
        e.verdict, e.max_ctx_fits
    );
    for n in &e.notes {
        println!("note         {n}");
    }
    Ok(())
}

fn chat_cmd(model: &std::path::Path, prompt: &str) -> R {
    let mut eng = Engine::start(&config(model, 4096, &[]))?;
    eprintln!(
        "[ready in {:.2}s on port {}]",
        eng.startup.as_secs_f64(),
        eng.port()
    );
    let mut s = eng.chat(json!([{"role": "user", "content": prompt}]), 256, false)?;
    while let Some(d) = s.next_delta() {
        let d = d?;
        print!("{}", d.content);
        std::io::stdout().flush()?;
        if let Some(t) = d.timings {
            eprintln!(
                "\n[{:.1} tok/s generation, {:.1} tok/s prompt]",
                t["predicted_per_second"].as_f64().unwrap_or(0.0),
                t["prompt_per_second"].as_f64().unwrap_or(0.0)
            );
        }
    }
    println!();
    let t = eng.stop(Duration::from_secs(5))?;
    eprintln!("[stopped in {:.0} ms]", t.as_secs_f64() * 1000.0);
    Ok(())
}

fn soak(model: &std::path::Path, rounds: usize) -> R {
    let before = llama_servers();
    if !before.is_empty() {
        return Err(format!("llama-server already running: {before:?}").into());
    }
    let (mut startup, mut first_tok, mut cancel_idle, mut stop_ms, mut tps) =
        (vec![], vec![], vec![], vec![], vec![]);
    let mut failures = vec![];
    for i in 0..rounds {
        let res: R = (|| {
            let mut eng = Engine::start(&config(model, 4096, &[]))?;
            startup.push(eng.startup.as_secs_f64() * 1000.0);
            let spid = eng.server_pid().ok_or("no server pid")?;

            // 1. A long reply, cancelled after 20 pieces.
            let t0 = Instant::now();
            let mut s = eng.chat(json!([{"role": "user", "content": "Count slowly from 1 to 500, one number per line."}]), 2000, false)?;
            let (mut n, mut got_first) = (0, false);
            while let Some(d) = s.next_delta() {
                let d = d?;
                if !d.content.is_empty() {
                    if !got_first {
                        first_tok.push(t0.elapsed().as_secs_f64() * 1000.0);
                        got_first = true;
                    }
                    n += 1;
                }
                if n == 20 {
                    break;
                }
            }
            if n < 20 {
                return Err(
                    format!("reply ended after {n} pieces, before the cancel point").into(),
                );
            }
            let tc = Instant::now();
            s.canceller().cancel();
            drop(s);
            loop {
                if !eng.busy()? {
                    break;
                }
                if tc.elapsed() > Duration::from_secs(3) {
                    return Err("server still busy 3 s after cancel".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            cancel_idle.push(tc.elapsed().as_secs_f64() * 1000.0);

            // 2. The server must still answer normally after a cancel.
            let mut s = eng.chat(
                json!([{"role": "user", "content": "Reply with the single word: ready"}]),
                16,
                false,
            )?;
            let mut text = String::new();
            let mut finished = false;
            while let Some(d) = s.next_delta() {
                let d = d?;
                text.push_str(&d.content);
                if let Some(t) = d.timings {
                    tps.push(t["predicted_per_second"].as_f64().unwrap_or(0.0));
                }
                finished |= d.finish_reason.is_some();
            }
            if !finished || text.trim().is_empty() {
                return Err(format!("second reply incomplete: {text:?}").into());
            }

            // 3. Stop, and the server process must be gone.
            stop_ms.push(eng.stop(Duration::from_secs(5))?.as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(20));
            if alive(spid) {
                return Err(format!("llama-server {spid} still alive after stop").into());
            }
            Ok(())
        })();
        if let Err(e) = res {
            eprintln!("round {i}: FAIL {e}");
            failures.push(i);
        } else if i % 10 == 9 {
            eprintln!("round {} ok", i + 1);
        }
    }
    let left = llama_servers();
    println!(
        "soak: {rounds} rounds, {} failures, stray llama-server after: {left:?}",
        failures.len()
    );
    stats("startup (warm)", &mut startup, "ms");
    stats("first token", &mut first_tok, "ms");
    stats("cancel → idle", &mut cancel_idle, "ms");
    stats("stop", &mut stop_ms, "ms");
    stats("generation", &mut tps, "tok/s");
    if failures.is_empty() && left.is_empty() {
        Ok(())
    } else {
        Err("soak failed".into())
    }
}

/// Internal: start the engine, print the server pid, then wait to be killed.
fn hold(model: &std::path::Path) -> R {
    let eng = Engine::start(&config(model, 4096, &[]))?;
    println!("{}", eng.server_pid().ok_or("no pid")?);
    std::io::stdout().flush()?;
    // Stream a reply forever-ish so the crash happens mid-generation.
    let mut s = eng.chat(
        json!([{"role": "user", "content": "Count from 1 to 5000."}]),
        8000,
        false,
    )?;
    while s.next_delta().is_some() {}
    std::thread::sleep(Duration::from_secs(3600));
    Ok(())
}

fn spawn_hold(
    model: &std::path::Path,
) -> Result<(std::process::Child, i32), Box<dyn std::error::Error>> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("hold")
        .arg(model)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
    let spid: i32 = line
        .trim()
        .parse()
        .map_err(|_| format!("hold printed {line:?}"))?;
    std::thread::sleep(Duration::from_millis(300)); // let generation start
    Ok((child, spid))
}

fn crash(model: &std::path::Path, rounds: usize) -> R {
    let mut gone_ms = vec![];
    let mut fails = 0;
    for i in 0..rounds {
        let (mut app, spid) = spawn_hold(model)?;
        unsafe { libc::kill(app.id() as i32, libc::SIGKILL) };
        let _ = app.wait();
        let t0 = Instant::now();
        while alive(spid) && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if alive(spid) {
            eprintln!("round {i}: FAIL llama-server {spid} survived the app's kill -9");
            unsafe { libc::kill(spid, libc::SIGKILL) };
            fails += 1;
        } else {
            gone_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    let left = llama_servers();
    println!("crash: {rounds} kill -9 of the app mid-reply, {fails} survivors, stray llama-server after: {left:?}");
    stats("server gone after", &mut gone_ms, "ms");
    if fails == 0 && left.is_empty() {
        Ok(())
    } else {
        Err("crash test failed".into())
    }
}

fn guard_kill(model: &std::path::Path) -> R {
    let (mut app, spid) = spawn_hold(model)?;
    // Find the guard: the server's parent.
    let out = Command::new("ps")
        .args(["-o", "ppid=", "-p", &spid.to_string()])
        .output()?;
    let gpid: i32 = String::from_utf8_lossy(&out.stdout).trim().parse()?;
    unsafe { libc::kill(gpid, libc::SIGKILL) };
    unsafe { libc::kill(app.id() as i32, libc::SIGKILL) };
    let _ = app.wait();
    std::thread::sleep(Duration::from_millis(500));
    let orphan = alive(spid);
    println!("guard killed with kill -9 (then the app): llama-server {spid} orphaned = {orphan}");
    // The next start sweeps it via the pidfile.
    let rt = config(model, 4096, &[]).runtime_dir;
    let swept = frazy_engine_trial::engine::sweep_stale(&rt);
    std::thread::sleep(Duration::from_millis(200));
    println!(
        "next start's sweep killed: {swept:?}; still alive = {}",
        alive(spid)
    );
    let left = llama_servers();
    println!("stray llama-server after: {left:?}");
    if left.is_empty() {
        Ok(())
    } else {
        Err("orphan left".into())
    }
}

fn measure(model: &std::path::Path, ctx: u64, fit_on: bool) -> R {
    fit_cmd(model, ctx)?;
    let est = fit::estimate(model, ctx)?;
    let (used0, swap0) = (used_mib(), swap_used_mib());
    // fit-on: let llama.cpp shrink what does not fit (safe for a model that would exceed RAM).
    let cfg = config(
        model,
        ctx as u32,
        if fit_on {
            &["--fit", "on"]
        } else {
            &["--fit", "off", "-ngl", "999"]
        },
    );
    let mut eng = match Engine::start(&cfg) {
        Ok(e) => e,
        Err(e) => {
            println!("RESULT load failed: {e}");
            return Ok(());
        }
    };
    let spid = eng.server_pid().ok_or("no pid")?;
    let idle_fp = footprint_mib(spid);
    let used_idle = used_mib() - used0;
    // A real reply to see that it works, and its speed.
    let mut s = eng.chat(
        json!([{"role": "user", "content": "Explain in about 150 words why rivers meander."}]),
        220,
        false,
    )?;
    let (mut tps, mut text, mut err) = (0.0, String::new(), None);
    while let Some(d) = s.next_delta() {
        match d {
            Ok(d) => {
                text.push_str(&d.content);
                if let Some(t) = d.timings {
                    tps = t["predicted_per_second"].as_f64().unwrap_or(0.0);
                }
            }
            Err(e) => {
                err = Some(e);
                break;
            }
        }
    }
    let busy_fp = footprint_mib(spid);
    let used_busy = used_mib() - used0;
    let swap_delta = swap_used_mib() - swap0;
    eng.stop(Duration::from_secs(5))?;
    // llama.cpp prints its device memory breakdown when it exits.
    let log = std::fs::read_to_string(cfg.runtime_dir.join(frazy_engine_trial::engine::LOGFILE))
        .unwrap_or_default();
    let projected = log
        .lines()
        .rev()
        .find(|l| l.contains("MTL0 (") && l.contains(" = "))
        .map(|l| l.split('|').nth(2).unwrap_or("").trim().to_string());
    let fit_lines: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("common_params_fit") || l.contains("llama_context: n_ctx "))
        .collect();
    for l in fit_lines {
        println!(
            "  log: {}",
            l.split_once(": ").map(|x| x.1).unwrap_or(l).trim()
        );
    }
    println!(
        "RESULT loaded in {:.2}s; reply {} chars at {:.1} tok/s{}",
        eng.startup.as_secs_f64(),
        text.len(),
        tps,
        err.map(|e| format!(" (error: {e})")).unwrap_or_default()
    );
    println!(
        "  llama.cpp device breakdown [MiB]: {}",
        projected.unwrap_or_default()
    );
    println!("  our estimate {:.0} MiB; process footprint idle {:?} / after reply {:?} MiB (excludes mapped weights)", est.total as f64 / MIB, idle_fp, busy_fp);
    println!("  system memory used +{used_idle:.0} MiB idle, +{used_busy:.0} MiB after reply; swap +{swap_delta:.0} MiB");
    Ok(())
}
