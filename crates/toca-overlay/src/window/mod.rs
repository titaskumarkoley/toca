//! The bar's window: transparent per pixel, on a thread of its own.
//!
//! `UpdateLayeredWindow` lets clicks through wherever nothing is drawn. This thread owns
//! everything that moves; the app only says what to show ([`BarState`]) and hears what was
//! pressed ([`BarEvent`]).

mod messages;
mod place;

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use toca_core::{Error, Rect, Result};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW,
    HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_QUIT, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::bar::typing::{Edit, text_at};
use crate::bar::{self, Hit, MAX_W, Motion, PAD, Pointer, Stand, Target, View, render};
use crate::layered::{Surface, exclude_from_capture, present};
use crate::mark::COLUMNS;
use crate::pace::{self, Alarm, Refresh};
use crate::screen::Screen;
use crate::tint::Tint;

pub use self::place::Grip;
use self::place::{Spot, WM_LET_GO, WM_PULL, WM_TAKE, Where};

const WM_WAKE: u32 = WM_APP + 10;
/// Leaving the bar this briefly does not count as leaving.
const HOVER_GRACE: Duration = Duration::from_millis(160);

#[derive(Debug, Clone)]
pub enum BarEvent {
    Click(Hit),
    /// A change to the line being typed.
    Edit(Edit),
    /// Copy what is selected; with `true`, take it away too.
    Copy(bool),
    Submit,
    Escape,
    HistoryUp,
    HistoryDown,
    FocusChanged(bool),
    /// The pointer is over the bar (with a short grace when it leaves).
    Hover(bool),
    /// A hand has put it here: see [`BarState::place`].
    Moved((f32, f32), Screen),
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarState {
    pub view: View,
    /// The colours of its light.
    pub tint: Tint,
    pub screen: Screen,
    /// Where on the screen, as parts of the room that is free there: `(0.5, 0.0)` is the middle
    /// of the upper edge.
    pub place: (f32, f32),
    /// False with reduced motion: it fades, and nothing travels.
    pub animate: bool,
    /// Clicks go through it: a command is moving the mouse.
    pub passthrough: bool,
}

enum Cmd {
    Show(Box<BarState>),
    Hide,
    Focus,
}

/// Handle to the bar's thread. Dropping it closes the window.
pub struct Bar {
    tx: Sender<Cmd>,
    events: Receiver<BarEvent>,
    grip: Grip,
    thread: Option<JoinHandle<()>>,
}

impl Bar {
    /// `voice` says how loud each part of what is heard is right now, from low to high. The bar
    /// asks for every picture.
    pub fn start(
        voice: fn() -> [f32; COLUMNS],
        on_event: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<BarEvent>();
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<u32, String>>();
        let notify = Arc::new(on_event);
        let spot = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&spot);
        let thread_handle = std::thread::Builder::new()
            .name("toca-bar".into())
            .spawn(move || run(rx, ev_tx, notify, voice, shared, ready_tx))
            .map_err(|e| Error::Other(format!("bar thread: {e}")))?;
        match ready_rx.recv() {
            Ok(Ok(thread)) => Ok(Self {
                tx,
                events: ev_rx,
                grip: Grip { thread, bar: spot },
                thread: Some(thread_handle),
            }),
            Ok(Err(e)) => Err(Error::Other(e)),
            Err(_) => Err(Error::Other("bar thread ended early".into())),
        }
    }

    pub fn show(&self, state: BarState) {
        self.send(Cmd::Show(Box::new(state)));
    }

    pub fn hide(&self) {
        self.send(Cmd::Hide);
    }

    /// Take the keyboard (typing).
    pub fn focus(&self) {
        self.send(Cmd::Focus);
    }

    pub fn try_recv(&self) -> Option<BarEvent> {
        self.events.try_recv().ok()
    }

    /// The way to move it while clicks go through it.
    pub fn grip(&self) -> Grip {
        self.grip.clone()
    }

