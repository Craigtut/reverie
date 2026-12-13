//! Windows named pipes in byte mode. Each accepted connection gets its own
//! instance. Always create the replacement before releasing the prior name.
use std::cell::UnsafeCell;
use std::io::{self, Error, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

use super::security::{self, Descriptor};

fn pipe_name(path: &Path) -> Vec<u16> {
    // A caller's path can never select a UNC host or insert pipe separators.
    // UTF-16LE gives independently updated processes a stable mapping.
    let bytes: Vec<_> = path
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    let hash = Sha256::digest(bytes);
    format!(r"\\.\pipe\reverie-{hash:x}")
        .encode_utf16()
        .chain([0])
        .collect()
}

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: unnamed manual-reset event, no inherited handle.
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    if raw.is_null() {
        return Err(Error::last_os_error());
    }
    // SAFETY: a successful call transfers ownership to us.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

pub struct LocalListener {
    name: Vec<u16>,
    next: Mutex<Instance>,
    nonblocking: AtomicBool,
}

// The OS can still be filling in the operation when a polling accept returns.
// Its address must stay stable through moves, retries and cancellation.
struct Instance {
    file: OwnedHandle,
    event: OwnedHandle,
    op: Box<UnsafeCell<OVERLAPPED>>,
    pending: bool,
}

// SAFETY: the only non-Send fields in OVERLAPPED are opaque pointers owned
// by Windows. The allocation remains fixed and accept is serialized by next.
unsafe impl Send for Instance {}

impl Instance {
    fn listen(name: &[u16], first: bool) -> io::Result<Self> {
        let descriptor = Descriptor::current_user(false)?;
        let flags = PIPE_ACCESS_DUPLEX
            | FILE_FLAG_OVERLAPPED
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        // SAFETY: the name and the descriptor remain valid through creation.
        let raw = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                flags,
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                65536,
                65536,
                0,
                &descriptor.attributes(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return Err(Error::last_os_error());
        }
        // SAFETY: the new pipe handle is valid and uniquely owned.
        let file = unsafe { OwnedHandle::from_raw_handle(raw) };
        let event = event()?;
        let op = Box::new(UnsafeCell::new(OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..Default::default()
        }));
        // SAFETY: Instance drains any pending operation before freeing op.
        let pending = if unsafe { ConnectNamedPipe(raw, op.get()) } != 0 {
            false
        } else {
            let error = Error::last_os_error();
            match error.raw_os_error().map(|n| n as u32) {
                Some(ERROR_PIPE_CONNECTED) => false,
                Some(ERROR_IO_PENDING) => true,
                _ => return Err(error),
            }
        };
        Ok(Self {
            file,
            event,
            op,
            pending,
        })
    }

    fn ready(&mut self, nonblocking: bool) -> io::Result<()> {
        if !self.pending {
            return Ok(());
        }
        let timeout = if nonblocking { 0 } else { INFINITE };
        // SAFETY: file, event and op are retained by this instance.
        unsafe {
            match WaitForSingleObject(self.event.as_raw_handle(), timeout) {
                WAIT_TIMEOUT => return Err(ErrorKind::WouldBlock.into()),
                WAIT_OBJECT_0 => {}
                _ => return Err(Error::last_os_error()),
            }
            self.pending = false;
            let mut unused = 0;
            if GetOverlappedResult(self.file.as_raw_handle(), self.op.get(), &mut unused, 1) == 0 {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if self.pending {
            // SAFETY: cancellation is asynchronous. Drain it before dropping
            // either the event or the OVERLAPPED storage.
            unsafe {
                CancelIoEx(self.file.as_raw_handle(), self.op.get());
                let mut unused = 0;
                GetOverlappedResult(self.file.as_raw_handle(), self.op.get(), &mut unused, 1);
            }
        }
    }
}

impl LocalListener {
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let name = pipe_name(path.as_ref());
        let next = Mutex::new(Instance::listen(&name, true)?);
        Ok(Self {
            name,
            next,
            nonblocking: AtomicBool::new(false),
        })
    }

    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        self.nonblocking.store(enabled, Ordering::Relaxed);
        Ok(())
    }

    pub fn accept(&self) -> io::Result<(LocalStream, ())> {
        let mut next = self.next.lock().unwrap();
        if let Err(error) = next.ready(self.nonblocking.load(Ordering::Relaxed)) {
            if error.kind() != ErrorKind::WouldBlock {
                *next = Instance::listen(&self.name, false)?;
            }
            return Err(error);
        }
        let connected = std::mem::replace(&mut *next, Instance::listen(&self.name, false)?);
        Ok((LocalStream::new(connected.file.try_clone()?, true)?, ()))
    }

    pub fn incoming(&self) -> impl Iterator<Item = io::Result<LocalStream>> + '_ {
        std::iter::repeat_with(|| self.accept().map(|(stream, _)| stream))
    }
}

struct Direction {
    // One read and one write can proceed simultaneously on the same handle.
    completion: Mutex<OwnedHandle>,
    shutdown: OwnedHandle,
    timeout: AtomicU32,
}

impl Direction {
    fn new() -> io::Result<Self> {
        Ok(Self {
            completion: Mutex::new(event()?),
            shutdown: event()?,
            timeout: AtomicU32::new(INFINITE),
        })
    }

    fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout == Some(Duration::ZERO) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let ms = timeout.map_or(INFINITE, |d| {
            d.as_millis().clamp(1, (INFINITE - 1) as u128) as u32
        });
        self.timeout.store(ms, Ordering::Relaxed);
        Ok(())
    }

    fn closed(&self) -> bool {
        // SAFETY: shutdown is a live manual-reset event.
        unsafe { WaitForSingleObject(self.shutdown.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    fn close(&self) -> io::Result<()> {
        // SAFETY: shutdown is a live manual-reset event.
        if unsafe { SetEvent(self.shutdown.as_raw_handle()) } == 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    }
}

struct Endpoint {
    file: Mutex<Option<Arc<OwnedHandle>>>,
    server: bool,
    nonblocking: AtomicBool,
    read: Direction,
    write: Direction,
}

pub struct LocalStream(Arc<Endpoint>);

impl LocalStream {
    fn new(file: OwnedHandle, server: bool) -> io::Result<Self> {
        Ok(Self(Arc::new(Endpoint {
            file: Mutex::new(Some(Arc::new(file))),
            server,
            nonblocking: AtomicBool::new(false),
            read: Direction::new()?,
            write: Direction::new()?,
        })))
    }

    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        let name = pipe_name(path.as_ref());
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            // SAFETY: the path is local and terminated. Identification permits
            // peer checks without granting server impersonation rights.
            let raw = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            if raw != INVALID_HANDLE_VALUE {
                // SAFETY: CreateFileW returned a new valid handle.
                let file = unsafe { OwnedHandle::from_raw_handle(raw) };
                security::verify_owner(&file)?;
                return Self::new(file, false);
            }
            let error = Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || Instant::now() >= deadline {
                return Err(error);
            }
            // SAFETY: name remains live until the call returns.
            unsafe {
                WaitNamedPipeW(name.as_ptr(), 50);
            }
        }
    }

    fn file(&self) -> io::Result<Arc<OwnedHandle>> {
        self.0
            .file
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| ErrorKind::BrokenPipe.into())
    }

    pub fn peer_pid(&self) -> io::Result<u32> {
        let file = self.file()?;
        let mut pid = 0;
        // SAFETY: the handle is live, and pid is a writable DWORD.
        let ok = unsafe {
            if self.0.server {
                GetNamedPipeClientProcessId(file.as_raw_handle(), &mut pid)
            } else {
                GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid)
            }
        };
        if ok == 0 {
            return Err(Error::last_os_error());
        }
        Ok(pid)
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.read.set_timeout(timeout)
    }
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.write.set_timeout(timeout)
    }
    pub fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
        self.0.nonblocking.store(enabled, Ordering::Relaxed);
        Ok(())
    }

    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        if how != Shutdown::Write {
            self.0.read.close()?;
        }
        if how != Shutdown::Read {
            self.0.write.close()?;
        }
        if self.0.read.closed() && self.0.write.closed() {
            self.0.file.lock().unwrap().take();
        }
        Ok(())
    }

    fn transfer(
        &self,
        direction: &Direction,
        submit: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let completion = direction.completion.lock().unwrap();
        if direction.closed() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        let file = self.file()?;
        let raw = file.as_raw_handle();
        let op = UnsafeCell::new(OVERLAPPED {
            hEvent: completion.as_raw_handle(),
            ..Default::default()
        });
        let mut count = 0;
        let mut cancelled = None;
        // SAFETY: keep the buffer, handle, event and operation live until
        // GetOverlappedResult reports final completion, even after timeout.
        unsafe {
            if submit(raw, op.get()) == 0 {
                let error = Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Err(error);
                }
                let timeout = if self.0.nonblocking.load(Ordering::Relaxed) {
                    0
                } else {
                    direction.timeout.load(Ordering::Relaxed)
                };
                let events = [
                    completion.as_raw_handle(),
                    direction.shutdown.as_raw_handle(),
                ];
                match WaitForMultipleObjects(2, events.as_ptr(), 0, timeout) {
                    WAIT_OBJECT_0 => {}
                    WAIT_TIMEOUT if timeout == 0 => {
                        cancelled = Some(Error::from(ErrorKind::WouldBlock))
                    }
                    WAIT_TIMEOUT => cancelled = Some(Error::from(ErrorKind::TimedOut)),
                    n if n == WAIT_OBJECT_0 + 1 => {
                        cancelled = Some(Error::from(ErrorKind::BrokenPipe))
                    }
                    _ => cancelled = Some(Error::last_os_error()),
                }
                if cancelled.is_some() {
                    CancelIoEx(raw, op.get());
                }
            }
            // A completion can win the cancellation race. Return its count
            // instead of asking the caller to repeat a successful write.
            if GetOverlappedResult(raw, op.get(), &mut count, 1) == 0 {
                return Err(cancelled.unwrap_or_else(Error::last_os_error));
            }
        }
        Ok(count as usize)
    }
}

impl Read for &LocalStream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let n = bytes.len().min(u32::MAX as usize) as u32;
        // SAFETY: transfer drains the operation before returning the borrow.
        let result = self.transfer(&self.0.read, |handle, op| unsafe {
            ReadFile(handle, bytes.as_mut_ptr(), n, null_mut(), op)
        });
        match result {
            Err(e)
                if e.kind() == ErrorKind::BrokenPipe
                    || e.raw_os_error() == Some(ERROR_PIPE_NOT_CONNECTED as i32) =>
            {
                Ok(0)
            }
            other => other,
        }
    }
}

impl Write for &LocalStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let n = bytes.len().min(u32::MAX as usize) as u32;
        // SAFETY: transfer drains the operation before returning the borrow.
        self.transfer(&self.0.write, |handle, op| unsafe {
            WriteFile(handle, bytes.as_ptr(), n, null_mut(), op)
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for LocalStream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        (&*self).read(bytes)
    }
}
impl Write for LocalStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
