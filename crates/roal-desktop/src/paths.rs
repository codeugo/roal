//! Log and state directories; a portable copy keeps them in its `data` folder.

use std::path::{Path, PathBuf};

use roal_core::DataDir;

/// Shared with the installers.
pub(crate) const IDENTIFIER: &str = "app.roal.desktop";

pub(crate) fn log_dir() -> Option<PathBuf> {
    log_dir_for(DataDir::portable_default().as_deref())
}

/// Single-instance lock and endpoint.
pub(crate) fn state_dir() -> Option<PathBuf> {
    state_dir_for(DataDir::portable_default().as_deref())
}

fn log_dir_for(portable_data: Option<&Path>) -> Option<PathBuf> {
    if let Some(data) = portable_data {
        return Some(data.join("logs"));
    }
    let base = directories::BaseDirs::new()?;
    if cfg!(target_os = "macos") {
        Some(base.home_dir().join("Library/Logs").join(IDENTIFIER))
    } else {
        Some(base.data_local_dir().join(IDENTIFIER).join("logs"))
    }
}

fn state_dir_for(portable_data: Option<&Path>) -> Option<PathBuf> {
    if let Some(data) = portable_data {
        return Some(data.to_path_buf());
    }
    directories::BaseDirs::new().map(|base| base.data_local_dir().join(IDENTIFIER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portable_copy_keeps_logs_and_state_in_its_data_folder() {
        let data = Path::new("portable").join("data");
        assert_eq!(log_dir_for(Some(&data)), Some(data.join("logs")));
        assert_eq!(state_dir_for(Some(&data)), Some(data.clone()));

        for dir in [log_dir_for(None), state_dir_for(None)]
            .into_iter()
            .flatten()
        {
            assert!(dir.is_absolute());
            assert!(dir.iter().any(|part| part == IDENTIFIER), "{dir:?}");
        }
    }
}
