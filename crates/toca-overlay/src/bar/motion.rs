//! How the bar moves. Sizes and places run on springs; the mark is five columns with springs of
//! their own, which are its pieces, the bars of a voice and a tick in turn.

use super::canvas::smooth;
use super::parts::{Shape, WORDS, shape};
use super::{LINE, MAX_W, View};
use crate::mark::{COLUMNS, Pose, spots};
use crate::spring::{Feel, Spring};
use crate::tint::Tint;

/// Sizes and places, coming and going, colours.
const MOVE: Feel = (0.36, 1.0);
const SHOW: Feel = (0.30, 1.0);
const LEAVE: Feel = (0.24, 1.0);
const COLOUR: Feel = (0.36, 1.0);
/// The mark opens to bars, and folds back.
const OPEN: Feel = (0.36, 0.80);
const FOLD: Feel = (0.34, 0.90);
const TICK: Feel = (0.38, 0.82);
/// The pieces lock into each other when it arrives.
const LOCK: Feel = (0.42, 0.84);
/// The bar grows with the words, and later they run through it. Slower than the time between
/// two guesses, so one movement flows into the next.
const FLOW: Feel = (0.72, 1.0);
/// A bar follows the voice up quickly, and comes down as if it had weight.
const RISE: Feel = (0.17, 1.0);
const FALL: Feel = (0.38, 1.0);
/// The light breathes: it covers too much of the screen to flicker with every syllable.
const SWELL: Feel = (0.28, 1.0);
const CALM: Feel = (0.75, 1.0);
/// The light after a tick.
const FLASH: Feel = (0.70, 1.0);
/// One view leaves before the next comes in, so their words never lie on each other.
const FADE_OUT: f32 = 0.10;
const FADE_IN: f32 = 0.20;
const WORD_IN: f32 = 0.24;
/// Words that were guessed together come in one after the other: this long apart, and all of
/// them before the next guess.
const APART: f64 = 0.13;
const TOGETHER: f64 = 0.50;
const STEP: f32 = 0.34;
/// From one column to the next: when the mark opens or folds, and when it bends to a tick.
const STAGGER: f32 = 0.018;
const BEND: f32 = 0.024;
/// The light runs along the T once in this time.
const RUN: f32 = 1.35;
const MIDDLE: usize = COLUMNS / 2;

/// A word of what you say, where it stands on its line and since when.
pub(super) struct Word {
    pub text: String,
    pub x: f32,
    pub w: f32,
    since: f64,
}

#[derive(Clone, Copy, Default)]
struct Column {
    open: Spring,
    tick: Spring,
    level: Spring,
    slide: Spring,
}

#[derive(Default)]
pub struct Motion {
    /// The time of the last call, in seconds. Whoever draws keeps the clock.
    now: f64,
    started: bool,
    animate: bool,
    shown: Spring,
    w: Spring,
    h: Spring,
    mark_x: Spring,
    mark_y: Spring,
    mark_w: Spring,
    lead: Spring,
    /// The tag before the words, coming in.
    tag: Spring,
    /// The light, how bright, and in which colours.
    glow: Spring,
    tint: Option<Tint>,
    columns: [Column; COLUMNS],
    /// The mark opens (or folds), since when.
    open: bool,
    open_since: f64,
    ticked: bool,
    tick_since: f64,
    flash: Spring,
    loud: Spring,
    busy: Spring,
    /// How far the running light is on its way, 0 to 1.
    run: f32,
    since: f64,
    ghost: Option<(View, f64)>,
    pub(super) words: Vec<Word>,
    scroll: Spring,
    /// While you talk the bar only grows.
    widest: f32,
    step: String,
    step_before: String,
    step_since: f64,
}

impl Motion {
    /// A new state has come: notes what is new in it.
    pub fn observe(&mut self, now: f64, before: Option<&View>, view: &View) {
        let other =
            before.is_none_or(|b| std::mem::discriminant(b) != std::mem::discriminant(view));
        if other {
            self.ghost = before.map(|b| (b.clone(), now));
            self.since = now;
        }
        // Otherwise they stay for the ghost, until it has gone.
        if let View::Listen { words, .. } = view {
            self.hear(now, words);
        }
        if !view.listening() {
            self.widest = 0.0;
        }
        if let View::Work { step, .. } = view {
            if *step != self.step {
                self.step_before = std::mem::replace(&mut self.step, step.clone());
                self.step_since = now;
            }
        } else {
            self.step.clear();
            self.step_before.clear();
        }
        if view.listening() != self.open {
            self.open = !self.open;
            self.open_since = now;
        }
        if view.ticked() != self.ticked {
            self.ticked = !self.ticked;
            self.tick_since = now;
            if self.ticked {
                self.flash = Spring::at(1.0);
            }
        }
    }

