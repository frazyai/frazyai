// SPDX-License-Identifier: AGPL-3.0-only
//! When the engine unloads and when the hub stops by itself, with the engine started as the app starts it: a
//! `llama-server` program, here a stand-in (`examples/fake-llama-server.rs`) behind a small stand-in guard.
mod common;
use common::engine_pid as pid;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use frazy_hub::client::Client;
use frazy_hub::folder;
use frazy_hub::hub::{self, Config, EngineSource, Timing};
use serde_json::{Value, json};

const SHORT: Duration = Duration::from_millis(250);
const NEVER: Duration = Duration::from_secs(3600);

struct TestHub {
    c: Client,
    home: PathBuf,
    serving: Option<JoinHandle<()>>,
    hub: std::sync::Arc<hub::Hub>,
    _dir: tempfile::TempDir,
}

impl Drop for TestHub {
    fn drop(&mut self) {
        self.hub.shutdown();
    }
}

fn timing(grace: Duration, idle: Duration) -> Timing {
    Timing {
        window_grace: grace,
        window_start: grace,
        engine_idle: Some(idle),
    }
}

fn start(for_window: bool, timing: Timing) -> TestHub {
    start_with(for_window, timing, |model| model)
}

fn start_with(
    for_window: bool,
    timing: Timing,
    choose: impl FnOnce(PathBuf) -> PathBuf,
) -> TestHub {
    let dir = tempfile::tempdir().unwrap();
    let (engine_dir, model) = common::stand_in_engine(dir.path());
    let model = choose(model);
    let home = dir.path().join("home");
    let running = hub::bind(Config {
        folder: folder::prepare(Some(&home), &[]).unwrap(),
        engine: EngineSource::Bundled {
            engine_dir,
            model,
            ctx: 4096,
        },
        max_tokens: 64,
        for_window,
        login_item: false,
        version: hub::VERSION.into(),
        timing,
    })
    .unwrap();
    let hub = running.hub();
    TestHub {
        c: Client::new(hub.folder().socket()),
        home,
        serving: Some(std::thread::spawn(move || running.serve())),
        hub,
        _dir: dir,
    }
}

impl TestHub {
    fn chat(&self) -> i64 {
        self.c.create_chat(None).unwrap()["id"].as_i64().unwrap()
    }
    fn answering(&self) -> bool {
        self.c.hello().is_ok()
    }
    /// The hub stopped by itself, and everything went with it.
    fn assert_stops(&mut self) {
        wait("the hub to stop", || !self.answering());
        self.serving.take().unwrap().join().unwrap();
        assert!(!self.home.join("hub.sock").exists());
        assert!(!pidfile(&self.home).exists(), "the engine stopped too");
    }
}

