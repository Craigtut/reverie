//! One outstanding stop confirmation per verified package. A terminal ID
//! identifies one run, even if the same conversation resumes in a new host.
use crate::terminal::host;
use anyhow::Result;
use reverie_core::session_supervision::ExpectedRuns;
use serde::Serialize;
use std::sync::Mutex;
use uuid::Uuid;

pub(super) struct RestartRequests {
    pub(super) can_preserve: bool,
    pending: Mutex<Option<(Uuid, ExpectedRuns)>>,
}

pub(super) enum RestartDecision {
    Proceed,
    Ask(StopPrompt),
    Stop,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StopPrompt {
    pub(super) request_id: Uuid,
    title: &'static str,
    body: &'static str,
    confirm_label: &'static str,
}

impl StopPrompt {
    fn new(request_id: Uuid) -> Self {
        Self {
            request_id,
            title: "Stop agents and update Reverie?",
            body: "This update requires stopping all running agents on this computer. Work in progress will be interrupted. You can resume saved conversations when Reverie reopens.",
            confirm_label: "Stop agents and update",
        }
    }

    pub(super) fn confirm_native(&self) -> bool {
        let answer = rfd::MessageDialog::new()
            .set_title(self.title)
            .set_description(self.body)
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(rfd::MessageButtons::OkCancelCustom(
                self.confirm_label.into(),
                "Cancel".into(),
            ))
            .show();
        matches!(answer, rfd::MessageDialogResult::Custom(label) if label == self.confirm_label)
    }
}

impl RestartRequests {
    pub(super) fn new(protocol: Option<u64>) -> Self {
        Self {
            can_preserve: protocol == Some(host::VERSION as u64),
            pending: Mutex::default(),
        }
    }

    pub(super) fn decide(
        &self,
        request: Option<Uuid>,
        inventory: impl FnOnce() -> Result<ExpectedRuns>,
    ) -> Result<RestartDecision> {
        if self.can_preserve {
            return Ok(RestartDecision::Proceed);
        }
        let previous = self.pending.lock().unwrap().take();
        let runs = inventory()?;
        if runs.is_empty() {
            return Ok(RestartDecision::Proceed);
        }
        if let Some((id, shown)) = previous
            && request == Some(id)
            && runs
                .iter()
                .all(|(terminal, session)| shown.get(terminal) == Some(session))
        {
            return Ok(RestartDecision::Stop);
        }
        let id = Uuid::new_v4();
        *self.pending.lock().unwrap() = Some((id, runs));
        Ok(RestartDecision::Ask(StopPrompt::new(id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use RestartDecision::*;

    fn ask(requests: &RestartRequests, runs: &ExpectedRuns, id: Option<Uuid>) -> Uuid {
        let Ask(prompt) = requests.decide(id, || Ok(runs.clone())).unwrap() else {
            panic!("expected a new confirmation")
        };
        let wire = serde_json::to_value(&prompt).unwrap();
        assert_eq!(wire["confirmLabel"], "Stop agents and update");
        assert_eq!(wire["requestId"], prompt.request_id.to_string());
        prompt.request_id
    }

    #[test]
    fn compatible_update_or_no_hosts_needs_no_stop() {
        let r = RestartRequests::new(None);
        assert!(matches!(
            RestartRequests::new(Some(host::VERSION as u64))
                .decide(None, || unreachable!())
                .unwrap(),
            Proceed
        ));
        assert!(matches!(
            r.decide(None, || Ok(ExpectedRuns::new())).unwrap(),
            Proceed
        ));
        assert!(r.decide(None, || anyhow::bail!("recovering")).is_err());
    }

    #[test]
    fn approval_is_single_use_and_scoped_to_the_runs_shown() {
        let r = RestartRequests::new(None);
        let session = Some(Uuid::new_v4());
        let first = Uuid::new_v4();
        let mut runs = ExpectedRuns::from([(first, session)]);
        let dismissed = ask(&r, &runs, None);
        let _second = ask(&r, &runs, None);
        let old = ask(&r, &runs, Some(dismissed));
        runs.insert(Uuid::new_v4(), session);
        let fresh = ask(&r, &runs, Some(old));
        runs.remove(&first);
        assert!(matches!(
            r.decide(Some(fresh), || Ok(runs.clone())).unwrap(),
            Stop
        ));
        ask(&r, &runs, Some(fresh));
    }

    #[test]
    fn incompatible_host_requires_confirmation_even_for_an_idle_terminal() {
        let r = RestartRequests::new(Some(host::VERSION as u64 + 1));
        let runs = ExpectedRuns::from([(Uuid::new_v4(), None)]);
        let decide = |id| r.decide(id, || Ok(runs.clone())).unwrap();
        let Ask(prompt) = decide(None) else {
            panic!("expected stop confirmation")
        };
        assert!(matches!(decide(Some(prompt.request_id)), Stop));
    }
}
