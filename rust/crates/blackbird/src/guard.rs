//! Unexpected failures in background work (BB-BOOT-04). C# catches an exception from an action, writes it to
//! `crash.log`, says "That didn't work" and keeps running. A panic in a GPUI background task would instead end the
//! whole process, so all of the app's background work is spawned through [`GuardedSpawn::guarded_spawn`]: a panic
//! is caught (the panic hook has already written `crash.log`), the window says so once, and the action simply never
//! finishes, unless it was spawned through [`GuardedSpawn::guarded_try`], which tells its owner. Expected failures are `Result`s and never get here. A panic on the UI thread can't be recovered from;
//! the panic hook reports it and the app closes, as C# does for a fatal error.

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;

use smol::future::FutureExt as _;
use titanium::actions::gpui::{AsyncApp, BackgroundExecutor};
use titanium::prelude::*;

static FAILURES: OnceLock<smol::channel::Sender<()>> = OnceLock::new();

/// Spawning background work that can't take the app down with it.
pub trait GuardedSpawn {
    fn executor(&self) -> BackgroundExecutor;

    /// For work that something waits on: None when it stopped unexpectedly, so the owner can let go of what it held.
    // allow: the one place plain background spawning is wrapped.
    #[allow(clippy::disallowed_methods)]
    fn guarded_try<R: Send + 'static>(&self, work: impl Future<Output = R> + Send + 'static) -> Task<Option<R>> {
        self.executor().spawn(async move {
            let done = AssertUnwindSafe(work).catch_unwind().await.ok();
            if done.is_none()
                && let Some(tx) = FAILURES.get()
            {
                tx.try_send(()).ok();
            }
            done
        })
    }

    /// For work whose owner has nothing to let go of: after a panic, whoever awaits it never hears back.
    fn guarded_spawn<R: Send + 'static>(&self, work: impl Future<Output = R> + Send + 'static) -> Task<R> {
        let work = self.guarded_try(work);
        // allow: as above.
        #[allow(clippy::disallowed_methods)]
        self.executor().spawn(async move {
            match work.await {
                Some(done) => done,
                None => std::future::pending().await,
            }
        })
    }
}

impl GuardedSpawn for App {
    fn executor(&self) -> BackgroundExecutor {
        self.background_executor().clone()
    }
}

impl GuardedSpawn for AsyncApp {
    fn executor(&self) -> BackgroundExecutor {
        self.background_executor().clone()
    }
}

impl GuardedSpawn for BackgroundExecutor {
    fn executor(&self) -> BackgroundExecutor {
        self.clone()
    }
}

/// Shows "That didn't work" over `window` when background work fails unexpectedly; one message at a time.
pub fn report_failures(window: &mut Window, cx: &mut App) -> Task<()> {
    let (tx, rx) = smol::channel::bounded::<()>(1);
    FAILURES.set(tx).ok();
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            let crash_log = bb_services::logs::data_dir().join("crash.log");
            let text = format!(
                "The action stopped unexpectedly. If something still looks busy, restart Blackbird. Details are in {}.",
                crash_log.display()
            );
            cx.update_window(handle, |_, window, cx| {
                if !titanium::overlay::is_dialog_open(window, cx) {
                    titanium::overlay::message(window, cx, "That didn't work", text);
                }
            })
            .ok();
        }
    })
}
