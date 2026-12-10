//! Termination signals: Ctrl-C everywhere, SIGTERM on Unix, console close / shutdown on Windows.

/// Resolves on the first termination request.
pub(crate) async fn terminate() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(error) => {
                tracing::warn!(%error, "cannot listen for SIGTERM");
                ctrl_c().await;
            }
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        // Closing the console window or shutting Windows down leaves a few seconds to clean up.
        let close = async {
            match (windows::ctrl_close(), windows::ctrl_shutdown()) {
                (Ok(mut close), Ok(mut shutdown)) => {
                    tokio::select! {
                        _ = close.recv() => {}
                        _ = shutdown.recv() => {}
                    }
                }
                _ => std::future::pending().await,
            }
        };
        tokio::select! {
            () = ctrl_c() => {}
            () = close => {}
        }
    }
    #[cfg(not(any(unix, windows)))]
    ctrl_c().await;
}

async fn ctrl_c() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::warn!(%error, "cannot listen for Ctrl-C");
        std::future::pending::<()>().await;
    }
}
