//! Engine events → webview.
//!
//! Every [`Event`] is emitted as the Tauri event [`EVENT_NAME`] with the event's JSON as
//! payload (the same JSON as on the WebSocket). If the forwarder falls behind and the broadcast
//! channel drops events, it emits a full resynchronisation instead, shaped like the WebSocket's
//! `{"type":"snapshot","snapshot":{…}}` frame; the web UI's reducer replaces its state with it.

use mirage_core::EngineHandle;
use mirage_core::model::Snapshot;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;

use crate::tray;

/// Name of the webview event carrying engine events.
pub(crate) const EVENT_NAME: &str = "mirage://event";

/// Non-engine messages sent on [`EVENT_NAME`].
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum StreamMessage<'a> {
    /// Full state, sent after events were dropped.
    Snapshot { snapshot: &'a Snapshot },
}

/// Pumps engine events into the webview (and the tray) until the engine goes away.
///
/// The receiver is created here, synchronously, so no event emitted after this call is missed.
pub(crate) fn spawn_forwarder(app: AppHandle, engine: EngineHandle) {
    let mut events = engine.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    tray::on_event(&app, &event);
                    emit(&app, &event);
                }
                Err(RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "event forwarder lagged; resynchronising the UI");
                    match engine.snapshot().await {
                        Ok(snapshot) => {
                            tray::on_snapshot(&app, &snapshot);
                            emit(
                                &app,
                                &StreamMessage::Snapshot {
                                    snapshot: &snapshot,
                                },
                            );
                        }
                        Err(error) => {
                            tracing::warn!(%error, "cannot resynchronise: engine unavailable");
                        }
                    }
                }
                Err(RecvError::Closed) => break,
            }
        }
        tracing::debug!("engine event stream closed");
    });
}

fn emit(app: &AppHandle, payload: &impl Serialize) {
    if let Err(error) = app.emit(EVENT_NAME, payload) {
        tracing::warn!(%error, "cannot emit engine event to the webview");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirage_core::Config;
    use mirage_core::model::{BytesPerSecond, Event};

    #[test]
    fn resync_message_matches_the_websocket_snapshot_frame() {
        let snapshot = Snapshot {
            version: "0.1.0".into(),
            seeding: false,
            restart_required: false,
            client: None,
            config: Config::default_with_client("qbittorrent-5.0.0.client"),
            available_clients: vec![],
            global_speed: BytesPerSecond::ZERO,
            total_uploaded: 0,
            torrents: vec![],
        };
        let value = serde_json::to_value(StreamMessage::Snapshot {
            snapshot: &snapshot,
        })
        .unwrap();
        assert_eq!(value["type"], "snapshot");
        assert_eq!(value["snapshot"], serde_json::to_value(&snapshot).unwrap());
        assert_eq!(value.as_object().unwrap().len(), 2);
    }

    #[test]
    fn engine_events_are_forwarded_verbatim() {
        let value = serde_json::to_value(Event::SeedingStopped).unwrap();
        assert_eq!(value, serde_json::json!({ "type": "seedingStopped" }));
    }
}
