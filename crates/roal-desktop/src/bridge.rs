//! The engine side: a tokio runtime fed [`Command`]s by the UI, answering with [`Message`]s.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use roal_core::model::{Event, Snapshot};
use roal_core::{DataDir, EngineHandle, EngineOptions, InfoHash};
use tokio::sync::{broadcast::error::RecvError, mpsc};

use crate::i18n::tr;
use crate::torrents;

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

/// Windows calls an app slower than about 5 s on `WM_ENDSESSION` a shutdown blocker.
const SESSION_END_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug)]
pub(crate) enum Command {
    Start,
    Stop,
    Add(Vec<PathBuf>),
    /// Their files are deleted.
    Remove(Vec<InfoHash>),
    Pause(Vec<InfoHash>),
    Resume(Vec<InfoHash>),
    /// Then [`Message::ShutdownComplete`].
    Shutdown,
}

#[derive(Debug)]
pub(crate) enum Message {
    /// First, and again after the forwarder lagged.
    Snapshot(Box<Snapshot>),
    Event(Box<Event>),
    /// A start or stop is in flight.
    Busy(bool),
    Failed {
        title: &'static str,
        message: String,
    },
    /// `(file name, reason)`.
    AddFailed(Vec<(String, String)>),
    ShutdownComplete,
    SecondLaunch(crate::instance::Request),
    /// SIGTERM or Ctrl-C.
    Quit,
}

/// Called from runtime threads; marshals onto the UI thread.
pub(crate) type Sink = Arc<dyn Fn(Message) + Send + Sync>;

/// Stopped explicitly at Windows session end: the CRT kills its threads and joining them aborts.
#[derive(Debug)]
pub(crate) struct Runtime(RefCell<Option<tokio::runtime::Runtime>>);

impl Runtime {
    pub(crate) fn start() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("roal-engine")
            .enable_all()
            .build()?;
        Ok(Self(RefCell::new(Some(runtime))))
    }

    /// `None` on timeout or once the runtime is stopped.
    pub(crate) fn block_on<F: Future>(&self, timeout: Duration, future: F) -> Option<F::Output> {
        self.0
            .borrow()
            .as_ref()?
            .block_on(async { tokio::time::timeout(timeout, future).await.ok() })
    }

    pub(crate) fn stop(&self) {
        if let Some(runtime) = self.0.borrow_mut().take() {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
    }

    fn is_stopped(&self) -> bool {
        self.0.borrow().is_none()
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug)]
pub(crate) struct Bridge {
    engine: EngineHandle,
    commands: mpsc::UnboundedSender<Command>,
}

impl Bridge {
    /// Blocks while the engine loads its configuration and torrents.
    pub(crate) fn start(
        runtime: &Runtime,
        data_dir: DataDir,
        sink: Sink,
    ) -> Result<Self, roal_core::Error> {
        let (commands, receiver) = mpsc::unbounded_channel();
        let spawned = runtime.block_on(Duration::from_secs(60), async move {
            let engine = EngineHandle::spawn(data_dir, EngineOptions::default()).await?;
            let events = engine.subscribe();
            tokio::spawn(forward_events(engine.clone(), events, sink.clone()));
            tokio::spawn(quit_on_signal(sink.clone()));
            tokio::spawn(run_commands(engine.clone(), receiver, sink));
            Ok::<_, roal_core::Error>(engine)
        });
        let engine = spawned.unwrap_or(Err(roal_core::Error::EngineStopped))?;
        Ok(Self { engine, commands })
    }

    pub(crate) fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::warn!("the engine command loop is gone");
        }
    }

    pub(crate) fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    /// The engine joins it to a shutdown already in progress.
    pub(crate) fn shutdown_for_session_end(&self, runtime: &Runtime) {
        if runtime.is_stopped() {
            return;
        }
        tracing::info!("the session is ending: stopping the engine");
        match runtime.block_on(SESSION_END_TIMEOUT, self.engine.clone().shutdown()) {
            Some(Ok(())) => {}
            Some(Err(error)) => tracing::warn!(%error, "engine shutdown failed"),
            None => {
                tracing::warn!(timeout = ?SESSION_END_TIMEOUT, "engine shutdown cut short by the session end");
            }
        }
        // End the runtime while its threads can still be joined.
        runtime.stop();
    }
}

