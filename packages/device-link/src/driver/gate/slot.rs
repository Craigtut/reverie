//! Shared verbatim by the driver and the loom model.
use super::Mutex;

enum State<T> {
    Empty,
    Live(T),
    Retired,
}

pub(super) struct Slot<T>(Mutex<State<T>>);

impl<T> Slot<T> {
    pub(super) fn new() -> Self {
        Self(Mutex::new(State::Empty))
    }

    pub(super) fn install(
        &self,
        next: T,
        replace: impl FnOnce(&T) -> bool,
    ) -> Result<Option<T>, ()> {
        let mut state = self.0.lock().map_err(|_| ())?;
        match &*state {
            State::Retired => return Err(()),
            State::Live(old) if !replace(old) => return Err(()),
            _ => {}
        }
        Ok(match std::mem::replace(&mut *state, State::Live(next)) {
            State::Live(old) => Some(old),
            _ => None,
        })
    }

    pub(super) fn reserve<R>(&self, step: impl FnOnce(Option<&T>) -> Option<R>) -> Option<R> {
        let state = self.0.lock().ok()?;
        match &*state {
            State::Live(current) => step(Some(current)),
            State::Empty => step(None),
            State::Retired => None,
        }
    }

    pub(super) fn retire(&self) -> Option<T> {
        let mut state = self.0.lock().unwrap_or_else(|err| err.into_inner());
        match std::mem::replace(&mut *state, State::Retired) {
            State::Live(old) => Some(old),
            _ => None,
        }
    }
}
