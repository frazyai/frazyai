// SPDX-License-Identifier: AGPL-3.0-only
//! Users and permissions. Users are compared by their SID in text form, like `S-1-5-21-…-1001`.
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    GetNamedSecurityInfoW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT,
    SetNamedSecurityInfoW,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorDacl,
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSID,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{check, wide};

pub const SYSTEM: &str = "S-1-5-18";
pub const ADMINISTRATORS: &str = "S-1-5-32-544";

/// Memory that Windows handed out and wants back.
pub struct Local(*mut c_void);

impl Local {
    pub fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

/// The user this process runs as.
pub fn me() -> io::Result<String> {
    let mut token = std::ptr::null_mut();
    unsafe {
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        user_of(&OwnedHandle::from_raw_handle(token))
    }
}

pub fn user_of(token: &OwnedHandle) -> io::Result<String> {
    // Room for a TOKEN_USER and the longest SID (68 bytes), aligned as it needs.
    let mut buf = [0u64; 32];
    let (p, size) = (buf.as_mut_ptr().cast(), size_of_val(&buf) as u32);
    let mut used = 0;
    unsafe {
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            p,
            size,
            &mut used,
        ))?;
        sid_text((*p.cast::<TOKEN_USER>()).User.Sid)
    }
}

unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = std::ptr::null_mut();
    unsafe {
        check(ConvertSidToStringSidW(sid, &mut text))?;
        let _free = Local(text.cast());
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        Ok(String::from_utf16_lossy(std::slice::from_raw_parts(
            text, len,
        )))
    }
}

/// Permissions written in Windows' text form (SDDL).
pub fn descriptor(sddl: &str) -> io::Result<Local> {
    let mut d = std::ptr::null_mut();
    unsafe {
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            SDDL_REVISION_1,
            &mut d,
            std::ptr::null_mut(),
        ))?;
    }
    Ok(Local(d))
}

pub enum What<'a> {
    /// A file or folder.
    Path(&'a Path),
    Pipe(HANDLE),
}

/// Whose something is, and who may do anything with it.
pub struct Access {
    pub owner: String,
    /// Includes `everyone` if there are no limits at all, and `?` for a kind of entry not known here.
    pub allowed: Vec<String>,
}

pub fn access(what: What) -> io::Result<Access> {
    let parts = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let (mut owner, mut d) = (std::ptr::null_mut(), std::ptr::null_mut());
    let mut acl: *mut ACL = std::ptr::null_mut();
    let (no_group, no_sacl) = (std::ptr::null_mut(), std::ptr::null_mut());
    unsafe {
        win32(match what {
            What::Path(path) => GetNamedSecurityInfoW(
                wide(path).as_ptr(),
                SE_FILE_OBJECT,
                parts,
                &mut owner,
                no_group,
                &mut acl,
                no_sacl,
                &mut d,
            ),
            What::Pipe(handle) => GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                parts,
                &mut owner,
                no_group,
                &mut acl,
                no_sacl,
                &mut d,
            ),
        })?;
        let _free = Local(d);
        let owner = sid_text(owner)?;
        if acl.is_null() {
            let allowed = vec!["everyone".into()];
            return Ok(Access { owner, allowed });
        }
        let mut allowed = Vec::new();
        for i in 0..(*acl).AceCount as u32 {
            let mut entry = std::ptr::null_mut();
            check(GetAce(acl, i, &mut entry))?;
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            match (*entry).Header.AceType {
                0 => allowed.push(sid_text((&raw mut (*entry).SidStart).cast())?),
                1 => {} // denies
                _ => allowed.push("?".into()),
            }
        }
        Ok(Access { owner, allowed })
    }
}

/// Give `path` the permissions in `sddl`, and none from the folder it's in.
pub fn set_access(path: &Path, sddl: &str) -> io::Result<()> {
    let d = descriptor(sddl)?;
    let (mut present, mut defaulted) = (0, 0);
    let mut acl = std::ptr::null_mut();
    unsafe {
        check(GetSecurityDescriptorDacl(
            d.as_ptr(),
            &mut present,
            &mut acl,
            &mut defaulted,
        ))?;
        win32(SetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            acl,
            std::ptr::null(),
        ))
    }
}

/// For the calls that return their error instead of leaving it behind.
fn win32(error: u32) -> io::Result<()> {
    match error {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}
