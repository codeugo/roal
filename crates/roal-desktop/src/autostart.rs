//! Launch at login.

use std::path::Path;

use auto_launch::{AutoLaunch, AutoLaunchBuilder};

use crate::cli;
use crate::i18n::tr;

const NAME: &str = "ROAL";

#[derive(Debug)]
pub(crate) struct Autostart {
    inner: Option<AutoLaunch>,
}

impl Autostart {
    pub(crate) fn new(data_dir: &Path) -> Self {
        let inner = match executable() {
            Some(path) => {
                let args =
                    cli::autostart_args(data_dir, roal_core::DataDir::builtin_default().as_deref());
                let mut builder = AutoLaunchBuilder::new();
                builder
                    .set_app_name(NAME)
                    .set_app_path(&path)
                    .set_args(&args)
                    .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
                    .set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent)
                    .set_linux_launch_mode(auto_launch::LinuxLaunchMode::XdgAutostart);
                builder
                    .build()
                    .inspect_err(|error| tracing::warn!(%error, "launch at login unavailable"))
                    .ok()
            }
            None => None,
        };
        Self { inner }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.inner.as_ref().is_some_and(|auto| {
            auto.is_enabled().unwrap_or_else(|error| {
                tracing::warn!(%error, "cannot read the launch at login registration");
                false
            })
        })
    }

    pub(crate) fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let auto = self
            .inner
            .as_ref()
            .ok_or_else(|| tr().launch_at_login_unavailable.to_owned())?;
        let result = if enabled {
            auto.enable()
        } else {
            auto.disable()
        };
        result.map_err(|error| error.to_string())
    }
}

/// The `AppImage` itself when running from one: the executable path is a temporary mount.
fn executable() -> Option<String> {
    if cfg!(target_os = "linux")
        && let Some(appimage) = std::env::var_os("APPIMAGE").filter(|p| !p.is_empty())
    {
        return Some(appimage.to_string_lossy().into_owned());
    }
    std::env::current_exe()
        .inspect_err(|error| tracing::warn!(%error, "cannot locate the executable"))
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}
