// SPDX-License-Identifier: AGPL-3.0-only
//! The connection between the app and the hub: a named pipe that only the user's account can open, from this computer
//! only. Nothing on the network and no web page can reach it.
//!
//! A pipe isn't a file in a folder: every program on the computer sees the names of all of them, and whoever is first
//! can take a name. So the pipe gets a new random name each time, and what is at the socket's path is a small private
//! file with that name in it. It comes and goes as a Unix socket's file does. The app checks that the pipe belongs to
//! its own user before sending anything.
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::{RevertToSelf, SECURITY_ATTRIBUTES, TOKEN_QUERY};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    ImpersonateNamedPipeClient, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, INFINITE, OpenThreadToken, WaitForSingleObject,
};

use super::security::{self, Local, What};
use super::{check, wide};
use crate::random_hex;

/// The longest path for the file with the pipe's name. Many programs stop at 260, and the hub's folder holds files with
/// longer names than this one's.
pub const MAX_PATH: usize = 220;

const PREFIX: &str = r"\\.\pipe\frazy-";
const BUFFER: u32 = 64 << 10;
/// How long to wait for the hub to take a connection. It only has to be between two.
const PATIENCE: Duration = Duration::from_secs(5);

/// One connection.
#[derive(Debug)]
pub struct Stream {
    pipe: OwnedHandle,
    /// Signals the end of the read or write under way. One is enough: both need the whole stream.
    done: OwnedHandle,
    read_timeout: AtomicU32,
    hubs_end: bool,
}

pub fn connect(path: &Path) -> io::Result<Stream> {
    let name = std::fs::read_to_string(path)?;
    if !name.starts_with(PREFIX) {
        return Err(io::ErrorKind::NotFound.into());
    }
    let name = wide(&name);
    let deadline = Instant::now() + PATIENCE;
    let pipe = loop {
        // "Identification": the other end may see who this is, but not act as them.
        let how = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        let pipe = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                how,
                std::ptr::null_mut(),
            )
        };
        if pipe != INVALID_HANDLE_VALUE {
            break unsafe { OwnedHandle::from_raw_handle(pipe) };
        }
        let e = io::Error::last_os_error();
        if !is(&e, ERROR_PIPE_BUSY) || Instant::now() > deadline {
            return Err(e);
        }
        unsafe { WaitNamedPipeW(name.as_ptr(), 100) };
    };
    let stream = Stream::new(pipe, false)?;
    if !peer(&stream)?.same_user {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}

pub struct Listener {
    name: Vec<u16>,
    permissions: Local,
    /// The end the next client connects to. There is always one, so the name stays taken.
    next: Mutex<Option<OwnedHandle>>,
}

// The permissions are only read.
unsafe impl Send for Listener {}
unsafe impl Sync for Listener {}

impl Listener {
    /// Listen at `path`, replacing what is there. The caller makes sure no other hub uses it.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        let name = format!("{PREFIX}{}", random_hex(16)?);
        let me = security::me()?;
        let l = Listener {
            name: wide(&name),
            // The user's own, and for nobody else.
            permissions: security::descriptor(&format!("O:{me}D:P(A;;GA;;;{me})"))?,
            next: Mutex::new(None),
        };
        *l.next.lock().unwrap() = Some(l.new_end(FILE_FLAG_FIRST_PIPE_INSTANCE)?);
        // Only now is there something to find.
        let _ = std::fs::remove_file(path);
        std::fs::write(path, name)?;
        Ok(l)
    }

    fn new_end(&self, first: u32) -> io::Result<OwnedHandle> {
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.permissions.as_ptr(),
            bInheritHandle: 0,
        };
        let pipe = unsafe {
            CreateNamedPipeW(
                self.name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &security,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(pipe) })
    }

    pub fn accept(&self) -> io::Result<Stream> {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let pipe = match next.take() {
            Some(p) => p,
            None => self.new_end(0)?,
        };
        let stream = Stream::new(pipe, true)?;
        let connected = stream.run(INFINITE, |pipe, o| unsafe { ConnectNamedPipe(pipe, o) });
        *next = self.new_end(0).ok();
        match connected {
            Ok(_) => Ok(stream),
            // Somebody was quicker than this call, and may have left again. What they sent can still be read.
            Err(e) if is(&e, ERROR_PIPE_CONNECTED) || is(&e, ERROR_NO_DATA) => Ok(stream),
            Err(e) => Err(e),
        }
    }
}

