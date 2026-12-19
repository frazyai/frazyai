// SPDX-License-Identifier: AGPL-3.0-only
//! No `llama-server` outlives the hub. Windows does this itself: the hub puts the server in a job object that ends
//! everything in it once its last handle closes. The hub holds the only one, and Windows closes it when the hub ends,
//! however it ends.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::{Child, ExitCode};

use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

use super::check;

/// No program is needed between the hub and `llama-server`.
pub const PROGRAM: Option<&str> = None;

/// Held by whoever started a process that must not outlive it. Dropping it ends that process.
pub struct Tied {
    _job: OwnedHandle,
}

/// Call right after starting `child`. (Should the hub be killed between the two, the next engine start finds the server
/// by its pidfile.)
pub fn tie(child: &Child) -> io::Result<Tied> {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        check(AssignProcessToJobObject(
            job.as_raw_handle(),
            child.as_raw_handle(),
        ))?;
        Ok(Tied { _job: job })
    }
}

/// The `frazy-engine-guard` program, which only the other systems use.
pub fn main() -> ExitCode {
    eprintln!("frazy-engine-guard: not needed on Windows");
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tied_process_ends_with_its_tie() {
        let mut c = super::super::process::tests::long_running();
        let tied = tie(&c).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(c.try_wait().unwrap().is_none());
        drop(tied);
        c.wait().unwrap();
    }
}
