//! The tray icon, one Toca per session, and starting with Windows.
//!
//! The icon lives on its own thread with a hidden window that pumps its messages. A click opens
//! Toca's window; the menu does that too, takes a typed command, stops one or quits. A second
//! launch finds the hidden window by its class, clicks it, so to speak, and exits. The installer
//! finds it the same way, to ask Toca to end.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HICON, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
    WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::win::{Hwnd, Shortcuts};

/// What the tray asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCmd {
    Open,
    Type,
    CopyLast,
    Settings,
    Stop,
}

const CLASS: PCWSTR = w!("Toca.Tray");
const WM_TRAY: u32 = WM_APP + 1;
/// Sent by a second launch.
const WM_OPEN: u32 = WM_APP + 2;
/// Sent by the installer, before it replaces or removes the files.
const WM_LEAVE: u32 = WM_APP + 3;
const ICON_ID: u32 = 1;

struct State {
    tx: Mutex<Sender<TrayCmd>>,
    main: Hwnd,
    shortcuts: Arc<Shortcuts>,
    repaint: Box<dyn Fn() + Send + Sync>,
    icon: isize,
    tray: Mutex<isize>,
    taskbar_created: u32,
}

static STATE: OnceLock<State> = OnceLock::new();

/// Set by Quit in the tray menu, so closing the window really quits instead of hiding.
pub static QUITTING: AtomicBool = AtomicBool::new(false);

/// Claims this session for this process. `false`: another Toca runs and was asked to
/// show itself.
pub fn claim_single_instance() -> bool {
    // SAFETY: a named mutex owned for the life of the process (the handle is kept open).
    unsafe {
        let _mutex = CreateMutexW(None, false, w!("Local\\Toca.App.Single"));
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if let Ok(other) = FindWindowW(CLASS, None) {
            let _ = PostMessageW(Some(other), WM_OPEN, WPARAM(0), LPARAM(0));
        }
        false
    }
}

/// Puts the icon in the tray. `rgba` is a `size`×`size` picture.
pub fn spawn(
    main: Hwnd,
    shortcuts: Arc<Shortcuts>,
    rgba: Vec<u8>,
    size: u32,
    repaint: impl Fn() + Send + Sync + 'static,
) -> Receiver<TrayCmd> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("toca-tray".into())
        .spawn(move || {
            // SAFETY: Win32 calls on this thread's own window and icon; the strings are static.
            unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    return;
                };
                let icon = make_icon(&rgba, size);
                let state = State {
                    tx: Mutex::new(tx),
                    main,
                    shortcuts,
                    repaint: Box::new(repaint),
                    icon: icon.0 as isize,
                    tray: Mutex::new(0),
                    taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                };
                if STATE.set(state).is_err() {
                    return;
                }
                let class = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: module.into(),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                RegisterClassW(&class);
                let Ok(hwnd) = CreateWindowExW(
                    Default::default(),
                    CLASS,
                    w!("Toca tray"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(module.into()),
                    None,
                ) else {
                    tracing::warn!("tray window could not be made");
                    return;
                };
                if let Some(s) = STATE.get() {
                    *s.tray.lock().unwrap_or_else(|e| e.into_inner()) = hwnd.0 as isize;
                }
                add_icon(hwnd);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .ok();
    rx
}

/// Takes the icon out of the tray; call on the way out.
pub fn remove() {
    let Some(s) = STATE.get() else { return };
    let hwnd = *s.tray.lock().unwrap_or_else(|e| e.into_inner());
    if hwnd == 0 {
        return;
    }
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(hwnd as *mut _),
        uID: ICON_ID,
        ..Default::default()
    };
    // SAFETY: removes our own icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

unsafe fn make_icon(rgba: &[u8], size: u32) -> HICON {
    // Icons take BGRA rows; the AND mask is unused with an alpha channel.
    let mut bgra = rgba.to_vec();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let mask = vec![0u8; (size * size / 8) as usize];
    // SAFETY: both buffers have the sizes a `size`×`size` 32-bit icon needs.
    unsafe {
        CreateIcon(
            None,
            size as i32,
            size as i32,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        )
        .unwrap_or_default()
    }
}

/// The icon and its tooltip, which names the shortcuts.
fn icon_data(hwnd: HWND, s: &State) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: HICON(s.icon as *mut _),
        ..Default::default()
    };
    let [text, action] = s.shortcuts.keys().map(|k| k.label());
    let tip = format!("Toca\n{text} to type\n{action} to act");
    write_text(&mut data.szTip, &tip);
    data
}

