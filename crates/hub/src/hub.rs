// SPDX-License-Identifier: AGPL-3.0-only
//! The hub: one process that owns the archive and the model engine, and answers the app on a socket file.
//!
//! API v1 (JSON; every request but `GET /v1/hello` and `POST /v1/hub/stop` carries `Frazy-Api: 1`. Those two must work
//! the same in every version: they are how an updated app finds and replaces an older hub):
//!
//! | Request | Answer |
//! |---|---|
//! | `GET /v1/hello` | the hub's name, version, API version and archive schema |
//! | `GET /v1/chats` | every chat with its message count, most recent first |
//! | `POST /v1/chats` `{"title"?}` | a new, empty chat |
//! | `GET /v1/chats/{id}` | the chat and its messages |
//! | `PATCH /v1/chats/{id}` `{"title"}` | renames a chat of Frazy's own; answers with the chat. It keeps its place in the list |
//! | `DELETE /v1/chats/{id}` | deletes it for good (the core's erase) |
//! | `GET /v1/chats/{id}/used` | `{"chats": [{"id", "title", "replies"}]}`: the other chats with replies that used this one ([`recall::used_in`]), so that the app can say so before it deletes it |
//! | `POST /v1/chats/{id}/reply` `{"content"}` | saves the message, then streams the model's reply as events: `start`, `token` (`{"text"}`), `looking` (`{"tool"}`: the model looks something up in the user's other chats, see [`crate::recall`]), then `done` (`{"stopped", "message_id", "tokens_per_second"}`) or `error` |
//! | `GET /v1/private` | the open private chats ([`crate::private`]), like `GET /v1/chats` |
//! | `POST /v1/private` | a new private chat; its ID is text |
//! | `GET /v1/private/{id}` | the private chat and its messages |
//! | `DELETE /v1/private/{id}` | closes it: it's forgotten, with the reply being written in it |
//! | `POST /v1/private/{id}/reply` `{"content"}` | like a saved chat's, but nothing is saved, and nothing looked up |
//! | `POST /v1/reply/stop` | stops the reply being written (what was written so far is saved, marked stopped) |
//! | `GET /v1/search?q=&limit=` | the user's own keyword search, best first |
//! | `GET /v1/window` | held open by the app for as long as its window is: one `ready` event, then nothing |
//! | `GET /v1/settings` | the settings (`keep_running`, `engine_idle_minutes`) |
//! | `PATCH /v1/settings` | changes the settings named in the body, and answers with all of them |
//! | `POST /v1/hub/stop` | stops the hub in good order (a reply being written is saved as stopped) |
//! | `GET /v1/engine` | `{"state", "model"}`: `running`, `stopped`, or `changing` (starting or stopping); `model` is its name, `null` if none is chosen |
//! | `POST /v1/engine/start` | starts the engine ahead of the first reply; answers like `GET /v1/engine` once it is ready, or 409 if no model is chosen |
//!
//! **When the hub stops by itself:** once the last window has closed (or crashed: the system closes its
//! connection either way) and [`Timing::window_grace`] has passed, unless `keep_running` is on or a reply is still
//! being written. A hub no window ever opened runs until it's told to stop, unless it was started for one
//! ([`Config::for_window`]). **When the engine unloads:** after `engine_idle_minutes` without a reply (or since
//! `POST /v1/engine/start`); the next reply starts it again. **When private chats go:** when they're closed, when the
//! last window has closed (at once, even if the hub keeps running), and when the hub stops.
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chatrecall_core::json::Json;
use chatrecall_core::models::{ConversationIn, MessageIn, StoredConversation, StoredMessage};
use chatrecall_core::{Archive, archive, search};
use frazy_engine::engine::{Client, Engine, EngineConfig};
use frazy_engine::http::Canceller;
use frazy_platform::ipc::{self, Listener, Stream};
use frazy_platform::{guard, random_hex};
use serde_json::{Value, json};

use crate::draft::{self, Draft};
use crate::folder::DataFolder;
use crate::http::{self, Request};
use crate::private::{self, PrivateChats};
use crate::recall::{self, Matches, Used};
use crate::room::Prompt;
use crate::settings::{ChangeError, Settings};
use crate::{log, starts};

/// The API this hub speaks. The app and the hub refuse each other when they differ.
pub const API_VERSION: u32 = 1;
/// Of the app and the hub in it, which always come together. A release build can set it with FRAZY_VERSION.
pub const VERSION: &str = match option_env!("FRAZY_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// How `frazy-hub` exits when another hub has the folder.
pub const EXIT_ALREADY_RUNNING: i32 = 3;
pub const API_HEADER: &str = "frazy-api";
/// The source name of chats the app writes, as ChatRecall's recall tools know it.
pub const SOURCE: &str = chatrecall_core::tools::FRAZY;
/// Of a title made from the first message.
const TITLE_CHARS: usize = 60;
/// Of a title the user types.
const MAX_TITLE_CHARS: usize = 200;

pub enum EngineSource {
    /// Start the bundled `llama-server` (in `engine_dir`, with `frazy-engine-guard` where the system needs it) when a reply first
    /// needs it.
    Bundled {
        engine_dir: PathBuf,
        model: PathBuf,
        ctx: u32,
    },
    /// Use a server that is already running (tests use a stand-in).
    Attached {
        client: Client,
        model_name: String,
        ctx: u32,
    },
}

pub struct Config {
    pub folder: DataFolder,
    pub engine: EngineSource,
    pub max_tokens: u32,
    /// Started by the app for its window: stop if no window connects within [`Timing::window_start`].
    pub for_window: bool,
    /// Started by macOS as a Login Item: give up after [`starts::MAX_CRASHES`] crashes in a row.
    pub login_item: bool,
    /// [`VERSION`], except in tests.
    pub version: String,
    pub timing: Timing,
}

#[derive(Debug, Clone)]
pub struct Timing {
    /// How long the hub waits after its last window closed, in case the window is only restarting.
    pub window_grace: Duration,
    /// How long a hub started for a window waits for it to connect.
    pub window_start: Duration,
    /// Instead of the `engine_idle_minutes` setting (tests can't wait for minutes).
    pub engine_idle: Option<Duration>,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            window_grace: Duration::from_secs(5),
            window_start: Duration::from_secs(30),
            engine_idle: None,
        }
    }
}

