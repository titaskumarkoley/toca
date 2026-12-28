//! The handover: low-level mouse and keyboard hooks that notice the person's own input.
//!
//! While a [`Handover`] is alive, a dedicated thread runs `WH_MOUSE_LL` and `WH_KEYBOARD_LL`
//! hooks. Events Toca injected carry [`crate::INJECTED_TAG`] and are ignored. The person
//! takes the controls back by pressing Esc twice within [`PANIC_WINDOW`]: the panic button.
//! Moving the mouse, clicking or typing does not stop a flight (the person may glance around
//! or nudge the pointer), but every physical press is still noted for approvals.
//!
//! What clicks go through while a flight runs (the bar) can still be moved by hand: see
//! [`Movable`].
//!
//! Low-level hooks are process-global, so only one `Handover` can be active at a time.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use toca_core::{Error, Result};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE,
    WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN,
};

use crate::INJECTED_TAG;

/// Two physical Esc presses this close together take the controls.
pub const PANIC_WINDOW: Duration = Duration::from_millis(800);
const VK_ESCAPE: u32 = 0x1B;

/// What the person did to take the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    Mouse,
    Keyboard,
}

/// Something on the screen that a hand can move although clicks go through it. Only the
/// person's own mouse moves it, never Toca's.
pub trait Movable: Send {
    /// The button went down here. True when that is on it: the press goes nowhere else then.
    fn take(&self, x: i32, y: i32) -> bool;
    /// The hand went this far.
    fn pull(&self, dx: i32, dy: i32);
    fn let_go(&self);
}

thread_local! {
    /// What can be moved, and whether a hand has it. Only the hook thread knows.
    static MOVABLE: RefCell<Option<Box<dyn Movable>>> = const { RefCell::new(None) };
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// Gives the person's own mouse to what can be moved. True when it has used the event up.
fn moves(event: u32, at: POINT) -> bool {
    MOVABLE.with_borrow(|movable| {
        let Some(thing) = movable else { return false };
        match event {
            WM_LBUTTONDOWN => {
                HELD.set(thing.take(at.x, at.y));
                HELD.get()
            }
            WM_LBUTTONUP if HELD.replace(false) => {
                thing.let_go();
                true
            }
            WM_MOUSEMOVE if HELD.get() => {
                // The pointer is still where it was before this movement. The command may move
                // it in between, so only the difference counts.
                let mut from = POINT::default();
                // SAFETY: a read-only query into a local.
                if unsafe { GetCursorPos(&mut from) }.is_ok() {
                    thing.pull(at.x - from.x, at.y - from.y);
                }
                false
            }
            _ => false,
        }
    })
}

/// Keyboard low-level hook flag for events injected from a lower-integrity process.
const LLKHF_LOWER_IL_INJECTED: u32 = 0x02;

/// True for mouse events injected by Toca or by any other process.
fn is_injected_mouse(flags: u32, extra_info: usize) -> bool {
    extra_info == INJECTED_TAG || (flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED)) != 0
}

/// True for keyboard events injected by Toca or by any other process.
fn is_injected_key(flags: u32, extra_info: usize) -> bool {
    extra_info == INJECTED_TAG || (flags & (LLKHF_INJECTED.0 | LLKHF_LOWER_IL_INJECTED)) != 0
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static TAKEN: AtomicU32 = AtomicU32::new(0); // 0 none, 1 mouse, 2 keyboard
static TAKEN_AT_US: AtomicU64 = AtomicU64::new(0);
/// When the person last pressed Esc (µs from `EPOCH`, 0 for none).
static LAST_ESC_US: AtomicU64 = AtomicU64::new(0);
/// Tracks whether Esc is currently held so key autorepeat cannot fake a double-Esc.
static ESC_DOWN: AtomicBool = AtomicBool::new(false);
static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// The newest physical button or key press packed as `(us << 1) | key_bit` (0 for none).
static LAST_PRESS: AtomicU64 = AtomicU64::new(0);
/// Microseconds since the first call, never 0 (0 marks "no anchor").
fn now_us() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1
}

fn take(kind: Takeover) {
    let v = match kind {
        Takeover::Mouse => 1,
        Takeover::Keyboard => 2,
    };
    if TAKEN
        .compare_exchange(0, v, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        TAKEN_AT_US.store(now_us(), Ordering::SeqCst);
    }
}

fn note_press(key: bool) {
    let packed = (now_us() << 1) | u64::from(key);
    LAST_PRESS.store(packed, Ordering::SeqCst);
}

/// The newest physical button or key press seen by the active hooks.
pub(crate) fn last_press() -> Option<crate::PhysicalPress> {
    let packed = LAST_PRESS.load(Ordering::SeqCst);
    let us = packed >> 1;
    if us == 0 || !ACTIVE.load(Ordering::SeqCst) {
        return None;
    }
    let at = *EPOCH.get()? + Duration::from_micros(us - 1);
    let kind = if packed & 1 == 1 {
        crate::PressKind::Key
    } else {
        crate::PressKind::Button
    };
    Some(crate::PhysicalPress::new(at, kind))
}

