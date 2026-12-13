//! Poll platform power and pressure, then ask core which live sessions can
//! be parked. Missing evidence always leaves the agent running.

use std::thread;
use std::time::{Duration, Instant};

use reverie_core::idle_policy::{self, IdleBudget, StopReason};
use reverie_core::{WorkspaceService, WorkspaceSnapshot};

use crate::terminal::runtime::{
    TerminalRuntimeStatus, TerminalSessionRecord, TerminalSessionRuntime,
};

const POLL_INTERVAL: Duration = Duration::from_secs(15);
const SHED_SETTLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoryPressure {
    Normal,
    #[cfg(target_os = "macos")]
    Warn,
    #[cfg(target_os = "macos")]
    Critical,
}

pub fn spawn_reaper(runtime: TerminalSessionRuntime, service: WorkspaceService) {
    thread::Builder::new()
        .name("reverie-session-reaper".to_owned())
        .spawn(move || {
            loop {
                thread::sleep(POLL_INTERVAL);
                sweep(&runtime, &service, power_budget());
                // Give the OS time to reclaim memory after each successful stop.
                while current_memory_pressure() != MemoryPressure::Normal
                    && sweep(&runtime, &service, IdleBudget::MemoryPressure)
                {
                    thread::sleep(SHED_SETTLE);
                }
            }
        })
        .ok();
}

fn power_budget() -> IdleBudget {
    if crate::power::current_power_status().on_battery {
        IdleBudget::Battery
    } else {
        IdleBudget::WallPower
    }
}

fn idle_for(record: &TerminalSessionRecord, now: Instant) -> Duration {
    now.saturating_duration_since(record.last_output_at.max(record.last_active_at))
}

fn candidate(
    runtime: &TerminalSessionRuntime,
    snapshot: &WorkspaceSnapshot,
    record: &TerminalSessionRecord,
    budget: IdleBudget,
    now: Instant,
) -> Option<StopReason> {
    let session = record.session_id?;
    if record.status != TerminalRuntimeStatus::Running
        || !runtime.is_current_terminal_for_session(Some(session), record.terminal_id)
        || runtime.require_resolved(session).is_err()
    {
        return None;
    }
    idle_policy::decision(
        snapshot,
        session,
        runtime.is_controlled(record.terminal_id),
        idle_for(record, now),
        budget,
    )
}

fn sweep(runtime: &TerminalSessionRuntime, service: &WorkspaceService, budget: IdleBudget) -> bool {
    let Ok(records) = runtime.list_sessions() else {
        return false;
    };
    let Ok(snapshot) = service.snapshot() else {
        return false;
    };
    let now = Instant::now();
    let candidates = records.iter().filter_map(|record| {
        candidate(runtime, &snapshot, record, budget, now).map(|reason| (record, reason))
    });
    if budget == IdleBudget::MemoryPressure {
        return candidates
            .filter(|(_, reason)| *reason == StopReason::Idle)
            .max_by_key(|(record, _)| idle_for(record, now))
            .is_some_and(|(record, reason)| {
                stop_if_unchanged(runtime, service, record, reason, budget)
            });
    }
    let mut stopped = false;
    for (record, reason) in candidates {
        stopped |= stop_if_unchanged(runtime, service, record, reason, budget);
    }
    stopped
}

/// Revalidate each candidate because earlier stops may have taken several
/// seconds. A launch, archive, or recovery in progress wins this round.
fn stop_if_unchanged(
    runtime: &TerminalSessionRuntime,
    service: &WorkspaceService,
    selected: &TerminalSessionRecord,
    reason: StopReason,
    budget: IdleBudget,
) -> bool {
    let Ok(_guard) = runtime.lifecycle.try_lock() else {
        return false;
    };
    let budget = match budget {
        IdleBudget::MemoryPressure if current_memory_pressure() == MemoryPressure::Normal => {
            return false;
        }
        IdleBudget::MemoryPressure => budget,
        _ => power_budget(),
    };
    let Ok(snapshot) = service.snapshot() else {
        return false;
    };
    let Ok(records) = runtime.list_sessions() else {
        return false;
    };
    let Some(record) = records
        .iter()
        .find(|r| r.terminal_id == selected.terminal_id && r.session_id == selected.session_id)
    else {
        return false;
    };
    if candidate(runtime, &snapshot, record, budget, Instant::now()) != Some(reason) {
        return false;
    }
    if let Err(error) = runtime.terminate_session(record.terminal_id) {
        eprintln!(
            "[reverie] could not stop {reason:?} terminal {}: {error:#}",
            record.terminal_id
        );
        return false;
    }
    true
}

/// Read macOS's own memory-pressure verdict via
/// `kern.memorystatus_vm_pressure_level` (1 = normal, 2 = warn, 4 = critical).
/// We react to this rather than to a raw free-memory figure, which macOS keeps
/// near zero by design (compression + swap); the OS verdict already accounts for
/// all of that.
#[cfg(target_os = "macos")]
fn current_memory_pressure() -> MemoryPressure {
    let name = c"kern.memorystatus_vm_pressure_level";
    let mut level: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut level as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        // Cannot read the level: assume healthy so we never reap blindly.
        return MemoryPressure::Normal;
    }
    match level {
        2 => MemoryPressure::Warn,
        4 => MemoryPressure::Critical,
        _ => MemoryPressure::Normal,
    }
}

#[cfg(not(target_os = "macos"))]
fn current_memory_pressure() -> MemoryPressure {
    MemoryPressure::Normal
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_core::terminal::TerminalId;

    #[test]
    fn idle_time_starts_at_the_last_input_or_output() {
        let now = Instant::now();
        let old = now - Duration::from_secs(7200);
        let mut run = TerminalSessionRecord {
            session_id: None,
            terminal_id: TerminalId::new_v4(),
            title: None,
            cols: 120,
            rows: 40,
            status: TerminalRuntimeStatus::Running,
            frames_emitted: 0,
            bytes_read: 0,
            last_exit_success: None,
            last_output_at: old,
            last_active_at: now,
        };
        assert_eq!(idle_for(&run, now), Duration::ZERO);
        run.last_active_at = old;
        assert_eq!(idle_for(&run, now), Duration::from_secs(7200));
        run.last_output_at = now;
        assert_eq!(idle_for(&run, now), Duration::ZERO);
    }
}
