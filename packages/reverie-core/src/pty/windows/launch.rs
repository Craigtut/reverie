//! Construct the Win32 startup attributes and per-process command buffers.
use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::HPCON;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
};

use super::check;
use crate::agents::{CommandSpec, windows::executable};
use crate::pty::command_builder;

pub(super) fn suspended(
    spec: &CommandSpec,
    console: HPCON,
    job: HANDLE,
) -> Result<(u32, OwnedHandle, OwnedHandle)> {
    let (program, entrypoint) = executable(&spec.program)?;
    let application = wide(program.as_os_str())?;
    let cwd = wide(spec.cwd.as_os_str())?;
    let mut command = Vec::new();
    quote(&mut command, program.as_os_str())?;
    if let Some(entrypoint) = entrypoint {
        quote(&mut command, entrypoint.as_os_str())?;
    }
    for arg in &spec.args {
        quote(&mut command, OsStr::new(arg))?;
    }
    command.push(0);
    ensure!(
        command.len() <= 32767,
        "Windows command line exceeds 32767 UTF-16 units"
    );
    let mut env = Vec::new();
    for (key, value) in command_builder(spec).iter_full_env_as_str() {
        // cmd.exe may leave per-drive working-directory pseudo-variables
        // such as =C: in the inherited process environment.
        if key.starts_with('=') {
            continue;
        }
        ensure!(
            !key.contains(['=', '\0']) && !value.contains('\0'),
            "invalid environment entry"
        );
        env.extend(key.encode_utf16());
        env.push(b'=' as u16);
        env.extend(value.encode_utf16());
        env.push(0);
    }
    env.push(0);

    let mut attrs = Attributes::new()?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    // Keep the host's redirected bootstrap and log handles out of the CLI.
    // As in portable-pty, let ConPTY supply all three console handles.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = attrs.ptr();
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: PSEUDOCONSOLE takes HPCON itself while JOB_LIST takes a pointer
    // to an array of handles. Both are live until attrs drops. All strings and
    // the environment are terminated, the command line is writable, and no
    // ordinary handles (including the job and host pipes) are inherited.
    unsafe {
        check(UpdateProcThreadAttribute(
            attrs.ptr(),
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const _,
            size_of::<HPCON>(),
            null_mut(),
            null(),
        ))?;
        check(UpdateProcThreadAttribute(
            attrs.ptr(),
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            (&job as *const HANDLE).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ))?;
        check(CreateProcessW(
            application.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        ))
        .context("cannot create suspended Windows PTY process in its job")?;
        Ok((
            info.dwProcessId,
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        ))
    }
}

fn wide(value: &OsStr) -> Result<Vec<u16>> {
    let mut data: Vec<_> = value.encode_wide().collect();
    ensure!(!data.contains(&0), "unexpected nul in launch path");
    data.push(0);
    Ok(data)
}

// Quote every argument following the Windows CRT argv rules. Runs of
// backslashes are doubled only before a quote or the closing delimiter.
fn quote(command: &mut Vec<u16>, value: &OsStr) -> Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    if !command.is_empty() {
        command.push(b' ' as u16);
    }
    command.push(QUOTE);
    let mut slashes = 0;
    for unit in value.encode_wide() {
        ensure!(unit != 0, "unexpected nul in Windows argument");
        if unit == SLASH {
            slashes += 1;
            continue;
        }
        let count = if unit == QUOTE {
            2 * slashes + 1
        } else {
            slashes
        };
        command.extend(std::iter::repeat_n(SLASH, count));
        command.push(unit);
        slashes = 0;
    }
    command.extend(std::iter::repeat_n(SLASH, 2 * slashes));
    command.push(QUOTE);
    Ok(())
}

// Keep allocator alignment suitable for an opaque list of pointer-sized entries.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: the null query reports the required capacity for two attributes.
        unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        // SAFETY: storage owns the requested capacity and is never reallocated.
        check(unsafe {
            InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 2, 0, &mut bytes)
        })?;
        Ok(Self(storage))
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: this is the unique initialized list created by new().
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}
