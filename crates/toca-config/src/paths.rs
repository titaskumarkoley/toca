//! Where Toca keeps its files.

use std::path::PathBuf;

/// Per-user data: `%LOCALAPPDATA%\Toca` on Windows, `$XDG_DATA_HOME/toca` or
/// `~/.local/share/toca` elsewhere. `TOCA_DATA_DIR` overrides it.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("TOCA_DATA_DIR") {
        return Some(PathBuf::from(d));
    }
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Toca"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|d| d.join("toca"))
    }
}

/// The flight log database.
pub fn flight_log() -> Option<PathBuf> {
    data_dir().map(|d| d.join("flightlog.db"))
}

/// What the app noticed while it ran.
pub fn app_log() -> Option<PathBuf> {
    data_dir().map(|d| d.join("logs").join("app.log"))
}

/// Per-user settings: `%APPDATA%\Toca` on Windows, `$XDG_CONFIG_HOME/toca` or
/// `~/.config/toca` elsewhere. `TOCA_CONFIG_DIR` overrides it.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("TOCA_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Toca"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("toca"))
    }
}

pub fn settings_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.json"))
}
