//! ConPTY launch for independent Windows sessions. portable-pty's public
//! spawn API doesn't expose the startup attribute list or primary thread.
//! Create the CLI suspended in its own job, durably record it, then resume.
mod job;
mod launch;

use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, ensure};
use portable_pty::{ExitStatus, PtySize};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::JobObjects::IsProcessInJob;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    ResumeThread, TerminateProcess, WaitForSingleObject,
};

use super::{PtyProcess, TerminalId, TerminalSpawnSpec, pty_size};
use job::Job;
pub use job::job_empty;

pub(super) type SharedChild = Arc<Child>;
pub(super) type SharedMaster = Arc<Mutex<Console>>;

pub(super) struct Child {
    process: Arc<OwnedHandle>,
    job: Job,
}

pub(super) struct Console(Option<HPCON>);

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn pipe() -> io::Result<(File, File)> {
    let (mut reader, mut writer) = (null_mut(), null_mut());
    // SAFETY: null attributes give non-inheritable handles. ConPTY requires
    // synchronous pipes, with one reader and one writer running independently.
    unsafe {
        check(CreatePipe(&mut reader, &mut writer, null(), 0))?;
        Ok((File::from_raw_handle(reader), File::from_raw_handle(writer)))
    }
}

struct Output(File);

impl io::Read for Output {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self.0.read(bytes) {
            // ReadFile reports a closed anonymous pipe as ERROR_BROKEN_PIPE.
            Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(0),
            result => result,
        }
    }
}

fn dimensions(size: PtySize) -> Result<COORD> {
    ensure!(size.cols != 0 && size.rows != 0, "invalid PTY dimensions");
    Ok(COORD {
        X: size.cols.try_into()?,
        Y: size.rows.try_into()?,
    })
}

impl Console {
    fn open(size: PtySize, input: &File, output: &File) -> Result<Self> {
        let mut console = 0;
        // SAFETY: both endpoints remain open through CreateProcessW.
        let status = unsafe {
            CreatePseudoConsole(
                dimensions(size)?,
                input.as_raw_handle(),
                output.as_raw_handle(),
                0,
                &mut console,
            )
        };
        ensure!(status >= 0, "CreatePseudoConsole failed ({status:#x})");
        Ok(Self(Some(console)))
    }

    pub(super) fn resize(&self, size: PtySize) -> Result<()> {
        let Some(console) = self.0 else {
            return Ok(());
        };
        // SAFETY: resize and taking the handle for close share one mutex.
        let status = unsafe { ResizePseudoConsole(console, dimensions(size)?) };
        ensure!(status >= 0, "ResizePseudoConsole failed ({status:#x})");
        Ok(())
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        if let Some(console) = self.0.take() {
            // SAFETY: a pseudoconsole has exactly one owner after take().
            unsafe { ClosePseudoConsole(console) };
        }
    }
}

fn creation_time(process: HANDLE) -> io::Result<String> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: process is borrowed from a live owner. Each output is distinct.
    check(unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) })?;
    Ok(((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)).to_string())
}

/// Query-only process identity. Process control never reopens a recorded PID.
pub fn process_birth(pid: u32) -> Option<String> {
    // SAFETY: no handle inheritance, and the returned handle is ours to close.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    creation_time(process.as_raw_handle()).ok()
}

pub fn spawn(
    terminal_id: TerminalId,
    spec: &TerminalSpawnSpec,
    record: impl FnOnce(u32, String) -> Result<()>,
) -> Result<PtyProcess> {
    let size = pty_size(spec.cols, spec.rows);
    let (input, writer) = pipe()?;
    let (reader, output) = pipe()?;
    let console = Console::open(size, &input, &output)?;
    let job = Job::new(terminal_id)?;
    let (pid, process, thread) = launch::suspended(
        &spec.command,
        console.0.context("missing pseudoconsole")?,
        job.handle(),
    )?;
    drop((input, output));
    let mut contained = 0;
    // SAFETY: both handles come from this launch. If the kernel cannot prove
    // containment, terminate only this still-suspended process by its handle.
    unsafe {
        if IsProcessInJob(process.as_raw_handle(), job.handle(), &mut contained) == 0
            || contained == 0
        {
            check(TerminateProcess(process.as_raw_handle(), 1))?;
            anyhow::bail!("Windows did not confirm PTY job membership");
        }
    }

    // Dropping the last job handle kills even a still-suspended child if
    // recording the launch, starting the waiter or resuming the CLI fails.
    record(pid, creation_time(process.as_raw_handle())?)?;
    let child = Arc::new(Child {
        process: Arc::new(process),
        job,
    });
    let master = Arc::new(Mutex::new(console));
    watch_exit(&child, master.clone())?;
    // SAFETY: CreateProcessW returned the primary thread suspended once.
    let count = unsafe { ResumeThread(thread.as_raw_handle()) };
    if count == u32::MAX {
        return Err(io::Error::last_os_error()).context("failed to resume PTY process");
    }
    ensure!(count == 1, "unexpected PTY thread suspension state");
    Ok(PtyProcess {
        terminal_id,
        size: Arc::new(Mutex::new(size)),
        master,
        child,
        pid: Some(pid),
        reader: Box::new(Output(reader)),
        writer: Arc::new(Mutex::new(Box::new(writer))),
    })
}

fn watch_exit(child: &SharedChild, master: SharedMaster) -> Result<()> {
    // Keeping a job reference here would let an abandoned PTY survive forever.
    // Wait on the original process handle even if its PID is later reused.
    let process = child.process.clone();
    let owner = Arc::downgrade(child);
    std::thread::Builder::new()
        .name("reverie-conpty-close".into())
        .spawn(move || {
            // SAFETY: process remains owned by the waiter until it returns.
            unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) };
            if let Some(child) = owner.upgrade() {
                let _ = child.job.stop();
            }
            // Descendants may hold the console open. Close on this thread so the
            // PTY reader can drain the final output and receive EOF concurrently.
            let handle = master.lock().unwrap_or_else(|e| e.into_inner()).0.take();
            drop(Console(handle));
        })?;
    Ok(())
}

fn status(child: &SharedChild, timeout: u32) -> Result<Option<ExitStatus>> {
    let process = child.process.as_raw_handle();
    // SAFETY: process is borrowed from the shared owner. Polling the handle
    // first also distinguishes a real exit code of 259 from STILL_ACTIVE.
    match unsafe { WaitForSingleObject(process, timeout) } {
        WAIT_TIMEOUT => Ok(None),
        WAIT_OBJECT_0 => {
            let mut code = 0;
            check(unsafe { GetExitCodeProcess(process, &mut code) })?;
            Ok(Some(ExitStatus::with_exit_code(code)))
        }
        _ => Err(io::Error::last_os_error().into()),
    }
}

pub(super) fn try_wait_child(child: &SharedChild) -> Result<Option<ExitStatus>> {
    status(child, 0)
}

pub(super) fn wait_child(child: &SharedChild) -> Result<ExitStatus> {
    let exit = status(child, INFINITE)?.context("PTY child did not exit")?;
    child.job.verify_stopped()?;
    Ok(exit)
}

pub(super) fn group_term(child: &SharedChild, _: Option<u32>) {
    let _ = child.job.stop();
}

pub(super) fn terminate_tree_now(child: &SharedChild, _: Option<u32>) -> Result<()> {
    child.job.stop()?;
    child.job.verify_stopped()
}

// Windows has no job-wide graceful signal. The host never broadcasts Ctrl-C
// to a shared console or targets a single PID as a fallback.
pub(super) use terminate_tree_now as terminate_tree_graceful;

#[cfg(test)]
mod tests;