/// What decides when the engine unloads and when the hub stops.
#[derive(Default)]
struct Life {
    windows: usize,
    replying: bool,
    /// When to stop if no window is open by then. `None` until a window has been open (or is expected).
    stop_at: Option<Instant>,
    /// When the last reply ended; `None` while one is written and once the engine is unloaded.
    idle_since: Option<Instant>,
    /// [`Hub::shutdown`] has finished.
    stopped: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum ChatId {
    Saved(i64),
    Private(String),
}

struct Reply {
    chat: ChatId,
    canceller: Option<Canceller>,
    stop_requested: bool,
}

pub struct Hub {
    config: Config,
    archive: Mutex<Archive>,
    /// `reply` and `life` may be locked while holding it, never the other way round.
    private: Mutex<PrivateChats>,
    engine: Mutex<Option<Engine>>,
    reply: Mutex<Option<Reply>>,
    /// The last chat that outgrew the model's context, and the first of its messages that the model still gets.
    cut: Mutex<Option<(ChatId, usize)>>,
    settings: Mutex<Settings>,
    /// Never locked while holding another lock except `archive` and `private`; `settings` may be locked while holding it.
    life: Mutex<Life>,
    life_changed: Condvar,
    shutting_down: AtomicBool,
}

/// The one reply slot, claimed; freed when dropped, however the reply ends.
struct ReplySlot<'a>(&'a Hub);

impl Drop for ReplySlot<'_> {
    fn drop(&mut self) {
        *lock(&self.0.reply) = None;
        self.0.update_life(|l| {
            l.replying = false;
            l.idle_since = Some(Instant::now());
        });
    }
}

/// An open window, counted for as long as it lives.
struct Window<'a>(&'a Hub);

impl Drop for Window<'_> {
    fn drop(&mut self) {
        let grace = self.0.config.timing.window_grace;
        let mut last = false;
        self.0.update_life(|l| {
            l.windows -= 1;
            last = l.windows == 0;
            l.stop_at = Some(Instant::now() + grace);
        });
        if last {
            self.0.close_all_private();
        }
    }
}

/// Why a hub couldn't start.
#[derive(Debug, Clone, PartialEq)]
pub enum BindError {
    AlreadyRunning(PathBuf),
    /// Starting again won't help; also left in `run/problem.txt`.
    Problem(String),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::AlreadyRunning(folder) => {
                write!(f, "another hub is already running for {}", folder.display())
            }
            BindError::Problem(p) => write!(f, "{p}"),
        }
    }
}

/// A bound hub: holds the folder's single-instance lock for as long as it lives.
pub struct Running {
    listener: Listener,
    hub: Arc<Hub>,
    _lock: File,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while a lock was held doesn't leave the data half-written (SQLite transactions roll back), so go on.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Take the folder's single-instance lock, open the archive and bind the socket (readable only by its owner).
pub fn bind(config: Config) -> Result<Running, BindError> {
    let folder = config.folder.clone();
    let lock_file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.lock())
        .map_err(|e| BindError::Problem(format!("can't open the hub's lock file: {e}")))?;
    let patience = Instant::now() + Duration::from_secs(5);
    while let Err(e) = lock_file.try_lock() {
        if let std::fs::TryLockError::Error(e) = e {
            return Err(BindError::Problem(format!("can't lock the folder: {e}")));
        }
        // With no socket, the other hub is on its way out (or only just starting): see which.
        if folder.socket().exists() || Instant::now() > patience {
            return Err(BindError::AlreadyRunning(folder.path));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // The folder is this hub's now, so is its record of problems and crashes.
    let runtime = folder.runtime();
    let crashes = starts::begin(&runtime, now_ms());
    if crashes > 0 {
        log::write(&format!("the last hub crashed ({crashes} in a row)"));
    }
    let opened = if config.login_item && crashes >= starts::MAX_CRASHES {
        Err(format!(
            "Frazy's background hub crashed {crashes} times in a row, so it was stopped. Open Frazy to try again."
        ))
    } else {
        open(config, lock_file)
    };
    match opened {
        Ok(running) => {
            starts::clear_problem(&runtime);
            Ok(running)
        }
        Err(p) => {
            starts::set_problem(&runtime, &p);
            starts::end(&runtime);
            Err(BindError::Problem(p))
        }
    }
}

fn open(config: Config, lock_file: File) -> Result<Running, String> {
    let folder = config.folder.clone();
    let settings = Settings::load(&folder.path)?;
    let archive = Archive::open(&folder.archive().to_string_lossy())
        .map_err(|e| format!("can't open the archive: {e}"))?;
    // Holding the lock, any socket file left here is from a hub that is gone.
    let socket = folder.socket();
    let listener = Listener::bind(&socket)
        .map_err(|e| format!("can't listen on {}: {e}", socket.display()))?;
    let life = Life {
        stop_at: config
            .for_window
            .then(|| Instant::now() + config.timing.window_start),
        ..Default::default()
    };
    let running = Running {
        listener,
        hub: Arc::new(Hub {
            config,
            archive: Mutex::new(archive),
            private: Mutex::default(),
            engine: Mutex::new(None),
            reply: Mutex::new(None),
            cut: Mutex::new(None),
            settings: Mutex::new(settings),
            life: Mutex::new(life),
            life_changed: Condvar::new(),
            shutting_down: AtomicBool::new(false),
        }),
        _lock: lock_file,
    };
    if let Err((_, e)) = running.hub.recover_draft(&lock(&running.hub.archive)) {
        // Kept for the next try; the rest of the app works without it.
        log::write(&format!("a cut-off reply couldn't be saved: {e}"));
    }
    Ok(running)
}

impl Running {
    pub fn hub(&self) -> Arc<Hub> {
        self.hub.clone()
    }

    /// Answer connections until [`Hub::shutdown`] has finished; each connection gets its own thread.
    pub fn serve(self) {
        let hub = self.hub.clone();
        std::thread::spawn(move || hub.look_after_itself());
        loop {
            let conn = self.listener.accept();
            if self.hub.shutting_down.load(Ordering::SeqCst) {
                break;
            }
            let Ok(conn) = conn else { continue };
            let hub = self.hub.clone();
            std::thread::spawn(move || hub.handle(conn));
        }
        // Any connection can end the loop once a shutdown has begun; the caller may exit only when it's done.
        self.hub.wait_stopped();
    }
}

fn is_hub_stop(path: &str) -> bool {
    path.trim_end_matches('/') == "/v1/hub/stop"
}

/// Requests about private chats aren't logged at all: the log would tell when there was one.
fn is_private(path: &str) -> bool {
    path.split('/').nth(2) == Some("private")
}

fn private_message(
    role: &'static str,
    content: String,
    model: Option<String>,
    stopped: bool,
) -> private::Message {
    private::Message {
        id: 0, // given when it's added
        role,
        content,
        model,
        created_at: now_ms(),
        metadata: if stopped {
            json!({ "frazy": { "stopped": true } })
        } else {
            json!({})
        },
    }
}

fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut t: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        t = t.trim_end().to_string() + "…";
    }
    Some(t)
}

