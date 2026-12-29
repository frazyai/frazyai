// SPDX-License-Identifier: AGPL-3.0-only
//! The `frazy-hub` program being killed, stopped, replaced and started again, with a stand-in engine.
mod common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use frazy_hub::client::Client;
use frazy_hub::folder;
use frazy_hub::hub::{self, Config, EngineSource, Timing};
use frazy_hub::launcher::{Launcher, Start, Status};
use frazy_platform::{ipc, process};

const HUB: &str = env!("CARGO_BIN_EXE_frazy-hub");
const LONG: Duration = Duration::from_secs(20);
/// In a message, to look for in places that must hold no chat text.
const SECRET: &str = "marmalade";

struct Sandbox {
    dir: tempfile::TempDir,
    args: Vec<OsString>,
    engine: (PathBuf, PathBuf),
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // Whatever hub a test leaves, started by the test or by a launcher.
        let _ = self.client().stop_hub();
    }
}

fn sandbox() -> Sandbox {
    let dir = tempfile::tempdir().unwrap();
    let engine = common::stand_in_engine(dir.path());
    let args = [
        "--engine-dir".into(),
        engine.0.clone().into_os_string(),
        "--model".into(),
        engine.1.clone().into_os_string(),
    ];
    Sandbox {
        dir,
        args: args.into(),
        engine,
    }
}

impl Sandbox {
    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }
    fn run(&self) -> PathBuf {
        self.home().join("run")
    }
    fn client(&self) -> Client {
        Client::new(self.home().join("hub.sock"))
    }
    fn spawn(&self, extra: &[&str]) -> Child {
        Command::new(HUB)
            .args(&self.args)
            .arg("--data-folder")
            .arg(self.home())
            .args(extra)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }
    /// Start a hub and wait until it answers.
    fn hub(&self, extra: &[&str]) -> (Child, Client) {
        let (child, c) = (self.spawn(extra), self.client());
        wait("the hub to answer", || c.hello().is_ok());
        (child, c)
    }
    fn launcher(&self) -> Launcher {
        Launcher::new(
            folder::prepare(Some(&self.home()), &[]).unwrap(),
            Start::Program {
                hub: HUB.into(),
                args: self.args.clone(),
            },
        )
    }
    fn draft(&self) -> PathBuf {
        self.run().join("reply.draft")
    }
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < LONG, "waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Begin a slow reply in a new chat; returns the chat and a channel that hears each piece of it.
fn slow_reply(c: &Client) -> (i64, Receiver<String>) {
    let id = c.create_chat(None).unwrap()["id"].as_i64().unwrap();
    let (c, (tx, rx)) = (c.clone(), mpsc::channel());
    std::thread::spawn(move || {
        let _ = c.reply(id, &format!("Tell it slowly, {SECRET}."), |e, d| {
            let _ = tx.send(format!("{e} {}", d["text"].as_str().unwrap_or("")));
        });
    });
    for _ in 0..6 {
        rx.recv_timeout(LONG).unwrap();
    }
    (id, rx)
}