/// Subscribed before the first snapshot, so that no event is lost in between.
async fn forward_events(
    engine: EngineHandle,
    mut events: tokio::sync::broadcast::Receiver<Event>,
    sink: Sink,
) {
    send_snapshot(&engine, &sink).await;
    loop {
        match events.recv().await {
            Ok(event) => sink(Message::Event(Box::new(event))),
            Err(RecvError::Lagged(missed)) => {
                tracing::warn!(missed, "event forwarder lagged; resynchronising the UI");
                send_snapshot(&engine, &sink).await;
            }
            Err(RecvError::Closed) => break,
        }
    }
    tracing::debug!("engine event stream closed");
}

async fn send_snapshot(engine: &EngineHandle, sink: &Sink) {
    match engine.snapshot().await {
        Ok(snapshot) => sink(Message::Snapshot(Box::new(snapshot))),
        Err(error) => tracing::warn!(%error, "cannot take a snapshot: engine unavailable"),
    }
}

/// A Linux logout or shutdown sends SIGTERM; Windows and macOS end the session through wx.
async fn quit_on_signal(sink: Sink) {
    #[cfg(unix)]
    let received = {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => tokio::select! {
                _ = terminate.recv() => Ok(()),
                result = tokio::signal::ctrl_c() => result,
            },
            Err(error) => Err(error),
        }
    };
    #[cfg(not(unix))]
    let received = tokio::signal::ctrl_c().await;
    match received {
        Ok(()) => {
            tracing::info!("quit signal received");
            sink(Message::Quit);
        }
        Err(error) => tracing::warn!(%error, "cannot listen for quit signals"),
    }
}

async fn run_commands(
    engine: EngineHandle,
    mut commands: mpsc::UnboundedReceiver<Command>,
    sink: Sink,
) {
    while let Some(command) = commands.recv().await {
        match command {
            Command::Start => {
                sink(Message::Busy(true));
                if let Err(error) = engine.start().await {
                    tracing::warn!(%error, "cannot start seeding");
                    sink(Message::Failed {
                        title: tr().cannot_start_seeding,
                        message: error.to_string(),
                    });
                }
                sink(Message::Busy(false));
            }
            Command::Stop => {
                sink(Message::Busy(true));
                if let Err(error) = engine.stop().await {
                    tracing::warn!(%error, "cannot stop seeding");
                    sink(Message::Failed {
                        title: tr().cannot_stop_seeding,
                        message: error.to_string(),
                    });
                }
                sink(Message::Busy(false));
            }
            Command::Add(paths) => add(&engine, paths, &sink).await,
            Command::Remove(hashes) => {
                let mut errors = Vec::new();
                for info_hash in hashes {
                    if let Err(error) = engine.remove_torrent(info_hash).await {
                        tracing::warn!(%error, %info_hash, "cannot remove torrent");
                        errors.push(error.to_string());
                    }
                }
                report(&sink, tr().cannot_remove, &errors);
            }
            Command::Pause(hashes) => set_paused(&engine, hashes, true, &sink).await,
            Command::Resume(hashes) => set_paused(&engine, hashes, false, &sink).await,
            Command::Shutdown => {
                tracing::info!("shutting down");
                match tokio::time::timeout(SHUTDOWN_TIMEOUT, engine.clone().shutdown()).await {
                    Ok(Ok(())) => tracing::info!("engine stopped"),
                    Ok(Err(error)) => tracing::warn!(%error, "engine shutdown failed"),
                    Err(_) => {
                        tracing::warn!(timeout = ?SHUTDOWN_TIMEOUT, "engine shutdown timed out");
                    }
                }
                sink(Message::ShutdownComplete);
                break;
            }
        }
    }
}

async fn set_paused(engine: &EngineHandle, hashes: Vec<InfoHash>, paused: bool, sink: &Sink) {
    let mut errors = Vec::new();
    for info_hash in hashes {
        let outcome = if paused {
            engine.pause_torrent(info_hash).await
        } else {
            engine.resume_torrent(info_hash).await
        };
        if let Err(error) = outcome {
            tracing::warn!(%error, %info_hash, paused, "cannot pause or resume torrent");
            errors.push(error.to_string());
        }
    }
    let title = if paused {
        tr().cannot_pause
    } else {
        tr().cannot_resume
    };
    report(sink, title, &errors);
}