/// A title as the user typed it, on one line. `None` if it's empty.
fn clean_title(text: &str) -> Result<Option<String>, Fail> {
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err((
            400,
            format!("a title can have at most {MAX_TITLE_CHARS} characters"),
        ));
    }
    Ok(Some(title).filter(|t| !t.is_empty()))
}

fn to_in(m: &StoredMessage) -> MessageIn {
    MessageIn {
        key: m.key.clone(),
        position: m.position,
        role: m.role.clone(),
        content: m.content.clone(),
        thinking: m.thinking.clone(),
        model: m.model.clone(),
        created_at: m.created_at,
        metadata: m.metadata.clone(),
    }
}

/// A saved chat, to be written back with a change.
fn conv_in(c: &StoredConversation) -> ConversationIn {
    ConversationIn {
        source: c.source.clone(),
        source_id: c.source_id.clone(),
        title: c.title.clone(),
        model: c.model.clone(),
        system_prompt: c.system_prompt.clone(),
        created_at: c.created_at,
        updated_at: c.updated_at,
        metadata: c.metadata.clone(),
    }
}

/// An error answer: (HTTP status, message).
type Fail = (u16, String);

fn no_private() -> Fail {
    (404, "that private chat is closed".into())
}

fn internal(e: impl std::fmt::Display) -> Fail {
    (500, e.to_string())
}

impl Hub {
    pub fn folder(&self) -> &DataFolder {
        &self.config.folder
    }

