//! One record per live run, scoped by the app channel's private data directory.
//! No commands, prompts, agent credentials or terminal contents on disk.
use std::fs::{self, File};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use reverie_core::session_supervision::Run;

#[derive(Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub run: Run,
    pub host_pid: u32,
    /// Older hosts could start an agent before writing its PID.
    #[serde(default)]
    pub gated: bool,
    pub secret: Uuid,
    pub socket_id: Uuid,
}

impl Ticket {
    pub fn socket_dir(&self) -> PathBuf {
        #[cfg(windows)]
        return PathBuf::from(format!("rv-{}", self.socket_id.simple()));
        #[cfg(unix)]
        PathBuf::from("/tmp").join(format!("rv-{}", self.socket_id.simple()))
    }
    pub fn socket(&self) -> PathBuf {
        self.socket_dir().join("control")
    }
    pub fn record(&self, root: &Path) -> PathBuf {
        root.join(format!("{}.json", self.run.terminal_id))
    }
    pub fn same_owner(&self, other: &Self) -> bool {
        self.run.terminal_id == other.run.terminal_id
            && self.run.session_id == other.run.session_id
            && self.run.started_ms == other.run.started_ms
            && self.secret == other.secret
            && self.gated == other.gated
            && self.host_pid == other.host_pid
            && self.socket_id == other.socket_id
    }
    pub fn launch_record(&self, root: &Path) -> PathBuf {
        self.record(root).with_extension("launch")
    }
    pub fn persist_launch(&self, root: &Path) -> Result<()> {
        self.persist(root)?;
        // Keep the exact leader identity separately. An interrupted write
        // here must still prevent the gated command from running.
        Ok(crate::session_files::replace(
            &self.launch_record(root),
            &serde_json::to_vec(self)?,
        )?)
    }
    pub fn lock(&self, root: &Path) -> Result<File> {
        self.take_lock(root, true)
    }

    // Never create a replacement inode as proof that the host released its lock.
    pub fn check_lock(&self, root: &Path) -> Result<File> {
        self.take_lock(root, false)
    }

    fn take_lock(&self, root: &Path, create: bool) -> Result<File> {
        let key = self.run.session_id.unwrap_or(self.run.terminal_id);
        let file = crate::session_files::lock_file(&root.join(format!("{key}.lock")), create)?;
        file.try_lock()
            .context("session is still owned by another host")?;
        Ok(file)
    }
    /// A dead leader does not prove that its descendants have exited.
    pub fn settled(&self, root: &Path) -> bool {
        if self.run.exit.is_none() && self.check_lock(root).is_err() {
            return false;
        }
        #[cfg(windows)]
        return reverie_core::pty::windows::job_empty(self.run.terminal_id);
        #[cfg(unix)]
        self.run
            .pid
            .map_or(self.gated || self.run.exit.is_some(), group_empty)
    }

    // Windows closes the job on host death. Only settled() can lift the fence.
    #[cfg(windows)]
    pub fn stop_orphan(&self, _root: &Path) {}

    #[cfg(unix)]
    /// A crashed host loses the master PTY. Reclaim its group only if the
    /// original leader still proves ownership. A leaderless group stays fenced.
    pub fn stop_orphan(&self, root: &Path) {
        let (Some(pid), Some(birth)) = (self.run.pid, &self.run.child_started) else {
            return;
        };
        let Ok(_free) = self.check_lock(root) else {
            return;
        };
        if self.gated && group_identity(pid).as_ref() == Some(birth) {
            // SAFETY: group_identity verifies the user, start time and group leader.
            // No fallback to a bare PID if this group has already exited.
            unsafe {
                libc::killpg(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }

    pub fn persist(&self, root: &Path) -> Result<()> {
        let path = self.record(root);
        Ok(crate::session_files::replace(
            &path,
            &serde_json::to_vec(self)?,
        )?)
    }
}

#[cfg(windows)]
pub fn private_dir(path: &Path) -> Result<()> {
    Ok(reverie_core::local_ipc::private_directory(path)?)
}

#[cfg(unix)]
pub fn private_dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    check_private_dir(path)
}

#[cfg(unix)]
pub(super) fn check_private_dir(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    // SAFETY: geteuid has no preconditions.
    ensure!(
        metadata.is_dir()
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o077 == 0,
        "unsafe session directory"
    );
    Ok(())
}

#[cfg(unix)]
fn group_empty(pid: u32) -> bool {
    let Ok(id) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal zero probes existence. EPERM is inconclusive.
    id > 1
        && unsafe { libc::killpg(id, 0) } == -1
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

#[cfg(unix)]
pub(super) fn group_identity(pid: u32) -> Option<String> {
    let id = libc::pid_t::try_from(pid).ok().filter(|id| *id > 1)?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = std::mem::size_of_val(&info) as i32;
    // SAFETY: the kernel receives exactly one writable proc_bsdinfo. Read it
    // only after a complete response, including the microsecond birth time.
    let data = unsafe {
        if libc::proc_pidinfo(
            id,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        ) != size
        {
            return None;
        }
        info.assume_init()
    };
    if data.pbi_pid != pid || data.pbi_pgid != pid || data.pbi_uid != unsafe { libc::geteuid() } {
        return None;
    }
    Some(format!(
        "{}.{:06}",
        data.pbi_start_tvsec, data.pbi_start_tvusec
    ))
}