    /// Every guess reads all of it again. A word that it reads differently changes where it
    /// stands; only new ones fade in, or the end of the line would blink.
    fn hear(&mut self, now: f64, words: &str) {
        let face = WORDS();
        let space = face.width(" ");
        let new: Vec<&str> = words.split_whitespace().collect();
        self.words.truncate(new.len());
        let more = new.len() - self.words.len();
        let apart = APART.min(TOGETHER / more.max(1) as f64);
        let mut since = self.words.last().map_or(now, |w| now.max(w.since + apart));
        let mut x = 0.0;
        for (i, word) in new.into_iter().enumerate() {
            match self.words.get_mut(i) {
                Some(old) if old.text == word => {}
                Some(old) => {
                    old.w = face.width(word);
                    old.text = word.to_string();
                }
                None => {
                    self.words.push(Word {
                        text: word.to_string(),
                        x,
                        w: face.width(word),
                        since,
                    });
                    since += apart;
                }
            }
            self.words[i].x = x;
            x += self.words[i].w + space;
        }
    }

    /// Where the words that have come in so far end.
    pub(super) fn said(&self) -> f32 {
        let last = self.words.iter().rfind(|w| w.since <= self.now);
        last.map_or(0.0, |w| w.x + w.w)
    }

    /// Goes on to `now`, by `dt` seconds; true while anything still moves. `voice` is how loud
    /// each part of what is heard is, from low to high; `leaving` takes the bar away.
    pub fn tick(
        &mut self,
        now: f64,
        dt: f32,
        view: &View,
        tint: Tint,
        voice: [f32; COLUMNS],
        (leaving, animate): (bool, bool),
    ) -> bool {
        self.now = now;
        self.animate = animate;
        let mut to = shape(view, self);
        if leaving && to.h <= LINE + 10.0 {
            // A line closes round its mark on the way out.
            to.w = to.w.min(LINE.max(self.w.x * 0.60));
        }
        if !self.started {
            self.start(view, &to);
        }
        let (goal, feel) = if leaving { (0.0, LEAVE) } else { (1.0, SHOW) };
        let mut moving = self.shown.step(goal, dt, feel, 0.004);
        let over = match view {
            View::Listen { .. } => (self.said() - (to.w - to.lead - to.after)).max(0.0),
            _ => self.scroll.x,
        };
        if animate {
            let talks = view.listening() && !self.words.is_empty();
            let width = if talks { FLOW } else { MOVE };
            for (spring, target, feel) in [
                (&mut self.w, to.w, width),
                (&mut self.h, to.h, MOVE),
                (&mut self.mark_x, to.mark.0, MOVE),
                (&mut self.mark_y, to.mark.1, MOVE),
                (&mut self.mark_w, to.mark_w, MOVE),
                (&mut self.lead, to.lead, MOVE),
                (&mut self.scroll, over, FLOW),
            ] {
                moving |= spring.step(target, dt, feel, 0.03);
            }
        } else {
            self.jump(&to);
            self.scroll = Spring::at(over);
        }
        let one = |on: bool| f32::from(u8::from(on));
        let tagged = one(matches!(view, View::Listen { tag, .. } if !tag.is_empty()));
        if animate {
            // In step with the words, which make room for it.
            moving |= self.tag.step(tagged, dt, MOVE, 0.001);
        } else {
            self.tag = Spring::at(tagged);
        }
        moving |= self.glow.step(view.glow(), dt, COLOUR, 0.004);
        moving |= self.busy.step(one(view.busy()), dt, COLOUR, 0.004);
        moving |= self.flash.step(0.0, dt, FLASH, 0.004);
        moving |= self.blend(tint, dt);

        self.run = if self.busy.x > 0.02 {
            (self.run + dt / RUN).fract()
        } else {
            0.0
        };
        moving |= self.move_columns(view, voice, dt);

        if self
            .ghost
            .as_ref()
            .is_some_and(|(_, at)| self.age(*at) > FADE_OUT)
        {
            self.ghost = None;
            if !matches!(view, View::Listen { .. }) {
                self.words.clear();
                self.scroll = Spring::default();
            }
        }
        moving
            || self.ghost.is_some()
            || self.age(self.since) < FADE_OUT + FADE_IN
            || self
                .words
                .last()
                .is_some_and(|w| self.age(w.since) < WORD_IN)
            || self.age(self.step_since) < STEP
            || view.listening()
            || view.busy()
    }

