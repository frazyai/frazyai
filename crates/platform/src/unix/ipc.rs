// SPDX-License-Identifier: AGPL-3.0-only
//! The connection between the app and the hub: a Unix socket, a file that only the user's account can open. Nothing
//! on the network and no web page can reach it.
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;

/// One connection: reads, writes, and `set_read_timeout`.
pub use std::os::unix::net::UnixStream as Stream;

/// The longest path a socket can have here, in bytes (`sun_path` without its final NUL).
pub const MAX_PATH: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

pub fn connect(path: &Path) -> io::Result<Stream> {
    Stream::connect(path)
}

pub struct Listener(UnixListener);

impl Listener {
    /// Listen at `path`, replacing what is there. The caller makes sure no other hub uses it.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        let _ = std::fs::remove_file(path);
        // Private from the first moment, not only once the permissions are set.
        let old = unsafe { libc::umask(0o077) };
        let listener = UnixListener::bind(path);
        unsafe { libc::umask(old) };
        let listener = listener?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener(listener))
    }

    pub fn accept(&self) -> io::Result<Stream> {
        self.0.accept().map(|(s, _)| s)
    }
}

/// Who is on the other end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peer {
    pub same_user: bool,
    /// Not known on macOS once the other end has closed.
    pub pid: Option<u32>,
}

#[cfg(target_os = "macos")]
pub fn peer(conn: &Stream) -> io::Result<Peer> {
    let (mut uid, mut gid, mut pid) = (0, 0, 0i32);
    if unsafe { libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let known = option(conn, libc::SOL_LOCAL, libc::LOCAL_PEERPID, &mut pid).is_ok();
    Ok(Peer {
        same_user: uid == unsafe { libc::geteuid() },
        pid: known.then_some(pid as u32),
    })
}

#[cfg(target_os = "linux")]
pub fn peer(conn: &Stream) -> io::Result<Peer> {
    let mut c = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    option(conn, libc::SOL_SOCKET, libc::SO_PEERCRED, &mut c)?;
    Ok(Peer {
        same_user: c.uid == unsafe { libc::geteuid() },
        pid: Some(c.pid as u32),
    })
}

fn option<T>(conn: &Stream, level: i32, name: i32, value: &mut T) -> io::Result<()> {
    let mut len = size_of::<T>() as libc::socklen_t;
    let p = (&raw mut *value).cast();
    match unsafe { libc::getsockopt(conn.as_raw_fd(), level, name, p, &mut len) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_socket_that_knows_its_peer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        std::fs::write(&path, "left over").unwrap();
        let l = Listener::bind(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let ours = connect(&path).unwrap();
        let me = Peer {
            same_user: true,
            pid: Some(std::process::id()),
        };
        let theirs = l.accept().unwrap();
        assert_eq!(peer(&theirs).unwrap(), me);
        assert_eq!(peer(&ours).unwrap(), me);
        // One that has sent its request and left is still the same user.
        drop(ours);
        assert!(peer(&theirs).unwrap().same_user);
    }
}
