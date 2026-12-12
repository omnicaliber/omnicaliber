//! Timer primitives for native runtimes and browser executors.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use tokio::time::{Instant, sleep_until, timeout};
#[cfg(target_arch = "wasm32")]
pub(crate) use web_time::Instant;

#[cfg(target_arch = "wasm32")]
pub(crate) async fn sleep(duration: std::time::Duration) {
    gloo_timers::future::TimeoutFuture::new(
        u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
    )
    .await;
}
#[cfg(target_arch = "wasm32")]
pub(crate) async fn sleep_until(deadline: Instant) {
    sleep(deadline.saturating_duration_since(Instant::now())).await;
}
#[cfg(target_arch = "wasm32")]
pub(crate) struct Elapsed;

#[cfg(target_arch = "wasm32")]
pub(crate) async fn timeout<F: std::future::Future>(
    duration: std::time::Duration,
    future: F,
) -> Result<F::Output, Elapsed> {
    use futures_util::{
        future::{Either, select},
        pin_mut,
    };
    let timer = sleep(duration);
    pin_mut!(future, timer);
    match select(future, timer).await {
        Either::Left((value, _)) => Ok(value),
        Either::Right(_) => Err(Elapsed),
    }
}

/// Wall clock for HTTP-date retry headers; std's clock is unavailable in Wasm.
#[must_use]
pub fn system_time_now() -> std::time::SystemTime {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
    }
    #[cfg(target_arch = "wasm32")]
    {
        std::time::UNIX_EPOCH
            + web_time::SystemTime::now()
                .duration_since(web_time::SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
    }
}
