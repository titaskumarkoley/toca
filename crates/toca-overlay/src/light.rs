//! The light round the screen while a command runs: soft, at the very edge, and in the colours
//! of the bar's own light. It is one click-through window that screen capture leaves out, on its
//! own thread.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use toca_core::{Error, Rect, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    PostThreadMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WM_APP, WM_QUIT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::layered::{Surface, exclude_from_capture, present};
use crate::mark::{grain, put};
use crate::pace::{Alarm, Refresh, SMOOTH};
use crate::tint::{MOON, RED, Tint};

/// How far the light reaches into the screen, in logical pixels.
const REACH: f32 = 30.0;
const FADE: Duration = Duration::from_millis(280);

/// The whole screen, dark and see-through but for its edges.
pub fn picture(w: u32, h: u32, scale: f32, tint: &Tint) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let (w, h) = (pm.width(), pm.height());
    let reach = REACH * scale.max(0.5);
    let edge = reach.ceil() as u32;
    let row = w as usize;
    let px = pm.pixels_mut();
    let mut light = |x: u32, y: u32| {
        let dx = x.min(w - 1 - x) as f32 + 0.5;
        let dy = y.min(h - 1 - y) as f32 + 0.5;
        // The two sides of a corner add up without a seam.
        let away = |d: f32| (1.0 - d / reach).clamp(0.0, 1.0);
        let (a, b) = (away(dx).powi(3), away(dy).powi(3));
        let k = 1.0 - (1.0 - a) * (1.0 - b);
        if k <= 0.002 {
            return;
        }
        // The colours flow into each other from one corner of the screen to the other.
        let across = (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
        let side = 0.5 - 0.5 * (across * std::f32::consts::TAU).cos();
        let c = tint.at(0.05 + 0.50 * side + 0.18 * (1.0 - k));
        let at = (x as usize, y as usize);
        let k = (k * 0.70 + grain(at) / 200.0).clamp(0.0, 1.0);
        put(&mut px[at.1 * row + at.0], c, k, [0.0; 3], at);
    };
    for y in 0..h {
        if y < edge || y + edge >= h {
            (0..w).for_each(|x| light(x, y));
        } else {
            (0..edge.min(w)).for_each(|x| light(x, y));
            (w.saturating_sub(edge)..w).for_each(|x| light(x, y));
        }
    }
    Some(pm)
}

const WM_WAKE: u32 = WM_APP + 1;

enum Cmd {
    Show(bool),
    Tint(Tint),
    Monitor { bounds: Rect, scale: f32 },
}