fn pidfile(home: &Path) -> PathBuf {
    home.join("run/llama-server.pid")
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(20), "waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Start a slow reply on another thread; returns once its first words are here.
fn slow_reply(c: &Client, id: i64) -> JoinHandle<(String, Value)> {
    let (c, (tx, rx)) = (c.clone(), mpsc::channel());
    let reply = std::thread::spawn(move || {
        c.reply(id, "Tell it slowly.", |e, _| {
            if e == "token" {
                let _ = tx.send(());
            }
        })
        .unwrap()
    });
    rx.recv_timeout(Duration::from_secs(20)).unwrap();
    reply
}

#[test]
fn an_idle_engine_unloads_and_comes_back() {
    let t = start(false, timing(NEVER, SHORT));
    assert_eq!(t.c.engine_state().unwrap(), "stopped");
    let id = t.chat();
    assert_eq!(t.c.reply(id, "Hello", |_, _| {}).unwrap().0, "done");
    assert_eq!(t.c.engine_state().unwrap(), "running");
    let first = pid(&t.home);
    wait("the engine to unload", || {
        t.c.engine_state().unwrap() == "stopped"
    });
    assert!(!common::engine_runs(first), "its process is gone");
    assert_eq!(t.c.reply(id, "Again", |_, _| {}).unwrap().0, "done");
    assert_ne!(pid(&t.home), first);
    let chat = t.c.chat(id).unwrap();
    assert_eq!(chat["messages"].as_array().unwrap().len(), 4);
}

#[test]
fn the_app_can_start_the_engine_ahead_of_a_reply() {
    let t = start(false, timing(NEVER, Duration::from_secs(2)));
    let ready = json!({ "state": "running", "model": "stand-in" });
    assert_eq!(t.c.start_engine().unwrap(), ready);
    let first = pid(&t.home);
    assert_eq!(t.c.start_engine().unwrap(), ready, "again does nothing");
    assert_eq!(pid(&t.home), first);
    // No reply came: it doesn't stay in memory for good.
    wait("the engine to unload", || {
        t.c.engine_state().unwrap() == "stopped"
    });
    assert!(!common::engine_runs(first));
}

#[test]
fn without_a_model_the_engine_says_so() {
    let t = start_with(false, timing(NEVER, NEVER), |_| PathBuf::new());
    let engine = t.c.engine().unwrap();
    assert_eq!(engine, json!({ "state": "stopped", "model": null }));
    assert_eq!(t.c.start_engine().unwrap_err().status, 409);
    let t = start_with(false, timing(NEVER, NEVER), |_| "gone.gguf".into());
    let e = t.c.start_engine().unwrap_err();
    assert!(e.status == 500 && e.message.contains("gone.gguf"), "{e}");
}

#[test]
fn the_engine_never_unloads_during_a_reply() {
    let t = start(false, timing(NEVER, Duration::from_millis(50)));
    let reply = slow_reply(&t.c, t.chat());
    let first = pid(&t.home);
    std::thread::sleep(Duration::from_millis(500)); // ten times the idle limit
    assert!(!reply.is_finished());
    assert_eq!(pid(&t.home), first);
    t.c.stop().unwrap();
    assert_eq!(reply.join().unwrap().0, "done");
    wait("the engine to unload", || {
        t.c.engine_state().unwrap() == "stopped"
    });
}

#[test]
fn a_crashed_engine_is_started_again() {
    let t = start(false, timing(NEVER, NEVER));
    let id = t.chat();
    assert_eq!(t.c.reply(id, "Please crash", |_, _| {}).unwrap().0, "error");
    wait("the crash to show", || {
        t.c.engine_state().unwrap() == "stopped"
    });
    assert_eq!(t.c.reply(id, "Hello", |_, _| {}).unwrap().0, "done");
}

#[test]
fn closing_the_last_window_stops_the_hub_and_its_engine() {
    let mut t = start(false, timing(SHORT, NEVER));
    let (one, two) = (t.c.open_window().unwrap(), t.c.open_window().unwrap());
    t.c.reply(t.chat(), "Hello", |_, _| {}).unwrap();
    drop(one);
    std::thread::sleep(SHORT * 3);
    assert!(t.answering(), "another window is still open");
    drop(two);
    t.assert_stops();
}

#[test]
fn a_window_that_restarts_keeps_the_hub() {
    let mut t = start(false, timing(Duration::from_secs(2), NEVER));
    drop(t.c.open_window().unwrap());
    let again = t.c.open_window().unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(t.answering());
    drop(again);
    t.assert_stops();
}

#[test]
fn keep_running_keeps_it_until_turned_off() {
    let mut t = start(false, timing(SHORT, NEVER));
    let s =
        t.c.change_settings(&json!({ "keep_running": true }))
            .unwrap();
    assert_eq!(
        s,
        json!({ "keep_running": true, "engine_idle_minutes": 10 })
    );
    drop(t.c.open_window().unwrap());
    std::thread::sleep(SHORT * 3);
    assert!(t.answering());
    t.c.change_settings(&json!({ "keep_running": false }))
        .unwrap();
    t.assert_stops();
}

#[test]
fn a_hub_started_for_a_window_doesnt_wait_for_ever() {
    start(true, timing(SHORT, NEVER)).assert_stops();
    // Started by hand it stays.
    let t = start(false, timing(SHORT, NEVER));
    std::thread::sleep(SHORT * 3);
    assert!(t.answering());
}

#[test]
fn the_hub_waits_for_a_reply_before_stopping() {
    let mut t = start(false, timing(SHORT, NEVER));
    let reply = slow_reply(&t.c, t.chat());
    drop(t.c.open_window().unwrap());
    std::thread::sleep(SHORT * 3);
    assert!(!reply.is_finished() && t.answering());
    t.c.stop().unwrap();
    assert_eq!(reply.join().unwrap().0, "done");
    t.assert_stops();
}

#[test]
fn shutting_down_mid_reply_saves_what_was_written() {
    let t = start(false, timing(NEVER, NEVER));
    let id = t.chat();
    let reply = slow_reply(&t.c, id);
    t.hub.shutdown();
    let db = t.home.join("chatrecall.db");
    let archive = chatrecall_core::Archive::open(&db.to_string_lossy()).unwrap();
    let saved = chatrecall_core::archive::messages(&archive, id, false).unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved[1].content.starts_with("word "));
    assert_eq!(reply.join().unwrap().1["stopped"], true);
    assert!(!pidfile(&t.home).exists());
}

