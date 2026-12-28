//! One ordered queue for the files Blackbird rewrites as you work: Workshop drafts, saved build logs and the
//! gdtdb gate's state. Work runs in the order it was queued, so an older save can't
//! land after a newer one. Quitting drains the queue. Only quick file work belongs here.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

type Work = Box<dyn FnOnce() + Send>;

static QUEUE: OnceLock<mpsc::Sender<Work>> = OnceLock::new();

/// Queued work's result. Dropping it doesn't cancel the work.
pub struct Queued<R>(smol::channel::Receiver<R>);

impl<R> Queued<R> {
    /// Waits for the work. None when it panicked (the panic hook has written `crash.log`).
    pub async fn done(self) -> Option<R> {
        self.0.recv().await.ok()
    }
}

/// Runs `work` after everything queued before it.
pub fn queue<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> Queued<R> {
    let (tx, rx) = smol::channel::bounded(1);
    push(Box::new(move || {
        if let Ok(result) = catch_unwind(AssertUnwindSafe(work)) {
            tx.try_send(result).ok();
        }
    }));
    Queued(rx)
}

/// Waits for everything queued so far, then for `work`, which runs off the queue: a slow read or scan that must
/// see the last save without holding up the next one.
pub async fn after_saves<R>(work: impl FnOnce() -> R) -> R {
    queue(|| ()).done().await;
    work()
}

/// Waits for everything queued so far. False when it took longer than `timeout`.
pub fn drain(timeout: Duration) -> bool {
    let (tx, rx) = mpsc::channel();
    push(Box::new(move || {
        tx.send(()).ok();
    }));
    rx.recv_timeout(timeout).is_ok()
}

fn push(work: Work) {
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Work>();
        // Without a thread the receiver goes with the closure, and `push` runs the work where it is.
        std::thread::Builder::new().name("writes".into()).spawn(move || rx.into_iter().for_each(|work| work())).ok();
        tx
    });
    if let Err(mpsc::SendError(work)) = queue.send(work) {
        work();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    #[allow(clippy::panic)] // One queued save panics on purpose.
    fn a_slow_save_lands_before_the_newer_one_and_a_panic_loses_only_itself() {
        let landed = Arc::new(Mutex::new(Vec::new()));
        let (release, held) = mpsc::channel::<()>();
        let first = landed.clone();
        queue(move || {
            // Everything queued behind it has to wait until it's let go.
            held.recv().ok();
            first.lock().unwrap().push("A");
        });
        let lost = queue(|| -> u32 { panic!("expected by this test") });
        let second = landed.clone();
        let read = queue(move || {
            second.lock().unwrap().push("B");
            second.lock().unwrap().clone()
        });
        assert!(!drain(Duration::ZERO), "the first save is still held");
        release.send(()).unwrap();
        assert_eq!(smol::block_on(lost.done()), None);
        assert_eq!(smol::block_on(read.done()), Some(vec!["A", "B"]));
        assert!(drain(Duration::from_secs(20)));
    }
}
