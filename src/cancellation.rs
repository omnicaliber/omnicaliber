//! Cooperative cancellation shared across the extraction and decision paths.
//!
//! The harness (a watch cycle, a worker host) holds a [`Cancellation`] and raises
//! it when outstanding work is superseded or interrupted. See
//! [ADR 0011](../docs/decisions/0011-resident-core-cancellation.md) for the
//! contract: an operation that observes the signal aborts (a subprocess is killed
//! via `kill_on_drop`, an in-flight request is dropped); one that cannot runs to
//! completion and has its result discarded by the harness. Either way the harness
//! reports the work cancelled, and any spend already incurred is retained for
//! budgeting rather than erased.
use tokio::sync::watch;

/// A clonable cancel flag. Clones share one signal, so a host can cancel every
/// operation it handed a clone to. Completed results remain in the host's report.
#[derive(Clone, Debug)]
pub struct Cancellation(watch::Sender<bool>);
impl Default for Cancellation {
    fn default() -> Self {
        Self(watch::channel(false).0)
    }
}
impl Cancellation {
    /// Raise the signal for this run and every clone of it.
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    /// Whether the signal has been raised. Cheap enough to poll between steps.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolve once the signal is raised. Select against the work so cancelling
    /// drops the work future; a subprocess spawned with `kill_on_drop` then dies.
    pub async fn wait(&self) {
        // Subscribe before checking state so cancellation cannot be missed.
        // Watch retains the value even when no waiter exists and needs no timer.
        let mut receiver = self.0.subscribe();
        let _ = receiver.wait_for(|cancelled| *cancelled).await;
    }
}

#[cfg(test)]
mod tests {
    use super::Cancellation;
    use futures_util::{
        FutureExt,
        task::{ArcWake, waker},
    };
    use std::{
        future::Future,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        task::Context,
    };

    #[derive(Default)]
    struct WakeFlag(AtomicBool);
    impl ArcWake for WakeFlag {
        fn wake_by_ref(flag: &Arc<Self>) {
            flag.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn cancellation_before_subscription_is_retained() {
        let cancel = Cancellation::default();
        cancel.cancel();
        cancel.cancel();
        assert!(cancel.clone().cancelled());
        assert_eq!(cancel.wait().now_or_never(), Some(()));
    }

    #[test]
    fn cancellation_wakes_every_waiter_without_a_runtime() {
        let cancel = Cancellation::default();
        let clone = cancel.clone();
        let first = cancel.wait();
        let second = clone.wait();
        tokio::pin!(first, second);
        let first_wake = Arc::new(WakeFlag::default());
        let second_wake = Arc::new(WakeFlag::default());
        assert!(
            first
                .as_mut()
                .poll(&mut Context::from_waker(&waker(first_wake.clone())))
                .is_pending()
        );
        assert!(
            second
                .as_mut()
                .poll(&mut Context::from_waker(&waker(second_wake.clone())))
                .is_pending()
        );
        cancel.cancel();
        assert!(first_wake.0.load(Ordering::SeqCst));
        assert!(second_wake.0.load(Ordering::SeqCst));
        assert_eq!(first.now_or_never(), Some(()));
        assert_eq!(second.now_or_never(), Some(()));
    }
}
