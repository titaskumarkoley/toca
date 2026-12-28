//! Windows glue: the window's place, look and focus, handing focus back to the app the person
//! was in, moving that app's window, the clock, and the two global shortcuts.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Globalization::{
    DATE_LONGDATE, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOD_NOREPEAT, RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_D,
    VK_ESCAPE, VK_LWIN, VK_SNAPSHOT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, GA_ROOT, GetAncestor, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsZoomed, MB_ICONERROR, MSG,
    MessageBoxW, PostThreadMessageW, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
    SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_HOTKEY,
};

use toca_core::Rect;
use toca_overlay::Screen;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use crate::instant::Put;
use crate::shortcut::Keys;

/// A window handle that can cross threads (HWNDs are plain numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hwnd(pub isize);

impl Hwnd {
    pub(crate) fn raw(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

pub fn hwnd_of(h: &impl HasWindowHandle) -> Hwnd {
    match h.window_handle().map(|w| w.as_raw()) {
        Ok(RawWindowHandle::Win32(w)) => Hwnd(w.hwnd.get()),
        _ => Hwnd(0),
    }
}

/// A cloaked window counts as shown, but the desktop leaves it out: time to paint it before
/// anyone sees it.
pub fn cloak(h: Hwnd, on: bool) {
    let on = BOOL::from(on);
    // SAFETY: an attribute on our own window; the pointer outlives the call.
    unsafe {
        let _ = DwmSetWindowAttribute(
            h.raw(),
            DWMWA_CLOAK,
            (&raw const on).cast(),
            std::mem::size_of_val(&on) as u32,
        );
    }
}

/// Opens a web page in the person's browser. Anything that is not one stays shut.
pub fn open_url(url: &str) {
    if url.starts_with("https://") {
        shell_open(url);
    }
}

/// Begins a mail to `address` in the person's own mail program.
pub fn write_to(address: &str) {
    shell_open(&format!("mailto:{address}"));
}

/// Opens a page of Windows' own settings.
pub fn open_settings(page: &str) {
    shell_open(&format!("ms-settings:{page}"));
}

/// Opens a file or a folder of Toca's own.
pub fn open_path(path: &std::path::Path) {
    if path.exists() {
        shell_open(&path.to_string_lossy());
    }
}

fn shell_open(what: &str) {
    // SAFETY: the strings live for the call.
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(what),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // By its documentation: 32 and below are errors.
    if r.0 as isize <= 32 {
        tracing::warn!("Windows did not open {what}");
    }
}

/// Native Windows 11 look for the frameless window: rounded corners and the DWM shadow.
pub fn style_window(h: Hwnd, border: [u8; 3]) {
    // SAFETY: attributes on our own window; the pointers outlive the calls.
    unsafe {
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            h.raw(),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            std::mem::size_of_val(&round) as u32,
        );
        // A one-pixel frame extension is what gives a borderless window its shadow.
        let m = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 1,
            cyBottomHeight: 0,
        };
        let _ = DwmExtendFrameIntoClientArea(h.raw(), &m);
    }
    set_border(h, border);
}

/// The colour of the one-pixel DWM border (Windows 11).
pub fn set_border(h: Hwnd, [r, g, b]: [u8; 3]) {
    let c = COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16));
    // SAFETY: as above.
    unsafe {
        let _ = DwmSetWindowAttribute(
            h.raw(),
            DWMWA_BORDER_COLOR,
            (&raw const c).cast(),
            std::mem::size_of_val(&c) as u32,
        );
    }
}

pub fn hide(h: Hwnd) {
    // SAFETY: hides our own window.
    unsafe {
        let _ = ShowWindow(h.raw(), SW_HIDE);
    }
}

