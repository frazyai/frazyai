// SPDX-License-Identifier: AGPL-3.0-only
//! The built app, with the hub and the real engine inside it, on a sandbox folder: it opens, starts both, gets over a
//! hub that stops, and leaves nothing running however it ends. It opens real windows and needs the built app and the
//! test model (see app/README.md), so it's ignored by default:
//!
//!   cargo test -p frazy-app --test opens -- --ignored --nocapture
//!
//! FRAZY_APP and FRAZY_MODEL override where they are looked for.
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use frazy_hub::client::Client;
use frazy_platform::process;

fn program() -> PathBuf {
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/release");
    let program = std::env::var_os("FRAZY_APP")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                built.join("bundle/macos/Frazy.app/Contents/MacOS/frazy")
            } else {
                built.join(format!("frazy{}", std::env::consts::EXE_SUFFIX))
            }
        });
    assert!(program.is_file(), "build the app first: app/README.md");
    program
}

fn model() -> PathBuf {
    let model = std::env::var_os("FRAZY_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::home_dir()
                .unwrap_or_default()
                .join(".cache/frazy-trials/models/Qwen3-0.6B-Q8_0.gguf")
        });
    assert!(model.is_file(), "run engine/get.sh model first");
    model
}

struct App {
    window: Child,
    home: PathBuf,
    client: Client,
    _dir: tempfile::TempDir,
}

/// A failed test leaves no window behind; its hub then stops by itself.
impl Drop for App {
    fn drop(&mut self) {
        let _ = self.window.kill();
        let _ = self.window.wait();
    }
}

impl App {
    fn open(model: Option<PathBuf>) -> App {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let mut command = Command::new(program());
        command.env("FRAZY_HOME", &home).env_remove("FRAZY_MODEL");
        if let Some(model) = model {
            command.env("FRAZY_MODEL", model);
        }
        App {
            window: command.spawn().unwrap(),
            client: Client::new(home.join("hub.sock")),
            home,
            _dir: dir,
        }
    }

    /// Only the page asks for the engine, so this also shows that the page loaded and can talk to the app.
    fn wait_for_engine(&self) -> u32 {
        // CI's Mac needs over half a minute to start the engine.
        wait("the engine to run", Duration::from_secs(120), || {
            self.client.engine_state().is_ok_and(|s| s == "running")
        });
        let pid = std::fs::read_to_string(self.home.join("run/llama-server.pid")).unwrap();
        let pid = pid.trim().parse().unwrap();
        assert!(process::is_running(pid, "llama-server"));
        pid
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.home.join("run/hub.log")).unwrap_or_default()
    }

    fn crash(&mut self) {
        self.window.kill().unwrap();
        self.window.wait().unwrap();
    }

    /// The hub holds this lock for as long as its process lives.
    fn hub_is_gone(&self) -> bool {
        std::fs::File::open(self.home.join("hub.lock")).is_ok_and(|f| f.try_lock().is_ok())
    }
}

fn wait(what: &str, limit: Duration, mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < limit, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("{what}: {:.2} s", t.elapsed().as_secs_f64());
}

#[test]
#[ignore = "opens windows; needs the built app and the test model"]
fn the_app_starts_everything_and_leaves_nothing_behind() {
    let mut app = App::open(Some(model()));
    let first = app.wait_for_engine();

    // The hub stops under an open window: the app starts another, and the page the engine.
    app.client.stop_hub().unwrap();
    wait("the first engine to go", Duration::from_secs(10), || {
        !process::is_running(first, "llama-server")
    });
    let second = app.wait_for_engine();
    assert_ne!(first, second);
    eprintln!("{}", app.log()); // where the time went, if it took long
    assert!(app.window.try_wait().unwrap().is_none());

    app.crash();
    wait("the hub to go too", Duration::from_secs(15), || {
        app.hub_is_gone()
    });
    assert!(!process::is_running(second, "llama-server"));
    assert!(app.log().contains("stopping (no window is open)"));
}

#[test]
#[ignore = "opens windows; needs the built app"]
fn a_crash_while_everything_starts_leaves_nothing_behind() {
    let mut app = App::open(Some(model()));
    wait("the hub to answer", Duration::from_secs(60), || {
        app.client.hello().is_ok()
    });
    app.crash();
    // A hub that saw no window yet waits 30 seconds for one.
    wait("the hub to go too", Duration::from_secs(45), || {
        app.hub_is_gone()
    });
    if let Ok(pid) = std::fs::read_to_string(app.home.join("run/llama-server.pid")) {
        let pid = pid.trim().parse().unwrap();
        wait("the engine to go", Duration::from_secs(6), || {
            !process::is_running(pid, "llama-server")
        });
    }
}

#[test]
#[ignore = "opens windows; needs the built app"]
fn without_a_model_the_app_opens_and_starts_no_engine() {
    let mut app = App::open(None);
    wait("the page to ask", Duration::from_secs(60), || {
        app.log().contains("GET /v1/engine 200")
    });
    wait(
        "the page to list the chats",
        Duration::from_secs(10),
        || app.log().contains("GET /v1/chats 200"),
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!app.log().contains("/v1/engine/start"));
    app.crash();
    wait("the hub to go too", Duration::from_secs(15), || {
        app.hub_is_gone()
    });
}
