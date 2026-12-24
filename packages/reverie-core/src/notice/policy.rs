//! Which activity transitions deserve a notice.
//!
//! Notices fire on entering a state, never on dwelling in it, and never for a
//! snapshot that is not fresh: the activity spine also replays persisted state
//! at boot and after a CLI restart, and a notification for an ask the user
//! already handled hours ago would teach them to ignore notifications.

use crate::activity::{ActivityState, ActivityStatus};

use super::NoticeKind;

/// How old an activity snapshot may be and still notify. Generous enough for a
/// slow hook delivery, far short of any replay.
pub const FRESH_WINDOW_MS: i64 = 2 * 60 * 1000;

/// The notice kind a snapshot represents on its own, if any.
pub fn kind_of(state: &ActivityState) -> Option<NoticeKind> {
    if state.last_error.as_ref().is_some_and(|e| !e.recoverable) {
        return Some(NoticeKind::Errored);
    }
    match state.status {
        ActivityStatus::AwaitingPermission => Some(NoticeKind::Permission),
        ActivityStatus::AwaitingResponse => Some(NoticeKind::Question),
        ActivityStatus::AwaitingInput | ActivityStatus::Done => Some(NoticeKind::Finished),
        ActivityStatus::Working | ActivityStatus::Idle | ActivityStatus::Error => None,
    }
}

/// Whether moving from `prior` to `next` should notify, and as what.
///
/// - Blocking kinds (error, permission, question) notify on entry. A second,
///   different permission request in a row notifies again.
/// - `Finished` notifies only when a working turn comes to rest. Resting after
///   startup, a resume, or the `done` a CLI writes when Reverie quits it does not
///   count as finishing work.
pub fn activity_notice(
    prior: Option<&ActivityState>,
    next: &ActivityState,
    now_ms: i64,
) -> Option<NoticeKind> {
    let updated = crate::time::iso8601_to_epoch_millis(&next.updated_at)?;
    if now_ms.saturating_sub(updated) > FRESH_WINDOW_MS {
        return None;
    }
    let kind = kind_of(next)?;
    let prior_kind = prior.and_then(kind_of);
    match kind {
        NoticeKind::Finished => {
            (prior.map(|p| p.status) == Some(ActivityStatus::Working)).then_some(kind)
        }
        NoticeKind::Permission => {
            let new_request = prior
                .and_then(|p| p.awaiting_permission.as_ref())
                .map(|p| &p.id)
                != next.awaiting_permission.as_ref().map(|p| &p.id);
            (prior_kind != Some(kind) || new_request).then_some(kind)
        }
        _ => (prior_kind != Some(kind)).then_some(kind),
    }
}

/// The detail line for an activity notice: the permission summary or error.
pub fn activity_detail(state: &ActivityState, kind: NoticeKind) -> Option<String> {
    match kind {
        NoticeKind::Permission => state
            .awaiting_permission
            .as_ref()
            .map(|p| p.display_summary.clone()),
        NoticeKind::Errored => state.last_error.as_ref().map(|e| e.message.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::{ActivityError, ErrorCategory, PermissionRequest};

    const NOW: &str = "2026-12-13T10:00:00.000Z";
    const STALE: &str = "2026-12-13T09:00:00.000Z";

    fn now_ms() -> i64 {
        crate::time::iso8601_to_epoch_millis(NOW).unwrap()
    }

    fn state(status: ActivityStatus, at: &str) -> ActivityState {
        ActivityState {
            version: 1,
            session_id: "native".into(),
            status,
            updated_at: at.into(),
            sequence: 1,
            cwd: "/tmp".into(),
            turn: None,
            active_tools: vec![],
            awaiting_permission: None,
            last_error: None,
            final_exit: None,
            work_in_flight: None,
        }
    }

    fn asking(id: &str) -> ActivityState {
        let mut s = state(ActivityStatus::AwaitingPermission, NOW);
        s.awaiting_permission = Some(PermissionRequest {
            id: id.into(),
            tool_name: "Bash".into(),
            display_summary: "Run shell: ls".into(),
            args: None,
            requested_at: NOW.into(),
        });
        s
    }

    #[test]
    fn entering_a_blocking_state_notifies_once() {
        let working = state(ActivityStatus::Working, NOW);
        let question = state(ActivityStatus::AwaitingResponse, NOW);
        assert_eq!(
            activity_notice(Some(&working), &question, now_ms()),
            Some(NoticeKind::Question)
        );
        assert_eq!(activity_notice(Some(&question), &question, now_ms()), None);
    }

    #[test]
    fn a_new_permission_request_notifies_again() {
        let first = asking("a");
        assert_eq!(
            activity_notice(None, &first, now_ms()),
            Some(NoticeKind::Permission)
        );
        assert_eq!(activity_notice(Some(&first), &first, now_ms()), None);
        assert_eq!(
            activity_notice(Some(&first), &asking("b"), now_ms()),
            Some(NoticeKind::Permission)
        );
        assert_eq!(
            activity_detail(&first, NoticeKind::Permission).as_deref(),
            Some("Run shell: ls")
        );
    }

    #[test]
    fn stale_snapshots_never_notify() {
        let working = state(ActivityStatus::Working, STALE);
        let question = state(ActivityStatus::AwaitingResponse, STALE);
        assert_eq!(activity_notice(Some(&working), &question, now_ms()), None);
    }

    #[test]
    fn only_a_working_turn_coming_to_rest_is_finished() {
        let working = state(ActivityStatus::Working, NOW);
        let resting = state(ActivityStatus::AwaitingInput, NOW);
        let done = state(ActivityStatus::Done, NOW);
        assert_eq!(
            activity_notice(Some(&working), &resting, now_ms()),
            Some(NoticeKind::Finished)
        );
        // Startup / resume rest, and the quit-time `done` after a rest.
        assert_eq!(activity_notice(None, &resting, now_ms()), None);
        assert_eq!(
            activity_notice(Some(&state(ActivityStatus::Idle, NOW)), &resting, now_ms()),
            None
        );
        assert_eq!(activity_notice(Some(&resting), &done, now_ms()), None);
    }

    #[test]
    fn an_unrecoverable_error_outranks_the_status() {
        let mut errored = state(ActivityStatus::Working, NOW);
        errored.last_error = Some(ActivityError {
            category: ErrorCategory::Other,
            message: "boom".into(),
            recoverable: false,
            occurred_at: NOW.into(),
        });
        let working = state(ActivityStatus::Working, NOW);
        assert_eq!(
            activity_notice(Some(&working), &errored, now_ms()),
            Some(NoticeKind::Errored)
        );
        errored.last_error.as_mut().unwrap().recoverable = true;
        assert_eq!(activity_notice(Some(&working), &errored, now_ms()), None);
    }
}
