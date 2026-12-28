//! The monitors: where they are, what of them is free, and how large things are on them.

use toca_core::Rect;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// A monitor, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub area: Rect,
    /// The part of it that the taskbar leaves free.
    pub work: Rect,
    /// Physical pixels in a logical one.
    pub scale: f32,
}

impl Screen {
    pub fn primary() -> Self {
        // SAFETY: a read-only query.
        Self::of(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
    }

    /// The one at a place, or the one closest to it.
    pub fn at(x: i32, y: i32) -> Self {
        // SAFETY: as above.
        Self::of(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
    }

    /// The one with the larger part of a window.
    pub fn of_window(hwnd: isize) -> Self {
        // SAFETY: as above; a window that is gone gives the primary monitor.
        Self::of(unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTOPRIMARY) })
    }

    fn of(monitor: HMONITOR) -> Self {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: read-only queries into locals; the size of the first is set.
        unsafe {
            let _ = GetMonitorInfoW(monitor, &mut info);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        }
        let rect = |r: RECT| Rect::from_ltrb(r.left, r.top, r.right, r.bottom);
        Self {
            area: rect(info.rcMonitor),
            work: rect(info.rcWork),
            scale: dpi as f32 / 96.0,
        }
    }
}
