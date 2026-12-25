//! One disposable preview at a time per recording. The UI shows the latest
//! window, so we never stitch guesses or use them for the final transcript.
use std::sync::mpsc::{Receiver, TryRecvError};

const FIRST_SECONDS: f32 = 1.2;
const INTERVAL_SECONDS: f32 = 0.5;
pub(crate) const WINDOW_SECONDS: usize = 8;

#[derive(Default)]
pub(crate) struct LivePreview {
    pending: Option<Receiver<Option<String>>>,
    last_request: f32,
    next: f32,
    heard_audio: bool,
    last_text: String,
}

impl LivePreview {
    pub(crate) fn update(
        &mut self,
        seconds: f32,
        rms: f32,
        ready: bool,
        request: impl FnOnce() -> Receiver<Option<String>>,
    ) -> Option<String> {
        self.heard_audio |= rms > 0.001;
        if let Some(reply) = &self.pending {
            let result = match reply.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => None,
                Ok(result) => result,
            };
            self.pending = None;
            // Leave time between passes on slower devices. No queue of old
            // windows can accumulate while the model is loading.
            let elapsed = seconds - self.last_request;
            self.next = self.next.max(seconds + elapsed.min(1.0) * 0.5);
            let text = result?;
            let text = text.trim();
            if !text.is_empty() && text != self.last_text {
                self.last_text = text.to_owned();
                return Some(self.last_text.clone());
            }
        } else if ready && self.heard_audio && seconds >= FIRST_SECONDS.max(self.next) {
            self.last_request = seconds;
            self.next = seconds + INTERVAL_SECONDS;
            self.heard_audio = false;
            self.pending = Some(request());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn slow_previews_skip_stale_windows_and_silence() {
        let mut live = LivePreview::default();
        let skip = || panic!("unexpected preview");
        assert_eq!(live.update(0.6, 0.1, true, skip), None);
        assert_eq!(live.update(1.2, 0., false, skip), None);
        let (tx, rx) = channel();
        assert_eq!(live.update(1.3, 0., true, || rx), None);
        assert_eq!(live.update(2., 0.1, true, skip), None);
        tx.send(Some(" item ".into())).unwrap();
        assert_eq!(live.update(2.5, 0., true, skip).as_deref(), Some("item"));
        assert_eq!(live.update(2.6, 0., true, skip), None);
        let (tx, rx) = channel();
        live.update(3.1, 0., true, || rx);
        tx.send(Some("itemize".into())).unwrap();
        assert_eq!(live.update(3.3, 0., true, skip).as_deref(), Some("itemize"));
        assert_eq!(live.update(5., 0., true, skip), None);
    }

    #[test]
    fn dropping_a_capture_discards_its_late_preview() {
        let mut live = LivePreview::default();
        let (tx, rx) = channel();
        live.update(1.5, 0.1, true, || rx);
        drop(live);
        assert!(tx.send(Some("old capture".into())).is_err());
    }
}