/// Whether the person has taken the controls since the active handover was armed.
/// `false` when no handover is active.
pub fn taken() -> Option<Takeover> {
    match TAKEN.load(Ordering::SeqCst) {
        1 => Some(Takeover::Mouse),
        2 => Some(Takeover::Keyboard),
        _ => None,
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points at an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if !is_injected_mouse(info.flags, info.dwExtraInfo) {
            let event = wparam.0 as u32;
            if moves(event, info.pt) {
                return LRESULT(1);
            }
            if matches!(
                event,
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
            ) {
                // Not a takeover, but a physical press: it can approve a hold.
                note_press(false);
            }
        }
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points at a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        let up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
        // Stopping is always safe, so the panic Esc ignores only Toca's own keys: remote
        // desktops (Parsec, RDP-like tools), remappers and on-screen keyboards inject too.
        // Approving a hold still needs a truly physical press.
        let ours = info.dwExtraInfo == INJECTED_TAG;
        let physical = !is_injected_key(info.flags.0, info.dwExtraInfo);
        if !ours {
            if up && info.vkCode == VK_ESCAPE {
                ESC_DOWN.store(false, Ordering::SeqCst);
            } else if down {
                if physical {
                    note_press(true);
                }
                if info.vkCode == VK_ESCAPE && !ESC_DOWN.swap(true, Ordering::SeqCst) {
                    let t = now_us();
                    let last = LAST_ESC_US.swap(t, Ordering::SeqCst);
                    if last != 0 && t - last <= PANIC_WINDOW.as_micros() as u64 {
                        take(Takeover::Keyboard);
                    }
                }
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Watches for the person's own input while alive. Drop it to remove the hooks.
pub struct Handover {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Handover {
    /// Installs the hooks on their own thread and clears any earlier takeover. `movable` can be
    /// moved by hand meanwhile.
    pub fn start(movable: Option<Box<dyn Movable>>) -> Result<Self> {
        if ACTIVE.swap(true, Ordering::SeqCst) {
            return Err(Error::Input("a handover monitor is already running".into()));
        }
        TAKEN.store(0, Ordering::SeqCst);
        LAST_ESC_US.store(0, Ordering::SeqCst);
        ESC_DOWN.store(false, Ordering::SeqCst);
        LAST_PRESS.store(0, Ordering::SeqCst);
        let _ = now_us();
        let (tx, rx) = mpsc::channel::<std::result::Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("toca-handover".into())
            .spawn(move || {
                MOVABLE.set(movable);
                // SAFETY: standard hook installation on this thread, which then pumps
                // messages until WM_QUIT so the hook procedures get called.
                unsafe {
                    let module = GetModuleHandleW(None).ok();
                    let hinst = module.map(|m| m.into());
                    let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), hinst, 0);
                    let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0);
                    let (mouse, keyboard) = match (mouse, keyboard) {
                        (Ok(m), Ok(k)) => (m, k),
                        (m, k) => {
                            if let Ok(m) = m {
                                let _ = UnhookWindowsHookEx(m);
                            }
                            if let Ok(k) = k {
                                let _ = UnhookWindowsHookEx(k);
                            }
                            let _ = tx.send(Err("SetWindowsHookExW failed".into()));
                            return;
                        }
                    };
                    let _ = tx.send(Ok(GetCurrentThreadId()));
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let _ = UnhookWindowsHookEx(mouse);
                    let _ = UnhookWindowsHookEx(keyboard);
                }
                // The command is over while a hand still has it.
                if HELD.get() {
                    MOVABLE.with_borrow(|m| m.iter().for_each(|m| m.let_go()));
                }
            })
            .map_err(|e| Error::Input(format!("handover thread: {e}")))?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                ACTIVE.store(false, Ordering::SeqCst);
                Err(Error::Input(e))
            }
            Err(_) => {
                ACTIVE.store(false, Ordering::SeqCst);
                Err(Error::Input("handover thread ended early".into()))
            }
        }
    }

    pub fn taken(&self) -> Option<Takeover> {
        taken()
    }

    /// Forgets a takeover, e.g. after the person approved a hold with the mouse.
    pub fn reset(&self) {
        TAKEN.store(0, Ordering::SeqCst);
        LAST_ESC_US.store(0, Ordering::SeqCst);
        ESC_DOWN.store(false, Ordering::SeqCst);
    }
}

impl Drop for Handover {
    fn drop(&mut self) {
        // SAFETY: posts WM_QUIT to the hook thread's own queue.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        TAKEN.store(0, Ordering::SeqCst);
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