/// Copies `text` into a fixed field. The last place stays zero: the text must end.
fn write_text(field: &mut [u16], text: &str) {
    let room = field.len() - 1;
    for (to, from) in field[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}

unsafe fn add_icon(hwnd: HWND) {
    let Some(s) = STATE.get() else { return };
    // SAFETY: the data describes our own window and icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd, s));
    }
}

/// A shortcut changed: say the new keys in the tooltip.
pub fn refresh_tip() {
    let Some(s) = STATE.get() else { return };
    let hwnd = *s.tray.lock().unwrap_or_else(|e| e.into_inner());
    if hwnd != 0 {
        // SAFETY: as in `add_icon`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &icon_data(HWND(hwnd as *mut _), s));
        }
    }
}

/// Tells the app what was picked.
fn send(s: &State, cmd: TrayCmd) {
    s.shortcuts.remember_front();
    let _ = s.tx.lock().unwrap_or_else(|e| e.into_inner()).send(cmd);
    (s.repaint)();
}

/// Ends Toca, rather than hiding its window.
fn leave(s: &State) {
    QUITTING.store(true, Ordering::SeqCst);
    // SAFETY: a plain message to our own window.
    unsafe {
        let _ = PostMessageW(Some(s.main.raw()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

unsafe fn menu(hwnd: HWND, s: &State) {
    const OPEN: usize = 1;
    const TYPE: usize = 2;
    const COPY: usize = 3;
    const STOP: usize = 4;
    const SETTINGS: usize = 5;
    const QUIT: usize = 6;
    // SAFETY: a popup menu owned and destroyed here.
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, OPEN, w!("Open Toca"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, TYPE, w!("Type a command"));
        let _ = AppendMenuW(m, MF_STRING, COPY, w!("Copy last text"));
        let flying = s.shortcuts.flying.load(Ordering::SeqCst);
        let stop_flags = if flying {
            MF_STRING
        } else {
            MF_STRING | MF_GRAYED
        };
        let _ = AppendMenuW(m, stop_flags, STOP, w!("Stop the command"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, SETTINGS, w!("Settings"));
        let _ = AppendMenuW(m, MF_STRING, QUIT, w!("Quit Toca"));
        let mut pt = Default::default();
        let _ = GetCursorPos(&mut pt);
        // The menu closes on a click elsewhere only if its owner is in front.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        match picked.0 as usize {
            OPEN => send(s, TrayCmd::Open),
            TYPE => send(s, TrayCmd::Type),
            COPY => send(s, TrayCmd::CopyLast),
            SETTINGS => send(s, TrayCmd::Settings),
            STOP => send(s, TrayCmd::Stop),
            QUIT => leave(s),
            _ => {}
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(s) = STATE.get() {
        match msg {
            WM_TRAY => match lp.0 as u32 {
                WM_LBUTTONUP => send(s, TrayCmd::Open),
                // SAFETY: our own window, on its own thread.
                WM_RBUTTONUP => unsafe { menu(hwnd, s) },
                _ => {}
            },
            WM_OPEN => send(s, TrayCmd::Open),
            WM_LEAVE => leave(s),
            // Another resolution, scale or main monitor, or light instead of dark.
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => (s.repaint)(),
            // Explorer restarted: put the icon back.
            m if m == s.taskbar_created && m != 0 => unsafe { add_icon(hwnd) },
            _ => {}
        }
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("Toca");

/// Whether Toca starts with Windows (a value under the per-user Run key).
pub fn autostart() -> bool {
    let mut len = 0u32;
    // SAFETY: a size query on a per-user key.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut len),
        )
        .is_ok()
    }
}

/// Starts Toca with Windows, in the tray, or stops doing that.
pub fn set_autostart(on: bool) -> Result<(), String> {
    // SAFETY: writes or deletes one value under the per-user Run key.
    unsafe {
        if !on {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
            return if r.is_ok() || !autostart() {
                Ok(())
            } else {
                Err(format!("could not remove the start-up entry ({})", r.0))
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let line = format!("\"{}\" --background", exe.display());
        let wide: Vec<u16> = line.encode_utf16().chain(Some(0)).collect();
        let r = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        );
        if r.is_ok() {
            Ok(())
        } else {
            Err(format!("could not add the start-up entry ({})", r.0))
        }
    }
}
