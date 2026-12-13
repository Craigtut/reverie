//! Each terminal has one kernel job. Only the creating host uses a control
//! handle. Recovery can query the run's job, even if the PID has been reused.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, SetLastError,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, OpenJobObjectW, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::SystemServices::JOB_OBJECT_QUERY;

use super::check;
use crate::terminal::TerminalId;

fn name(id: TerminalId) -> Vec<u16> {
    format!("Global\\Reverie-terminal-{}\0", id.simple())
        .encode_utf16()
        .collect()
}

pub(super) struct Job(OwnedHandle);

impl Job {
    pub(super) fn new(id: TerminalId) -> Result<Self> {
        let name = name(id);
        // SAFETY: the name is nul terminated, and null security attributes
        // create a non-inheritable handle with the host's default DACL.
        let (handle, error) = unsafe {
            SetLastError(0);
            let handle = CreateJobObjectW(null(), name.as_ptr());
            (handle, GetLastError())
        };
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32))
                .context("cannot create PTY job");
        }
        // SAFETY: CreateJobObjectW returned a new owned handle.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
        ensure!(error != ERROR_ALREADY_EXISTS, "terminal job already exists");
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure and size match the requested information class.
        check(unsafe {
            SetInformationJobObject(
                job.handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )
        })
        .context("cannot configure PTY job lifetime")?;
        Ok(job)
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    pub(super) fn empty(&self) -> io::Result<bool> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the kernel receives the exact accounting struct and capacity.
        check(unsafe {
            QueryInformationJobObject(
                self.handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        })?;
        Ok(info.ActiveProcesses == 0)
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        // SAFETY: this handle refers to the host's own job, not a PID lookup.
        check(unsafe { TerminateJobObject(self.handle(), 1) })
    }

    pub(super) fn verify_stopped(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.empty()? {
            ensure!(
                Instant::now() < deadline,
                "PTY job still contains live processes"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

/// An absent kernel job or a successful zero count settles a run. Access
/// denied and every other unknown state keep the run fenced.
pub fn job_empty(id: TerminalId) -> bool {
    let name = name(id);
    // SAFETY: valid name, query only, no inheritance.
    let raw = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, 0, name.as_ptr()) };
    if raw.is_null() {
        return unsafe { GetLastError() } == ERROR_FILE_NOT_FOUND;
    }
    // SAFETY: a successful open returned a new handle to close after probing.
    let job = Job(unsafe { OwnedHandle::from_raw_handle(raw) });
    matches!(job.empty(), Ok(true))
}