    /// The first moment: a small circle with the mark, its pieces apart.
    fn start(&mut self, view: &View, to: &Shape) {
        self.started = true;
        self.jump(to);
        let tagged = matches!(view, View::Listen { tag, .. } if !tag.is_empty());
        self.tag = Spring::at(f32::from(u8::from(tagged)));
        self.w.x = to.w.min(LINE);
        self.glow.x = view.glow() * 0.3;
        if self.animate && !view.listening() {
            for (i, column) in self.columns.iter_mut().enumerate() {
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                column.slide.x = side * (0.9 + 0.25 * i.abs_diff(MIDDLE) as f32);
            }
        }
    }

    /// One colour flows into the next.
    fn blend(&mut self, to: Tint, dt: f32) -> bool {
        let now = match self.tint {
            Some(t) if t != to => t.towards(&to, 1.0 - (-9.0 * dt).exp()),
            _ => to,
        };
        let away = (0..3)
            .flat_map(|i| (0..3).map(move |j| (i, j)))
            .map(|(i, j)| (now.0[i][j] - to.0[i][j]).abs())
            .fold(0.0, f32::max);
        self.tint = Some(if away < 0.004 { to } else { now });
        away >= 0.004
    }

    fn move_columns(&mut self, view: &View, voice: [f32; COLUMNS], dt: f32) -> bool {
        let one = |on: bool| f32::from(u8::from(on));
        let listening = view.listening();
        let loud = voice.into_iter().fold(0.0, f32::max) * one(listening);
        let feel = if loud > self.loud.x { SWELL } else { CALM };
        let mut moving = self.loud.step(loud, dt, feel, 0.003);
        // The lowest voices move the middle, the highest the ends.
        let own = [voice[3], voice[1], voice[0], voice[2], voice[4]];
        let (t, open_for, bent_for) = (
            self.now as f32,
            self.age(self.open_since),
            self.age(self.tick_since),
        );
        for (i, c) in self.columns.iter_mut().enumerate() {
            let out = i.abs_diff(MIDDLE);
            let level = if listening {
                // Calm water when nobody speaks: a slow wave from the middle outwards.
                let calm = if self.animate {
                    0.045 + 0.045 * (t * 2.6 - out as f32 * 0.9).sin()
                } else {
                    0.04
                };
                let said = 0.58 * own[i] + 0.42 * loud * (1.0 - 0.16 * out as f32);
                calm + said * (1.0 - calm)
            } else {
                0.0
            };
            let feel = if level > c.level.x { RISE } else { FALL };
            moving |= c.level.step(level, dt, feel, 0.002);
            if !self.animate {
                c.open = Spring::at(one(self.open));
                c.tick = Spring::at(one(self.ticked));
                c.slide = Spring::default();
                continue;
            }
            // It opens from the middle outwards, folds from the ends inwards, and a tick is
            // written from left to right.
            let (wait, feel) = if self.open {
                (out, OPEN)
            } else {
                (MIDDLE - out, FOLD)
            };
            if open_for < wait as f32 * STAGGER {
                moving = true;
            } else {
                moving |= c.open.step(one(self.open), dt, feel, 0.003);
            }
            if bent_for < i as f32 * BEND {
                moving = true;
            } else {
                moving |= c.tick.step(one(self.ticked), dt, TICK, 0.003);
            }
            moving |= c.slide.step(0.0, dt, LOCK, 0.004);
        }
        moving
    }

    fn jump(&mut self, to: &Shape) {
        self.w = Spring::at(to.w);
        self.h = Spring::at(to.h);
        self.mark_x = Spring::at(to.mark.0);
        self.mark_y = Spring::at(to.mark.1);
        self.mark_w = Spring::at(to.mark_w);
        self.lead = Spring::at(to.lead);
    }

    fn age(&self, since: f64) -> f32 {
        (self.now - since) as f32
    }

    /// It has left the screen.
    pub fn gone(&self) -> bool {
        self.shown.x <= 0.004
    }