impl Stream {
    fn new(pipe: OwnedHandle, hubs_end: bool) -> io::Result<Stream> {
        let done = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if done.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Stream {
            pipe,
            done: unsafe { OwnedHandle::from_raw_handle(done) },
            read_timeout: AtomicU32::new(INFINITE),
            hubs_end,
        })
    }

    /// A read that takes longer fails with `TimedOut`.
    pub fn set_read_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        let ms = match limit {
            None => INFINITE,
            Some(d) => u32::try_from(d.as_millis()).unwrap_or(INFINITE - 1).max(1),
        };
        self.read_timeout.store(ms, Ordering::Relaxed);
        Ok(())
    }

    /// Begin something on the pipe and wait for it to end, at most `limit` milliseconds. Returns how many bytes went
    /// over.
    fn run(
        &self,
        limit: u32,
        begin: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let pipe = self.pipe.as_raw_handle();
        let mut o: OVERLAPPED = unsafe { std::mem::zeroed() };
        o.hEvent = self.done.as_raw_handle();
        // From here on only through this pointer: Windows writes to it until the operation has ended, so this never
        // returns before that.
        let o = &raw mut o;
        if let Err(e) = check(begin(pipe, o))
            && !is(&e, ERROR_IO_PENDING)
        {
            return Err(e);
        }
        let mut n = 0;
        unsafe {
            let late = WaitForSingleObject(self.done.as_raw_handle(), limit) == WAIT_TIMEOUT;
            if late {
                CancelIoEx(pipe, o);
            }
            match check(GetOverlappedResult(pipe, o, &mut n, 1)) {
                Ok(()) => Ok(n as usize), // also if it ended just before it was cancelled
                Err(e) if late && is(&e, ERROR_OPERATION_ABORTED) => {
                    Err(io::ErrorKind::TimedOut.into())
                }
                Err(e) => Err(e),
            }
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let limit = self.read_timeout.load(Ordering::Relaxed);
        let read = self.run(limit, |pipe, o| unsafe {
            ReadFile(pipe, buf.as_mut_ptr(), len, std::ptr::null_mut(), o)
        });
        match read {
            // The other end has closed, and everything it sent has been read.
            Err(e) if is(&e, ERROR_BROKEN_PIPE) || is(&e, ERROR_PIPE_NOT_CONNECTED) => Ok(0),
            r => r,
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0); // would reach the other end as an empty read: the end of the stream
        }
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        self.run(INFINITE, |pipe, o| unsafe {
            WriteFile(pipe, buf.as_ptr(), len, std::ptr::null_mut(), o)
        })
    }

    /// Nothing is held back here. What was written can be read even after this end has closed.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Who is on the other end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peer {
    pub same_user: bool,
    pub pid: Option<u32>,
}

pub fn peer(conn: &Stream) -> io::Result<Peer> {
    let pipe = conn.pipe.as_raw_handle();
    let mut pid = 0;
    let (known, user) = unsafe {
        if conn.hubs_end {
            let known = GetNamedPipeClientProcessId(pipe, &mut pid);
            (known, client_user(pipe)?)
        } else {
            let known = GetNamedPipeServerProcessId(pipe, &mut pid);
            (known, security::access(What::Pipe(pipe))?.owner)
        }
    };
    Ok(Peer {
        same_user: user == security::me()?,
        pid: (known != 0).then_some(pid),
    })
}

/// The user at the app's end, as Windows noted it when they connected: this thread becomes them for a moment.
unsafe fn client_user(pipe: HANDLE) -> io::Result<String> {
    let mut token = std::ptr::null_mut();
    unsafe {
        check(ImpersonateNamedPipeClient(pipe))?;
        let opened = check(OpenThreadToken(
            GetCurrentThread(),
            TOKEN_QUERY,
            1,
            &mut token,
        ));
        if RevertToSelf() == 0 {
            std::process::abort(); // never go on as somebody else
        }
        opened?;
        security::user_of(&OwnedHandle::from_raw_handle(token))
    }
}

fn is(e: &io::Error, code: u32) -> bool {
    e.raw_os_error() == Some(code as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;

    fn pair() -> (tempfile::TempDir, Listener, Stream, Stream) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        std::fs::write(&path, "left over").unwrap();
        assert!(connect(&path).is_err());
        let l = Listener::bind(&path).unwrap();
        assert!(files::is_private(&path).unwrap());
        let ours = connect(&path).unwrap();
        let theirs = l.accept().unwrap();
        (dir, l, ours, theirs)
    }

    #[test]
    fn a_private_pipe_that_knows_its_peer() {
        let (_dir, _l, ours, theirs) = pair();
        let me = Peer {
            same_user: true,
            pid: Some(std::process::id()),
        };
        assert_eq!(peer(&theirs).unwrap(), me);
        assert_eq!(peer(&ours).unwrap(), me);
        // One that has sent its request and left is still the same user.
        drop(ours);
        assert!(peer(&theirs).unwrap().same_user);
    }

    #[test]
    fn nobody_else_is_let_in() {
        let (_dir, _l, ours, _theirs) = pair();
        let access = security::access(What::Pipe(ours.pipe.as_raw_handle())).unwrap();
        assert_eq!(access.allowed, [security::me().unwrap()]);
    }

    #[test]
    fn reads_time_out_and_end_after_the_last_byte() {
        let (_dir, _l, mut ours, mut theirs) = pair();
        let limit = Duration::from_millis(50);
        theirs.set_read_timeout(Some(limit)).unwrap();
        let t = Instant::now();
        let e = theirs.read(&mut [0; 8]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(t.elapsed() >= limit / 2);
        // More than the pipe holds, while the other end reads.
        let sent = vec![7u8; 300_000];
        let copy = sent.clone();
        let writer = std::thread::spawn(move || ours.write_all(&copy).map(|()| ours));
        theirs.set_read_timeout(None).unwrap();
        let mut got = vec![0; sent.len()];
        theirs.read_exact(&mut got).unwrap();
        assert!(got == sent);
        let mut ours = writer.join().unwrap().unwrap();
        // What was sent just before closing still arrives; then comes the end, and writing fails.
        ours.write_all(b"bye").unwrap();
        drop(ours);
        let mut rest = String::new();
        theirs.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "bye");
        assert!(theirs.write_all(b"hello?").is_err());
    }
}