/// One dialog for a whole selection, as for added files.
fn report(sink: &Sink, title: &'static str, errors: &[String]) {
    if !errors.is_empty() {
        sink(Message::Failed {
            title,
            message: errors.join("\n"),
        });
    }
}

async fn add(engine: &EngineHandle, paths: Vec<PathBuf>, sink: &Sink) {
    let mut failures = Vec::new();
    for path in paths {
        let file = torrents::display_name(&path);
        let outcome = match torrents::read_torrent_file(&path).await {
            Ok((name, bytes)) => engine
                .add_torrent(&name, bytes)
                .await
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.message(tr())),
        };
        match outcome {
            Ok(torrent) => tracing::info!(
                name = %roal_core::Escaped(&torrent.name),
                "torrent added"
            ),
            Err(reason) => {
                tracing::warn!(path = %path.display(), %reason, "cannot add torrent");
                failures.push((file, reason));
            }
        }
    }
    if !failures.is_empty() {
        sink(Message::AddFailed(failures));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Collector(Mutex<Vec<Message>>);

    impl Collector {
        fn sink(self: &Arc<Self>) -> Sink {
            let this = self.clone();
            Arc::new(move |message| this.0.lock().unwrap().push(message))
        }

        fn wait(&self, what: &str, predicate: impl Fn(&Message) -> bool) {
            for _ in 0..200 {
                if self.0.lock().unwrap().iter().any(&predicate) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("no {what} message; got {:?}", self.0.lock().unwrap());
        }
    }

    #[test]
    fn snapshot_first_then_commands_and_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::start().unwrap();
        let collector = Arc::new(Collector::default());
        let bridge = Bridge::start(&runtime, DataDir::new(dir.path()), collector.sink()).unwrap();
        collector.wait("snapshot", |m| matches!(m, Message::Snapshot(_)));

        let not_a_torrent = dir.path().join("notes.txt");
        std::fs::write(&not_a_torrent, "x").unwrap();
        bridge.send(Command::Add(vec![not_a_torrent]));
        collector.wait("add failure", |m| {
            matches!(m, Message::AddFailed(failures) if failures.len() == 1 && failures[0].0 == "notes.txt")
        });
        bridge.send(Command::Resume(vec![
            InfoHash::new([7; 20]),
            InfoHash::new([8; 20]),
        ]));
        collector.wait(
            "resume failure",
            |m| matches!(m, Message::Failed { title, message } if *title == tr().cannot_resume && message.lines().count() == 2),
        );
        let messages = collector.0.lock().unwrap();
        let failures = messages
            .iter()
            .filter(|m| matches!(m, Message::Failed { .. }));
        assert_eq!(failures.count(), 1, "one dialog for the selection");
        drop(messages);

        bridge.send(Command::Shutdown);
        collector.wait("shutdown", |m| matches!(m, Message::ShutdownComplete));
        assert!(matches!(
            runtime.block_on(Duration::from_secs(1), bridge.engine().snapshot()),
            Some(Err(roal_core::Error::EngineStopped))
        ));
        bridge.shutdown_for_session_end(&runtime);
    }

    #[test]
    fn a_locked_data_dir_is_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::start().unwrap();
        let collector = Arc::new(Collector::default());
        let _first = Bridge::start(&runtime, DataDir::new(dir.path()), collector.sink()).unwrap();
        let second = Bridge::start(&runtime, DataDir::new(dir.path()), collector.sink());
        assert!(matches!(second, Err(roal_core::Error::Conflict(_))));
    }

    #[test]
    fn session_end_shuts_the_engine_down() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Runtime::start().unwrap();
        let collector = Arc::new(Collector::default());
        let bridge = Bridge::start(&runtime, DataDir::new(dir.path()), collector.sink()).unwrap();
        bridge.shutdown_for_session_end(&runtime);
        assert!(runtime.is_stopped());
        assert_eq!(runtime.block_on(Duration::from_secs(1), async { 1 }), None);
        bridge.shutdown_for_session_end(&runtime);
        let other = Runtime::start().unwrap();
        assert!(Bridge::start(&other, DataDir::new(dir.path()), collector.sink()).is_ok());
    }
}
