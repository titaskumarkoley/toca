//! Where the bar stands, and how a hand moves it. It follows the pointer as long as it is held;
//! let go, it glides on, and stops where it was going to or at an edge or a middle close by.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use toca_core::{Point, Rect};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

use crate::screen::Screen;
use crate::spring::{Feel, Spring};

/// The room between the bar and the edges of the screen, in logical pixels.
const EDGE: f32 = 12.0;
/// A press that moves less than this is a click.
const STILL: f32 = 4.0;
/// Edges and middles catch the bar from this close.
const MAGNET: f32 = 26.0;
/// How long it glides on at the speed it was let go with, in seconds, and the speed below which
/// it does not.
const GLIDE: f32 = 0.18;
const SLOW: f32 = 160.0;
/// The speed is taken from the last movements.
const TRAIL: Duration = Duration::from_millis(90);
const REST: Duration = Duration::from_millis(60);
const PUT: Feel = (0.40, 1.0);
const THROWN: Feel = (0.46, 0.84);
const LIFT: Feel = (0.24, 1.0);

/// A place on a monitor, as parts of the room that is free there: `(0.5, 0.0)` is the middle of
/// the upper edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Where {
    pub place: (f32, f32),
    pub screen: Screen,
}

impl Where {
    pub fn scale(&self) -> f32 {
        self.screen.scale.max(0.5)
    }

    /// The upper left corner of something `size` pixels large that stands here.
    pub fn corner(&self, size: (f32, f32)) -> (f32, f32) {
        let (work, m) = (self.screen.work, EDGE * self.scale());
        let along = |from: i32, room: i32, size: f32, part: f32| {
            from as f32 + m + part * (room as f32 - 2.0 * m - size).max(0.0)
        };
        (
            along(work.x, work.w, size.0, self.place.0),
            along(work.y, work.h, size.1, self.place.1),
        )
    }

    /// The way to the nearest edge. The bar comes from there and leaves that way.
    pub fn way_out(&self) -> (f32, f32) {
        let ((x, y), work) = (self.place, self.screen.work);
        let away = |part: f32, room: i32| part.min(1.0 - part) * room as f32;
        let step = |part: f32| if part <= 0.5 { -1.0 } else { 1.0 };
        if away(y, work.h) <= away(x, work.w) {
            (0.0, step(y))
        } else {
            (step(x), 0.0)
        }
    }

    /// Where something comes to rest that is let go of at `corner` with this `speed`.
    fn landing(screen: Screen, size: (f32, f32), corner: (f32, f32), speed: (f32, f32)) -> Self {
        let s = screen.scale.max(0.5);
        let m = EDGE * s;
        let along = |from: i32, room: i32, size: f32, at: f32, speed: f32| {
            let free = room as f32 - 2.0 * m - size;
            if free < 1.0 {
                return 0.5;
            }
            let on = if speed.abs() < SLOW * s {
                0.0
            } else {
                speed * GLIDE
            };
            let to = at + on - from as f32 - m;
            let near = |goal: f32| (to - goal).abs() < MAGNET * s;
            if to < MAGNET * s {
                0.0
            } else if to > free - MAGNET * s {
                1.0
            } else if near(free / 2.0) {
                0.5
            } else {
                to / free
            }
        };
        let work = screen.work;
        Self {
            place: (
                along(work.x, work.w, size.0, corner.0, speed.0),
                along(work.y, work.h, size.1, corner.1, speed.1),
            ),
            screen,
        }
    }
}

/// A hand on the bar.
struct Hold {
    /// Where the pointer took it, and how far the bar was from its place then.
    from: (f32, f32),
    off: (f32, f32),
    /// Where the pointer is.
    at: (f32, f32),
    moves: bool,
    trail: VecDeque<(Instant, (f32, f32))>,
}

/// The bar's place, and how far it is from there right now, in pixels of the screen.
pub(super) struct Spot {
    pub at: Where,
    /// What the app asked for last. A hand may have moved the bar since.
    asked: Where,
    off: (Spring, Spring),
    feel: Feel,
    lift: Spring,
    hold: Option<Hold>,
}

impl Spot {
    pub fn new(at: Where) -> Self {
        Self {
            at,
            asked: at,
            off: (Spring::default(), Spring::default()),
            feel: PUT,
            lift: Spring::default(),
            hold: None,
        }
    }

    /// The app wants it here. When that is new, the bar glides there; `size` is how large it is.
    pub fn ask(&mut self, to: Where, size: (f32, f32), animate: bool) {
        if to == self.asked {
            return;
        }
        self.asked = to;
        if self.hold.is_some() || to == self.at {
            return;
        }
        let now = self.corner(size);
        let glides = animate && to.screen == self.at.screen;
        self.at = to;
        let rest = to.corner(size);
        self.feel = PUT;
        self.off = if glides {
            (Spring::at(now.0 - rest.0), Spring::at(now.1 - rest.1))
        } else {
            (Spring::default(), Spring::default())
        };
    }

