// SPDX-License-Identifier: AGPL-3.0-only
//! The hub: one process that owns the archive and the model engine, and answers the app on a socket file.
//!
//! API v1 (JSON; every request but `GET /v1/hello` carries `Frazy-Api: 1`):
//!
//! | Request | Answer |
//! |---|---|
//! | `GET /v1/hello` | the hub's name, version, API version and archive schema |
//! | `GET /v1/chats` | every chat with its message count, most recent first |
//! | `POST /v1/chats` `{"title"?}` | a new, empty chat |
//! | `GET /v1/chats/{id}` | the chat and its messages |
//! | `DELETE /v1/chats/{id}` | deletes it for good (the core's erase) |
//! | `POST /v1/chats/{id}/reply` `{"content"}` | saves the message, then streams the model's reply as events: `start`, `token` (`{"text"}`), then `done` (`{"stopped", "message_id", "tokens_per_second"}`) or `error` |
//! | `POST /v1/reply/stop` | stops the reply being written (what was written so far is saved, marked stopped) |
//! | `GET /v1/search?q=&limit=` | the user's own keyword search, best first |
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chatrecall_core::json::Json;
use chatrecall_core::models::{ConversationIn, MessageIn, StoredConversation, StoredMessage};
use chatrecall_core::{Archive, archive, search};
use frazy_engine::engine::{Client, Engine, EngineConfig};
use frazy_engine::http::Canceller;
use serde_json::{Value, json};

use crate::folder::DataFolder;
use crate::http::{self, Request};

/// The API this hub speaks. The app and the hub refuse each other when they differ.
pub const API_VERSION: u32 = 1;
pub const API_HEADER: &str = "frazy-api";
/// The source name of chats the app writes. Provisional: how ChatRecall's recall tools name it (their app
/// filter and descriptions) is ChatRecall change 6, made in Step 3b.
pub const SOURCE: &str = "frazy";
const TITLE_CHARS: usize = 60;

pub enum EngineSource {
    /// Start the bundled `llama-server` (through `frazy-engine-guard`, both in `engine_dir`) when a reply first
    /// needs it.
    Bundled {
        engine_dir: PathBuf,
        model: PathBuf,
        ctx: u32,
    },
    /// Use a server that is already running (tests use a stand-in).
    Attached { client: Client, model_name: String },
}

pub struct Config {
    pub folder: DataFolder,
    pub engine: EngineSource,
    pub max_tokens: u32,
}

struct Reply {
    chat_id: i64,
    canceller: Option<Canceller>,
    stop_requested: bool,
}

pub struct Hub {
    config: Config,
    archive: Mutex<Archive>,
    engine: Mutex<Option<Engine>>,
    reply: Mutex<Option<Reply>>,
    shutting_down: AtomicBool,
}

/// A bound hub: holds the folder's single-instance lock for as long as it lives.
pub struct Running {
    listener: UnixListener,
    hub: Arc<Hub>,
    _lock: File,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_hex(n: usize) -> io::Result<String> {
    let mut b = vec![0u8; n];
    File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while a lock was held doesn't leave the data half-written (SQLite transactions roll back), so go on.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Take the folder's single-instance lock, open the archive and bind the socket (readable only by its owner).
pub fn bind(config: Config) -> Result<Running, String> {
    let folder = config.folder.clone();
    let lock_file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.lock())
        .map_err(|e| format!("can't open the hub's lock file: {e}"))?;
    if unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(format!(
            "another hub is already running for {}",
            folder.path.display()
        ));
    }
    let archive = Archive::open(&folder.archive().to_string_lossy())
        .map_err(|e| format!("can't open the archive: {e}"))?;
    // Holding the lock, any socket file left here is from a hub that is gone.
    let socket = folder.socket();
    let _ = std::fs::remove_file(&socket);
    let old = unsafe { libc::umask(0o077) };
    let listener = UnixListener::bind(&socket);
    unsafe { libc::umask(old) };
    let listener = listener.map_err(|e| format!("can't listen on {}: {e}", socket.display()))?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("can't protect the socket: {e}"))?;
    Ok(Running {
        listener,
        hub: Arc::new(Hub {
            config,
            archive: Mutex::new(archive),
            engine: Mutex::new(None),
            reply: Mutex::new(None),
            shutting_down: AtomicBool::new(false),
        }),
        _lock: lock_file,
    })
}

impl Running {
    pub fn hub(&self) -> Arc<Hub> {
        self.hub.clone()
    }

