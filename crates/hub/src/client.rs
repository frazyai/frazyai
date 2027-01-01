// SPDX-License-Identifier: AGPL-3.0-only
//! A client for the hub's socket: what the Mac window's Rust side will use, and what the tests and the
//! `frazy-hub-client` tool use now. Answers are JSON values, as the hub sends them.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use frazy_platform::ipc::{self, Stream};
use serde_json::{Value, json};

use crate::http::percent_encode;
use crate::hub::API_VERSION;

#[derive(Debug, Clone)]
pub struct Client {
    socket: PathBuf,
}

/// The hub answered with an error, or couldn't be reached.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    /// The HTTP status; 0 when the hub couldn't be reached or answered something unreadable.
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{} ({})", self.message, self.status)
        }
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

fn io_err(e: impl std::fmt::Display) -> Error {
    Error {
        status: 0,
        message: format!("couldn't talk to the hub: {e}"),
    }
}

fn private_path(id: &str) -> String {
    format!("/v1/private/{}", percent_encode(id))
}

/// One answer: status, then the body, still to be read.
struct Answer {
    status: u16,
    body: BufReader<Stream>,
}

impl Client {
    pub fn new(socket: impl AsRef<Path>) -> Client {
        Client {
            socket: socket.as_ref().to_path_buf(),
        }
    }

    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Answer> {
        let mut conn = ipc::connect(&self.socket).map_err(io_err)?;
        let body = body.map(Value::to_string).unwrap_or_default();
        write!(
            conn,
            "{method} {path} HTTP/1.1\r\nHost: frazy-hub\r\nFrazy-Api: {API_VERSION}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .map_err(io_err)?;
        let mut r = BufReader::new(conn);
        let mut line = String::new();
        r.read_line(&mut line).map_err(io_err)?;
        let status = line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| io_err(format!("bad status line {line:?}")))?;
        loop {
            line.clear();
            if r.read_line(&mut line).map_err(io_err)? == 0 || line.trim().is_empty() {
                break;
            }
        }
        Ok(Answer { status, body: r })
    }

    fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut a = self.send(method, path, body)?;
        let mut text = String::new();
        a.body.read_to_string(&mut text).map_err(io_err)?;
        let v: Value = serde_json::from_str(&text).map_err(io_err)?;
        if a.status >= 400 {
            return Err(Error {
                status: a.status,
                message: v["error"].as_str().unwrap_or("error").to_string(),
            });
        }
        Ok(v)
    }

    /// The hub's name, version, API version and archive schema. Refuses a hub that speaks another API.
    pub fn hello(&self) -> Result<Value> {
        let v = self.json("GET", "/v1/hello", None)?;
        if v["api"].as_u64() != Some(API_VERSION as u64) {
            return Err(Error {
                status: 0,
                message: format!(
                    "the hub speaks API v{}, this app v{API_VERSION}: restart Frazy so both are the same version",
                    v["api"]
                ),
            });
        }
        Ok(v)
    }

    /// The hub's version, whatever API it speaks.
    pub fn version(&self) -> Result<String> {
        let v = self.json("GET", "/v1/hello", None)?;
        Ok(v["version"].as_str().unwrap_or_default().to_string())
    }

    /// Ask the hub to stop in good order, whatever API it speaks. It answers before it has stopped.
    pub fn stop_hub(&self) -> Result<Value> {
        self.json("POST", "/v1/hub/stop", None)
    }

    pub fn chats(&self) -> Result<Value> {
        self.json("GET", "/v1/chats", None)
    }

    pub fn create_chat(&self, title: Option<&str>) -> Result<Value> {
        self.json("POST", "/v1/chats", Some(&json!({ "title": title })))
    }

    pub fn chat(&self, id: i64) -> Result<Value> {
        self.json("GET", &format!("/v1/chats/{id}"), None)
    }

    /// The other chats with replies that used this one.
    pub fn used(&self, id: i64) -> Result<Value> {
        self.json("GET", &format!("/v1/chats/{id}/used"), None)
    }

    /// Give a chat of Frazy's own a new title; returns the chat.
    pub fn rename(&self, id: i64, title: &str) -> Result<Value> {
        let body = json!({ "title": title });
        self.json("PATCH", &format!("/v1/chats/{id}"), Some(&body))
    }

    /// The open private chats (kept only in the hub's memory).
    pub fn private_chats(&self) -> Result<Value> {
        self.json("GET", "/v1/private", None)
    }

    pub fn create_private(&self) -> Result<Value> {
        self.json("POST", "/v1/private", None)
    }

    pub fn private_chat(&self, id: &str) -> Result<Value> {
        self.json("GET", &private_path(id), None)
    }

    /// Close a private chat: it's gone, with the reply being written in it.
    pub fn close_private(&self, id: &str) -> Result<Value> {
        self.json("DELETE", &private_path(id), None)
    }

    pub fn delete(&self, id: i64) -> Result<Value> {
        self.json("DELETE", &format!("/v1/chats/{id}"), None)
    }

    pub fn search(&self, query: &str, limit: i64) -> Result<Value> {
        let path = format!("/v1/search?q={}&limit={limit}", percent_encode(query));
        self.json("GET", &path, None)
    }

    pub fn stop(&self) -> Result<Value> {
        self.json("POST", "/v1/reply/stop", None)
    }

    pub fn settings(&self) -> Result<Value> {
        self.json("GET", "/v1/settings", None)
    }

    /// Change the settings named in `changes`; returns all of them.
    pub fn change_settings(&self, changes: &Value) -> Result<Value> {
        self.json("PATCH", "/v1/settings", Some(changes))
    }

    /// The engine's `state` and its `model`.
    pub fn engine(&self) -> Result<Value> {
        self.json("GET", "/v1/engine", None)
    }

    /// Start the engine now instead of with the first reply; answers once it is ready.
    pub fn start_engine(&self) -> Result<Value> {
        self.json("POST", "/v1/engine/start", None)
    }

    /// `running`, `stopped` or `changing`.
    pub fn engine_state(&self) -> Result<String> {
        let v = self.engine()?;
        Ok(v["state"].as_str().unwrap_or_default().to_string())
    }

    /// Tell the hub a window is open, for as long as the returned value lives.
    pub fn open_window(&self) -> Result<Window> {
        let mut a = self.send("GET", "/v1/window", None)?;
        let mut line = String::new();
        // The hub has counted the window once its first event is here.
        a.body.read_line(&mut line).map_err(io_err)?;
        if a.status != 200 || line.trim_end() != "event: ready" {
            return Err(Error {
                status: a.status,
                message: "the hub didn't accept the window (is it stopping?)".into(),
            });
        }
        Ok(Window { conn: a.body })
    }

    /// Send a message and follow the reply: `on_event(name, data)` for every event as it arrives (`start`,
    /// `token`, ...). Returns the last event (`done` or `error`) and its data.
    pub fn reply(
        &self,
        id: i64,
        content: &str,
        on_event: impl FnMut(&str, &Value),
    ) -> Result<(String, Value)> {
        self.follow_reply(&format!("/v1/chats/{id}/reply"), content, on_event)
    }

    /// Like [`Client::reply`], in a private chat.
    pub fn private_reply(
        &self,
        id: &str,
        content: &str,
        on_event: impl FnMut(&str, &Value),
    ) -> Result<(String, Value)> {
        self.follow_reply(&(private_path(id) + "/reply"), content, on_event)
    }

    fn follow_reply(
        &self,
        path: &str,
        content: &str,
        mut on_event: impl FnMut(&str, &Value),
    ) -> Result<(String, Value)> {
        let mut a = self.send("POST", path, Some(&json!({ "content": content })))?;
        if a.status >= 400 {
            let mut text = String::new();
            a.body.read_to_string(&mut text).map_err(io_err)?;
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            return Err(Error {
                status: a.status,
                message: v["error"].as_str().unwrap_or("error").to_string(),
            });
        }
        let (mut event, mut last) = (String::new(), None);
        let mut line = String::new();
        loop {
            line.clear();
            if a.body.read_line(&mut line).map_err(io_err)? == 0 {
                break;
            }
            let l = line.trim_end();
            if let Some(name) = l.strip_prefix("event:") {
                event = name.trim().to_string();
            } else if let Some(data) = l.strip_prefix("data:") {
                let v: Value = serde_json::from_str(data.trim()).map_err(io_err)?;
                on_event(&event, &v);
                last = Some((event.clone(), v));
            }
        }
        last.filter(|(e, _)| e == "done" || e == "error")
            .ok_or_else(|| io_err("the reply ended without a done or error event"))
    }
}

/// An open window, as the hub sees it. Dropping it (or the process ending in any way) closes it.
pub struct Window {
    conn: BufReader<Stream>,
}

impl Window {
    /// Blocks until the hub has gone away.
    pub fn wait_for_hub_to_stop(&mut self) {
        let mut line = String::new();
        while matches!(self.conn.read_line(&mut line), Ok(n) if n > 0) {
            line.clear();
        }
    }
}
