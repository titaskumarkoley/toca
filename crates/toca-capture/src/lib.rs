//! Screen capture. Every `unsafe` block carries a `// SAFETY:` comment.

#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub use win::{CaptureSource, DxgiCapture, Following, GdiCapture, front_area, monitors, open_best};

#[cfg(not(windows))]
pub fn monitors() -> toca_core::Result<Vec<toca_core::MonitorInfo>> {
    Err(toca_core::Error::Unsupported(
        "screen capture works on Windows only",
    ))
}