    /// The upper left corner of the bar on the screen.
    pub fn corner(&self, size: (f32, f32)) -> (f32, f32) {
        let rest = self.at.corner(size);
        (rest.0 + self.off.0.x, rest.1 + self.off.1.x)
    }

    pub fn lift(&self) -> f32 {
        self.lift.x.clamp(0.0, 1.0)
    }

    pub fn held(&self) -> bool {
        self.hold.is_some()
    }

    /// Someone moves it, not only presses it.
    pub fn dragged(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.moves)
    }

    pub fn take(&mut self, x: f32, y: f32) {
        self.hold = Some(Hold {
            from: (x, y),
            off: (self.off.0.x, self.off.1.x),
            at: (x, y),
            moves: false,
            trail: VecDeque::new(),
        });
    }

    /// The pointer is here now. True when the bar goes with it.
    pub fn pull(&mut self, x: f32, y: f32) -> bool {
        let still = STILL * self.at.scale();
        let Some(h) = &mut self.hold else {
            return false;
        };
        h.at = (x, y);
        if !h.moves {
            if (x - h.from.0).hypot(y - h.from.1) < still {
                return false;
            }
            // From here on, so it does not jump by what was a click until now.
            h.moves = true;
            h.from = (x, y);
            h.off = (self.off.0.x, self.off.1.x);
        }
        let now = Instant::now();
        h.trail.push_back((now, (x, y)));
        while h.trail.front().is_some_and(|(at, _)| now - *at > TRAIL) {
            h.trail.pop_front();
        }
        self.off = (
            Spring::at(h.off.0 + x - h.from.0),
            Spring::at(h.off.1 + y - h.from.1),
        );
        true
    }

    /// The same, for a hand that only says how far it went.
    pub fn pull_by(&mut self, dx: f32, dy: f32) -> bool {
        let at = self.hold.as_ref().map(|h| h.at);
        at.is_some_and(|(x, y)| self.pull(x + dx, y + dy))
    }

    /// Lets go. Returns the new place when the bar was moved.
    pub fn let_go(&mut self, size: (f32, f32), animate: bool) -> Option<Where> {
        let h = self.hold.take().filter(|h| h.moves)?;
        let speed = match (h.trail.front(), h.trail.back()) {
            (Some((t0, a)), Some((t1, b))) if t1.elapsed() < REST && t1 > t0 => {
                let secs = (*t1 - *t0).as_secs_f32().max(0.008);
                ((b.0 - a.0) / secs, (b.1 - a.1) / secs)
            }
            _ => (0.0, 0.0),
        };
        let now = self.corner(size);
        let screen = Screen::at(h.at.0 as i32, h.at.1 as i32);
        self.at = Where::landing(screen, size, now, speed);
        if animate {
            let rest = self.at.corner(size);
            let spring = |x, v| Spring { x, v };
            self.off = (
                spring(now.0 - rest.0, speed.0),
                spring(now.1 - rest.1, speed.1),
            );
            let thrown = speed.0.hypot(speed.1) > SLOW * self.at.scale();
            self.feel = if thrown { THROWN } else { PUT };
        } else {
            self.off = (Spring::default(), Spring::default());
        }
        Some(self.at)
    }

    /// Goes on for `dt` seconds; true while it moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let dragged = self.dragged();
        let mut moving = self
            .lift
            .step(f32::from(u8::from(dragged)), dt, LIFT, 0.004);
        if !dragged {
            moving |= self.off.0.step(0.0, dt, self.feel, 0.05);
            moving |= self.off.1.step(0.0, dt, self.feel, 0.05);
        }
        moving || dragged
    }
}

pub(super) const WM_TAKE: u32 = WM_APP + 11;
pub(super) const WM_PULL: u32 = WM_APP + 12;
pub(super) const WM_LET_GO: u32 = WM_APP + 13;

/// Moves the bar while clicks go through it. Whoever watches the real mouse then says what a
/// hand does.
#[derive(Clone)]
pub struct Grip {
    pub(super) thread: u32,
    /// Where on the screen the bar is, while clicks go through it.
    pub(super) bar: Arc<Mutex<Option<Rect>>>,
}

impl Grip {
    /// The button went down here. True when that is on the bar: the press belongs to it.
    pub fn take(&self, x: i32, y: i32) -> bool {
        let bar = *self.bar.lock().unwrap_or_else(|e| e.into_inner());
        bar.is_some_and(|b| b.contains(Point::new(x, y))) && self.post(WM_TAKE, x, y)
    }

    pub fn pull(&self, dx: i32, dy: i32) {
        self.post(WM_PULL, dx, dy);
    }

    pub fn let_go(&self) {
        self.post(WM_LET_GO, 0, 0);
    }

    fn post(&self, message: u32, x: i32, y: i32) -> bool {
        let (x, y) = (WPARAM(x as isize as usize), LPARAM(y as isize));
        // SAFETY: a plain message to the bar's own thread.
        unsafe { PostThreadMessageW(self.thread, message, x, y).is_ok() }
    }
}
