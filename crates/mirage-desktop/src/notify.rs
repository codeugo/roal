//! Native notifications (best effort).

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Shows a native notification; failures (no notification daemon, permission refused) are
/// only logged.
pub(crate) fn show(app: &AppHandle, title: &str, body: &str) {
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        tracing::warn!(%error, "cannot show notification");
    }
}