/// The chat holds the question and a stopped reply with what was written so far, once.
fn assert_cut_reply_is_saved(c: &Client, id: i64) {
    let chat = c.chat(id).unwrap();
    let messages = chat["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    let text = messages[1]["content"].as_str().unwrap();
    assert!(text.starts_with("word word word word"), "{text:?}");
    assert_eq!(messages[1]["metadata"]["frazy"]["stopped"], true);
    assert_eq!(messages[1]["model"], "stand-in");
}

#[test]
fn a_killed_hub_loses_no_reply() {
    let s = sandbox();
    let (mut hub, c) = s.hub(&[]);
    let (id, _) = slow_reply(&c);
    assert!(s.draft().exists());
    let engine = common::engine_pid(&s.home());
    assert!(common::engine_runs(engine));
    hub.kill().unwrap();
    hub.wait().unwrap();
    wait("the engine to go too", || !common::engine_runs(engine));
    for _ in 0..2 {
        // Saved by the next hub, and not again by the one after it.
        let (mut hub, c) = s.hub(&[]);
        assert_cut_reply_is_saved(&c, id);
        assert!(!s.draft().exists());
        common::log_out(&hub);
        assert!(hub.wait().unwrap().success());
    }
}

#[test]
fn log_out_mid_reply_saves_it_and_leaves_no_chat_text_behind() {
    let s = sandbox();
    let (mut hub, c) = s.hub(&[]);
    let (id, _) = slow_reply(&c);
    c.search(SECRET, 5).unwrap();
    let t = Instant::now();
    common::log_out(&hub); // macOS gives it 20 s, Windows about 5
    assert_eq!(hub.wait().unwrap().code(), Some(0));
    assert!(t.elapsed() < Duration::from_secs(4));
    assert!(!s.home().join("hub.sock").exists() && !s.draft().exists());
    for f in std::fs::read_dir(s.run()).unwrap() {
        let path = f.unwrap().path();
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        for secret in [SECRET, "slowly", "word word"] {
            assert!(!text.contains(secret), "{secret:?} in {}", path.display());
        }
    }
    let log = std::fs::read_to_string(s.run().join("hub.log")).unwrap();
    assert!(log.contains("GET /v1/search 200") && log.contains(common::LOGGED_OUT));
    let (_hub, c) = s.hub(&[]);
    assert_cut_reply_is_saved(&c, id);
}

#[test]
fn the_window_comes_back_after_a_hub_crash() {
    let s = sandbox();
    let (tx, rx) = mpsc::channel();
    let launcher = s.launcher();
    std::thread::spawn(move || launcher.stay_connected(|st| tx.send(st).is_ok()));
    let next = || rx.recv_timeout(LONG).unwrap();
    let Status::Connected(c) = next() else {
        panic!("nothing was running, so it starts one")
    };
    let (id, _) = slow_reply(&c);
    let pid = hub_pid(&s.home());
    process::kill(pid);
    assert!(matches!(next(), Status::Lost));
    let Status::Connected(c) = next() else {
        panic!("it starts another")
    };
    assert_ne!(hub_pid(&s.home()), pid);
    assert_cut_reply_is_saved(&c, id);
}

/// The process that listens on the hub's socket.
fn hub_pid(home: &Path) -> u32 {
    let conn = ipc::connect(&home.join("hub.sock")).unwrap();
    ipc::peer(&conn).unwrap().pid.unwrap()
}

/// A hub of another version, in this process.
fn other_version(s: &Sandbox, version: &str) -> std::thread::JoinHandle<()> {
    let running = hub::bind(Config {
        folder: folder::prepare(Some(&s.home()), &[]).unwrap(),
        engine: EngineSource::Bundled {
            engine_dir: s.engine.0.clone(),
            model: s.engine.1.clone(),
            ctx: 4096,
        },
        max_tokens: 64,
        for_window: false,
        login_item: false,
        version: version.into(),
        timing: Timing::default(),
    })
    .unwrap();
    std::thread::spawn(move || running.serve())
}

#[test]
fn an_updated_app_replaces_the_old_hub_even_mid_reply() {
    let s = sandbox();
    let old = other_version(&s, "0.0.0");
    let (id, rx) = slow_reply(&s.client());
    let c = s.launcher().connect().unwrap();
    assert_eq!(c.version().unwrap(), hub::VERSION);
    old.join().unwrap();
    assert!(rx.iter().last().unwrap().starts_with("done"));
    assert_cut_reply_is_saved(&c, id);
}

#[test]
fn an_old_app_leaves_a_newer_hub_alone() {
    let s = sandbox();
    other_version(&s, "9.0.0");
    let err = s.launcher().connect().unwrap_err();
    assert!(err.contains("restart Frazy"), "{err}");
    assert_eq!(s.client().version().unwrap(), "9.0.0");
}

#[test]
fn an_app_with_the_wrong_hub_inside_says_so_instead_of_looping() {
    let s = sandbox();
    let mut launcher = s.launcher();
    launcher.version = "9.0.0".into();
    let err = launcher.connect().unwrap_err();
    assert!(err.contains("install Frazy again"), "{err}");
}

#[test]
fn two_windows_at_once_share_one_hub() {
    let s = sandbox();
    let both: Vec<_> = (0..2)
        .map(|_| {
            let l = s.launcher();
            std::thread::spawn(move || l.connect().map(|_| ()))
        })
        .collect();
    for w in both {
        w.join().unwrap().unwrap();
    }
    // The slower one's hub may still be starting. It ends by itself once it meets the other; stopping that first would
    // let it take over, and stay for the 30 s that it waits for a window.
    std::thread::sleep(Duration::from_millis(500));
}

#[test]
fn a_hub_that_cant_start_says_why_and_isnt_started_again() {
    let s = sandbox();
    std::fs::create_dir(s.home()).unwrap();
    let settings = s.home().join("settings.json");
    std::fs::write(&settings, "{oops").unwrap();
    assert_eq!(s.spawn(&[]).wait().unwrap().code(), Some(1));
    // macOS starts a Login Item again only if it fails.
    assert_eq!(s.spawn(&["--login-item"]).wait().unwrap().code(), Some(0));
    let problem = s.run().join("problem.txt");
    let text = std::fs::read_to_string(&problem).unwrap();
    assert!(text.contains("settings.json") && text.contains("damaged"));
    assert!(s.launcher().connect().unwrap_err().contains("damaged"));
    std::fs::remove_file(settings).unwrap();
    s.launcher().connect().unwrap();
    assert!(!problem.exists());
    // A second hub leaves the first alone, and that isn't a problem to show.
    assert_eq!(s.spawn(&[]).wait().unwrap().code(), Some(3));
    assert_eq!(s.spawn(&["--login-item"]).wait().unwrap().code(), Some(0));
    assert!(!problem.exists());
    assert!(s.client().hello().is_ok());
}

#[test]
fn a_login_item_that_keeps_crashing_gives_up() {
    let s = sandbox();
    for _ in 0..5 {
        let (mut hub, _) = s.hub(&["--login-item"]);
        hub.kill().unwrap();
        hub.wait().unwrap();
    }
    assert_eq!(s.spawn(&["--login-item"]).wait().unwrap().code(), Some(0));
    let text = std::fs::read_to_string(s.run().join("problem.txt")).unwrap();
    assert!(text.contains("5 times"), "{text}");
    // Opening the app tries again.
    s.launcher().connect().unwrap();
}

/// The files under `dir` that hold `text`. (On Windows a file another process has locked can't be read; those hold
/// no text.)
fn files_with(dir: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_with(&path, text));
        } else if path.is_file()
            && let Ok(bytes) = std::fs::read(&path)
            && (bytes.windows(text.len())).any(|w| w.eq_ignore_ascii_case(text.as_bytes()))
        {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_private_chat_never_reaches_the_disk() {
    let s = sandbox();
    let (mut hub, c) = s.hub(&[]);
    // First: this way of looking finds a saved chat, both in the archive and in the draft of its reply.
    let (id, saved) = slow_reply(&c);
    assert!(!files_with(&s.home(), SECRET).is_empty());
    assert_eq!(files_with(&s.home(), "word word"), [s.draft()]);
    c.stop().unwrap();
    while saved.recv().is_ok() {}
    c.rename(id, &format!("Seville {SECRET}")).unwrap();
    c.delete(id).unwrap();
    assert_eq!(files_with(&s.home(), SECRET), [] as [PathBuf; 0]);
    assert_eq!(files_with(&s.home(), "Seville"), [] as [PathBuf; 0]);

    let private = c.create_private().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let nowhere = |when: &str| {
        for text in [SECRET, "word word", private.as_str(), "private"] {
            assert_eq!(files_with(&s.home(), text), [] as [PathBuf; 0], "{when}");
        }
    };
    let ask = format!("Tell it slowly, {SECRET}.");
    let mut n = 0;
    c.private_reply(&private, &ask, |e, _| {
        if e == "token" {
            n += 1;
            if n == 5 {
                nowhere("while its reply is written");
                c.stop().unwrap();
            }
        }
    })
    .unwrap();
    assert!(n >= 5);
    nowhere("once it has a reply");
    c.close_private(&private).unwrap();
    assert_eq!(c.private_chat(&private).unwrap_err().status, 404);
    nowhere("once it is closed");

    // A hub killed in the middle of one leaves nothing, and the next knows nothing.
    let id = c.create_private().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (c2, (tx, rx)) = (c.clone(), mpsc::channel());
    std::thread::spawn(move || {
        let _ = c2.private_reply(&id, &ask, |_, _| {
            let _ = tx.send(());
        });
    });
    for _ in 0..6 {
        rx.recv_timeout(LONG).unwrap();
    }
    hub.kill().unwrap();
    hub.wait().unwrap();
    nowhere("after a crash");
    let (_hub, c) = s.hub(&[]);
    assert_eq!(c.private_chats().unwrap(), serde_json::json!([]));
    assert_eq!(c.chats().unwrap(), serde_json::json!([]));
    nowhere("in the next hub");
}