    fn send(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_ok() {
            // SAFETY: wakes our own window thread.
            unsafe {
                let _ = PostThreadMessageW(self.grip.thread, WM_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        // SAFETY: asks the bar's thread to leave its message loop.
        unsafe {
            let _ = PostThreadMessageW(self.grip.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Side effects collected while `INNER` is borrowed, run after the borrow ends: synchronous
/// Win32 messages (`WM_SETFOCUS`, …) can then never re-enter a borrowed `RefCell`.
#[derive(Default)]
struct Post {
    events: Vec<BarEvent>,
    show_noactivate: bool,
    hide: bool,
    bump_topmost: bool,
    focus: bool,
    capture: Option<bool>,
}

impl Post {
    fn is_empty(&self) -> bool {
        self.events.is_empty()
            && !self.show_noactivate
            && !self.hide
            && !self.bump_topmost
            && !self.focus
            && self.capture.is_none()
    }
}

fn run_post(
    hwnd: HWND,
    ev_tx: &Sender<BarEvent>,
    notify: &Arc<dyn Fn() + Send + Sync>,
    post: Post,
) {
    // SAFETY: all of these act on our own window, outside any RefCell borrow.
    unsafe {
        if post.hide {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if post.show_noactivate {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        if post.bump_topmost {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        if post.focus {
            let _ = SetForegroundWindow(hwnd);
        }
        match post.capture {
            Some(true) => {
                SetCapture(hwnd);
            }
            Some(false) => {
                let _ = ReleaseCapture();
            }
            None => {}
        }
    }
    if !post.events.is_empty() {
        for ev in post.events {
            let _ = ev_tx.send(ev);
        }
        (notify)();
    }
}

struct Inner {
    hwnd: HWND,
    ev_tx: Sender<BarEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
    surface: Option<Surface>,
    visible: bool,
    state: Option<BarState>,
    /// Where it is. `None` while it is not on the screen.
    spot: Option<Spot>,
    /// The app has let go of it; it is on its way out, or goes once a hand lets go of it too.
    leaving: bool,
    voice: fn() -> [f32; COLUMNS],
    /// Where the bar is, for a [`Grip`].
    grip: Arc<Mutex<Option<Rect>>>,
    targets: Vec<Target>,
    win_x: i32,
    win_y: i32,
    pointer: Pointer,
    tracking_leave: bool,
    hover: bool,
    hover_until: Option<Instant>,
    /// The button went down in the text: moving selects.
    selecting: bool,
    passthrough: bool,
    /// Something moves: pictures come as fast as the monitor shows them.
    moving: bool,
    /// When to draw again; never while nothing moves.
    due: Option<Instant>,
    looked_at: Instant,
    /// The refresh that the last picture was drawn for, on the clock of [`Inner::clock`].
    drawn_at: f64,
    /// What drawing a picture takes, evened out.
    cost: Duration,
    motion: Motion,
    started: Instant,
}

thread_local! {
    static INNER: RefCell<Option<Inner>> = const { RefCell::new(None) };
}

impl Inner {
    fn channel(&self) -> (Sender<BarEvent>, Arc<dyn Fn() + Send + Sync>) {
        (self.ev_tx.clone(), Arc::clone(&self.notify))
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        // Controls win over the bar itself, which is the first target.
        self.targets
            .iter()
            .rev()
            .find(|t| t.contains(x, y))
            .map(|t| t.hit)
    }

    /// The place in the typed text at `x` of the window, in pixels.
    fn text_at(&self, x: f32) -> Option<usize> {
        let st = self.state.as_ref()?;
        let body = self.targets.iter().find(|t| t.hit == Hit::Body)?;
        text_at(&st.view, x / self.scale() - body.rect.0)
    }

    /// Physical pixels in a logical one, where the bar is.
    fn scale(&self) -> f32 {
        self.spot.as_ref().map_or(1.0, |s| s.at.scale())
    }

    /// How large the bar is, in pixels of the screen.
    fn size(&self) -> (f32, f32) {
        let (s, (w, h)) = (self.scale(), self.motion.size());
        (w * s, h * s)
    }

    fn animates(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.animate)
    }

    /// A hand lets go of the bar. True when it had moved it.
    fn let_go(&mut self, post: &mut Post) -> bool {
        let (size, animate) = (self.size(), self.animates());
        let moved = self.spot.as_mut().and_then(|s| s.let_go(size, animate));
        if let Some(to) = moved {
            post.events.push(BarEvent::Moved(to.place, to.screen));
        }
        self.hurry();
        moved.is_some()
    }

    /// Seconds since the window was made.
    fn clock(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Where the pointer is; true when that changes the picture.
    fn update_hover(&mut self, post: &mut Post) -> bool {
        let Some(st) = &self.state else {
            return false;
        };
        let mut pt = POINT::default();
        // SAFETY: read-only cursor query.
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return false;
        }
        let s = self.scale();
        let at = (
            (pt.x - self.win_x) as f32 / s,
            (pt.y - self.win_y) as f32 / s,
        );
        let dragged = self.spot.as_ref().is_some_and(Spot::dragged);
        let hit = if st.passthrough {
            None
        } else if dragged {
            Some(Hit::Body)
        } else {
            self.hit_at(at.0, at.1)
        };
        let changed = hit != self.pointer.over;
        self.pointer.over = hit;
        let now = Instant::now();
        if hit.is_some() {
            self.hover_until = Some(now + HOVER_GRACE);
        }
        let hover = self.hover_until.is_some_and(|t| now < t);
        if hover != self.hover {
            self.hover = hover;
            post.events.push(BarEvent::Hover(hover));
        }
        changed
    }

    fn set_passthrough(&mut self, on: bool) {
        if on == self.passthrough {
            return;
        }
        self.passthrough = on;
        // SAFETY: flips one extended style bit on our own window.
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let bit = WS_EX_TRANSPARENT.0 as isize;
            let next = if on { ex | bit } else { ex & !bit };
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
        }
    }

    /// Draws, and sets when to draw again.
    fn draw(&mut self, bump_topmost: bool, post: &mut Post) {
        self.looked_at = Instant::now();
        let Some(st) = self.state.clone() else {
            self.due = None;
            return;
        };
        let refresh = Refresh::read();
        let begun = refresh.begun(self.looked_at);
        let now = begun
            .saturating_duration_since(self.started)
            .as_secs_f64()
            .max(self.drawn_at);
        // After a rest, or a hold-up, it goes on from where it is and does not leap.
        let dt = match (now - self.drawn_at) as f32 {
            dt if dt > 0.05 => refresh.every.as_secs_f32(),
            dt => dt,
        };
        self.drawn_at = now;
        let Some(spot) = &mut self.spot else { return };
        let mut moving = spot.step(dt);
        let how = (self.leaving && !spot.held(), st.animate);
        moving |= self
            .motion
            .tick(now, dt, &st.view, st.tint, (self.voice)(), how);
        self.motion.keep_width();
        if how.0 && self.motion.gone() {
            self.forget(post);
            return;
        }
        let s = spot.at.scale();
        // The bar moves in a room of its own, which keeps the same place as the bar would.
        let room = (MAX_W * s, bar::room(&st.view, &self.motion) * s);
        let corner = spot.corner(room);
        let (x, y) = (corner.0 - PAD.0 * s, corner.1 - PAD.1 * s);
        let stand = Stand {
            lean: spot.at.place,
            from: spot.at.way_out(),
            part: (x - x.floor(), y - y.floor()),
            lift: spot.lift(),
        };
        if let Some(frame) = render(&st.view, &self.motion, s, self.pointer, &stand) {
            self.win_x = x.floor() as i32;
            self.win_y = y.floor() as i32;
            self.targets = frame.targets;
            let bar = st.passthrough.then(|| self.on_screen(s)).flatten();
            *self.grip.lock().unwrap_or_else(|e| e.into_inner()) = bar;
            let first = !self.visible;
            if present(
                self.hwnd,
                &mut self.surface,
                &frame.pixmap,
                self.win_x,
                self.win_y,
                &mut self.visible,
            ) {
                post.show_noactivate = true;
            }
            post.bump_topmost |= bump_topmost || first;
        }
        self.cost = (self.cost * 7 + self.looked_at.elapsed()) / 8;
        self.moving = moving;
        self.due = if moving {
            let gap = pace::moving(refresh.every, self.cost);
            Some(refresh.after(begun, gap, Instant::now()))
        } else {
            // Only to notice that the pointer has gone.
            self.hover.then(|| self.looked_at + HOVER_GRACE)
        };
    }

    /// Where on the screen the bar is.
    fn on_screen(&self, s: f32) -> Option<Rect> {
        let (x, y, w, h) = self.targets.first()?.rect;
        let px = |v: f32| (v * s).round() as i32;
        Some(Rect::new(
            self.win_x + px(x),
            self.win_y + px(y),
            px(w),
            px(h),
        ))
    }

    /// Nothing is on the screen any more: lets go of the picture too.
    fn forget(&mut self, post: &mut Post) {
        self.state = None;
        self.spot = None;
        *self.grip.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.leaving = false;
        self.targets.clear();
        self.pointer = Pointer::default();
        self.motion = Motion::default();
        self.surface = None;
        self.moving = false;
        self.due = None;
        self.hover_until = None;
        self.set_passthrough(false);
        if std::mem::take(&mut self.hover) {
            post.events.push(BarEvent::Hover(false));
        }
        if std::mem::take(&mut self.visible) {
            post.hide = true;
        }
    }

    /// Something changed: draw at once, unless the next picture is about to come anyway.
    fn hurry(&mut self) {
        if !self.moving {
            self.moving = true;
            self.due = Some(Instant::now());
        }
    }

    /// What a hand does to the bar while clicks go through it (see [`Grip`]).
    fn feel(&mut self, message: u32, x: f32, y: f32, post: &mut Post) {
        let Some(spot) = &mut self.spot else { return };
        match message {
            WM_TAKE => spot.take(x, y),
            WM_PULL => {
                if spot.pull_by(x, y) {
                    self.hurry();
                }
            }
            _ => {
                self.let_go(post);
            }
        }
    }

    /// The time has come to look: where the pointer is, and what has moved.
    fn look(&mut self, post: &mut Post) {
        self.update_hover(post);
        self.draw(false, post);
    }
}

/// Runs `f` on the borrowed state, then its side effects after the borrow ends.
fn with_inner(hwnd: HWND, f: impl FnOnce(&mut Inner, &mut Post)) {
    let out = INNER.with(|cell| {
        let Ok(mut b) = cell.try_borrow_mut() else {
            return None;
        };
        let inner = b.as_mut()?;
        let mut post = Post::default();
        f(inner, &mut post);
        (!post.is_empty()).then(|| (inner.channel(), post))
    });
    if let Some(((ev_tx, notify), post)) = out {
        run_post(hwnd, &ev_tx, &notify, post);
    }
}

fn send_event(ev: BarEvent) {
    let ch = INNER.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|b| Some(b.as_ref()?.channel()))
    });
    if let Some((ev_tx, notify)) = ch {
        let _ = ev_tx.send(ev);
        (notify)();
    }
}

fn run(
    rx: Receiver<Cmd>,
    ev_tx: Sender<BarEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
    voice: fn() -> [f32; COLUMNS],
    grip: Arc<Mutex<Option<Rect>>>,
    ready: Sender<std::result::Result<u32, String>>,
) {
    // SAFETY: creates one layered popup window and runs its message loop on this thread.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            let _ = ready.send(Err("GetModuleHandleW failed".into()));
            return;
        };
        let class = w!("Toca.Bar");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(messages::wndproc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Toca"),
            WS_POPUP,
            0,
            0,
            120,
            120,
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
        INNER.with(|cell| {
            *cell.borrow_mut() = Some(Inner {
                hwnd,
                ev_tx,
                notify,
                surface: None,
                visible: false,
                state: None,
                spot: None,
                leaving: false,
                voice,
                grip,
                targets: Vec::new(),
                win_x: 0,
                win_y: 0,
                pointer: Pointer::default(),
                tracking_leave: false,
                hover: false,
                hover_until: None,
                selecting: false,
                passthrough: false,
                moving: false,
                due: None,
                looked_at: Instant::now(),
                drawn_at: 0.0,
                cost: Duration::ZERO,
                motion: Motion::default(),
                started: Instant::now(),
            });
        });
        let _ = ready.send(Ok(GetCurrentThreadId()));

        pace::come_first();
        let alarm = Alarm::new();
        let mut msg = MSG::default();
        'run: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_QUIT => break 'run,
                    WM_WAKE => hear(hwnd, &rx),
                    WM_TAKE | WM_PULL | WM_LET_GO => {
                        let (x, y) = (msg.wParam.0 as isize as f32, msg.lParam.0 as f32);
                        with_inner(hwnd, |inner, post| inner.feel(msg.message, x, y, post));
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            let due = INNER.with(|cell| cell.borrow().as_ref().and_then(|inner| inner.due));
            if due.is_some_and(|at| at <= Instant::now()) {
                with_inner(hwnd, Inner::look);
            } else {
                alarm.wait(due);
            }
        }
        INNER.with(|cell| {
            drop(cell.borrow_mut().take());
        });
        let _ = DestroyWindow(hwnd);
    }
}

/// What the app asked for since the last time: only the newest state counts.
fn hear(hwnd: HWND, rx: &Receiver<Cmd>) {
    let mut last = None;
    let mut focus = false;
    while let Ok(c) = rx.try_recv() {
        match c {
            Cmd::Focus => focus = true,
            other => last = Some(other),
        }
    }
    with_inner(hwnd, |inner, post| {
        match last {
            Some(Cmd::Hide) if inner.state.is_some() && !inner.leaving => {
                inner.leaving = true;
                inner.pointer = Pointer::default();
                inner.hurry();
            }
            Some(Cmd::Show(st)) if inner.leaving || inner.state.as_ref() != Some(&*st) => {
                inner.leaving = false;
                let before = inner.state.take().map(|s| s.view);
                let other = before
                    .as_ref()
                    .is_none_or(|p| std::mem::discriminant(p) != std::mem::discriminant(&st.view));
                inner.set_passthrough(st.passthrough);
                let to = Where {
                    place: st.place,
                    screen: st.screen,
                };
                let size = inner.size();
                match &mut inner.spot {
                    Some(spot) => spot.ask(to, size, st.animate),
                    None => inner.spot = Some(Spot::new(to)),
                }
                let now = inner.clock();
                inner.motion.observe(now, before.as_ref(), &st.view);
                inner.state = Some(*st);
                if other {
                    // The targets of another view are not where the pointer thinks.
                    inner.pointer = Pointer::default();
                    inner.targets.clear();
                }
                // While it moves, the next picture is a few milliseconds away and shows this
                // too: one more in between would only break the rhythm.
                if other || !inner.visible || !inner.moving {
                    inner.draw(other, post);
                }
            }
            _ => {}
        }
        if focus && inner.state.is_some() {
            inner.draw(true, post);
            post.focus = true;
        }
    });
}