    /// Stop the reply being written (what was written is saved), stop the engine, and remove the socket file.
    /// Returns when that is done, whoever began it.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return self.wait_stopped();
        }
        self.stop_reply();
        // Give the stopped reply time to be saved.
        let _ =
            self.life_changed
                .wait_timeout_while(lock(&self.life), Duration::from_secs(3), |l| l.replying);
        // An engine that is just starting holds this lock until it's ready. Don't wait that long: the guard stops
        // it when this process ends.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.engine.try_lock() {
                Ok(mut slot) => {
                    if let Some(mut e) = slot.take() {
                        let _ = e.stop(Duration::from_secs(5));
                    }
                    break;
                }
                Err(TryLockError::Poisoned(_)) => break,
                Err(TryLockError::WouldBlock) if Instant::now() > deadline => break,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        // Wake the accept loop so it sees the flag, then take the socket away.
        let socket = self.config.folder.socket();
        let _ = ipc::connect(&socket);
        let _ = std::fs::remove_file(&socket);
        starts::end(&self.config.folder.runtime());
        self.update_life(|l| l.stopped = true);
    }

    fn wait_stopped(&self) {
        drop(
            self.life_changed
                .wait_while(lock(&self.life), |l| !l.stopped),
        );
    }

    fn update_life(&self, change: impl FnOnce(&mut Life)) {
        change(&mut lock(&self.life));
        self.life_changed.notify_all();
    }

    /// Unloads the idle engine and stops the hub when its time comes (see the top of this file). Sleeps until the
    /// next of those moments, or until something changes, so an idle hub does nothing at all.
    fn look_after_itself(&self) {
        let mut life = lock(&self.life);
        loop {
            if self.shutting_down.load(Ordering::SeqCst) {
                return;
            }
            let (keep, idle) = {
                let s = lock(&self.settings);
                (s.keep_running, self.config.timing.engine_idle.or(s.idle()))
            };
            let stop_at = life
                .stop_at
                .filter(|_| life.windows == 0 && !life.replying && !keep);
            let unload_at = life.idle_since.zip(idle).map(|(t, d)| t + d);
            let now = Instant::now();
            if stop_at.is_some_and(|t| t <= now) {
                drop(life);
                log::write("stopping (no window is open)");
                return self.shutdown();
            }
            if unload_at.is_some_and(|t| t <= now) {
                life.idle_since = None;
                drop(life);
                self.unload_engine();
                life = lock(&self.life);
                continue;
            }
            life = match stop_at.into_iter().chain(unload_at).min() {
                Some(t) => {
                    self.life_changed
                        .wait_timeout(life, t - now)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self
                    .life_changed
                    .wait(life)
                    .unwrap_or_else(|e| e.into_inner()),
            };
        }
    }

    fn unload_engine(&self) {
        let reply = lock(&self.reply);
        if reply.is_some() {
            return; // one has just begun; its end starts the clock again
        }
        let mut slot = lock(&self.engine);
        // A reply may begin now, but it waits for the engine's lock: the old server is gone before a new one starts.
        drop(reply);
        if let Some(mut e) = slot.take() {
            let _ = e.stop(Duration::from_secs(5));
            log::write("engine unloaded (idle)");
        }
    }

    fn engine_state(&self) -> &'static str {
        match self.engine.try_lock() {
            Ok(mut slot) => {
                if slot.as_mut().is_some_and(Engine::alive) {
                    "running"
                } else {
                    "stopped"
                }
            }
            Err(_) => "changing",
        }
    }

    /// The name of the model the engine runs, if one is chosen.
    fn model_name(&self) -> Option<String> {
        match &self.config.engine {
            EngineSource::Attached { model_name, .. } => Some(model_name.clone()),
            EngineSource::Bundled { model, .. } => {
                model.file_stem().map(|s| s.to_string_lossy().into_owned())
            }
        }
    }

    fn engine_status(&self) -> Value {
        json!({ "state": self.engine_state(), "model": self.model_name() })
    }

    /// Start the engine before a reply needs it. Unused, it unloads like after a reply.
    fn start_engine(&self) -> Result<Value, Fail> {
        if self.model_name().is_none() {
            return Err((409, "no model is chosen yet".into()));
        }
        self.engine().map_err(internal)?;
        self.update_life(|l| {
            if !l.replying {
                l.idle_since = Some(Instant::now());
            }
        });
        Ok(self.engine_status())
    }

    /// Hold the connection open until the app's end closes.
    fn window(&self, conn: &mut Stream) -> Result<(), Fail> {
        let mut first = false;
        self.update_life(|l| {
            first = l.windows == 0;
            l.windows += 1;
        });
        let _open = Window(self);
        if first {
            // One that was asked for just as the last window went away.
            self.close_all_private();
        }
        if self.shutting_down.load(Ordering::SeqCst) {
            return Err((503, "the hub is stopping: start it again".into()));
        }
        http::start_events(conn)
            .and_then(|()| http::write_event(conn, "ready", &json!({})))
            .map_err(internal)?;
        let mut buf = [0u8; 64];
        while matches!(conn.read(&mut buf), Ok(n) if n > 0) {}
        Ok(())
    }

    fn change_settings(&self, changes: &Value) -> Result<Value, Fail> {
        let Some(changes) = changes.as_object() else {
            return Err((400, "send the settings to change as an object".into()));
        };
        let now = {
            let mut s = lock(&self.settings);
            s.change(changes).map_err(|e| match e {
                ChangeError::Invalid(m) => (400, m),
                ChangeError::NotSaved(m) => (500, m),
            })?;
            s.to_json()
        };
        let grace = self.config.timing.window_grace;
        self.update_life(|l| {
            // Turned off with no window open: the same wait as after closing one.
            if l.stop_at.is_some_and(|t| t < Instant::now() + grace) {
                l.stop_at = Some(Instant::now() + grace);
            }
        });
        Ok(now)
    }

    fn handle(&self, mut conn: Stream) {
        if !ipc::peer(&conn).is_ok_and(|p| p.same_user) {
            let _ = http::write_error(&mut conn, 403, "only the user who runs the hub may use it");
            return;
        }
        let _ = conn.set_read_timeout(Some(http::READ_TIMEOUT));
        let req = match http::read_request(&mut conn) {
            Ok(r) => r,
            Err(e) => {
                let _ = http::write_error(&mut conn, 400, &e.to_string());
                return;
            }
        };
        let _ = conn.set_read_timeout(None);
        // Logged: method, path and status only, never a query (searches) or a body (chat text).
        let status = match self.route(&mut conn, &req) {
            Ok(Some((status, body))) => {
                let _ = http::write_json(&mut conn, status, &body);
                status
            }
            Ok(None) => 200, // a streamed reply wrote its own answer
            Err((status, message)) => {
                let _ = http::write_error(&mut conn, status, &message);
                status
            }
        };
        // A path that isn't one of the hub's could hold anything.
        let path = if status == 404 || status == 426 {
            "(unknown)"
        } else {
            &req.path
        };
        if !is_private(&req.path) {
            log::write(&format!("{} {path} {status}", req.method));
        }
        if status == 200 && req.method == "POST" && is_hub_stop(&req.path) {
            drop(conn); // answered
            self.shutdown();
        }
    }

    fn route(&self, conn: &mut Stream, req: &Request) -> Result<Option<(u16, Value)>, Fail> {
        let parts: Vec<&str> = req.path.trim_end_matches('/').split('/').collect();
        let m = req.method.as_str();
        if parts == ["", "v1", "hello"] && m == "GET" {
            return self.hello().map(|v| Some((200, v)));
        }
        if is_hub_stop(&req.path) && m == "POST" {
            return Ok(Some((200, json!({ "stopping": true }))));
        }
        match req.header(API_HEADER) {
            Some(v) if v == API_VERSION.to_string() => {}
            other => {
                return Err((
                    426,
                    format!(
                        "this hub speaks API v{API_VERSION}, the app sent {}: restart Frazy so both are the same version",
                        other.map_or("none".to_string(), |v| format!("v{v}"))
                    ),
                ));
            }
        }
        let id = |s: &str| s.parse::<i64>().map_err(|_| (404, format!("no chat {s}")));
        let ok = |v: Value| Ok(Some((200, v)));
        let content = || {
            let body = req.json().map_err(|e| (400, e))?;
            match body["content"].as_str() {
                Some(t) if !t.trim().is_empty() => Ok(t.to_string()),
                _ => Err((
                    400,
                    "`content` is required: the message, as text".to_string(),
                )),
            }
        };
        match (m, parts.as_slice()) {
            ("GET", ["", "v1", "chats"]) => ok(self.chats()?),
            ("POST", ["", "v1", "chats"]) => {
                let body = req.json().map_err(|e| (400, e))?;
                let title = match &body["title"] {
                    Value::Null => None,
                    Value::String(s) => clean_title(s)?,
                    _ => return Err((400, "`title` must be text".into())),
                };
                Ok(Some((201, self.create_chat(title)?)))
            }
            ("GET", ["", "v1", "chats", n]) => ok(self.chat(id(n)?)?),
            ("PATCH", ["", "v1", "chats", n]) => {
                let body = req.json().map_err(|e| (400, e))?;
                let title = match body["title"].as_str().map(clean_title).transpose()? {
                    Some(Some(t)) => t,
                    _ => return Err((400, "`title` is required: the new name, as text".into())),
                };
                ok(self.rename(id(n)?, title)?)
            }
            ("DELETE", ["", "v1", "chats", n]) => ok(self.delete(id(n)?)?),
            ("GET", ["", "v1", "chats", n, "used"]) => ok(self.used(id(n)?)?),
            ("POST", ["", "v1", "chats", n, "reply"]) => {
                self.reply(conn, id(n)?, &content()?)?;
                Ok(None)
            }
            ("GET", ["", "v1", "private"]) => ok(lock(&self.private).list()),
            ("POST", ["", "v1", "private"]) => {
                let id = random_hex(8).map_err(internal)?;
                Ok(Some((201, lock(&self.private).create(id, now_ms()))))
            }
            ("GET", ["", "v1", "private", n]) => {
                ok(lock(&self.private).show(n).ok_or_else(no_private)?)
            }
            ("DELETE", ["", "v1", "private", n]) => ok(self.close_private(n)?),
            ("POST", ["", "v1", "private", n, "reply"]) => {
                self.private_reply(conn, n, content()?)?;
                Ok(None)
            }
            ("POST", ["", "v1", "reply", "stop"]) => ok(json!({ "stopped": self.stop_reply() })),
            ("GET", ["", "v1", "search"]) => {
                let q = req.param("q").unwrap_or("");
                let limit = match req.param("limit") {
                    None => 30,
                    Some(l) => l
                        .parse::<i64>()
                        .ok()
                        .filter(|n| (1..=500).contains(n))
                        .ok_or((400, "`limit` must be a number from 1 to 500".to_string()))?,
                };
                ok(self.search(q, limit)?)
            }
            ("GET", ["", "v1", "window"]) => {
                self.window(conn)?;
                Ok(None)
            }
            ("GET", ["", "v1", "settings"]) => ok(lock(&self.settings).to_json()),
            ("PATCH", ["", "v1", "settings"]) => {
                ok(self.change_settings(&req.json().map_err(|e| (400, e))?)?)
            }
            ("GET", ["", "v1", "engine"]) => ok(self.engine_status()),
            ("POST", ["", "v1", "engine", "start"]) => ok(self.start_engine()?),
            (
                _,
                ["", "v1", "hub", "stop"]
                | ["", "v1", "engine", "start"]
                | ["", "v1", "window" | "settings" | "engine"],
            )
            | (
                _,
                ["", "v1", "chats"]
                | ["", "v1", "chats", _]
                | ["", "v1", "chats", _, "reply" | "used"],
            )
            | (
                _,
                ["", "v1", "private"]
                | ["", "v1", "private", _]
                | ["", "v1", "private", _, "reply"],
            )
            | (_, ["", "v1", "reply", "stop"] | ["", "v1", "search"] | ["", "v1", "hello"]) => {
                Err((405, format!("{m} isn't used on {}", req.path)))
            }
            _ => Err((404, format!("nothing at {}", req.path))),
        }
    }

    fn hello(&self) -> Result<Value, Fail> {
        let schema = lock(&self.archive).schema_version().map_err(internal)?;
        Ok(json!({
            "service": "frazy-hub",
            "version": self.config.version,
            "api": API_VERSION,
            "schema": schema,
        }))
    }

    fn chats(&self) -> Result<Value, Fail> {
        let a = lock(&self.archive);
        let list = archive::summaries(&a, None, false).map_err(internal)?;
        serde_json::to_value(list).map_err(internal)
    }

    fn create_chat(&self, title: Option<String>) -> Result<Value, Fail> {
        let now = now_ms();
        let conv = ConversationIn {
            source: SOURCE.into(),
            source_id: random_hex(16).map_err(internal)?,
            title,
            model: None,
            system_prompt: None,
            created_at: Some(now),
            updated_at: Some(now),
            metadata: Json::empty_object(),
        };
        let a = lock(&self.archive);
        let r = archive::sync_conversation(&a, &conv, &[], now).map_err(internal)?;
        let stored = archive::get_conversation_by_id(&a, r.conversation_id)
            .map_err(internal)?
            .ok_or_else(|| internal("the new chat wasn't saved"))?;
        serde_json::to_value(stored).map_err(internal)
    }

    fn find(&self, a: &Archive, id: i64) -> Result<StoredConversation, Fail> {
        archive::get_conversation_by_id(a, id)
            .map_err(internal)?
            .ok_or((404, format!("no chat {id}")))
    }

    fn chat(&self, id: i64) -> Result<Value, Fail> {
        let a = lock(&self.archive);
        let conv = self.find(&a, id)?;
        let messages = archive::messages(&a, id, false).map_err(internal)?;
        Ok(json!({
            "conversation": serde_json::to_value(conv).map_err(internal)?,
            "messages": serde_json::to_value(messages).map_err(internal)?,
        }))
    }

    fn used(&self, id: i64) -> Result<Value, Fail> {
        let a = lock(&self.archive);
        let chat = self.find(&a, id)?;
        let chats = recall::used_in(&a, id, &chat.source_id).map_err(internal)?;
        Ok(json!({ "chats": chats }))
    }

    fn rename(&self, id: i64, title: String) -> Result<Value, Fail> {
        let a = lock(&self.archive);
        let conv = self.find(&a, id)?;
        if conv.source != SOURCE {
            return Err((
                409,
                format!(
                    "chat {id} was imported from another app, so it keeps its name; only Frazy's own chats can be renamed"
                ),
            ));
        }
        let messages = self.current(&a, id)?;
        // `updated_at` stays, and with it the chat's place in the list.
        let conv = ConversationIn {
            title: Some(title),
            ..conv_in(&conv)
        };
        archive::sync_conversation(&a, &conv, &messages, now_ms()).map_err(internal)?;
        serde_json::to_value(self.find(&a, id)?).map_err(internal)
    }

    fn close_private(&self, id: &str) -> Result<Value, Fail> {
        if !lock(&self.private).close(id) {
            return Err(no_private());
        }
        // Its reply has nowhere to go now. (One can't begin any more: that takes the chat.)
        self.stop_reply_if(|chat| matches!(chat, ChatId::Private(p) if p == id));
        Ok(json!({ "closed": true }))
    }

    fn close_all_private(&self) {
        lock(&self.private).close_all();
        self.stop_reply_if(|chat| matches!(chat, ChatId::Private(_)));
    }

    fn delete(&self, id: i64) -> Result<Value, Fail> {
        if lock(&self.reply)
            .as_ref()
            .is_some_and(|r| r.chat == ChatId::Saved(id))
        {
            return Err((
                409,
                "a reply is being written in this chat: stop it first".into(),
            ));
        }
        let a = lock(&self.archive);
        self.find(&a, id)?;
        archive::delete_conversation(&a, id, Some(now_ms())).map_err(internal)?;
        // Overwrite the freed pages too, so the deleted text is gone from the database files.
        archive::erase_leftovers(&a).map_err(internal)?;
        // The archive can give its ID to a new chat.
        lock(&self.cut).take_if(|(chat, _)| *chat == ChatId::Saved(id));
        Ok(json!({ "deleted": true }))
    }

    fn search(&self, q: &str, limit: i64) -> Result<Value, Fail> {
        let opts = search::Options {
            limit,
            ..Default::default()
        };
        let a = lock(&self.archive);
        let hits = search::search(&a, q, &opts).map_err(internal)?;
        Ok(json!({ "hits": serde_json::to_value(hits).map_err(internal)? }))
    }

    /// A saved chat's messages, to be written back with a change.
    fn current(&self, a: &Archive, id: i64) -> Result<Vec<MessageIn>, Fail> {
        let messages = archive::messages(a, id, false).map_err(internal)?;
        Ok(messages.iter().map(to_in).collect())
    }

    /// Add one message to a chat the app wrote; returns its ID. The chat's title comes from its first message.
    fn append(
        &self,
        a: &Archive,
        conv: &StoredConversation,
        role: &str,
        content: &str,
        model: Option<String>,
        metadata: Json,
    ) -> Result<i64, Fail> {
        let now = now_ms();
        let mut messages = self.current(a, conv.id)?;
        let position = messages.iter().map(|m| m.position + 1).max().unwrap_or(0);
        messages.push(MessageIn {
            key: format!("m{position}"),
            position,
            role: role.into(),
            content: content.into(),
            thinking: None,
            model,
            created_at: Some(now),
            metadata,
        });
        let title = conv
            .title
            .clone()
            .or_else(|| (role == "user").then(|| title_from(content)).flatten());
        let changed = ConversationIn {
            title,
            updated_at: Some(now),
            ..conv_in(conv)
        };
        archive::sync_conversation(a, &changed, &messages, now).map_err(internal)?;
        let saved = archive::messages(a, conv.id, false).map_err(internal)?;
        saved
            .iter()
            .find(|m| m.position == position)
            .map(|m| m.id)
            .ok_or_else(|| internal("the message wasn't saved"))
    }

    /// A client for the engine, starting the bundled one if it isn't running yet.
    fn engine(&self) -> Result<(Client, String), String> {
        match &self.config.engine {
            EngineSource::Attached {
                client, model_name, ..
            } => Ok((client.clone(), model_name.clone())),
            EngineSource::Bundled {
                engine_dir,
                model,
                ctx,
            } => {
                let name = self.model_name().unwrap_or_default();
                let mut slot = lock(&self.engine);
                if self.shutting_down.load(Ordering::SeqCst) {
                    return Err("the hub is stopping".into());
                }
                // One that died since the last reply is started again.
                if let Some(e) = slot.as_mut()
                    && e.alive()
                {
                    return Ok((e.client(), name));
                }
                *slot = None;
                if !model.is_file() {
                    return Err(format!("the model file {} isn't there", model.display()));
                }
                let cfg = EngineConfig {
                    server_dir: engine_dir.clone(),
                    guard: guard::PROGRAM.map(|p| engine_dir.join(p)),
                    model: model.clone(),
                    ctx: *ctx,
                    extra_args: vec![],
                    runtime_dir: self.config.folder.runtime(),
                    ready_timeout: Duration::from_secs(120),
                };
                let e = Engine::start(&cfg).map_err(|e| format!("the engine didn't start: {e}"))?;
                let took = e.startup.as_secs_f64();
                log::write(&format!("engine started in {took:.2} s"));
                let client = e.client();
                *slot = Some(e);
                Ok((client, name))
            }
        }
    }

    /// Stop the reply being written, if any. True if there was one.
    fn stop_reply(&self) -> bool {
        self.stop_reply_if(|_| true)
    }

    fn stop_reply_if(&self, wanted: impl Fn(&ChatId) -> bool) -> bool {
        let mut slot = lock(&self.reply);
        let Some(r) = slot.as_mut().filter(|r| wanted(&r.chat)) else {
            return false;
        };
        r.stop_requested = true;
        if let Some(c) = &r.canceller {
            c.cancel();
        }
        true
    }

    fn reply(&self, out: &mut Stream, id: i64, text: &str) -> Result<(), Fail> {
        // Check, claim the one reply slot and save the user's message; only then start streaming.
        let (history, _slot) = {
            let a = lock(&self.archive);
            let conv = self.find(&a, id)?;
            if conv.source != SOURCE {
                return Err((
                    409,
                    format!(
                        "chat {id} was imported from another app; only Frazy's own chats take new messages"
                    ),
                ));
            }
            let claimed = self.claim_reply(ChatId::Saved(id))?;
            self.recover_draft(&a)?; // one that couldn't be saved before, ahead of writing the next
            self.append(&a, &conv, "user", text, None, Json::empty_object())?;
            (archive::messages(&a, id, false).map_err(internal)?, claimed)
        };
        let user_message_id = history.last().map(|m| m.id);
        let messages = history
            .iter()
            .filter(|m| matches!(m.role.as_str(), "user" | "assistant" | "system"))
            .map(|m| json!({ "role": m.role, "content": m.content }))
            .collect();
        self.stream_reply(out, &ChatId::Saved(id), messages, user_message_id)
    }

    fn private_reply(&self, out: &mut Stream, id: &str, text: String) -> Result<(), Fail> {
        let chat = ChatId::Private(id.into());
        let (messages, user_message_id, _slot) = {
            let mut chats = lock(&self.private);
            chats.messages(id).ok_or_else(no_private)?;
            let claimed = self.claim_reply(chat.clone())?;
            let title = title_from(&text);
            let message = private_message("user", text, None, false);
            let added = chats.add(id, title, message);
            let messages = chats.messages(id).unwrap_or_default();
            let messages = messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.content }))
                .collect();
            (messages, added, claimed)
        };
        self.stream_reply(out, &chat, messages, user_message_id)
    }

    /// How many tokens the model can be sent, with room left for its reply.
    fn room(&self) -> usize {
        let (EngineSource::Bundled { ctx, .. } | EngineSource::Attached { ctx, .. }) =
            &self.config.engine;
        (ctx - self.config.max_tokens.min(ctx / 2)) as usize
    }

    /// Keep a reply that has ended, whole or stopped, where its chat is; returns the message's ID. A 404 if the chat
    /// is gone.
    fn keep_reply(
        &self,
        chat: &ChatId,
        text: String,
        model: String,
        used: &Used,
        stopped: bool,
    ) -> Result<i64, Fail> {
        match chat {
            ChatId::Saved(id) => {
                let metadata = recall::metadata(used, stopped);
                let a = lock(&self.archive);
                let conv = self.find(&a, *id)?;
                self.append(&a, &conv, "assistant", &text, Some(model), metadata)
            }
            ChatId::Private(id) => {
                let message = private_message("assistant", text, Some(model), stopped);
                lock(&self.private)
                    .add(id, None, message)
                    .ok_or_else(no_private)
            }
        }
    }

    /// Save a reply that a crash cut off, as a stopped one. Nothing to do if its chat has been deleted since, or if it
    /// was saved after all just before the crash.
    fn recover_draft(&self, a: &Archive) -> Result<(), Fail> {
        let runtime = self.config.folder.runtime();
        let Some((head, text)) = draft::left_behind(&runtime) else {
            return Ok(());
        };
        if let Some(conv) = archive::get_conversation_by_id(a, head.chat_id).map_err(internal)? {
            let last = archive::messages(a, conv.id, false).map_err(internal)?;
            let unanswered = last.last().is_some_and(|m| m.id == head.user_message_id);
            if unanswered && !text.is_empty() {
                self.append(
                    a,
                    &conv,
                    "assistant",
                    &text,
                    Some(head.model),
                    recall::metadata(&head.used, true),
                )?;
                log::write(&format!("saved the cut-off reply in chat {}", conv.id));
            }
        }
        draft::remove(&runtime);
        Ok(())
    }

    fn claim_reply(&self, chat: ChatId) -> Result<ReplySlot<'_>, Fail> {
        {
            let mut slot = lock(&self.reply);
            if self.shutting_down.load(Ordering::SeqCst) {
                return Err((503, "the hub is stopping: start it again".into()));
            }
            if slot.is_some() {
                return Err((
                    409,
                    "a reply is already being written: stop it first".into(),
                ));
            }
            *slot = Some(Reply {
                chat,
                canceller: None,
                stop_requested: false,
            });
        }
        self.update_life(|l| {
            l.replying = true;
            l.idle_since = None;
        });
        Ok(ReplySlot(self))
    }

    /// The messages to send, as many as there is room for.
    fn fitted(
        &self,
        client: &Client,
        prompt: &mut Prompt,
        tools: &Value,
        start: &mut usize,
    ) -> Result<Value, String> {
        let room = self.room();
        let tools_bytes = if tools.is_null() {
            0
        } else {
            tools.to_string().len()
        };
        prompt.fit(room, start, |messages| {
            // A token is at least a byte, so a short chat needn't be counted. (The rest is what the model's own
            // template adds.)
            let most = messages.to_string().len() + tools_bytes + 1024;
            if most <= room {
                return Ok(most);
            }
            client
                .count_tokens(messages, tools, false)
                .map_err(|e| format!("the engine couldn't read the chat: {e}"))
        })
    }

    /// `history` ends with the question.
    fn stream_reply(
        &self,
        out: &mut Stream,
        chat: &ChatId,
        mut history: Vec<Value>,
        user_message_id: Option<i64>,
    ) -> Result<(), Fail> {
        let send =
            |out: &mut Stream, event: &str, data: Value| http::write_event(out, event, &data);
        let shown_id = match chat {
            ChatId::Saved(id) => json!(id),
            ChatId::Private(id) => json!(id),
        };
        http::start_events(out).map_err(internal)?;
        let mut client_gone = send(
            out,
            "start",
            json!({ "chat_id": shown_id, "user_message_id": user_message_id }),
        )
        .is_err();
        let (client, model_name) = match self.engine() {
            Ok(e) => e,
            Err(e) => {
                let _ = send(out, "error", json!({ "message": e }));
                return Ok(());
            }
        };
        // Only a saved chat's reply looks things up.
        let looks_up_for = match chat {
            ChatId::Saved(id) => Some(*id),
            ChatId::Private(_) => None,
        };
        let tools = looks_up_for.map_or(Value::Null, |id| recall::offered(id, now_ms()));
        let turn = history.pop().into_iter().collect();
        let mut prompt = Prompt {
            instructions: looks_up_for.map(|_| recall::INSTRUCTIONS),
            history: &history,
            turn,
        };
        let mut start = match &*lock(&self.cut) {
            Some((c, start)) if c == chat => *start,
            _ => 0,
        };
        let (mut used, mut matches) = (Used::default(), Matches::default());
        let (mut lookups, mut rounds) = (0, 0);
        let (mut reply, mut finished, mut tps, mut failed) = (String::new(), false, 0.0, None);
        let runtime = self.config.folder.runtime();
        let mut draft: Option<Draft> = None;
        // Each round ends with lookups, whose results the next one gets, or with the answer.
        loop {
            if rounds == recall::MAX_ROUNDS {
                failed = Some(
                    "the model kept looking things up and didn't answer: ask again, perhaps in other words".into(),
                );
                break;
            }
            rounds += 1;
            let begun = self
                .fitted(&client, &mut prompt, &tools, &mut start)
                .and_then(|messages| {
                    if lookups == 0 && start > 0 {
                        *lock(&self.cut) = Some((chat.clone(), start));
                    }
                    client
                        .chat_with_tools(&messages, &tools, self.config.max_tokens, false)
                        .map_err(|e| format!("the engine refused the chat: {e}"))
                });
            let mut stream = match begun {
                Ok(s) => s,
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            };
            {
                let mut slot = lock(&self.reply);
                if let Some(r) = slot.as_mut() {
                    r.canceller = Some(stream.canceller());
                    if r.stop_requested {
                        stream.canceller().cancel();
                    }
                }
            }
            finished = false;
            let (mut said_something, before) = (false, reply.len());
            while let Some(d) = stream.next_delta() {
                let d = match d {
                    Ok(d) => d,
                    Err(e) => {
                        failed = Some(e.to_string());
                        break;
                    }
                };
                finished |= d.finish_reason.is_some();
                if let Some(t) = d.timings {
                    tps = t["predicted_per_second"].as_f64().unwrap_or(tps);
                }
                let mut text = d.content;
                if !said_something {
                    text = text.trim_start().to_string();
                    // What it said before a lookup stays, as a paragraph of its own.
                    if !text.is_empty() && !reply.is_empty() {
                        text.insert_str(0, "\n\n");
                    }
                }
                if text.is_empty() {
                    continue;
                }
                said_something = true;
                reply.push_str(&text);
                // Without a draft (a full disk, say) the reply still works; it's only less safe.
                // A private chat has none: it must never be on disk.
                if let Some(f) = draft.as_mut() {
                    let _ = f.add(&text);
                } else if let ChatId::Saved(id) = chat {
                    let head = draft::Head {
                        chat_id: *id,
                        user_message_id: user_message_id.unwrap_or_default(),
                        model: model_name.clone(),
                        used: used.clone(),
                    };
                    draft = Draft::start(&runtime, &head).ok();
                    if let Some(f) = draft.as_mut() {
                        let _ = f.add(&reply);
                    }
                }
                if !client_gone && send(out, "token", json!({ "text": text })).is_err() {
                    // The app went away mid-reply: stop writing, keep what was written.
                    client_gone = true;
                    stream.canceller().cancel();
                }
            }
            let calls = stream.tool_calls();
            let Some(id) =
                looks_up_for.filter(|_| failed.is_none() && finished && !calls.is_empty())
            else {
                break;
            };
            finished = false; // until the answer is
            prompt
                .turn
                .push(recall::as_message(&reply[before..], calls));
            for (n, call) in calls.iter().enumerate() {
                client_gone |= send(out, "looking", json!({ "tool": call.name })).is_err();
                let text = if lookups < recall::MAX_LOOKUPS {
                    recall::look_up(
                        &lock(&self.archive),
                        call,
                        id,
                        now_ms(),
                        &mut used,
                        &mut matches,
                    )
                } else {
                    recall::ENOUGH.into()
                };
                lookups += 1;
                prompt.turn.push(recall::result_message(call, n, text));
            }
            if client_gone {
                break;
            }
            // The next text starts the draft anew, with what has been looked up by then.
            draft = None;
        }
        // Stopped just as the engine was asked again: that isn't a failure.
        if lock(&self.reply).as_ref().is_some_and(|r| r.stop_requested) && !finished {
            failed = None;
        }
        let stopped = !finished;
        let mut message_id = None;
        if !reply.is_empty() {
            let kept = self.keep_reply(chat, reply, model_name, &used, stopped);
            drop(draft);
            let gone = matches!(kept, Err((404, _)));
            match kept {
                Ok(m) => message_id = Some(m),
                // A saved chat isn't deleted by this hub (that waits for the reply), but ChatRecall's own tools can.
                Err((404, _)) => failed = Some("this chat was deleted meanwhile".into()),
                Err((_, e)) => failed = Some(format!("the reply couldn't be saved: {e}")),
            }
            // Saved, or its chat is gone. One that couldn't be saved stays, to be tried again.
            if matches!(chat, ChatId::Saved(_)) && (message_id.is_some() || gone) {
                draft::remove(&runtime);
            }
        }
        if let Some(e) = failed {
            let _ = send(
                out,
                "error",
                json!({ "message": e, "message_id": message_id }),
            );
        } else {
            let _ = send(
                out,
                "done",
                json!({ "stopped": stopped, "message_id": message_id, "tokens_per_second": tps }),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_come_from_the_first_line() {
        assert_eq!(
            title_from("\n  Plan a garden \nmore").as_deref(),
            Some("Plan a garden")
        );
        let long = "word ".repeat(30);
        let t = title_from(&long).unwrap();
        assert!(t.ends_with('…') && t.chars().count() <= TITLE_CHARS + 1);
        assert_eq!(title_from("   \n "), None);
    }

    #[test]
    fn typed_titles_are_one_line_and_not_too_long() {
        assert_eq!(
            clean_title(" Herbs\n and  pots ").unwrap().as_deref(),
            Some("Herbs and pots")
        );
        assert_eq!(clean_title(" \n").unwrap(), None);
        assert!(clean_title(&"é".repeat(MAX_TITLE_CHARS)).is_ok());
        assert!(clean_title(&"é".repeat(MAX_TITLE_CHARS + 1)).is_err());
    }
}