/// Handle to the light's thread. Dropping it closes the window.
pub struct Light {
    tx: Sender<Cmd>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Light {
    /// Gets the light ready, off, for `bounds`: a monitor in physical pixels.
    pub fn start(bounds: Rect, scale: f32) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("toca-light".into())
            .spawn(move || run(bounds, scale, rx, ready_tx))
            .map_err(|e| Error::Other(format!("light thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                tx,
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(Error::Other(e)),
            Err(_) => Err(Error::Other("light thread ended early".into())),
        }
    }

    /// The light is on while a command runs.
    pub fn show(&self, on: bool) {
        self.send(Cmd::Show(on));
    }

    /// The colours it shines in.
    pub fn set_tint(&self, tint: Tint) {
        // Whoever wants no light on the bar still sees that something else has the mouse.
        let dark = tint.power() == 0.0;
        self.send(Cmd::Tint(if dark { MOON } else { tint }));
    }

    /// Moves it to another monitor.
    pub fn set_monitor(&self, bounds: Rect, scale: f32) {
        self.send(Cmd::Monitor { bounds, scale });
    }

    fn send(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_ok() {
            // SAFETY: wakes the light's message loop.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        // SAFETY: asks the light's thread to leave its message loop.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: default handling for every message.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

struct Window {
    hwnd: HWND,
    bounds: Rect,
    scale: f32,
    tint: Tint,
    on: bool,
    visible: bool,
    /// How bright it is, 0 to 1, and when that was last looked at.
    bright: f32,
    at: Instant,
}

impl Window {
    /// Draws the light for this monitor, as bright as it is now.
    fn paint(&mut self) {
        let (w, h) = (self.bounds.w.max(1) as u32, self.bounds.h.max(1) as u32);
        let Some(pm) = picture(w, h, self.scale, &self.tint) else {
            return;
        };
        // A picture of the whole screen: let go of it once Windows has its copy.
        let mut surface: Option<Surface> = None;
        let first = present(
            self.hwnd,
            &mut surface,
            &pm,
            self.bounds.x,
            self.bounds.y,
            &mut self.visible,
        );
        self.dim();
        if first {
            // SAFETY: shows our own window without activating it.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    /// Only the brightness: Windows keeps the picture.
    fn dim(&self) {
        let t = self.bright.clamp(0.0, 1.0);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: changes how our own window is mixed with what is under it.
        unsafe {
            if let Err(e) = UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                None,
                None,
                None,
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            ) {
                tracing::debug!("light: {e}");
            }
        }
    }

    /// Goes on towards on or off; true while it is on its way.
    fn step(&mut self) -> bool {
        let part = self.at.elapsed().as_secs_f32() / FADE.as_secs_f32();
        self.at = Instant::now();
        let to = if self.on { 1.0 } else { 0.0 };
        if self.bright == to {
            return false;
        }
        self.bright = if self.on {
            (self.bright + part).min(1.0)
        } else {
            (self.bright - part).max(0.0)
        };
        self.dim();
        if self.bright <= 0.0 && std::mem::take(&mut self.visible) {
            // SAFETY: hides our own window.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        self.bright != to
    }
}

/// When the next step is due: with a refresh of the screen, 60 times a second.
fn next() -> Instant {
    let (now, refresh) = (Instant::now(), Refresh::read());
    refresh.after(refresh.begun(now), SMOOTH, now)
}

fn run(
    bounds: Rect,
    scale: f32,
    rx: Receiver<Cmd>,
    ready: Sender<std::result::Result<u32, String>>,
) {
    // SAFETY: plain window creation and a message loop on this thread.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            let _ = ready.send(Err("GetModuleHandleW failed".into()));
            return;
        };
        let class = w!("Toca.Light");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Toca light"),
            WS_POPUP,
            bounds.x,
            bounds.y,
            bounds.w,
            bounds.h,
            None,
            None,
            Some(module.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = ready.send(Err(format!("CreateWindowExW: {e}")));
                return;
            }
        };
        exclude_from_capture(hwnd);
        let _ = ready.send(Ok(GetCurrentThreadId()));

        let mut win = Window {
            hwnd,
            bounds,
            scale,
            tint: RED,
            on: false,
            visible: false,
            bright: 0.0,
            at: Instant::now(),
        };
        let alarm = Alarm::new();
        let mut due = None;
        let mut msg = MSG::default();
        'run: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_QUIT => break 'run,
                    WM_WAKE => {
                        let before = (win.bounds, win.scale, win.tint);
                        while let Ok(cmd) = rx.try_recv() {
                            match cmd {
                                Cmd::Show(on) => win.on = on,
                                Cmd::Tint(tint) => win.tint = tint,
                                Cmd::Monitor { bounds, scale } => {
                                    (win.bounds, win.scale) = (bounds, scale);
                                }
                            }
                        }
                        let moved = win.visible && before != (win.bounds, win.scale, win.tint);
                        if moved || (win.on && !win.visible) {
                            win.paint();
                        }
                        win.at = Instant::now();
                        due = Some(next());
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            if due.is_some_and(|at| at <= Instant::now()) {
                due = win.step().then(next);
            }
            alarm.wait(due);
        }
        let _ = DestroyWindow(hwnd);
    }
}
