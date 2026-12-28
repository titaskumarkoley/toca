//! What the bar's window hears: the mouse, the keyboard and Windows itself.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_A, VK_BACK, VK_C,
    VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_INSERT, VK_LEFT, VK_MENU,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP, VK_V, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetCursorPos, IDC_ARROW, IDC_IBEAM, LoadCursorW, SetCursor, WM_CAPTURECHANGED,
    WM_CHAR, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETCURSOR,
    WM_SETFOCUS,
};

use super::{BarEvent, INNER, send_event, with_inner};
use crate::bar::typing::{Edit, Step};
use crate::bar::{Hit, View};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_CLOSE: u32 = 0x0010;
const MA_ACTIVATE: isize = 1;
const MA_NOACTIVATE: isize = 3;

thread_local! {
    /// The first half of a UTF-16 surrogate pair (emoji) waiting for its second half.
    static HIGH_SURROGATE: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

fn down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: read-only key state query.
    unsafe { (GetKeyState(i32::from(key.0)) as u16 & 0x8000) != 0 }
}

/// What a key means here. Letters come as `WM_CHAR` instead.
fn key_event(hwnd: HWND, key: VIRTUAL_KEY) -> Option<BarEvent> {
    // AltGr is Ctrl+Alt: it types letters (ą, ę, ł), it is not a shortcut.
    let ctrl = down(VK_CONTROL) && !down(VK_MENU);
    let shift = down(VK_SHIFT);
    let paste = || {
        let text = read_clipboard_text(hwnd)?;
        Some(BarEvent::Edit(Edit::Insert(text)))
    };
    let go = |step| Some(BarEvent::Edit(Edit::Move(step, shift)));
    let erase = |step| Some(BarEvent::Edit(Edit::Erase(step)));
    match key {
        VK_ESCAPE => Some(BarEvent::Escape),
        VK_RETURN => Some(BarEvent::Submit),
        VK_UP => Some(BarEvent::HistoryUp),
        VK_DOWN => Some(BarEvent::HistoryDown),
        VK_LEFT => go(if ctrl { Step::WordLeft } else { Step::Left }),
        VK_RIGHT => go(if ctrl { Step::WordRight } else { Step::Right }),
        VK_HOME => go(Step::Start),
        VK_END => go(Step::End),
        VK_BACK => erase(if ctrl { Step::WordLeft } else { Step::Left }),
        VK_DELETE if shift => Some(BarEvent::Copy(true)),
        VK_DELETE => erase(if ctrl { Step::WordRight } else { Step::Right }),
        VK_INSERT if shift => paste(),
        VK_INSERT if ctrl => Some(BarEvent::Copy(false)),
        VK_V if ctrl => paste(),
        VK_C if ctrl => Some(BarEvent::Copy(false)),
        VK_X if ctrl => Some(BarEvent::Copy(true)),
        VK_A if ctrl => Some(BarEvent::Edit(Edit::SelectAll)),
        _ => None,
    }
}

/// Plain text from the clipboard (`CF_UNICODETEXT`), on one line, for the typing field.
fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    const MAX_CHARS: usize = 2000;
    // SAFETY: standard OpenClipboard/GlobalLock/GlobalUnlock/CloseClipboard on our hwnd.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let out = (|| {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let mem = windows::Win32::Foundation::HGLOBAL(h.0);
            let byte_len = GlobalSize(mem);
            if byte_len < 2 {
                return None;
            }
            let ptr = GlobalLock(mem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let max_u16 = (byte_len / 2).min(MAX_CHARS + 1);
            let slice = std::slice::from_raw_parts(ptr, max_u16);
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let raw = String::from_utf16_lossy(&slice[..end]);
            let _ = GlobalUnlock(mem);
            let cleaned: String = raw
                .chars()
                .map(|c| {
                    if matches!(c, '\r' | '\n' | '\t') {
                        ' '
                    } else {
                        c
                    }
                })
                .filter(|c| !c.is_control() && !toca_core::is_hidden_format_char(*c))
                .take(MAX_CHARS)
                .collect();
            let trimmed = cleaned.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })();
        let _ = CloseClipboard();
        out
    }
}

/// Where on the screen the mouse is. The window moves with the bar, so its own coordinates are
/// no measure for how far a hand went.
fn on_screen() -> Option<(f32, f32)> {
    let mut at = POINT::default();
    // SAFETY: read-only query into a local.
    unsafe { GetCursorPos(&mut at) }.ok()?;
    Some((at.x as f32, at.y as f32))
}

/// Where in the window the mouse is, in pixels.
fn place(lp: LPARAM) -> (f32, f32) {
    let half = |v: isize| (v & 0xFFFF) as i16 as f32;
    (half(lp.0), half(lp.0 >> 16))
}

