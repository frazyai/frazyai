// SPDX-License-Identifier: AGPL-3.0-only
//! Start, stream from, cancel and stop the bundled `llama-server`.
use crate::http::{self, Canceller, Response};
use frazy_platform::{guard, process, random_hex};
use serde_json::{json, Value};
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct EngineConfig {
    /// The folder holding `llama-server` and its dylibs (inside the app: `Contents/Frameworks/engine` or similar).
    pub server_dir: PathBuf,
    /// The guard program, where the system needs one (`frazy_platform::guard::PROGRAM`). Without it, `llama-server`
    /// outlives a crashed hub there.
    pub guard: Option<PathBuf>,
    pub model: PathBuf,
    pub ctx: u32,
    /// Extra `llama-server` arguments, e.g. `["--fit", "off"]`.
    pub extra_args: Vec<String>,
    /// Where the pidfile and the server log live (the app's own runtime folder).
    pub runtime_dir: PathBuf,
    pub ready_timeout: Duration,
}

/// Talks to a running `llama-server` (its port on 127.0.0.1 and its API key). Cheap to clone; usable from any
/// thread while the [`Engine`] that started the server lives. [`Client::new`] also attaches to a server started
/// some other way (tests use a stand-in server).
#[derive(Clone, Debug)]
pub struct Client {
    port: u16,
    api_key: String,
}

pub struct Engine {
    child: Child,
    client: Client,
    runtime_dir: PathBuf,
    /// Time from spawning to `/health` answering 200.
    pub startup: Duration,
    stopped: bool,
    _tied: guard::Tied,
}

#[derive(Debug, Default, Clone)]
pub struct Delta {
    pub content: String,
    pub reasoning: String,
    pub finish_reason: Option<String>,
    /// llama-server's own timings, on the last chunk (prompt and generation speed).
    pub timings: Option<Value>,
}

/// A tool the model wants called, put together from its streamed pieces.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// JSON, as the model wrote it: it may be broken.
    pub arguments: String,
}

pub struct ChatStream {
    resp: Response,
    canceller: Canceller,
    done: bool,
    tool_calls: Vec<ToolCall>,
}

impl ChatStream {
    /// A handle that stops this reply from any thread; the server cancels the task at once.
    pub fn canceller(&self) -> Canceller {
        self.canceller.clone()
    }

    /// The tools the model called. Complete once the reply has ended with a `finish_reason`.
    pub fn tool_calls(&self) -> &[ToolCall] {
        &self.tool_calls
    }

    /// The next streamed piece, `None` when the reply ended (finished or cancelled).
    pub fn next_delta(&mut self) -> Option<io::Result<Delta>> {
        if self.done {
            return None;
        }
        match self.resp.next_sse_data() {
            Ok(None) => {
                self.done = true;
                None
            }
            Ok(Some(d)) if d == "[DONE]" => {
                self.done = true;
                None
            }
            Ok(Some(d)) => {
                let v: Value = match serde_json::from_str(&d) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(io::Error::new(io::ErrorKind::InvalidData, e))),
                };
                if let Some(err) = v.get("error") {
                    return Some(Err(io::Error::other(err.to_string())));
                }
                let c = &v["choices"][0];
                for piece in c["delta"]["tool_calls"].as_array().into_iter().flatten() {
                    add_piece(&mut self.tool_calls, piece);
                }
                Some(Ok(Delta {
                    content: c["delta"]["content"].as_str().unwrap_or("").to_string(),
                    reasoning: c["delta"]["reasoning_content"]
                        .as_str()
                        .unwrap_or("")
                        .to_string(),
                    finish_reason: c["finish_reason"].as_str().map(str::to_string),
                    timings: v.get("timings").cloned(),
                }))
            }
            // A cancelled stream ends with some error, a different one on each system: that is the expected end.
            Err(e) if self.canceller.cancelled() || is_closed(&e) => {
                self.done = true;
                None
            }
            Err(e) => Some(Err(e)),
        }
    }
}

/// The first piece of a call has its ID and name; its arguments come in many.
fn add_piece(calls: &mut Vec<ToolCall>, piece: &Value) {
    let index = piece["index"].as_u64().unwrap_or(0) as usize;
    // Calls come in order, so one that skips ahead can only be broken.
    if index > calls.len() {
        return;
    }
    if index == calls.len() {
        calls.push(ToolCall::default());
    }
    let call = &mut calls[index];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    call.id += &text(&piece["id"]);
    call.name += &text(&piece["function"]["name"]);
    call.arguments += &text(&piece["function"]["arguments"]);
}

fn is_closed(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::NotConnected
            | io::ErrorKind::UnexpectedEof
    )
}

pub const PIDFILE: &str = "llama-server.pid";
pub const LOGFILE: &str = "llama-server.log";

