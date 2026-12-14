use device_link::{Error, LinkContext};
use tokio::sync::mpsc;

/// One nonblocking acceptance point shared by the command, agent and view
/// queues. Producers must check owner state under its lock before insertion.
/// The consumer does any blocking work after the producer releases that lock.
pub struct Handoff<T> {
    link: LinkContext,
    queue: mpsc::Sender<T>,
}

impl<T> Handoff<T> {
    pub fn bounded(link: LinkContext, slots: usize) -> (Self, mpsc::Receiver<T>) {
        let (queue, reader) = mpsc::channel(slots);
        (Self { link, queue }, reader)
    }

    pub fn accept(&self, prepared: T) -> Result<(), Error> {
        // Capacity alone grants no authority. Check the exact connection
        // at insertion, even if preparing the item took an arbitrarily long time.
        let slot = self.queue.try_reserve().map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => Error::Deferred,
            mpsc::error::TrySendError::Closed(_) => Error::Offline,
        })?;
        self.link.try_reserve(|| slot.send(prepared))
    }
}

// The per-connection control worker dispatches one operation at a time.
// A prepared SQLite transaction or decision can borrow the locked snapshot.
// Drain this one-slot queue on that same blocking worker, outside the gate.
pub(in crate::peer) fn commit<T>(link: &LinkContext, write: impl FnOnce() -> T) -> Option<T> {
    let (queue, mut accepted) = Handoff::bounded(link.clone(), 1);
    queue.accept(write).ok()?;
    let apply = accepted.try_recv().ok()?;
    Some(apply())
}
