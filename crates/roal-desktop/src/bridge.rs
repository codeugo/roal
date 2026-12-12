//! The engine side of the app: a tokio runtime on a background thread runs the `roal-core`
//! engine; the UI thread talks to it with [`Command`]s and hears back through [`Message`]s
//! delivered by a [`Sink`] (which marshals them onto the UI thread, see `ui::post`).
//!
//! ```text
//!  UI thread ── Command ──► command loop ──► EngineHandle
//!      ▲                                          │ subscribe()
//!      └──────────── Message ◄── event forwarder ◄┘
//! ```
//!
//! The forwarder subscribes before taking the first snapshot, so no event is lost between the
//! two; when it falls behind and the broadcast channel drops events, it sends a fresh snapshot.
//! Nothing here touches wxWidgets.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use roal_core::model::{Event, Snapshot};
use roal_core::{DataDir, Engine, EngineHandle, EngineOptions, InfoHash};
use tokio::sync::{broadcast::error::RecvError, mpsc, oneshot};

use crate::i18n::tr;
use crate::lifecycle::{Lifecycle, Phase, SESSION_END_TIMEOUT, SHUTDOWN_TIMEOUT};
use crate::torrents;

/// What the UI asks the engine to do.
#[derive(Debug)]
pub(crate) enum Command {
    /// Start seeding.
    Start,
    /// Stop seeding (sends the `stopped` announces).
    Stop,
    /// Add `.torrent` files.
    Add(Vec<PathBuf>),
    /// Remove torrents (their files are deleted).
    Remove(Vec<InfoHash>),
    /// Pause torrents (an active one sends its `stopped` announce).
    Pause(Vec<InfoHash>),
    /// Resume paused torrents.
    Resume(Vec<InfoHash>),
    /// Graceful shutdown, then [`Message::ShutdownComplete`].
    Shutdown,
}

/// What the engine side tells the UI.
#[derive(Debug)]
pub(crate) enum Message {
    /// The full state (first, and after the forwarder lagged).
    Snapshot(Box<Snapshot>),
    /// An engine event.
    Event(Box<Event>),
    /// A start or stop is in flight (`true`) or finished (`false`).
    Busy(bool),
    /// A command failed.
    Failed {
        /// Short, translated summary.
        title: &'static str,
        /// Details.
        message: String,
    },
    /// Files that could not be added: `(file name, reason)`.
    AddFailed(Vec<(String, String)>),
    /// The engine is down; the app can exit.
    ShutdownComplete,
    /// A second launch handed over its arguments.
    SecondLaunch(crate::instance::Request),
}

/// Delivers [`Message`]s to the UI thread. Called from runtime threads.
pub(crate) type Sink = Arc<dyn Fn(Message) + Send + Sync>;

/// The tokio runtime, on a thread of its own.
///
/// [`Runtime::stop`] ends it; it must run while the process is alive and well: when Windows
/// ends the session, wxWidgets lets the C runtime exit the process right after the
/// `WM_ENDSESSION` handler, which kills the other threads before the main thread's
/// thread-locals are destroyed, and joining a killed thread then aborts. So the session-end
/// path stops the runtime explicitly once the engine is down.
#[derive(Debug)]
pub(crate) struct Runtime {
    handle: tokio::runtime::Handle,
    stop: std::sync::Mutex<Option<oneshot::Sender<()>>>,
    thread: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Runtime {
    /// Starts the runtime thread.
    pub(crate) fn start() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("roal-engine")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("roal-runtime".into())
            .spawn(move || {
                runtime.block_on(async {
                    let _ = stopped.await;
                });
                runtime.shutdown_timeout(Duration::from_secs(1));
            })?;
        Ok(Self {
            handle,
            stop: std::sync::Mutex::new(Some(stop)),
            thread: std::sync::Mutex::new(Some(thread)),
        })
    }

    /// Runs `future` to completion from a non-runtime thread (the UI thread), giving up after
    /// `timeout`. `None` as well once the runtime is stopped.
    pub(crate) fn block_on<F: Future>(&self, timeout: Duration, future: F) -> Option<F::Output> {
        if self.is_stopped() {
            return None;
        }
        self.handle
            .block_on(async { tokio::time::timeout(timeout, future).await.ok() })
    }

