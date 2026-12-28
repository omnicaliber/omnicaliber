//! Ends the process, and the programs that it started, on a termination signal.
//!
//! Each program has its own process group, so a terminal's signals reach only
//! this process (ADR 0061).

/// Contain the programs that this process starts, and stop them when a signal
/// ends it. `interrupts` says whether that includes Ctrl-C; a command that
/// reports partial results handles Ctrl-C itself.
///
/// # Errors
/// Reports a signal that can't be observed.
#[cfg(unix)]
pub(crate) fn contain_programs(interrupts: bool) -> std::io::Result<()> {
    use omnicaliber_core::process_groups;
    use std::io::IsTerminal as _;
    use tokio::signal::unix::{SignalKind, signal};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut kinds = vec![SignalKind::terminate(), SignalKind::quit()];
    if interrupts {
        kinds.push(SignalKind::interrupt());
    }
    // `nohup` asks to ignore hangups, and a handler would override that. It
    // redirects output away from the terminal, but not always input.
    if std::io::stdout().is_terminal() || std::io::stderr().is_terminal() {
        kinds.push(SignalKind::hangup());
    }
    let mut signals = {
        let _context = runtime.enter();
        kinds
            .into_iter()
            .map(|kind| signal(kind).map(|signal| (kind, signal)))
            .collect::<std::io::Result<Vec<_>>>()?
    };
    process_groups::contain();
    // The main thread can be busy, so it can't watch for signals.
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            let received = runtime.block_on(async {
                let waiting = signals
                    .iter_mut()
                    .map(|(kind, signal)| Box::pin(async { signal.recv().await.map(|()| *kind) }));
                futures_util::future::select_all(waiting).await.0
            });
            if let Some(kind) = received {
                process_groups::stop_all();
                super::remote_cache::exit(128 + kind.as_raw_value());
            }
        })?;
    Ok(())
}

/// Other platforms have no process groups, so the default handling applies.
#[cfg(not(unix))]
pub(crate) fn contain_programs(_: bool) -> std::io::Result<()> {
    Ok(())
}
