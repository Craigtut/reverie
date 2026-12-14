//! Native Bonjour browsing for a fixed set of public device identifiers.
//! No results for unknown names are retained or resolved. The caller owns
//! network policy and authentication, including for exact name matches.
#![cfg(target_vendor = "apple")]

mod dns_sd;
use dns_sd::{ADD, Query};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString, c_char, c_void},
    io,
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant},
};

type Key = [u8; 32];
type Name = *const c_char;
type Ptr = *mut c_void;
const LIMIT: usize = 16;
const INTERFACES: usize = 4;

#[derive(Default)]
struct Names {
    known: BTreeMap<String, Key>,
    seen: BTreeSet<(Key, u32)>,
    failed: bool,
}

unsafe extern "C" fn found(
    _: Ptr,
    flags: u32,
    index: u32,
    error: i32,
    name: Name,
    _: Name,
    _: Name,
    ctx: Ptr,
) {
    // SAFETY: Query<Names> lives through this synchronous DNSServiceBrowse callback.
    let names = unsafe { &mut *ctx.cast::<Names>() };
    if error != 0 {
        names.failed = true;
        return;
    }
    if name.is_null() {
        return;
    }
    // SAFETY: DNS-SD supplies a terminated instance label on success.
    let label = unsafe { CStr::from_ptr(name) }.to_bytes();
    if label.len() != 52 {
        return;
    }
    let Ok(label) = std::str::from_utf8(label) else {
        return;
    };
    let Some(&key) = names.known.get(&label.to_ascii_lowercase()) else {
        return;
    };
    if flags & ADD == 0 {
        names.seen.remove(&(key, index));
    } else if names.seen.iter().filter(|(k, _)| *k == key).count() < INTERFACES {
        names.seen.insert((key, index));
    }
}

#[derive(Default)]
struct Service {
    endpoint: Option<(CString, u16)>,
    failed: bool,
}

unsafe extern "C" fn resolved(
    _: Ptr,
    _: u32,
    _: u32,
    error: i32,
    _: Name,
    host: Name,
    port: u16,
    _: u16,
    _: *const u8,
    ctx: Ptr,
) {
    // SAFETY: Query<Service> owns this callback context until cancellation.
    let service = unsafe { &mut *ctx.cast::<Service>() };
    if error != 0 || host.is_null() || port == 0 {
        service.failed = true;
        return;
    }
    // SAFETY: a successful resolution supplies a terminated DNS host name.
    let name = unsafe { CStr::from_ptr(host) };
    let bytes = name.to_bytes();
    // Only resolve a single local host label. Never forward a peer-supplied
    // name into global DNS or a search domain.
    let Some(dot) = bytes.iter().position(|&c| c == b'.') else {
        return;
    };
    let (label, domain) = (&bytes[..dot], &bytes[dot + 1..]);
    if label.is_empty()
        || label.len() > 63
        || !label
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        || !domain.eq_ignore_ascii_case(b"local.")
    {
        return;
    }
    service.endpoint = Some((name.to_owned(), u16::from_be(port)));
}

#[derive(Default)]
struct Addresses {
    failed: bool,
    ips: BTreeSet<IpAddr>,
}

