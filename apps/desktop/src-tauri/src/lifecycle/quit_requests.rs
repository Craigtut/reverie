use std::{sync::Mutex, thread, time::Duration};

#[derive(Default)]
struct Attempt {
    id: u64,
    phase: Phase,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Waiting,
    Web,
    Native,
    Committing,
}

#[derive(Default)]
pub(crate) struct QuitRequests(Mutex<Attempt>);

impl QuitRequests {
    // Arm the timeout before returning the ID to the WebView delivery path.
    pub(crate) fn begin_with_timeout(
        &self,
        on_timeout: impl FnOnce(u64) + Send + 'static,
    ) -> Option<u64> {
        let id = self.begin()?;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(1500));
            on_timeout(id);
        });
        Some(id)
    }

    fn begin(&self) -> Option<u64> {
        let mut attempt = self.0.lock().unwrap();
        // A fresh Quit can replace a dismissed or frozen WebView prompt.
        if !matches!(attempt.phase, Phase::Idle | Phase::Web) {
            return None;
        }
        attempt.id += 1;
        attempt.phase = Phase::Waiting;
        Some(attempt.id)
    }

    fn transition(&self, id: u64, from: Phase, to: Phase) -> bool {
        let mut attempt = self.0.lock().unwrap();
        if attempt.id != id || attempt.phase != from {
            return false;
        }
        attempt.phase = to;
        true
    }

    pub(crate) fn acknowledge(&self, id: u64) -> bool {
        self.transition(id, Phase::Waiting, Phase::Web)
    }

    pub(crate) fn confirm_web(&self, id: u64) -> bool {
        self.transition(id, Phase::Web, Phase::Committing)
    }

    pub(crate) fn fallback(
        &self,
        id: u64,
        has_sessions: impl FnOnce() -> bool,
        prompt: impl FnOnce() -> bool,
    ) -> bool {
        if !self.transition(id, Phase::Waiting, Phase::Native) {
            return false;
        }
        // Never hold the request mutex while the native dialog is open.
        if has_sessions() && !prompt() {
            self.transition(id, Phase::Native, Phase::Idle);
            return false;
        }
        self.transition(id, Phase::Native, Phase::Committing)
    }

    pub(crate) fn failed(&self, id: u64) {
        self.transition(id, Phase::Committing, Phase::Idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_prompts_even_if_event_delivery_never_completes() {
        use std::sync::{Arc, mpsc};
        let requests = Arc::new(QuitRequests::default());
        let native = Arc::clone(&requests);
        let (send, receive) = mpsc::channel();
        let start = std::time::Instant::now();
        let id = requests
            .begin_with_timeout(move |id| {
                let confirmed = native.fallback(id, || true, || false);
                send.send((id, confirmed)).unwrap();
            })
            .unwrap();

        // Simulate a stalled event sender. No acknowledgement can arrive.
        assert_eq!(
            receive.recv_timeout(Duration::from_secs(5)).unwrap(),
            (id, false)
        );
        assert!(start.elapsed() >= Duration::from_millis(1500));
        assert!(!requests.acknowledge(id));
        assert!(requests.begin().is_some());
    }

    #[test]
    fn unresponsive_webview_cannot_override_native_cancel() {
        let requests = QuitRequests::default();
        let id = requests.begin().unwrap();
        assert!(requests.begin().is_none());
        assert!(!requests.fallback(
            id,
            || true,
            || {
                assert!(requests.begin().is_none());
                assert!(!requests.acknowledge(id));
                assert!(!requests.confirm_web(id));
                false
            }
        ));
        let retry = requests.begin().unwrap();
        assert!(!requests.acknowledge(id));
        assert!(!requests.confirm_web(id));
        assert!(requests.acknowledge(retry));
    }

    #[test]
    fn native_confirmation_excludes_other_attempts_until_failure() {
        let requests = QuitRequests::default();
        let id = requests.begin().unwrap();
        assert!(requests.fallback(id, || true, || true));
        assert!(!requests.fallback(id, || unreachable!(), || unreachable!()));
        assert!(!requests.acknowledge(id));
        assert!(requests.begin().is_none());
        requests.failed(id);
        let retry = requests.begin().unwrap();
        assert!(requests.fallback(retry, || false, || panic!("no sessions")));
    }

    #[test]
    fn superseded_web_prompt_cannot_authorize_quit_or_trigger_a_fallback() {
        let requests = QuitRequests::default();
        let old = requests.begin().unwrap();
        assert!(requests.acknowledge(old));
        let id = requests.begin().unwrap();
        assert!(!requests.fallback(old, || unreachable!(), || unreachable!()));
        assert!(requests.acknowledge(id));
        assert!(!requests.fallback(id, || unreachable!(), || unreachable!()));
        assert!(!requests.confirm_web(old));
        assert!(requests.confirm_web(id));
        assert!(!requests.confirm_web(id));
        assert!(requests.begin().is_none());
    }
}