/// Shows `h` and makes it the foreground window. Windows only lets the process that received
/// the last input do that, so a tagged tap of an unassigned key (ignored by the handover) comes
/// first. Not Alt: Alt would put the app the person is in into menu mode.
pub fn bring_to_front(h: Hwnd) {
    // SAFETY: our own window.
    unsafe {
        let show = if IsIconic(h.raw()).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(h.raw(), show);
        if GetForegroundWindow() != h.raw() {
            allow_focus();
            let _ = SetForegroundWindow(h.raw());
        }
    }
}

/// Lets this process take the foreground next (the bar, to type in it): a tagged tap of an
/// unassigned key makes it the process that received the last input.
pub fn allow_focus() {
    press(&[toca_input::win::VK_UNASSIGNED]);
}

/// Presses these keys together, tagged as Toca's own.
fn press(keys: &[VIRTUAL_KEY]) {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                dwExtraInfo: toca_input::INJECTED_TAG,
                ..Default::default()
            },
        },
    };
    let down = keys.iter().map(|k| key(*k, false));
    let up = keys.iter().rev().map(|k| key(*k, true));
    let events: Vec<INPUT> = down.chain(up).collect();
    // SAFETY: SendInput reads the local events.
    unsafe {
        SendInput(&events, std::mem::size_of::<INPUT>() as i32);
    }
}

/// The monitor with the window that has the keyboard.
pub fn screen_in_use() -> Screen {
    // SAFETY: a read-only query.
    Screen::of_window(unsafe { GetForegroundWindow() }.0 as isize)
}

// ---- what a word is enough for