    /// Answer connections until [`Hub::shutdown`]; each connection gets its own thread.
    pub fn serve(self) {
        for conn in self.listener.incoming() {
            if self.hub.shutting_down.load(Ordering::SeqCst) {
                break;
            }
            let Ok(conn) = conn else { continue };
            let hub = self.hub.clone();
            std::thread::spawn(move || hub.handle(conn));
        }
    }
}

/// The euid of the process on the other end of the socket.
fn peer_uid(conn: &UnixStream) -> Option<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    let ok = unsafe { libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) } == 0;
    ok.then_some(uid)
}

fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut t: String = line.chars().take(TITLE_CHARS).collect();
    if line.chars().count() > TITLE_CHARS {
        t = t.trim_end().to_string() + "…";
    }
    Some(t)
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

/// An error answer: (HTTP status, message).
type Fail = (u16, String);

fn internal(e: impl std::fmt::Display) -> Fail {
    (500, e.to_string())
}

impl Hub {
    pub fn folder(&self) -> &DataFolder {
        &self.config.folder
    }

    /// Stop the reply being written, stop the engine, and remove the socket file. Safe to call more than once.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_reply();
        if let Some(mut e) = lock(&self.engine).take() {
            let _ = e.stop(Duration::from_secs(5));
        }
        // Wake the accept loop so it sees the flag, then take the socket away.
        let socket = self.config.folder.socket();
        let _ = UnixStream::connect(&socket);
        let _ = std::fs::remove_file(&socket);
    }

    /// True while the bundled engine is running.
    pub fn engine_running(&self) -> bool {
        lock(&self.engine).is_some()
    }

    fn handle(&self, mut conn: UnixStream) {
        if peer_uid(&conn) != Some(unsafe { libc::geteuid() }) {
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
        eprintln!("frazy-hub: {} {} {status}", req.method, req.path);
    }

    fn route(&self, conn: &mut UnixStream, req: &Request) -> Result<Option<(u16, Value)>, Fail> {
        let parts: Vec<&str> = req.path.trim_end_matches('/').split('/').collect();
        let m = req.method.as_str();
        if parts == ["", "v1", "hello"] && m == "GET" {
            return self.hello().map(|v| Some((200, v)));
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
        match (m, parts.as_slice()) {
            ("GET", ["", "v1", "chats"]) => ok(self.chats()?),
            ("POST", ["", "v1", "chats"]) => {
                let body = req.json().map_err(|e| (400, e))?;
                let title = match &body["title"] {
                    Value::Null => None,
                    Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
                    _ => return Err((400, "`title` must be text".into())),
                };
                Ok(Some((201, self.create_chat(title)?)))
            }
            ("GET", ["", "v1", "chats", n]) => ok(self.chat(id(n)?)?),
            ("DELETE", ["", "v1", "chats", n]) => ok(self.delete(id(n)?)?),
            ("POST", ["", "v1", "chats", n, "reply"]) => {
                let body = req.json().map_err(|e| (400, e))?;
                let Some(text) = body["content"].as_str().filter(|t| !t.trim().is_empty()) else {
                    return Err((400, "`content` is required: the message, as text".into()));
                };
                self.reply(conn, id(n)?, text)?;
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
            (_, ["", "v1", "chats"] | ["", "v1", "chats", _] | ["", "v1", "chats", _, "reply"])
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
            "version": env!("CARGO_PKG_VERSION"),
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

    fn delete(&self, id: i64) -> Result<Value, Fail> {
        if lock(&self.reply).as_ref().is_some_and(|r| r.chat_id == id) {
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
        let mut messages: Vec<MessageIn> = archive::messages(a, conv.id, false)
            .map_err(internal)?
            .iter()
            .map(to_in)
            .collect();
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
        let conv_in = ConversationIn {
            source: conv.source.clone(),
            source_id: conv.source_id.clone(),
            title,
            model: conv.model.clone(),
            system_prompt: conv.system_prompt.clone(),
            created_at: conv.created_at,
            updated_at: Some(now),
            metadata: conv.metadata.clone(),
        };
        archive::sync_conversation(a, &conv_in, &messages, now).map_err(internal)?;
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
            EngineSource::Attached { client, model_name } => {
                Ok((client.clone(), model_name.clone()))
            }
            EngineSource::Bundled {
                engine_dir,
                model,
                ctx,
            } => {
                let name = model
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut slot = lock(&self.engine);
                if let Some(e) = slot.as_ref() {
                    return Ok((e.client(), name));
                }
                if !model.is_file() {
                    return Err(format!("the model file {} isn't there", model.display()));
                }
                let cfg = EngineConfig {
                    server_dir: engine_dir.clone(),
                    guard: Some(engine_dir.join("frazy-engine-guard")),
                    model: model.clone(),
                    ctx: *ctx,
                    extra_args: vec![],
                    runtime_dir: self.config.folder.runtime(),
                    ready_timeout: Duration::from_secs(120),
                };
                let e = Engine::start(&cfg).map_err(|e| format!("the engine didn't start: {e}"))?;
                let client = e.client();
                *slot = Some(e);
                Ok((client, name))
            }
        }
    }

    /// Stop the reply being written, if any. True if there was one.
    fn stop_reply(&self) -> bool {
        let mut slot = lock(&self.reply);
        let Some(r) = slot.as_mut() else { return false };
        r.stop_requested = true;
        if let Some(c) = &r.canceller {
            c.cancel();
        }
        true
    }

    fn reply(&self, out: &mut UnixStream, id: i64, text: &str) -> Result<(), Fail> {
        // Check and save the user's message first; only then claim the one reply slot and start streaming.
        let history = {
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
            {
                let mut slot = lock(&self.reply);
                if slot.is_some() {
                    return Err((
                        409,
                        "a reply is already being written: stop it first".into(),
                    ));
                }
                *slot = Some(Reply {
                    chat_id: id,
                    canceller: None,
                    stop_requested: false,
                });
            }
            let saved = self.append(&a, &conv, "user", text, None, Json::empty_object());
            if let Err(e) = saved {
                *lock(&self.reply) = None;
                return Err(e);
            }
            let messages = archive::messages(&a, id, false).map_err(internal);
            match messages {
                Ok(m) => m,
                Err(e) => {
                    *lock(&self.reply) = None;
                    return Err(e);
                }
            }
        };
        let user_message_id = history.last().map(|m| m.id);
        let result = self.stream_reply(out, id, &history, user_message_id);
        *lock(&self.reply) = None;
        result
    }

    fn stream_reply(
        &self,
        out: &mut UnixStream,
        id: i64,
        history: &[StoredMessage],
        user_message_id: Option<i64>,
    ) -> Result<(), Fail> {
        let send =
            |out: &mut UnixStream, event: &str, data: Value| http::write_event(out, event, &data);
        http::start_events(out).map_err(internal)?;
        let mut client_gone = send(
            out,
            "start",
            json!({ "chat_id": id, "user_message_id": user_message_id }),
        )
        .is_err();
        let messages: Vec<Value> = history
            .iter()
            .filter(|m| matches!(m.role.as_str(), "user" | "assistant" | "system"))
            .map(|m| json!({ "role": m.role, "content": m.content }))
            .collect();
        let started = self.engine().and_then(|(client, name)| {
            client
                .chat(Value::Array(messages), self.config.max_tokens, false)
                .map(|s| (s, name))
                .map_err(|e| format!("the engine refused the chat: {e}"))
        });
        let (mut stream, model_name) = match started {
            Ok(s) => s,
            Err(e) => {
                let _ = send(out, "error", json!({ "message": e }));
                return Ok(());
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
        let (mut reply, mut finished, mut tps, mut failed) = (String::new(), false, 0.0, None);
        while let Some(d) = stream.next_delta() {
            match d {
                Ok(d) => {
                    if !d.content.is_empty() {
                        reply.push_str(&d.content);
                        if !client_gone && send(out, "token", json!({ "text": d.content })).is_err()
                        {
                            // The app went away mid-reply: stop writing, keep what was written.
                            client_gone = true;
                            stream.canceller().cancel();
                        }
                    }
                    if let Some(t) = d.timings {
                        tps = t["predicted_per_second"].as_f64().unwrap_or(tps);
                    }
                    finished |= d.finish_reason.is_some();
                }
                Err(e) => {
                    failed = Some(e.to_string());
                    break;
                }
            }
        }
        let stopped = !finished;
        let mut message_id = None;
        if !reply.is_empty() {
            let metadata = if stopped {
                Json::Object(vec![(
                    "frazy".into(),
                    Json::Object(vec![("stopped".into(), Json::Bool(true))]),
                )])
            } else {
                Json::empty_object()
            };
            let a = lock(&self.archive);
            // The chat can't have been deleted meanwhile: deleting waits for the reply.
            let conv = self.find(&a, id)?;
            message_id =
                Some(self.append(&a, &conv, "assistant", &reply, Some(model_name), metadata)?);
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
}
