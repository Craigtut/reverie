//! Apple dns_sd.h. No dispatch queue is installed. Only process() invokes
//! callbacks and all operations, including cancellation, run on one thread.
use libc::{pollfd, sockaddr};
use std::{
    cell::UnsafeCell,
    ffi::{c_char, c_void},
    io, ptr,
};

type Ref = *mut c_void;
type Context = *mut c_void;
type Name = *const c_char;
type Browse = unsafe extern "C" fn(Ref, u32, u32, i32, Name, Name, Name, Context);
type Resolve = unsafe extern "C" fn(Ref, u32, u32, i32, Name, Name, u16, u16, *const u8, Context);
type Addresses = unsafe extern "C" fn(Ref, u32, u32, i32, Name, *const sockaddr, u32, Context);
pub const ADD: u32 = 2;

unsafe extern "C" {
    pub fn DNSServiceBrowse(
        r: *mut Ref,
        flags: u32,
        index: u32,
        kind: Name,
        domain: Name,
        cb: Browse,
        ctx: Context,
    ) -> i32;
    pub fn DNSServiceResolve(
        r: *mut Ref,
        flags: u32,
        index: u32,
        name: Name,
        kind: Name,
        domain: Name,
        cb: Resolve,
        ctx: Context,
    ) -> i32;
    pub fn DNSServiceGetAddrInfo(
        r: *mut Ref,
        flags: u32,
        index: u32,
        protocol: u32,
        host: Name,
        cb: Addresses,
        ctx: Context,
    ) -> i32;
    fn DNSServiceRefSockFD(r: Ref) -> i32;
    fn DNSServiceProcessResult(r: Ref) -> i32;
    fn DNSServiceRefDeallocate(r: Ref);
}

pub struct Query<T> {
    raw: Ref,
    state: Box<UnsafeCell<T>>,
}

impl<T> Query<T> {
    pub fn start(initial: T, start: impl FnOnce(*mut Ref, Context) -> i32) -> io::Result<Self> {
        let state = Box::new(UnsafeCell::new(initial));
        let mut raw = ptr::null_mut();
        if start(&mut raw, state.get().cast()) != 0 || raw.is_null() {
            return Err(io::Error::other("Bonjour unavailable"));
        }
        Ok(Self { raw, state })
    }
    pub fn state(&mut self) -> &mut T {
        self.state.get_mut()
    }

    pub fn process(&mut self, wait_ms: i32) -> io::Result<()> {
        // SAFETY: this query owns the live handle and the callback context.
        // No reference to the callback state is held across ProcessResult.
        unsafe {
            let mut fd = pollfd {
                fd: DNSServiceRefSockFD(self.raw),
                events: libc::POLLIN,
                revents: 0,
            };
            if fd.fd < 0 {
                return Err(io::Error::other("Bonjour stopped"));
            }
            match libc::poll(&mut fd, 1, wait_ms) {
                -1 => Err(io::Error::last_os_error()),
                0 => Ok(()),
                _ if fd.revents & libc::POLLIN != 0 && DNSServiceProcessResult(self.raw) == 0 => {
                    Ok(())
                }
                _ => Err(io::Error::other("Bonjour query failed")),
            }
        }
    }
}

impl<T> Drop for Query<T> {
    fn drop(&mut self) {
        // SAFETY: the handle is unique and the callback box is still alive.
        unsafe { DNSServiceRefDeallocate(self.raw) }
    }
}