#[test]
fn settings_are_checked_and_a_damaged_file_stops_the_hub() {
    let t = start(false, timing(NEVER, NEVER));
    let err =
        t.c.change_settings(&json!({ "engine_idle_minutes": 0 }))
            .unwrap_err();
    assert_eq!(err.status, 400);
    assert_eq!(t.c.change_settings(&json!([])).unwrap_err().status, 400);
    t.c.change_settings(&json!({ "engine_idle_minutes": null }))
        .unwrap();
    assert_eq!(
        t.c.settings().unwrap(),
        json!({ "keep_running": false, "engine_idle_minutes": null })
    );
    let dir = tempfile::tempdir().unwrap();
    let folder = folder::prepare(Some(dir.path()), &[]).unwrap();
    std::fs::write(dir.path().join("settings.json"), "{oops").unwrap();
    let bound = hub::bind(Config {
        folder,
        engine: EngineSource::Bundled {
            engine_dir: PathBuf::new(),
            model: PathBuf::new(),
            ctx: 1,
        },
        max_tokens: 1,
        for_window: false,
        login_item: false,
        version: hub::VERSION.into(),
        timing: Timing::default(),
    });
    assert!(bound.err().unwrap().to_string().contains("damaged"));
}

#[test]
fn private_chats_go_with_the_last_window_even_if_the_hub_stays() {
    let t = start(false, timing(NEVER, NEVER));
    t.c.change_settings(&json!({ "keep_running": true }))
        .unwrap();
    let (one, two) = (t.c.open_window().unwrap(), t.c.open_window().unwrap());
    let id = t.c.create_private().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (c, (tx, rx)) = (t.c.clone(), mpsc::channel());
    let reply = std::thread::spawn(move || {
        c.private_reply(&id, "Tell it slowly.", |e, _| {
            if e == "token" {
                let _ = tx.send(());
            }
        })
    });
    rx.recv_timeout(Duration::from_secs(20)).unwrap();
    let open = || t.c.private_chats().unwrap().as_array().unwrap().len();
    drop(one);
    std::thread::sleep(SHORT);
    assert_eq!(open(), 1, "another window is still open");
    drop(two);
    wait("the private chat to go", || open() == 0);
    assert_eq!(reply.join().unwrap().unwrap().0, "error");
    assert!(t.answering());

    // One that was asked for as the last window went isn't there for the next.
    t.c.create_private().unwrap();
    let _next = t.c.open_window().unwrap();
    assert_eq!(open(), 0);
}