    /// Stops the runtime and waits for its thread (idempotent).
    pub(crate) fn stop(&self) {
        if let Some(stop) = self.stop.lock().ok().and_then(|mut stop| stop.take()) {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.lock().ok().and_then(|mut thread| thread.take()) {
            let _ = thread.join();
        }
    }

    fn is_stopped(&self) -> bool {
        self.stop.lock().map_or(true, |stop| stop.is_none())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The running engine, from the UI thread's point of view.
#[derive(Debug)]
pub(crate) struct Bridge {
    engine: EngineHandle,
    commands: mpsc::UnboundedSender<Command>,
    lifecycle: Arc<Lifecycle>,
}

impl Bridge {
    /// Spawns the engine on `data_dir` (blocking: it loads the configuration and the torrents),
    /// then the event forwarder and the command loop.
    pub(crate) fn start(
        runtime: &Runtime,
        data_dir: DataDir,
        sink: Sink,
    ) -> Result<Self, roal_core::Error> {
        let spawned = runtime.block_on(
            Duration::from_secs(60),
            Engine::spawn(data_dir, EngineOptions::default()),
        );
        let engine = spawned.unwrap_or(Err(roal_core::Error::EngineStopped))?;
        let lifecycle = Arc::new(Lifecycle::default());
        let (commands, receiver) = mpsc::unbounded_channel();
        let events = engine.subscribe();
        runtime
            .handle
            .spawn(forward_events(engine.clone(), events, sink.clone()));
        runtime.handle.spawn(run_commands(
            engine.clone(),
            receiver,
            sink,
            lifecycle.clone(),
        ));
        Ok(Self {
            engine,
            commands,
            lifecycle,
        })
    }

    /// Queues a command.
    pub(crate) fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::warn!("the engine command loop is gone");
        }
    }

    /// The engine, for the few synchronous calls of the UI thread (settings).
    pub(crate) fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    /// The shutdown phase.
    #[cfg(test)]
    fn phase(&self) -> Phase {
        self.lifecycle.phase()
    }

    /// Shuts the engine down from the UI thread, bounded by [`SESSION_END_TIMEOUT`]: the OS is
    /// ending the session. Waits for a shutdown already in progress instead of starting one.
    pub(crate) fn shutdown_for_session_end(&self, runtime: &Runtime) {
        if runtime.is_stopped() {
            return;
        }
        let lifecycle = self.lifecycle.clone();
        let engine = self.engine.clone();
        let wait = async move {
            if lifecycle.begin_shutdown() {
                tracing::info!("the session is ending: stopping the engine");
                if let Err(error) = engine.shutdown().await {
                    tracing::warn!(%error, "engine shutdown failed");
                }
                lifecycle.finish_shutdown();
            } else {
                while lifecycle.phase() != Phase::Done {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        };
        if runtime.block_on(SESSION_END_TIMEOUT, wait).is_none() {
            tracing::warn!(timeout = ?SESSION_END_TIMEOUT, "engine shutdown cut short by the session end");
        }
        // The process may be torn down right after: end the runtime thread while it can be
        // joined (see `Runtime`).
        runtime.stop();
    }
}

/// Pumps engine events to the UI until the engine goes away.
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

/// Executes the UI's commands, one at a time.
async fn run_commands(
    engine: EngineHandle,
    mut commands: mpsc::UnboundedReceiver<Command>,
    sink: Sink,
    lifecycle: Arc<Lifecycle>,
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
                for info_hash in hashes {
                    if let Err(error) = engine.remove_torrent(info_hash).await {
                        tracing::warn!(%error, %info_hash, "cannot remove torrent");
                        sink(Message::Failed {
                            title: tr().cannot_remove,
                            message: error.to_string(),
                        });
                    }
                }
            }
            Command::Pause(hashes) => set_paused(&engine, hashes, true, &sink).await,
            Command::Resume(hashes) => set_paused(&engine, hashes, false, &sink).await,
            Command::Shutdown => {
                if lifecycle.begin_shutdown() {
                    tracing::info!("shutting down");
                    match tokio::time::timeout(SHUTDOWN_TIMEOUT, engine.clone().shutdown()).await {
                        Ok(Ok(())) => tracing::info!("engine stopped"),
                        Ok(Err(error)) => tracing::warn!(%error, "engine shutdown failed"),
                        Err(_) => {
                            tracing::warn!(timeout = ?SHUTDOWN_TIMEOUT, "engine shutdown timed out");
                        }
                    }
                    lifecycle.finish_shutdown();
                }
                sink(Message::ShutdownComplete);
                break;
            }
        }
    }
}

/// Pauses or resumes torrents, reporting each failure.
async fn set_paused(engine: &EngineHandle, hashes: Vec<InfoHash>, paused: bool, sink: &Sink) {
    for info_hash in hashes {
        let outcome = if paused {
            engine.pause_torrent(info_hash).await
        } else {
            engine.resume_torrent(info_hash).await
        };
        if let Err(error) = outcome {
            tracing::warn!(%error, %info_hash, paused, "cannot pause or resume torrent");
            sink(Message::Failed {
                title: if paused {
                    tr().cannot_pause
                } else {
                    tr().cannot_resume
                },
                message: error.to_string(),
            });
        }
    }
}

/// Reads and adds `.torrent` files, reporting the failures together.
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
                name = %roal_core::text::Escaped(&torrent.name),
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

    /// Collects the messages; `wait` polls for one matching a predicate.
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
        bridge.send(Command::Resume(vec![InfoHash::new([7; 20])]));
        collector.wait(
            "resume failure",
            |m| matches!(m, Message::Failed { title, .. } if *title == tr().cannot_resume),
        );

        assert_eq!(bridge.phase(), Phase::Running);
        bridge.send(Command::Shutdown);
        collector.wait("shutdown", |m| matches!(m, Message::ShutdownComplete));
        assert_eq!(bridge.phase(), Phase::Done);
        // A session end after a quit returns at once.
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
        assert_eq!(bridge.phase(), Phase::Done);
        // The runtime is stopped too; later calls are harmless.
        assert!(runtime.is_stopped());
        assert_eq!(runtime.block_on(Duration::from_secs(1), async { 1 }), None);
        bridge.shutdown_for_session_end(&runtime);
        // The lock is released: another engine can take the directory.
        let other = Runtime::start().unwrap();
        assert!(Bridge::start(&other, DataDir::new(dir.path()), collector.sink()).is_ok());
    }
}
