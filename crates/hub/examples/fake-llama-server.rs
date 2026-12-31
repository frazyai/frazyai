// SPDX-License-Identifier: AGPL-3.0-only
//! A stand-in for the bundled `llama-server` program, for the hub's tests: takes the same `--port` and
//! `LLAMA_API_KEY`, and answers every chat with a few words, or slowly if it's asked to go "slowly". Asked to
//! "crash", it exits.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn main() {
    #[cfg(unix)]
    without_the_real_guard();
    let args: Vec<String> = std::env::args().collect();
    let value = |name: &str| {
        let i = args.iter().position(|a| a == name).expect(name);
        args[i + 1].clone()
    };
    let key = std::env::var("LLAMA_API_KEY").unwrap();
    let key = format!("authorization: bearer {key}");
    let listener = TcpListener::bind(format!("127.0.0.1:{}", value("--port"))).unwrap();
    for conn in listener.incoming().flatten() {
        let key = key.clone();
        std::thread::spawn(move || answer(conn, &key));
    }
}

/// What the real guard does for llama-server. Windows needs no guard.
#[cfg(unix)]
fn without_the_real_guard() {
    // The hub blocks these signals, and a child inherits that.
    unsafe {
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
    }
    // Stop when the hub dies; the tests' stand-in guard can't see to that.
    // An orphan's new parent isn't always process 1, so look for a change.
    let parent = unsafe { libc::getppid() };
    std::thread::spawn(move || {
        while unsafe { libc::getppid() } == parent {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::process::exit(0);
    });
}

fn answer(mut conn: TcpStream, key: &str) -> Option<()> {
    let mut r = BufReader::new(conn.try_clone().ok()?);
    let (mut head, mut len) = (String::new(), 0);
    loop {
        let start = head.len();
        r.read_line(&mut head).ok()?;
        let line = head[start..].trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("content-length:") {
            len = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body).ok()?;
    if head.starts_with("GET /health") {
        return conn
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            .ok();
    }
    if !head.to_ascii_lowercase().contains(key) {
        return conn
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
            .ok();
    }
    if head.starts_with("POST /v1/chat/completions/input_tokens") {
        return conn
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 21\r\n\r\n{\"input_tokens\": 100}")
            .ok();
    }
    let body: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let asked = body["messages"].as_array()?.last()?["content"].as_str()?;
    if asked.contains("crash") {
        std::process::exit(9);
    }
    let (words, pause) = if asked.contains("slowly") {
        (500, 10)
    } else {
        (5, 0)
    };
    conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")
        .ok()?;
    for _ in 0..words {
        conn.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"word \"}}]}\n\n")
            .ok()?;
        std::thread::sleep(Duration::from_millis(pause));
    }
    conn.write_all(
        b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
    )
    .ok()
}
