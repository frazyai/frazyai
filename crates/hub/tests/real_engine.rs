// SPDX-License-Identifier: AGPL-3.0-only
//! The `frazy-hub` program with the real engine and a real model, on a sandbox folder. Needs the staged engine
//! (`trials/engine/stage.sh`) and the test model (`trials/engine/fetch.sh`), so it's ignored by default:
//!
//!   cargo test -p frazy-hub --test real_engine -- --ignored
//!
//! FRAZY_ENGINE_DIR and FRAZY_MODEL override where they are looked for.
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use frazy_hub::client::Client;

fn engine_dir() -> PathBuf {
    std::env::var_os("FRAZY_ENGINE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../trials/engine/vendor/stage/engine")
        })
}

fn model() -> PathBuf {
    std::env::var_os("FRAZY_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf")
        })
}

fn start_hub(home: &Path) -> (Child, Client) {
    let child = Command::new(env!("CARGO_BIN_EXE_frazy-hub"))
        .args(["--data-folder", home.to_str().unwrap()])
        .args(["--engine-dir", engine_dir().to_str().unwrap()])
        .args(["--model", model().to_str().unwrap()])
        .args(["--ctx", "4096", "--max-tokens", "300"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let client = Client::new(home.join("hub.sock"));
    wait("the hub to answer", Duration::from_secs(10), || {
        client.hello().is_ok()
    });
    (child, client)
}

fn wait(what: &str, limit: Duration, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < limit, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn server_pid(home: &Path) -> i32 {
    std::fs::read_to_string(home.join("run/llama-server.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

#[test]
#[ignore = "needs the staged engine and the test model"]
fn the_hub_with_the_real_engine() {
    assert!(
        engine_dir().join("llama-server").is_file(),
        "run trials/engine/stage.sh first"
    );
    assert!(model().is_file(), "run trials/engine/fetch.sh first");
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let (mut hub, c) = start_hub(&home);

    // The engine starts with the first reply.
    let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let t = Instant::now();
    let (event, done) = c
        .reply(
            id,
            "In one short sentence: why do tomatoes like sun?",
            |_, _| {},
        )
        .unwrap();
    eprintln!(
        "first reply (engine start included): {:.2} s",
        t.elapsed().as_secs_f64()
    );
    assert_eq!(event, "done", "{done}");
    assert_eq!(done["stopped"], false);
    let pid = server_pid(&home);
    assert!(alive(pid));
    let chat = c.chat(id).unwrap();
    assert!(
        !chat["messages"][1]["content"]
            .as_str()
            .unwrap()
            .trim()
            .is_empty()
    );
    assert_eq!(chat["messages"][1]["model"], "Qwen3-0.6B-Q8_0");

    // Stop a long reply after a few tokens.
    let (mut got, stopper) = (0, c.clone());
    let (_, done) = c
        .reply(
            id,
            "Write a long essay about the history of gardening.",
            |e, _| {
                if e == "token" {
                    got += 1;
                    if got == 3 {
                        stopper.stop().unwrap();
                    }
                }
            },
        )
        .unwrap();
    assert_eq!(done["stopped"], true);
    assert!(got < 40, "{got} tokens after Stop");
    assert_eq!(c.chat(id).unwrap()["messages"].as_array().unwrap().len(), 4);

    assert!(
        !c.search("tomatoes", 5).unwrap()["hits"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(c.delete(id).unwrap()["deleted"], true);
    assert!(
        c.search("tomatoes", 5).unwrap()["hits"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // SIGTERM: the hub stops the engine and takes its socket away.
    unsafe { libc::kill(hub.id() as i32, libc::SIGTERM) };
    let status = hub.wait().unwrap();
    assert!(status.success(), "{status}");
    wait("llama-server to stop", Duration::from_secs(6), || {
        !alive(pid)
    });
    assert!(!home.join("hub.sock").exists());

    // kill -9 of the hub mid-reply: the guard takes llama-server down with it.
    let (mut hub, c) = start_hub(&home);
    let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let c2 = c.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = c2.reply(id, "Count slowly from one to five hundred.", |e, _| {
            if e == "token" {
                let _ = tx.send(());
            }
        });
    });
    rx.recv_timeout(Duration::from_secs(60)).unwrap();
    let pid = server_pid(&home);
    hub.kill().unwrap();
    hub.wait().unwrap();
    let t = Instant::now();
    wait(
        "the guard to stop llama-server",
        Duration::from_secs(6),
        || !alive(pid),
    );
    eprintln!(
        "llama-server gone {} ms after kill -9 of the hub",
        t.elapsed().as_millis()
    );

    // The next hub starts over the leftover socket file, and the chats written so far are there.
    let (mut hub, c) = start_hub(&home);
    let chats = c.chats().unwrap();
    assert_eq!(chats.as_array().unwrap().len(), 1);
    unsafe { libc::kill(hub.id() as i32, libc::SIGTERM) };
    hub.wait().unwrap();
}
