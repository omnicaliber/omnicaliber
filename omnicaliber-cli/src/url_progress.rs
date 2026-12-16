//! Count-only progress for CLI reachability checks.
use std::io::Write;
use std::time::Duration;

use omnicaliber_core::{cancellation::Cancellation, url_fetch::UrlCounts};
use tokio::sync::watch;

const PERIOD: Duration = Duration::from_secs(5);

pub(super) async fn during<T>(
    counts: watch::Receiver<UrlCounts>,
    minimum: omnicaliber_core::Severity,
    cancel: &Cancellation,
    work: impl Future<Output = T>,
) -> T {
    if minimum == omnicaliber_core::Severity::Error {
        return work.await;
    }
    let baseline = counts.borrow().completed;
    let report = report(
        counts,
        baseline,
        cancel,
        || tokio::time::sleep(PERIOD),
        std::io::stderr(),
    );
    tokio::pin!(work);
    tokio::select! {
        biased;
        result = &mut work => result,
        () = report => work.await,
    }
}

async fn report(
    mut counts: watch::Receiver<UrlCounts>,
    baseline: usize,
    cancel: &Cancellation,
    delay: impl AsyncFn(),
    mut output: impl Write,
) {
    while counts.wait_for(|n| n.pending > 0).await.is_ok() {
        delay().await;
        let snapshot = *counts.borrow();
        if snapshot.pending > 0 && !cancel.cancelled() {
            let _ = writeln!(
                output,
                "URL checks: {} completed, {} pending",
                snapshot.completed - baseline,
                snapshot.pending,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn repeats_while_pending_and_stops_even_if_the_run_continues() {
        let (sender, counts) = watch::channel(UrlCounts {
            completed: 7,
            pending: 2,
        });
        let tick = tokio::sync::Notify::new();
        let cancel = Cancellation::default();
        let mut output = Vec::new();
        {
            let reporter = report(counts, 7, &cancel, || tick.notified(), &mut output);
            tokio::pin!(reporter);
            assert!(futures_util::poll!(&mut reporter).is_pending());
            for remaining in [2, 1, 0] {
                sender.send_replace(UrlCounts {
                    completed: 9 - remaining,
                    pending: remaining,
                });
                tick.notify_one();
                assert!(futures_util::poll!(&mut reporter).is_pending());
            }
        }
        assert_eq!(
            output,
            b"URL checks: 0 completed, 2 pending\nURL checks: 1 completed, 1 pending\n"
        );
    }
}
