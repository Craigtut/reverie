use loom::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    thread,
};

#[path = "../src/driver/gate/slot.rs"]
mod slot;

#[test]
fn i6_loom_handoff_and_revocation() {
    loom::model(|| {
        let slot = Arc::new(slot::Slot::new());
        slot.install(1, |_| true).unwrap();
        let running = Arc::new(AtomicBool::new(false));
        let retired = Arc::new(AtomicBool::new(false));
        let handoff = {
            let slot = slot.clone();
            let running = running.clone();
            let retired = retired.clone();
            thread::spawn(move || {
                slot.reserve(|_| {
                    running.store(true, SeqCst);
                    thread::yield_now();
                    assert!(!retired.load(SeqCst));
                    running.store(false, SeqCst);
                    Some(())
                })
            })
        };
        slot.retire();
        retired.store(true, SeqCst);
        assert!(!running.load(SeqCst));
        assert!(slot.install(2, |_| true).is_err());
        assert!(slot.reserve(|_| Some(())).is_none());
        handoff.join().unwrap();
    });
}