impl Engine {
    pub fn start(cfg: &EngineConfig) -> io::Result<Engine> {
        fs::create_dir_all(&cfg.runtime_dir)?;
        sweep_stale(&cfg.runtime_dir);
        let mut last_err = None;
        // A free port can be taken between choosing it and the server binding it: retry a few times.
        for _ in 0..3 {
            match Self::try_start(cfg) {
                Ok(e) => return Ok(e),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap())
    }

    fn try_start(cfg: &EngineConfig) -> io::Result<Engine> {
        let port = free_port()?;
        let api_key = random_hex(16)?;
        let server = cfg
            .server_dir
            .join(format!("llama-server{}", std::env::consts::EXE_SUFFIX));
        let mut args: Vec<String> = vec![
            "-m".into(),
            cfg.model.to_string_lossy().into(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            "--no-webui".into(),
            "-c".into(),
            cfg.ctx.to_string(),
            // One chat at a time: the whole context goes to it, and memory use is predictable.
            "-np".into(),
            "1".into(),
        ];
        args.extend(cfg.extra_args.iter().cloned());

        let log = fs::File::create(cfg.runtime_dir.join(LOGFILE))?;
        let pidfile = cfg.runtime_dir.join(PIDFILE);
        let mut cmd = match &cfg.guard {
            Some(guard) => {
                let mut c = Command::new(guard);
                c.arg("--parent")
                    .arg(std::process::id().to_string())
                    .arg("--pidfile")
                    .arg(&pidfile)
                    .arg("--")
                    .arg(&server)
                    .args(&args);
                c
            }
            None => {
                let mut c = Command::new(&server);
                c.args(&args);
                c
            }
        };
        // llama-server also takes options from LLAMA_* variables, such as one that logs whole prompts.
        // (Windows doesn't mind their case.)
        for (name, _) in std::env::vars_os() {
            if name
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("LLAMA_")
            {
                cmd.env_remove(name);
            }
        }
        // Without a key, any web page open in a browser could use the server (CORS allows all origins). Not among the
        // arguments: other users of the computer can see those.
        cmd.env("LLAMA_API_KEY", &api_key);
        cmd.stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        let t0 = Instant::now();
        let mut child = process::without_window(&mut cmd).spawn()?;
        let tied = guard::tie(&child).inspect_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
        })?;
        if cfg.guard.is_none() {
            fs::write(&pidfile, child.id().to_string())?;
        }

        loop {
            if let Some(status) = child.try_wait()? {
                let tail = log_tail(&cfg.runtime_dir, 15);
                return Err(io::Error::other(format!(
                    "llama-server exited during startup ({status}):\n{tail}"
                )));
            }
            if t0.elapsed() > cfg.ready_timeout {
                kill_tree(&mut child, &cfg.runtime_dir);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "llama-server did not become ready",
                ));
            }
            if let Ok((r, _)) = http::request(
                port,
                "GET",
                "/health",
                None,
                None,
                Some(Duration::from_secs(2)),
            ) {
                if r.status == 200 {
                    if !refuses_without_key(port) {
                        kill_tree(&mut child, &cfg.runtime_dir);
                        return Err(io::Error::other("llama-server answers without its key"));
                    }
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(Engine {
            child,
            client: Client { port, api_key },
            runtime_dir: cfg.runtime_dir.clone(),
            startup: t0.elapsed(),
            stopped: false,
            _tied: tied,
        })
    }

    /// A client for the server this engine started.
    pub fn client(&self) -> Client {
        self.client.clone()
    }

    pub fn port(&self) -> u16 {
        self.client.port
    }

    /// The pid of `llama-server` itself (not the guard).
    pub fn server_pid(&self) -> Option<u32> {
        read_pid(&self.runtime_dir)
    }

    pub fn get(&self, path: &str) -> io::Result<(u16, String)> {
        self.client.get(path)
    }

    /// Start a streamed chat reply. `messages` is an OpenAI-style array.
    pub fn chat(&self, messages: Value, max_tokens: u32, think: bool) -> io::Result<ChatStream> {
        self.client.chat(messages, max_tokens, think)
    }

    /// True while the server's slot is still working on a task (used to check that cancel really stops it).
    pub fn busy(&self) -> io::Result<bool> {
        self.client.busy()
    }

    /// False once the server (or its guard) has ended, e.g. after a crash.
    pub fn alive(&mut self) -> bool {
        !self.stopped && matches!(self.child.try_wait(), Ok(None))
    }

    /// Stop politely, then force after `grace`. Returns how long it took.
    pub fn stop(&mut self, grace: Duration) -> io::Result<Duration> {
        let t0 = Instant::now();
        if self.stopped {
            return Ok(Duration::ZERO);
        }
        self.stopped = true;
        // Already gone (a crash): its pid may belong to another process by now, so don't signal it.
        if self.child.try_wait()?.is_some() {
            let _ = fs::remove_file(self.runtime_dir.join(PIDFILE));
            return Ok(t0.elapsed());
        }
        process::ask_to_stop(self.child.id());
        while t0.elapsed() < grace {
            if self.child.try_wait()?.is_some() {
                let _ = fs::remove_file(self.runtime_dir.join(PIDFILE));
                return Ok(t0.elapsed());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        kill_tree(&mut self.child, &self.runtime_dir);
        Ok(t0.elapsed())
    }
}

impl Client {
    pub fn new(port: u16, api_key: impl Into<String>) -> Client {
        Client {
            port,
            api_key: api_key.into(),
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn get(&self, path: &str) -> io::Result<(u16, String)> {
        let (r, _) = http::request(
            self.port,
            "GET",
            path,
            Some(&self.api_key),
            None,
            Some(Duration::from_secs(10)),
        )?;
        let s = r.status;
        Ok((s, r.text()?))
    }

    /// Start a streamed chat reply. `messages` is an OpenAI-style array.
    pub fn chat(&self, messages: Value, max_tokens: u32, think: bool) -> io::Result<ChatStream> {
        self.chat_with_tools(&messages, &Value::Null, max_tokens, think)
    }

    /// Like [`Client::chat`], with tools the model may call (an OpenAI-style array, or null for none).
    pub fn chat_with_tools(
        &self,
        messages: &Value,
        tools: &Value,
        max_tokens: u32,
        think: bool,
    ) -> io::Result<ChatStream> {
        let mut body = chat_body(messages, tools, think);
        body["stream"] = json!(true);
        body["max_tokens"] = json!(max_tokens);
        let body = body.to_string();
        let (resp, canceller) = http::request(
            self.port,
            "POST",
            "/v1/chat/completions",
            Some(&self.api_key),
            Some(&body),
            None,
        )?;
        if resp.status != 200 {
            let s = resp.status;
            return Err(io::Error::other(format!(
                "chat returned {s}: {}",
                resp.text().unwrap_or_default()
            )));
        }
        Ok(ChatStream {
            resp,
            canceller,
            done: false,
            tool_calls: vec![],
        })
    }

    /// How many tokens a chat takes up in the context before the reply, exactly.
    pub fn count_tokens(&self, messages: &Value, tools: &Value, think: bool) -> io::Result<usize> {
        let (resp, _) = http::request(
            self.port,
            "POST",
            "/v1/chat/completions/input_tokens",
            Some(&self.api_key),
            Some(&chat_body(messages, tools, think).to_string()),
            Some(Duration::from_secs(30)),
        )?;
        let (status, text) = (resp.status, resp.text()?);
        serde_json::from_str::<Value>(&text)
            .ok()
            .filter(|_| status == 200)
            .and_then(|v| v["input_tokens"].as_u64())
            .map(|n| n as usize)
            .ok_or_else(|| io::Error::other(format!("counting tokens returned {status}")))
    }

    /// True while the server's slot is still working on a task (used to check that cancel really stops it).
    pub fn busy(&self) -> io::Result<bool> {
        let (_, body) = self.get("/slots")?;
        let v: Value = serde_json::from_str(&body)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(v.as_array()
            .map(|a| a.iter().any(|s| s["is_processing"].as_bool() == Some(true)))
            .unwrap_or(false))
    }
}

fn chat_body(messages: &Value, tools: &Value, think: bool) -> Value {
    let mut body = json!({
        "messages": messages,
        "chat_template_kwargs": {"enable_thinking": think},
    });
    if !tools.is_null() {
        body["tools"] = tools.clone();
    }
    body
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.stop(Duration::from_secs(5));
    }
}

fn kill_tree(child: &mut Child, runtime_dir: &Path) {
    if let Some(pid) = read_pid(runtime_dir) {
        process::kill(pid);
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(runtime_dir.join(PIDFILE));
}

fn read_pid(runtime_dir: &Path) -> Option<u32> {
    fs::read_to_string(runtime_dir.join(PIDFILE))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// If an earlier run left a `llama-server` behind (e.g. the guard itself was killed), kill it.
/// The process name is checked first so a reused pid is never touched.
pub fn sweep_stale(runtime_dir: &Path) -> Option<u32> {
    let pid = read_pid(runtime_dir)?;
    let _ = fs::remove_file(runtime_dir.join(PIDFILE));
    if process::is_running(pid, "llama-server") {
        process::kill(pid);
        return Some(pid);
    }
    None
}

/// Makes sure that the server took its key: one that didn't would work just as well, for everybody.
fn refuses_without_key(port: u16) -> bool {
    let limit = Some(Duration::from_secs(5));
    http::request(
        port,
        "POST",
        "/v1/chat/completions",
        None,
        Some("{}"),
        limit,
    )
    .is_ok_and(|(r, _)| r.status == 401)
}

fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

pub fn log_tail(runtime_dir: &Path, lines: usize) -> String {
    let s = fs::read_to_string(runtime_dir.join(LOGFILE)).unwrap_or_default();
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_calls_come_together_from_their_pieces() {
        let mut calls = vec![];
        for piece in [
            json!({"index": 0, "id": "a", "function": {"name": "find", "arguments": "{"}}),
            json!({"index": 0, "function": {"arguments": "\"q\":1}"}}),
            json!({"index": 1, "id": "b", "function": {"name": "open", "arguments": "{}"}}),
            json!({"index": 9, "id": "broken"}),
        ] {
            add_piece(&mut calls, &piece);
        }
        let call = |id: &str, name: &str, arguments: &str| ToolCall {
            id: id.into(),
            name: name.into(),
            arguments: arguments.into(),
        };
        assert_eq!(
            calls,
            [call("a", "find", "{\"q\":1}"), call("b", "open", "{}")]
        );
    }
}