unsafe extern "C" fn address(
    _: Ptr,
    flags: u32,
    _: u32,
    error: i32,
    _: Name,
    addr: *const libc::sockaddr,
    _: u32,
    ctx: Ptr,
) {
    // SAFETY: Query<Addresses> owns this callback context until cancellation.
    let result = unsafe { &mut *ctx.cast::<Addresses>() };
    if error != 0 || addr.is_null() {
        result.failed = true;
        result.ips.clear();
        return;
    }
    if result.failed {
        return;
    }
    // SAFETY: DNS-SD supplies a live sockaddr. Only read the matching
    // address family after checking its length.
    let ip = unsafe {
        match ((*addr).sa_family as i32, (*addr).sa_len as usize) {
            (libc::AF_INET, n) if n >= size_of::<libc::sockaddr_in>() => IpAddr::from(
                (*addr.cast::<libc::sockaddr_in>())
                    .sin_addr
                    .s_addr
                    .to_ne_bytes(),
            ),
            (libc::AF_INET6, n) if n >= size_of::<libc::sockaddr_in6>() => {
                IpAddr::from((*addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr)
            }
            _ => return,
        }
    };
    if flags & ADD == 0 {
        result.ips.remove(&ip);
    } else if result.ips.len() < LIMIT {
        result.ips.insert(ip);
    }
}

struct Lookup {
    resolve: Query<Service>,
    addresses: Option<((CString, u16), Query<Addresses>)>,
}

impl Lookup {
    fn new(key: Key, index: u32, kind: &CStr) -> io::Result<Self> {
        let name = CString::new(instance(key))?;
        // SAFETY: context matches resolved, and DNS-SD copies the string inputs.
        let resolve = Query::start(Service::default(), |r, c| unsafe {
            dns_sd::DNSServiceResolve(
                r,
                0,
                index,
                name.as_ptr(),
                kind.as_ptr(),
                c"local.".as_ptr(),
                resolved,
                c,
            )
        })?;
        Ok(Self {
            resolve,
            addresses: None,
        })
    }
    fn collect(&mut self, index: u32, routes: &mut BTreeSet<SocketAddr>) -> io::Result<()> {
        self.resolve.process(0)?;
        let service = self.resolve.state();
        if service.failed {
            return Err(io::Error::other("Bonjour resolution failed"));
        }
        let Some(endpoint) = &service.endpoint else {
            return Ok(());
        };
        if self
            .addresses
            .as_ref()
            .is_none_or(|(old, _)| old != endpoint)
        {
            // SAFETY: context matches address, and the host is a terminated local name.
            let query = Query::start(Addresses::default(), |r, c| unsafe {
                dns_sd::DNSServiceGetAddrInfo(r, 0, index, 3, endpoint.0.as_ptr(), address, c)
            })?;
            self.addresses = Some((endpoint.clone(), query));
        }
        if let Some(((_, port), query)) = &mut self.addresses {
            query.process(0)?;
            if query.state().failed {
                return Err(io::Error::other("Bonjour address lookup failed"));
            }
            for &ip in &query.state().ips {
                if routes.len() < LIMIT {
                    routes.insert(SocketAddr::new(ip, *port));
                }
            }
        }
        Ok(())
    }
}

fn instance(key: Key) -> String {
    data_encoding::BASE32_NOPAD
        .encode(&key)
        .to_ascii_lowercase()
}

pub struct Browser {
    kind: CString,
    names: Query<Names>,
    lookups: BTreeMap<(Key, u32), Result<Lookup, Instant>>,
}

impl Browser {
    /// Create a local-only browser for at most 16 already paired keys.
    /// Drop the browser on a change of grants or network.
    pub fn new(kind: &str, peers: &[Key]) -> io::Result<Self> {
        if peers.is_empty() || peers.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let kind = CString::new(kind)?;
        let state = Names {
            known: peers.iter().map(|&key| (instance(key), key)).collect(),
            ..Names::default()
        };
        // SAFETY: context matches found, and kind and domain are live C strings.
        let names = Query::start(state, |r, c| unsafe {
            dns_sd::DNSServiceBrowse(r, 0, 0, kind.as_ptr(), c"local.".as_ptr(), found, c)
        })?;
        Ok(Self {
            kind,
            names,
            lookups: BTreeMap::new(),
        })
    }

    /// Wait up to 200 ms for service changes. Each entry replaces the
    /// previous set, including an empty set on withdrawal.
    pub fn poll(&mut self) -> io::Result<BTreeMap<Key, BTreeSet<SocketAddr>>> {
        self.names.process(200)?;
        let names = self.names.state();
        if names.failed {
            return Err(io::Error::other("Bonjour browse failed"));
        }
        self.lookups.retain(|k, _| names.seen.contains(k));
        let mut result: BTreeMap<Key, _> = names
            .known
            .values()
            .map(|&key| (key, BTreeSet::new()))
            .collect();
        for &(key, index) in &names.seen {
            // A single service disappearing mid-resolution cannot stop the
            // other lookups or force a browser restart.
            let now = Instant::now();
            let start =
                || Lookup::new(key, index, &self.kind).map_err(|_| now + Duration::from_secs(15));
            let state = self.lookups.entry((key, index)).or_insert_with(start);
            if matches!(state,Err(retry) if *retry<=now) {
                *state = start();
            }
            if let Ok(lookup) = state
                && lookup
                    .collect(index, result.get_mut(&key).unwrap())
                    .is_err()
            {
                *state = Err(now + Duration::from_secs(15));
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn i5_failed_lookup_forgets_stale_addresses_without_touching_a_second_peer() {
        let mut stale = Addresses::default();
        let mut healthy = Addresses::default();
        for state in [&mut stale, &mut healthy] {
            state.ips.insert(IpAddr::from([192, 168, 0, 2]));
        }
        // SAFETY: on an error only the error code and context are usable.
        unsafe {
            address(
                ptr::null_mut(),
                0,
                0,
                -1,
                ptr::null(),
                ptr::null(),
                0,
                ptr::from_mut(&mut stale).cast(),
            )
        }
        assert!(stale.failed && stale.ips.is_empty());
        assert!(!healthy.failed);
        assert_eq!(healthy.ips.len(), 1);
    }

    #[test]
    fn i5_i9_native_browser_retains_only_known_peers_and_bounds_interfaces() {
        let key = [17; 32];
        let mut names = Names::default();
        names.known.insert(instance(key), key);
        let event = |names: &mut Names, flags, index, peer| {
            let name = CString::new(instance(peer)).unwrap();
            // SAFETY: both callback arguments remain alive for this call.
            unsafe {
                found(
                    ptr::null_mut(),
                    flags,
                    index,
                    0,
                    name.as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::from_mut(names).cast(),
                )
            }
        };
        event(&mut names, ADD, 1, [33; 32]);
        assert!(names.seen.is_empty());
        for interface in 1..=8 {
            event(&mut names, ADD, interface, key);
        }
        assert_eq!(names.seen.len(), INTERFACES);
        event(&mut names, 0, 1, key);
        assert!(!names.seen.contains(&(key, 1)));
    }

    #[test]
    fn i5_resolve_only_interface_scoped_local_targets_and_read_network_order_port() {
        let mut service = Service::default();
        let event = |state: &mut Service, host: &CStr| {
            // SAFETY: no pointers escape the synchronous callback.
            unsafe {
                resolved(
                    ptr::null_mut(),
                    0,
                    1,
                    0,
                    ptr::null(),
                    host.as_ptr(),
                    54682u16.to_be(),
                    0,
                    ptr::null(),
                    ptr::from_mut(state).cast(),
                )
            }
        };
        for invalid in [
            c"host.example.",
            c"domain.name.local.",
            c"bad_name.local.",
            c".local.",
        ] {
            event(&mut service, invalid);
            assert!(service.endpoint.is_none());
        }
        event(&mut service, c"device-54682.local.");
        assert_eq!(service.endpoint.unwrap().1, 54682);
    }
}
