// SPDX-License-Identifier: AGPL-3.0-only
//! The `frazy-hub` program with the real engine and a real model, on a sandbox folder. Needs the staged engine
//! (`engine/get.sh`) and the test model (`engine/get.sh model`), so it's ignored by default:
//!
//!   cargo test -p frazy-hub --test real_engine -- --ignored
//!
//! FRAZY_ENGINE_DIR and FRAZY_MODEL override where they are looked for.
mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use frazy_hub::client::Client;

fn engine_dir() -> PathBuf {
    std::env::var_os("FRAZY_ENGINE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine/stage"))
}

fn model() -> PathBuf {
    std::env::var_os("FRAZY_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::home_dir()
                .unwrap_or_default()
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

#[test]
#[ignore = "needs the staged engine and the test model"]
fn the_hub_with_the_real_engine() {
    assert!(
        engine_dir()
            .join(format!("llama-server{}", std::env::consts::EXE_SUFFIX))
            .is_file(),
        "run engine/get.sh first"
    );
    assert!(model().is_file(), "run engine/get.sh model first");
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
    let log = std::fs::read_to_string(home.join("run").join("hub.log")).unwrap();
    let started = log.lines().find(|l| l.contains("engine started"));
    eprintln!(
        "{}",
        started.expect("the log says how long the engine took")
    );
    assert_eq!(done["stopped"], false);
    let pid = common::engine_pid(&home);
    assert!(common::engine_runs(pid));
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

    // A private chat: the real engine writes nothing of it into its log or anywhere else in the data folder.
    let private = c.create_private().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (event, _) = c
        .private_reply(
            &private,
            "Spell the word marmalade, then explain it in one sentence.",
            |_, _| {},
        )
        .unwrap();
    assert_eq!(event, "done");
    let run = home.join("run");
    assert!(run.join("llama-server.log").is_file(), "the engine's log");
    for dir in [&home, &run] {
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let bytes = std::fs::read(file.path()).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            assert!(!text.contains("marmalade"), "{}", file.path().display());
        }
    }
    c.close_private(&private).unwrap();

    // Log-out: the hub stops the engine and takes its socket away.
    common::log_out(&hub);
    let status = hub.wait().unwrap();
    assert!(status.success(), "{status}");
    wait("llama-server to stop", Duration::from_secs(6), || {
        !common::engine_runs(pid)
    });
    assert!(!home.join("hub.sock").exists());

    // kill -9 of the hub mid-reply: llama-server goes down with it.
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
    let pid = common::engine_pid(&home);
    hub.kill().unwrap();
    hub.wait().unwrap();
    let t = Instant::now();
    wait("llama-server to go too", Duration::from_secs(6), || {
        !common::engine_runs(pid)
    });
    eprintln!(
        "llama-server gone {} ms after kill -9 of the hub",
        t.elapsed().as_millis()
    );

    // The next hub starts over the leftover socket file, and the chats written so far are there.
    let (mut hub, c) = start_hub(&home);
    let chats = c.chats().unwrap();
    assert_eq!(chats.as_array().unwrap().len(), 1);
    common::log_out(&hub);
    hub.wait().unwrap();
}