pub(super) unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        // Only typing takes the keyboard: every other button leaves the person's window focused.
        WM_MOUSEACTIVATE => {
            let wants_keys = INNER.with(|cell| {
                cell.try_borrow().is_ok_and(|b| {
                    let state = b.as_ref().and_then(|inner| inner.state.as_ref());
                    matches!(state.map(|s| &s.view), Some(View::Type { .. }))
                })
            });
            return LRESULT(if wants_keys {
                MA_ACTIVATE
            } else {
                MA_NOACTIVATE
            });
        }
        // Alt+F4 would destroy the window: treat it as Esc.
        WM_CLOSE => {
            send_event(BarEvent::Escape);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let cursor = INNER.with(|cell| {
                let b = cell.try_borrow().ok()?;
                Some(match b.as_ref()?.pointer.over {
                    Some(Hit::Input) => IDC_IBEAM,
                    _ => IDC_ARROW,
                })
            });
            if let Some(id) = cursor {
                // SAFETY: a standard system cursor.
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, id) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
            }
        }
        WM_MOUSEMOVE => {
            let (x, _) = place(lp);
            with_inner(hwnd, |inner, post| {
                if inner.selecting
                    && let Some(at) = inner.text_at(x)
                {
                    let to = Edit::Move(Step::To(at), true);
                    post.events.push(BarEvent::Edit(to));
                }
                if let (Some(spot), Some((x, y))) = (&mut inner.spot, on_screen())
                    && spot.pull(x, y)
                {
                    inner.hurry();
                }
                if !inner.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: asks for WM_MOUSELEAVE on our own window.
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    inner.tracking_leave = true;
                }
                if inner.update_hover(post) {
                    inner.hurry();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_inner(hwnd, |inner, post| {
                inner.tracking_leave = false;
                if inner.update_hover(post) {
                    inner.hurry();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = place(lp);
            with_inner(hwnd, |inner, post| {
                let s = inner.scale();
                let Some(hit) = inner.hit_at(x / s, y / s) else {
                    return;
                };
                inner.pointer.over = Some(hit);
                inner.pointer.pressed = Some(hit);
                post.capture = Some(true);
                if hit == Hit::Body
                    && let (Some(spot), Some((x, y))) = (&mut inner.spot, on_screen())
                {
                    spot.take(x, y);
                }
                if hit == Hit::Input {
                    post.focus = true;
                    if let Some(at) = inner.text_at(x) {
                        inner.selecting = true;
                        let to = Edit::Move(Step::To(at), down(VK_SHIFT));
                        post.events.push(BarEvent::Edit(to));
                    }
                }
                inner.hurry();
            });
            return LRESULT(0);
        }
        // A button counts when it is let go on: moving off it first takes the press back.
        WM_LBUTTONUP => {
            let (x, y) = place(lp);
            with_inner(hwnd, |inner, post| {
                post.capture = Some(false);
                let selecting = std::mem::take(&mut inner.selecting);
                let s = inner.scale();
                let on = inner.hit_at(x / s, y / s);
                let moved = inner.let_go(post);
                if let Some(hit) = inner.pointer.pressed.take()
                    && !selecting
                    && !moved
                    && on == Some(hit)
                {
                    post.events.push(BarEvent::Click(hit));
                }
                inner.hurry();
            });
            return LRESULT(0);
        }
        // Something else took the mouse: whatever was held is let go of.
        WM_CAPTURECHANGED => {
            with_inner(hwnd, |inner, post| {
                if inner.pointer.pressed.take().is_some() {
                    inner.selecting = false;
                    inner.let_go(post);
                }
            });
            return LRESULT(0);
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            send_event(BarEvent::FocusChanged(msg == WM_SETFOCUS));
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let ev = key_event(hwnd, VIRTUAL_KEY(wp.0 as u16));
            if let Some(e) = ev {
                send_event(e);
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            let unit = wp.0 as u16;
            // Emoji arrive as two WM_CHARs (a surrogate pair): join them.
            let code = if (0xD800..0xDC00).contains(&unit) {
                HIGH_SURROGATE.with(|h| h.set(unit));
                return LRESULT(0);
            } else if (0xDC00..0xE000).contains(&unit) {
                let high = HIGH_SURROGATE.with(|h| h.replace(0));
                if high == 0 {
                    return LRESULT(0);
                }
                0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00)
            } else {
                u32::from(unit)
            };
            // Ctrl+letter arrives as a control character and is dropped; AltGr letters pass.
            if let Some(ch) = char::from_u32(code)
                && !ch.is_control()
            {
                send_event(BarEvent::Edit(Edit::Insert(ch.into())));
                return LRESULT(0);
            }
        }
        _ => {}
    }
    // SAFETY: default window proc for everything else.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
