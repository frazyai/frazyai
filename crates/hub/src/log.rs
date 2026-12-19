// SPDX-License-Identifier: AGPL-3.0-only
//! The hub's log, `run/hub.log`: what it did and when, never what was said. Callers pass no chat text, titles or
//! searches; a panic is logged by its place in the code only, because its message could quote some. One older file
//! is kept (`hub.log.1`), each up to [`MAX_BYTES`].
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE_NAME: &str = "hub.log";
pub const MAX_BYTES: u64 = 512 << 10;

struct Log {
    path: PathBuf,
    file: File,
    size: u64,
    max: u64,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

impl Log {
    fn open(path: PathBuf, max: u64) -> std::io::Result<Log> {
        let file = File::options()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)?;
        let size = file.metadata()?.len();
        Ok(Log {
            path,
            file,
            size,
            max,
        })
    }

    fn write(&mut self, line: &str) -> std::io::Result<()> {
        if self.size > 0 && self.size + line.len() as u64 > self.max {
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
            *self = Log::open(self.path.clone(), self.max)?;
        }
        self.file.write_all(line.as_bytes())?;
        self.size += line.len() as u64;
        Ok(())
    }
}

/// Log to `runtime` from now on, as well as to stderr. For the `frazy-hub` program.
pub fn start(runtime: &Path) {
    if let Ok(l) = Log::open(runtime.join(FILE_NAME), MAX_BYTES) {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(l);
    }
    std::panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        write(&format!("internal error at {place}"));
    }));
}

pub fn write(message: &str) {
    // stderr may be gone (the app that started the hub has quit): that's no reason to fail.
    let _ = writeln!(std::io::stderr(), "frazy-hub: {message}");
    if let Some(l) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = l.write(&format!("{} {message}\n", local_time()));
    }
}

fn local_time() -> String {
    let mut out = [0u8; 32];
    let n = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        libc::strftime(
            out.as_mut_ptr().cast(),
            out.len(),
            c"%Y-%m-%d %H:%M:%S".as_ptr(),
            &tm,
        )
    };
    String::from_utf8_lossy(&out[..n]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut l = Log::open(path.clone(), 100).unwrap();
        for i in 0..50 {
            l.write(&format!("line number {i}\n")).unwrap();
        }
        let old = dir.path().join("hub.log.1");
        assert!(fs::metadata(&path).unwrap().len() <= 100);
        assert!(fs::metadata(&old).unwrap().len() <= 100);
        assert!(fs::read_to_string(&path).unwrap().ends_with("number 49\n"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(local_time().len(), 19);
    }
}
