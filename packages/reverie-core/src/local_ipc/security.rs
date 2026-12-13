//! Bind the endpoint to the process user's SID, even when an elevated
//! token's default owner would otherwise be the Administrators group.
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION,
    EqualSid, GetAce, GetSecurityDescriptorControl, GetTokenInformation, OBJECT_INHERIT_ACE,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
    SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ALL_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL,
};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

fn with_user<T>(use_sid: impl FnOnce(PSID) -> io::Result<T>) -> io::Result<T> {
    let mut raw = null_mut();
    // SAFETY: raw receives a new handle on success. The aligned stack buffer
    // covers TOKEN_USER and its trailing SID until the callback returns.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(raw);
        const SIZE: usize = size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize;
        let mut buffer = [0usize; SIZE.div_ceil(size_of::<usize>())];
        let user = buffer.as_mut_ptr().cast::<TOKEN_USER>();
        let mut written = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.cast(),
            size_of_val(&buffer) as u32,
            &mut written,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        use_sid((*user).User.Sid)
    }
}

pub(super) struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub fn current_user(inherit: bool) -> io::Result<Self> {
        with_user(|sid| {
            let mut text = null_mut();
            // SAFETY: both conversions allocate null-terminated/validated
            // output on success. Each allocation is freed with LocalFree.
            unsafe {
                if ConvertSidToStringSidW(sid, &mut text) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut len = 0;
                while *text.add(len) != 0 {
                    len += 1;
                }
                let user = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
                LocalFree(text.cast());
                let rights = if inherit { "OICI;FA" } else { ";GA" };
                let sddl: Vec<_> = format!("O:{user}D:P(A;{rights};;;{user})\0")
                    .encode_utf16()
                    .collect();
                let mut sd = null_mut();
                if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl.as_ptr(),
                    SDDL_REVISION_1,
                    &mut sd,
                    null_mut(),
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(sd))
            }
        })
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: each descriptor owns one LocalAlloc allocation.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// Create one private leaf under an existing trusted parent. Reopening a
/// registry never repairs a shared directory or follows a junction.
pub fn private_directory(path: &Path) -> io::Result<()> {
    let descriptor = Descriptor::current_user(true)?;
    let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name.push(0);
    // SAFETY: name is terminated and the descriptor lives through the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &descriptor.attributes()) } == 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    let file = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe registry directory",
        ));
    }
    verify_access(&file, true)
}

pub(super) fn verify_owner(pipe: &OwnedHandle) -> io::Result<()> {
    verify_access(pipe, false)
}

fn verify_access(handle: &impl AsRawHandle, directory: bool) -> io::Result<()> {
    let mut acl = null_mut();
    let mut owner = null_mut();
    let mut sd = null_mut();
    // SAFETY: owner points inside the returned descriptor. Both remain
    // valid until the comparison finishes.
    let status = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            if directory {
                SE_FILE_OBJECT
            } else {
                SE_KERNEL_OBJECT
            },
            OWNER_SECURITY_INFORMATION
                | if directory {
                    DACL_SECURITY_INFORMATION
                } else {
                    0
                },
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let _descriptor = Descriptor(sd);
    with_user(|user| {
        // SAFETY: both SIDs were supplied by Windows and remain live here.
        if !owner.is_null()
            && unsafe { EqualSid(owner, user) } != 0
            && (!directory || unsafe { private_acl(sd, acl, user) })
        {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unsafe local endpoint owner or permissions",
            ))
        }
    })
}

// SAFETY: descriptor and ACL are from one successful GetSecurityInfo call,
// and user refers to the process token SID.
unsafe fn private_acl(sd: PSECURITY_DESCRIPTOR, acl: *const ACL, user: PSID) -> bool {
    let mut flags = 0;
    let mut revision = 0;
    let mut ace = null_mut();
    // Only the single inheritable grant created above is valid. In
    // particular a NULL DACL would allow unrestricted access.
    unsafe {
        if acl.is_null()
            || (*acl).AceCount != 1
            || GetSecurityDescriptorControl(sd, &mut flags, &mut revision) == 0
            || flags & SE_DACL_PROTECTED == 0
            || GetAce(acl, 0, &mut ace) == 0
            || (*ace.cast::<ACE_HEADER>()).AceType as u32 != ACCESS_ALLOWED_ACE_TYPE
        {
            return false;
        }
        let grant = ace.cast::<ACCESS_ALLOWED_ACE>();
        (*grant).Header.AceFlags as u32 == (CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE)
            && (*grant).Mask == FILE_ALL_ACCESS
            && EqualSid(std::ptr::addr_of_mut!((*grant).SidStart).cast(), user) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_is_private_on_creation_and_reopen() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("registry");
        private_directory(&directory)?;
        private_directory(&directory)?;
        let existing_file = directory.join("file");
        std::fs::write(&existing_file, b"test")?;
        assert!(private_directory(&existing_file).is_err());
        Ok(())
    }
}
