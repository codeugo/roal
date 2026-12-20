//! Shutdown sequencing.

use std::time::Duration;

use tokio::sync::watch;

pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

/// Windows calls an app slower than about 5 s on `WM_ENDSESSION` a shutdown blocker.
pub(crate) const SESSION_END_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Phase {
    #[default]
    Running,
    ShuttingDown,
    Done,
}

/// Shared by the quit and session-end paths so that one waits for the other.
#[derive(Debug, Default)]
pub(crate) struct Lifecycle(watch::Sender<Phase>);

impl Lifecycle {
    #[cfg(test)]
    pub(crate) fn phase(&self) -> Phase {
        *self.0.borrow()
    }

    /// `false` if a shutdown already started.
    pub(crate) fn begin_shutdown(&self) -> bool {
        self.0.send_if_modified(|phase| {
            let begins = *phase == Phase::Running;
            if begins {
                *phase = Phase::ShuttingDown;
            }
            begins
        })
    }

    pub(crate) fn finish_shutdown(&self) {
        self.0.send_replace(Phase::Done);
    }

    pub(crate) async fn shutdown_done(&self) {
        self.0
            .subscribe()
            .wait_for(|phase| *phase == Phase::Done)
            .await
            .expect("the sender lives as long as self");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases() {
        let lifecycle = Lifecycle::default();
        assert_eq!(lifecycle.phase(), Phase::Running);
        assert!(lifecycle.begin_shutdown());
        assert!(!lifecycle.begin_shutdown());
        assert_eq!(lifecycle.phase(), Phase::ShuttingDown);
        lifecycle.finish_shutdown();
        assert_eq!(lifecycle.phase(), Phase::Done);
        assert!(!lifecycle.begin_shutdown());
    }
}