/// Moves the window that the person is in. May wait for that window, so not on Toca's own thread.
pub fn put(h: Hwnd, to: Put) -> Result<String, String> {
    let h = h.raw();
    let show = |how| {
        // SAFETY: shows a window another way; one that is gone fails.
        let _ = unsafe { ShowWindow(h, how) };
    };
    // SAFETY: a read-only query.
    if !unsafe { IsWindow(Some(h)) }.as_bool() {
        return Err("There is no window in front".into());
    }
    match to {
        Put::Away => show(SW_MINIMIZE),
        Put::Full => show(SW_MAXIMIZE),
        Put::Restored => show(SW_RESTORE),
        Put::Left | Put::Right => {
            // SAFETY: reads and moves a window; every result goes into locals.
            let moved = unsafe {
                if IsZoomed(h).as_bool() || IsIconic(h).as_bool() {
                    show(SW_RESTORE);
                    std::thread::sleep(Duration::from_millis(80));
                }
                // Windows counts the grips round a window as a part of it, though nobody sees
                // them: without them it would stand a few pixels off.
                let (mut all, mut seen) = (RECT::default(), RECT::default());
                let _ = GetWindowRect(h, &mut all);
                if DwmGetWindowAttribute(
                    h,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    (&raw mut seen).cast(),
                    std::mem::size_of::<RECT>() as u32,
                )
                .is_err()
                {
                    seen = all;
                }
                let room = Screen::of_window(h.0 as isize).work;
                let half = room.w / 2;
                let x = if to == Put::Left {
                    room.x
                } else {
                    room.x + room.w - half
                };
                SetWindowPos(
                    h,
                    None,
                    x - (seen.left - all.left),
                    room.y - (seen.top - all.top),
                    half + (seen.left - all.left) + (all.right - seen.right),
                    room.h + (seen.top - all.top) + (all.bottom - seen.bottom),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            if moved.is_err() {
                return Err("Windows did not let Toca move this window".into());
            }
        }
    }
    Ok(String::new())
}

pub fn show_desktop() {
    press(&[VK_LWIN, VK_D]);
}

/// Windows takes the picture and keeps it with the others.
pub fn take_screenshot() {
    press(&[VK_LWIN, VK_SNAPSHOT]);
}

pub fn lock() -> Result<String, String> {
    // SAFETY: no preconditions.
    match unsafe { LockWorkStation() } {
        Ok(()) => Ok(String::new()),
        Err(_) => Err("Windows did not lock the screen".into()),
    }
}

/// The time of day, in seconds.
pub fn seconds_today() -> u32 {
    // SAFETY: no preconditions.
    let t = unsafe { GetLocalTime() };
    u32::from(t.wHour) * 3600 + u32::from(t.wMinute) * 60 + u32::from(t.wSecond)
}

/// The time of day after `secs` more seconds, written the way the person has set it in Windows.
pub fn time_in(secs: u32) -> String {
    let mut buf = [0u16; 64];
    // SAFETY: no preconditions; then Windows writes into a local of the size it is given.
    let n = unsafe {
        let mut t = GetLocalTime();
        let then = (seconds_today() + secs % 86_400) % 86_400;
        t.wHour = (then / 3600) as u16;
        t.wMinute = (then / 60 % 60) as u16;
        t.wSecond = (then % 60) as u16;
        let usual = PCWSTR::null();
        GetTimeFormatEx(usual, TIME_NOSECONDS, Some(&t), usual, Some(&mut buf))
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// The day of the week and the date, written the way the person has set it in Windows.
pub fn today() -> String {
    let write = |how, form| {
        let mut buf = [0u16; 128];
        let usual = PCWSTR::null();
        // SAFETY: Windows writes into a local of the size it is given.
        let n = unsafe { GetDateFormatEx(usual, how, None, form, Some(&mut buf), usual) };
        String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
    };
    let (day, date) = (
        write(ENUM_DATE_FORMATS_FLAGS(0), w!("dddd")),
        write(DATE_LONGDATE, PCWSTR::null()),
    );
    if date.contains(&day) {
        date
    } else {
        format!("{day}, {date}")
    }
}

// ---- Toca's own window

/// Puts the window in the middle of `area`, `w`×`h` physical pixels.
pub fn place(h: Hwnd, area: Rect, (width, height): (i32, i32)) {
    // SAFETY: moves our own window.
    unsafe {
        let _ = SetWindowPos(
            h.raw(),
            None,
            area.x + (area.w - width) / 2,
            area.y + (area.h - height) / 2,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Gives the window another size, in physical pixels; its middle stays where it is.
pub fn resize(h: Hwnd, (width, height): (i32, i32)) {
    let mut r = RECT::default();
    // SAFETY: reads and moves our own window.
    unsafe {
        if GetWindowRect(h.raw(), &mut r).is_err() {
            return;
        }
        let (w, tall) = (r.right - r.left, r.bottom - r.top);
        if (w, tall) != (width, height) {
            place(h, Rect::new(r.left, r.top, w, tall), (width, height));
        }
    }
}

/// A plain Windows message, for when Toca has nothing of its own to say it with.
pub fn alert(text: &str) {
    // SAFETY: the strings live for the call.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("Toca"), MB_ICONERROR);
    }
}

/// What a shortcut is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Talk {
    /// Writes down what is said.
    Text,
    /// Does what is said.
    Action,
}

/// What the shortcut thread saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Down(Talk),
    /// The key came back up after this long.
    Up(Talk, Duration),
    /// Esc, while Toca listens.
    Escape,
}

/// Shared with the shortcut thread.
pub struct Shortcuts {
    /// The keys in use for text and for action, or wanted when another app owns them.
    keys: Mutex<[Keys; 2]>,
    /// Keys to try instead, for the shortcut thread.
    wanted: Mutex<Option<[Keys; 2]>>,
    /// The shortcut thread's id, once it listens.
    thread: AtomicU32,
    /// Which of the two are ours. Another app may own the keys.
    ours: [AtomicBool; 2],
    /// Set after every try to register.
    tried: AtomicBool,
    presses: Mutex<VecDeque<Press>>,
    /// The window the person was last in, to hand focus back.
    previous: AtomicIsize,
    /// A command is running: the tray's menu can stop it.
    pub flying: AtomicBool,
}

/// Nobody holds a key longer than this.
const LONGEST: Duration = Duration::from_secs(31 * 60);
/// Asks the shortcut thread to switch to the wanted keys.
const WM_REKEY: u32 = WM_APP + 9;
/// Asks it to watch for Esc, or to stop that.
const WM_ESCAPE: u32 = WM_APP + 10;

impl Shortcuts {
    pub fn new(keys: [Keys; 2]) -> Self {
        Self {
            keys: Mutex::new(keys),
            wanted: Mutex::new(None),
            thread: AtomicU32::new(0),
            ours: [AtomicBool::new(false), AtomicBool::new(false)],
            tried: AtomicBool::new(false),
            presses: Mutex::new(VecDeque::new()),
            previous: AtomicIsize::new(0),
            flying: AtomicBool::new(false),
        }
    }

    pub fn keys(&self) -> [Keys; 2] {
        *self.keys.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn of(&self, talk: Talk) -> Keys {
        self.keys()[talk as usize]
    }

    /// `false` when another app owns these keys. `None` until it is known.
    pub fn is_ours(&self, talk: Talk) -> Option<bool> {
        self.tried
            .load(Ordering::SeqCst)
            .then(|| self.ours[talk as usize].load(Ordering::SeqCst))
    }

    /// The next thing that was pressed.
    pub fn next(&self) -> Option<Press> {
        self.presses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }

    fn push(&self, p: Press) {
        self.presses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(p);
    }

    /// Notes which window the person is in, unless it is one of Toca's own.
    pub fn remember_front(&self) {
        // SAFETY: read-only queries; a window that is gone has process 0.
        let (front, process) = unsafe {
            let front = GetForegroundWindow();
            let mut process = 0;
            GetWindowThreadProcessId(front, Some(&mut process));
            (front, process)
        };
        if process != 0 && process != std::process::id() {
            self.previous.store(front.0 as isize, Ordering::SeqCst);
        }
    }

    /// The window the person was in last.
    pub fn previous(&self) -> Hwnd {
        Hwnd(self.previous.load(Ordering::SeqCst))
    }

    /// Hands focus back to the window the person was in.
    pub fn give_back_focus(&self) {
        let h = HWND(self.previous.load(Ordering::SeqCst) as *mut _);
        // SAFETY: `IsWindow` guards against a window that closed meanwhile.
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                let _ = SetForegroundWindow(h);
            }
        }
    }

    /// Posts a message to the shortcut thread. `false` while there is none.
    fn post(&self, message: u32, on: bool) -> bool {
        let thread = self.thread.load(Ordering::SeqCst);
        // SAFETY: a plain message to a thread of ours.
        thread != 0
            && unsafe {
                PostThreadMessageW(thread, message, WPARAM(usize::from(on)), LPARAM(0)).is_ok()
            }
    }

    /// Switches to `keys`. When one of them is taken by another app, the old one stays.
    pub fn switch_to(&self, keys: [Keys; 2]) {
        self.tried.store(false, Ordering::SeqCst);
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = Some(keys);
        self.post(WM_REKEY, true);
    }

    /// Whether Esc belongs to Toca, so it can end the listening. Only for as long as it takes.
    pub fn watch_escape(&self, on: bool) {
        self.post(WM_ESCAPE, on);
    }
}

/// Shared with `on_foreground`, which Windows calls on the shortcut thread.
static FOREGROUND: OnceLock<Arc<Shortcuts>> = OnceLock::new();

/// Another app's window came to the front: remember it as the window to hand focus back to.
unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    const OBJID_WINDOW: i32 = 0;
    if object != OBJID_WINDOW || hwnd.0.is_null() {
        return;
    }
    let Some(shared) = FOREGROUND.get() else {
        return;
    };
    // SAFETY: read-only queries on the window Windows just named.
    unsafe {
        let top = GetAncestor(hwnd, GA_ROOT);
        let top = if top.0.is_null() { hwnd } else { top };
        let mut class = [0u16; 64];
        let n = GetClassNameW(top, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        // The taskbar, the desktop and Alt+Tab are on the way to a window, not one.
        if matches!(
            class.as_str(),
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Progman"
                | "WorkerW"
                | "XamlExplorerHostIslandWindow"
                | "ForegroundStaging"
                | "MultitaskingViewFrame"
        ) {
            return;
        }
        shared.previous.store(top.0 as isize, Ordering::SeqCst);
    }
}

const IDS: [i32; 2] = [0x574D, 0x574E];
const ESCAPE_ID: i32 = 0x574F;

/// Registers the keys that are not ours yet, for the calling thread. Two keys that are the same
/// leave the second one out.
fn register(shared: &Shortcuts) {
    let keys = shared.keys();
    for (i, k) in keys.iter().enumerate() {
        // SAFETY: the hotkeys belong to this thread, which pumps its messages; one that is not
        // registered is fine to take back.
        let ours = unsafe {
            let _ = UnregisterHotKey(None, IDS[i]);
            RegisterHotKey(None, IDS[i], k.modifiers(), u32::from(k.vk)).is_ok()
        };
        if !ours {
            tracing::warn!("{} is taken by another app", k.label());
        }
        shared.ours[i].store(ours, Ordering::SeqCst);
    }
    shared.tried.store(true, Ordering::SeqCst);
}

/// Listens for the shortcuts on its own thread.
pub fn spawn_shortcuts(shared: Arc<Shortcuts>, repaint: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("toca-shortcuts".into())
        .spawn(move || {
            shared.thread.store(
                // SAFETY: no arguments, no failure.
                unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
                Ordering::SeqCst,
            );
            register(&shared);
            repaint();
            // Keep `previous` on the last window the person used (clicked, alt-tabbed to), not
            // only the one in front at the last press: a command starts from it.
            let _ = FOREGROUND.set(shared.clone());
            // SAFETY: the hook and the messages belong to this thread; `on_foreground` only
            // reads.
            unsafe {
                let hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    match (msg.message, msg.wParam.0 as i32) {
                        (WM_REKEY, _) => rekey(&shared),
                        (WM_ESCAPE, on) => {
                            let _ = UnregisterHotKey(None, ESCAPE_ID);
                            if on != 0 {
                                let _ = RegisterHotKey(
                                    None,
                                    ESCAPE_ID,
                                    MOD_NOREPEAT,
                                    u32::from(VK_ESCAPE.0),
                                );
                            }
                            continue;
                        }
                        (WM_HOTKEY, ESCAPE_ID) => shared.push(Press::Escape),
                        (WM_HOTKEY, id) if id == IDS[0] => pressed(&shared, Talk::Text, &repaint),
                        (WM_HOTKEY, id) if id == IDS[1] => {
                            pressed(&shared, Talk::Action, &repaint);
                        }
                        _ => continue,
                    }
                    repaint();
                }
                if !hook.is_invalid() {
                    let _ = UnhookWinEvent(hook);
                }
            }
        })
        .ok();
}

/// Changes the registered keys, or keeps the old ones when a new one is taken.
fn rekey(shared: &Shortcuts) {
    let Some(new) = shared
        .wanted
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return;
    };
    let put = |keys: [Keys; 2]| {
        *shared.keys.lock().unwrap_or_else(|e| e.into_inner()) = keys;
        register(shared);
    };
    let old = shared.keys();
    put(new);
    if (0..2).any(|i| new[i] != old[i] && !shared.ours[i].load(Ordering::SeqCst)) {
        put(old);
    }
}

/// A shortcut went down: say so, and watch its key until it comes up. A tap talks hands-free,
/// holding it is push to talk.
fn pressed(shared: &Shortcuts, talk: Talk, repaint: &impl Fn()) {
    shared.remember_front();
    shared.push(Press::Down(talk));
    repaint();
    let down = Instant::now();
    let vk = i32::from(shared.of(talk).vk);
    // SAFETY: reads the state of one key.
    while (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0 && down.elapsed() < LONGEST {
        std::thread::sleep(Duration::from_millis(10));
    }
    shared.push(Press::Up(talk, down.elapsed()));
}
