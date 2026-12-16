//! The one place cleanup runs before Interlude exits.
//!
//! Modules register an async hook with [`Shutdown::register`] (phase 03, for
//! example, restores ducked apps). [`Shutdown::run`] runs every hook once, newest
//! first, however exit happens: tray Quit, `RunEvent::ExitRequested`/`Exit`, or
//! Windows ending the session (tao turns `WM_ENDSESSION` into `RunEvent::Exit`,
//! then the process ends as soon as the handler returns; see `shell::lifecycle`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::OnceCell;

/// How long one hook may take. Windows gives a session-end handler about five
/// seconds in all, so hooks must be quick; a stuck one is abandoned.
pub const HOOK_TIMEOUT: Duration = Duration::from_secs(3);

type HookFuture = Pin<Box<dyn Future<Output = ()> + Send>>;
type Hook = Box<dyn FnOnce() -> HookFuture + Send>;

#[derive(Default)]
pub struct Shutdown {
    hooks: Mutex<Vec<(&'static str, Hook)>>,
    done: OnceCell<()>,
}

impl Shutdown {
    /// Adds a cleanup step. Hooks registered after shutdown has run never run.
    pub fn register<F, Fut>(&self, name: &'static str, hook: F)
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let hook: Hook = Box::new(move || Box::pin(hook()));
        self.hooks.lock().unwrap_or_else(|e| e.into_inner()).push((name, hook));
    }

    /// Runs every hook, newest first, each bounded by [`HOOK_TIMEOUT`]. Safe to
    /// call more than once and from several places at once: the first call does
    /// the work, and any others wait for it to finish.
    pub async fn run(&self) {
        self.done
            .get_or_init(|| async {
                tracing::info!("shutting down");
                let hooks = std::mem::take(&mut *self.hooks.lock().unwrap_or_else(|e| e.into_inner()));
                for (name, hook) in hooks.into_iter().rev() {
                    if tokio::time::timeout(HOOK_TIMEOUT, hook()).await.is_err() {
                        tracing::warn!(hook = name, "shutdown hook timed out");
                    }
                }
                tracing::info!("shutdown complete");
            })
            .await;
    }

    /// Whether [`run`](Self::run) has finished.
    pub fn is_done(&self) -> bool {
        self.done.initialized()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn recorder() -> (Arc<Mutex<Vec<&'static str>>>, Shutdown) {
        (Arc::default(), Shutdown::default())
    }

    #[tokio::test]
    async fn runs_hooks_once_newest_first() {
        let (log, shutdown) = recorder();
        for name in ["first", "second"] {
            let log = log.clone();
            shutdown.register(name, move || async move { log.lock().unwrap().push(name) });
        }
        assert!(!shutdown.is_done());
        shutdown.run().await;
        shutdown.run().await;
        assert!(shutdown.is_done());
        assert_eq!(*log.lock().unwrap(), ["second", "first"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stuck_hook_does_not_block_the_rest() {
        let (log, shutdown) = recorder();
        let l = log.clone();
        shutdown.register("quick", move || async move { l.lock().unwrap().push("quick") });
        shutdown.register("stuck", std::future::pending);
        shutdown.run().await;
        assert_eq!(*log.lock().unwrap(), ["quick"]);
    }

    #[tokio::test]
    async fn concurrent_callers_wait_for_the_first() {
        let (log, shutdown) = recorder();
        let l = log.clone();
        shutdown.register("slow", move || async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            l.lock().unwrap().push("slow");
        });
        let shutdown = Arc::new(shutdown);
        let other = tokio::spawn({
            let shutdown = shutdown.clone();
            async move { shutdown.run().await }
        });
        shutdown.run().await;
        other.await.unwrap();
        assert_eq!(*log.lock().unwrap(), ["slow"]);
    }
}