    pub(super) fn shown(&self) -> f32 {
        self.shown.x.clamp(0.0, 1.0)
    }

    /// How far it still is from its place, coming or going.
    pub(super) fn far(&self) -> f32 {
        if self.animate {
            (1.0 - self.shown()) * 14.0
        } else {
            0.0
        }
    }

    pub fn size(&self) -> (f32, f32) {
        (self.w.x.clamp(LINE * 0.8, MAX_W), self.h.x.max(LINE * 0.8))
    }

    pub(super) fn mark(&self) -> (f32, f32) {
        (self.mark_x.x, self.mark_y.x)
    }

    pub(super) fn mark_width(&self) -> f32 {
        self.mark_w.x
    }

    pub(super) fn lead(&self) -> f32 {
        self.lead.x
    }

    pub(super) fn tag(&self) -> f32 {
        self.tag.x.clamp(0.0, 1.0)
    }

    pub(super) fn tint(&self) -> Tint {
        self.tint.unwrap_or(crate::tint::MOON)
    }

    /// How bright the light under the bar is: with the voice, and with the light that runs
    /// along the T.
    pub(super) fn light(&self) -> f32 {
        let runs = 0.70 + 0.34 * bell((self.along() - 0.55) / 0.42);
        let busy = self.busy.x.clamp(0.0, 1.0);
        let calm = 0.60 + 0.40 * self.loud();
        let base = if self.open { calm } else { 0.72 };
        self.glow.x.max(0.0) * (base + (runs - base) * busy) + 0.30 * self.flash.x
    }

    pub(super) fn loud(&self) -> f32 {
        self.loud.x.clamp(0.0, 1.0)
    }

    pub(super) fn scroll(&self) -> f32 {
        self.scroll.x.max(0.0)
    }

    pub(super) fn content(&self) -> f32 {
        smooth((self.age(self.since) - FADE_OUT) / FADE_IN)
    }

    pub(super) fn ghost(&self) -> Option<(&View, f32)> {
        self.ghost
            .as_ref()
            .map(|(v, at)| (v, 1.0 - smooth(self.age(*at) / FADE_OUT)))
    }

    /// How much of a word shows, and how far it still has to rise.
    pub(super) fn word_shown(&self, word: &Word) -> (f32, f32) {
        let t = smooth(self.age(word.since) / WORD_IN);
        (t, if self.animate { (1.0 - t) * 4.0 } else { 0.0 })
    }

    /// The step before this one, and how far this one has taken its place.
    pub(super) fn step_change(&self) -> (&str, f32) {
        let t = if self.animate {
            smooth(self.age(self.step_since) / STEP)
        } else {
            1.0
        };
        (&self.step_before, t)
    }

    /// The width of the bar while you talk: at least as wide as it already was.
    pub(super) fn at_least(&self, w: f32) -> f32 {
        w.max(self.widest)
    }

    /// Remembers it.
    pub fn keep_width(&mut self) {
        if self.open {
            self.widest = self.widest.max(self.w.x);
        }
    }

    /// Where the running light is: it comes from before the T and leaves behind it.
    fn along(&self) -> f32 {
        let t = self.run;
        -0.30 + 1.66 * (t + (smooth(t) - t) * 0.6)
    }

    pub(super) fn pose(&self) -> Pose {
        let busy = self.busy.x.clamp(0.0, 1.0);
        let at = self.along();
        let mut pose = Pose {
            light: 1.0 + 0.4 * self.flash.x,
            ..Pose::default()
        };
        if self.animate {
            pose.run = (busy, at);
        } else {
            // Nothing travels: the T only breathes.
            pose.light -= busy * (0.35 + 0.35 * (self.now as f32 * 3.4).cos());
        }
        // The ribbon gives way a little where the light passes.
        let x = spots(at)[0].0 - 0.5;
        for (i, c) in self.columns.iter().enumerate() {
            pose.open[i] = c.open.x;
            pose.tick[i] = c.tick.x;
            pose.level[i] = c.level.x.clamp(0.0, 1.0);
            let wave = if self.animate && (0.0..1.0).contains(&at) {
                bell((x - i as f32) / 1.1) * smooth(at * 5.0) * smooth((1.0 - at) * 3.0)
            } else {
                0.0
            };
            pose.slide[i] = c.slide.x - 0.17 * wave * busy;
        }
        pose
    }
}

fn bell(x: f32) -> f32 {
    (-x * x).exp()
}
