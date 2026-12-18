// SPDX-License-Identifier: AGPL-3.0-only
//! The little HTTP/1.1 the hub speaks on its socket: one request per connection, a JSON body in and out, and
//! Server-Sent Events for a streamed reply (the connection closing ends the stream).
//!
//! Own code, as F0a's engine client is, rather than a server crate: the socket is local, only the user's own
//! account can open it, and the hub's clients are our own. Step 4 (other devices, over the network, encrypted)
//! will need a full HTTP stack; this layer is small enough to swap then.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::time::Duration;

use serde_json::Value;

/// Requests larger than this are refused (a chat message is far smaller).
pub const MAX_BODY: usize = 1 << 20;
const MAX_HEAD: usize = 16 << 10;
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    /// The path without its query, percent-decoded.
    pub path: String,
    /// Query parameters, percent-decoded, in order.
    pub query: Vec<(String, String)>,
    /// Header names lowercased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The body as JSON; an empty body is `{}`.
    pub fn json(&self) -> Result<Value, String> {
        if self.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Object(Default::default()));
        }
        serde_json::from_slice(&self.body)
            .map_err(|e| format!("the request body isn't valid JSON: {e}"))
    }
}

pub fn read_request(stream: &mut impl Read) -> io::Result<Request> {
    let mut r = BufReader::new(stream);
    let mut head = Vec::new();
    loop {
        let before = head.len();
        let n = r
            .by_ref()
            .take((MAX_HEAD - before) as u64)
            .read_until(b'\n', &mut head)?;
        if n == 0 {
            return Err(bad("the connection closed before the request ended"));
        }
        if head.ends_with(b"\r\n\r\n") || head.ends_with(b"\n\n") {
            break;
        }
        if head.len() >= MAX_HEAD {
            return Err(bad("the request's head is too long"));
        }
    }
    let head = String::from_utf8(head).map_err(|_| bad("the request's head isn't UTF-8"))?;
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split(' ');
    let (method, target, version) = (parts.next(), parts.next(), parts.next());
    let (Some(method), Some(target), Some(version)) = (method, target, version) else {
        return Err(bad("malformed request line"));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(bad("only HTTP/1.x is spoken here"));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut req = Request {
        method: method.to_string(),
        path: percent_decode(path).ok_or_else(|| bad("bad percent-encoding in the path"))?,
        ..Default::default()
    };
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = percent_decode(&k.replace('+', " ")).ok_or_else(|| bad("bad percent-encoding"))?;
        let v = percent_decode(&v.replace('+', " ")).ok_or_else(|| bad("bad percent-encoding"))?;
        req.query.push((k, v));
    }
    for line in lines.filter(|l| !l.is_empty()) {
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| bad("malformed header"))?;
        req.headers
            .push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
    }
    if req.header("transfer-encoding").is_some() {
        return Err(bad(
            "chunked request bodies aren't accepted; send Content-Length",
        ));
    }
    let len: usize = match req.header("content-length") {
        Some(v) => v.parse().map_err(|_| bad("bad Content-Length"))?,
        None => 0,
    };
    if len > MAX_BODY {
        return Err(bad("the request body is too large"));
    }
    req.body = vec![0; len];
    r.read_exact(&mut req.body)?;
    Ok(req)
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        426 => "Upgrade Required",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

pub fn write_json(out: &mut impl Write, status: u16, body: &Value) -> io::Result<()> {
    let text = body.to_string();
    write!(
        out,
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        reason(status),
        text.len()
    )?;
    out.flush()
}

pub fn write_error(out: &mut impl Write, status: u16, message: &str) -> io::Result<()> {
    write_json(out, status, &serde_json::json!({ "error": message }))
}

/// Starts a Server-Sent Events response; send events with [`write_event`].
pub fn start_events(out: &mut impl Write) -> io::Result<()> {
    out.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    )?;
    out.flush()
}

pub fn write_event(out: &mut impl Write, event: &str, data: &Value) -> io::Result<()> {
    write!(out, "event: {event}\ndata: {data}\n\n")?;
    out.flush()
}

/// Percent-encode everything but unreserved characters (for query values and paths built by the client).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_request_with_query_and_body() {
        let raw = b"POST /v1/search?q=tomato%20pots&limit=5 HTTP/1.1\r\nHost: hub\r\nContent-Length: 2\r\nFrazy-Api: 1\r\n\r\n{}";
        let req = read_request(&mut &raw[..]).unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/search");
        assert_eq!(req.param("q"), Some("tomato pots"));
        assert_eq!(req.param("limit"), Some("5"));
        assert_eq!(req.header("frazy-api"), Some("1"));
        assert_eq!(req.json().unwrap(), serde_json::json!({}));
    }

    #[test]
    fn refuses_bad_requests() {
        for raw in [
            &b"GET /\r\n\r\n"[..],
            b"GET / HTTP/2\r\n\r\n",
            b"POST / HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n",
            b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"GET /%zz HTTP/1.1\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost",
        ] {
            assert!(
                read_request(&mut &raw[..]).is_err(),
                "{:?}",
                String::from_utf8_lossy(raw)
            );
        }
    }

    #[test]
    fn percent_encoding_round_trips() {
        for s in ["plain", "with space & = ?", "ünïcødé 🍅", "100%"] {
            assert_eq!(percent_decode(&percent_encode(s)).as_deref(), Some(s));
        }
    }
}
