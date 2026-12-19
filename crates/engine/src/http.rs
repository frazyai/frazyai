// SPDX-License-Identifier: AGPL-3.0-only
//! A minimal HTTP/1.1 client for talking to `llama-server` on 127.0.0.1.
//!
//! Own code instead of a client crate for one reason: cancelling. The socket can be shut down from
//! another thread at any moment (even while the server is still reading a long prompt), which closes
//! the connection, and `llama-server` cancels the task as soon as it sees the client gone.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct Response {
    pub status: u16,
    body: Box<dyn BufRead + Send>,
}

impl Response {
    pub fn text(mut self) -> io::Result<String> {
        let mut s = String::new();
        self.body.read_to_string(&mut s)?;
        Ok(s)
    }

    /// Next Server-Sent Events `data:` payload, or `None` at the end of the stream.
    pub fn next_sse_data(&mut self) -> io::Result<Option<String>> {
        let mut line = String::new();
        loop {
            line.clear();
            if self.body.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if let Some(d) = line.trim_end().strip_prefix("data:") {
                return Ok(Some(d.trim_start().to_string()));
            }
        }
    }
}

/// A handle that aborts an in-flight request from any thread.
#[derive(Clone)]
pub struct Canceller(Arc<(TcpStream, AtomicBool)>);

impl Canceller {
    pub fn cancel(&self) {
        self.0 .1.store(true, Ordering::SeqCst);
        let _ = self.0 .0.shutdown(Shutdown::Both);
    }

    pub fn cancelled(&self) -> bool {
        self.0 .1.load(Ordering::SeqCst)
    }
}

pub fn request(
    port: u16,
    method: &str,
    path: &str,
    api_key: Option<&str>,
    body: Option<&str>,
    timeout: Option<Duration>,
) -> io::Result<(Response, Canceller)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let stream = match timeout {
        Some(t) => TcpStream::connect_timeout(&addr, t)?,
        None => TcpStream::connect(addr)?,
    };
    stream.set_read_timeout(timeout)?;
    stream.set_nodelay(true)?;
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(k) = api_key {
        head.push_str(&format!("Authorization: Bearer {k}\r\n"));
    }
    if let Some(b) = body {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    head.push_str("\r\n");
    let mut w = &stream;
    w.write_all(head.as_bytes())?;
    if let Some(b) = body {
        w.write_all(b.as_bytes())?;
    }
    let canceller = Canceller(Arc::new((stream.try_clone()?, AtomicBool::new(false))));
    let mut r = BufReader::new(stream);

    let mut status_line = String::new();
    r.read_line(&mut status_line)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("bad status line {status_line:?}"),
            )
        })?;
    let (mut chunked, mut length) = (false, None::<u64>);
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        let lower = h.to_ascii_lowercase();
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        } else if let Some(v) = lower.strip_prefix("content-length:") {
            length = v.trim().parse().ok();
        }
    }
    let body: Box<dyn BufRead + Send> = if chunked {
        Box::new(BufReader::new(Chunked {
            inner: r,
            left: 0,
            done: false,
        }))
    } else if let Some(n) = length {
        Box::new(BufReader::new(r.take(n)))
    } else {
        Box::new(r)
    };
    Ok((Response { status, body }, canceller))
}

/// Decodes `Transfer-Encoding: chunked`.
struct Chunked<R: BufRead> {
    inner: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            let mut size = String::new();
            if self.inner.read_line(&mut size)? == 0 {
                self.done = true;
                return Ok(0);
            }
            let hex = size.trim().split(';').next().unwrap_or("");
            self.left = usize::from_str_radix(hex, 16).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("bad chunk size {size:?}"),
                )
            })?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let n = buf.len().min(self.left);
        let got = self.inner.read(&mut buf[..n])?;
        if got == 0 {
            self.done = true;
            return Ok(0);
        }
        self.left -= got;
        if self.left == 0 {
            let mut crlf = String::new();
            self.inner.read_line(&mut crlf)?;
        }
        Ok(got)
    }
}
