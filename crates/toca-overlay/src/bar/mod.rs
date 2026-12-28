//! The bar: a black capsule with a light under it. It listens, shows what a command does, asks,
//! and answers. The colours of the light say what your voice does.
//!
//! The app says what to show ([`View`]); [`Motion`] moves it there; [`render`] draws a frame.

mod canvas;
mod motion;
mod parts;
pub mod typing;

use tiny_skia::{FillRule, Mask, Pixmap, PixmapPaint, Transform};

use self::canvas::{Cv, Light, body, smooth};
pub use self::motion::Motion;
use self::parts::Pen;
pub use self::typing::Caret;
use crate::Rgb;
use crate::mark::{self, Ink, Place, Wave};

/// Room round the bar inside its window, for the shadow.
const PAD_X: f32 = 40.0;
const PAD_TOP: f32 = 16.0;
const PAD_BOTTOM: f32 = 46.0;
/// The widest the bar gets. The window is always this wide, so it never moves sideways.
pub const MAX_W: f32 = 480.0;
/// The height of a line, and the size of the bar with only the mark in it.
const LINE: f32 = 44.0;
/// The mark, opened to the bars of a sound.
const WAVE: Wave = Wave {
    bar: 3.0,
    pitch: 6.0,
    tall: 26.0,
};

const WHITE: Rgb = Rgb(255, 255, 255);
const BLACK: Rgb = Rgb(0, 0, 0);
/// How strongly white shows: text, text that matters less, and the least.
const INK: f32 = 0.96;
const SOFT: f32 = 0.62;
const FAINT: f32 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Listening,
    /// The words are being written down, or the first step is being planned.
    Thinking,
}

/// Something on the bar that can be pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// Anywhere without a control.
    Body,
    /// Stop listening and use what was said.
    Finish,
    /// Stop listening and forget it. Also closes a card.
    Close,
    Allow,
    Skip,
    /// The first button of a note or an answer; the app knows what it does.
    Primary,
    Copy,
    /// Answer by typing.
    Reply,
    Input,
    Send,
}

#[derive(Debug, Clone, PartialEq)]
pub enum View {
    Listen {
        stage: Stage,
        /// What was heard so far.
        words: String,
        /// What the bar says before the first word.
        empty: String,
        /// What the words become when that is not a text, in a few letters.
        tag: &'static str,
        /// Nobody holds the key: the bar shows how to end it.
        hands_free: bool,
    },
    /// A few words, or with no text only the mark.
    Note {
        text: String,
        /// The mark is a tick.
        done: bool,
        button: Option<String>,
    },
    /// A command runs.
    Work {
        step: String,
        /// How to stop it.
        hint: String,
    },
    /// It waits for your OK.
    Ask {
        question: String,
        detail: String,
        verb: String,
        danger: bool,
        /// The card has been up long enough for a click to be meant.
        ready: bool,
    },
    /// A command has ended.
    Answer {
        done: bool,
        lead: String,
        meta: String,
        message: String,
        primary: Option<String>,
        /// The message can be copied; true for a moment once it is.
        copied: Option<bool>,
        reply: bool,
    },
    /// Typing a command.
    Type {
        text: String,
        empty: String,
        focused: bool,
        /// The blinking caret shows now.
        caret_on: bool,
        caret: Caret,
    },
}

impl View {
    /// How bright the light is, 0 to 1. On a card it would light nothing.
    fn glow(&self) -> f32 {
        match self {
            View::Listen { .. } | View::Work { .. } => 1.0,
            View::Type { .. } => 0.8,
            View::Note { .. } => 0.55,
            View::Ask { .. } | View::Answer { .. } => 0.0,
        }
    }

    fn ticked(&self) -> bool {
        matches!(
            self,
            View::Note { done: true, .. } | View::Answer { done: true, .. }
        )
    }

    fn listening(&self) -> bool {
        matches!(
            self,
            View::Listen {
                stage: Stage::Listening,
                ..
            }
        )
    }

    /// The light runs along the T: something is on its way.
    fn busy(&self) -> bool {
        matches!(
            self,
            View::Work { .. }
                | View::Listen {
                    stage: Stage::Thinking,
                    ..
                }
        )
    }
}

/// A part of the bar that can be pressed: `(x, y, w, h)` from the window's top left.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub hit: Hit,
    pub rect: (f32, f32, f32, f32),
}

impl Target {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        let (x, y, w, h) = self.rect;
        px >= x && px <= x + w && py >= y && py <= y + h
    }
}

/// What the pointer does.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pointer {
    pub over: Option<Hit>,
    pub pressed: Option<Hit>,
}

/// Where the bar stands in its picture.
#[derive(Debug, Clone, Copy)]
pub struct Stand {
    /// Which side stays put when it grows: 0 the left (or upper) one, 1 the other.
    pub lean: (f32, f32),
    /// The way back to the nearest edge of the screen, as a step of one.
    pub from: (f32, f32),
    /// A part of a pixel, so slow movements do not step.
    pub part: (f32, f32),
    /// How far a hand has lifted it off the screen, 0 to 1.
    pub lift: f32,
}

impl Default for Stand {
    fn default() -> Self {
        Self {
            lean: (0.5, 0.0),
            from: (0.0, -1.0),
            part: (0.0, 0.0),
            lift: 0.0,
        }
    }
}

pub struct Frame {
    pub pixmap: Pixmap,
    /// What can be pressed. The first one is the bar itself.
    pub targets: Vec<Target>,
}

/// The height kept free for the bar in its picture. It grows in steps, so the window is not
/// resized in every frame of a change.
pub fn room(view: &View, m: &Motion) -> f32 {
    (m.size().1.max(parts::shape(view, m).h) / 48.0).ceil() * 48.0
}

/// From the picture's corner to the room the bar moves in.
pub const PAD: (f32, f32) = (PAD_X, PAD_TOP);

/// One picture of the bar. Sizes are logical; the picture is `scale` times as large.
pub fn render(
    view: &View,
    m: &Motion,
    scale: f32,
    pointer: Pointer,
    stand: &Stand,
) -> Option<Frame> {
    let s = scale.max(0.5);
    let shown = m.shown();
    let (w, h) = m.size();
    let room = room(view, m);
    let (width, height) = (MAX_W + 2.0 * PAD_X, PAD_TOP + room + PAD_BOTTOM);
    let mut pm = Pixmap::new((width * s).ceil() as u32, (height * s).ceil() as u32)?;
    let far = m.far();
    let x0 = PAD_X + stand.lean.0 * (MAX_W - w) + stand.from.0 * far + stand.part.0 / s;
    let y0 = PAD_TOP + stand.lean.1 * (room - h) + stand.from.1 * far + stand.part.1 / s;
    let r = (h / 2.0).min(26.0);
    let shape = body(x0, y0, w, h, r)?;
    let mut targets = vec![Target {
        hit: Hit::Body,
        rect: (x0, y0, w, h),
    }];

    // The light falls on the ground under the mark, and on what is behind the bar.
    let tint = m.tint();
    let bright = m.light() * (1.0 - (h - 52.0) / 30.0).clamp(0.0, 1.0);
    let ground = (x0 + m.mark().0, y0 + h);
    let mut light = Light {
        tint,
        from: ground.0,
        along: 70.0 + 0.42 * w * (0.80 + 0.35 * m.loud()),
        up: 34.0 + 9.0 * m.loud(),
        out: 24.0 + 6.0 * m.loud(),
        bright: 0.62 * bright,
    };
    {
        let mut cv = Cv::new(&mut pm, s, None);
        cv.halo(
            (x0 + 7.0, y0 + 12.0 + 4.0 * stand.lift, w - 14.0, h - 10.0),
            r,
            38.0,
            BLACK,
            0.40 + 0.14 * stand.lift,
        );
        cv.halo((x0, y0 + 0.5, w, h), r, 6.0, BLACK, 0.16);
        cv.light((x0, y0, w, h), r, &light, true);
        cv.fill(&shape, BLACK, 1.0);
    }
    let mut clip = Mask::new(pm.width(), pm.height())?;
    clip.fill_path(&shape, FillRule::Winding, true, Transform::from_scale(s, s));
    {
        let mut cv = Cv::new(&mut pm, s, Some(&clip));
        light.bright = 0.86 * bright;
        cv.light((x0, y0, w, h), r, &light, false);
    }
    // One pixel of light round the edge keeps black apart from black. Next to the ground it has
    // its colour.
    if let Some(edge) = body(
        x0 + 0.5 / s,
        y0 + 0.5 / s,
        w - 1.0 / s,
        h - 1.0 / s,
        r - 0.5 / s,
    ) {
        let mut cv = Cv::new(&mut pm, s, None);
        cv.stroke(&edge, WHITE, 0.13, 1.0 / s);
        cv.rim(
            &edge,
            1.2 / s,
            ground,
            light.along * 1.5,
            &tint,
            0.85 * bright,
        );
    }

    if let Some((ghost, a)) = m.ghost()
        && a > 0.01
    {
        let mut pen = Pen::new(
            Cv::new(&mut pm, s, Some(&clip)),
            m,
            pointer,
            (x0, y0),
            (w, h),
        );
        pen.cv.alpha = a;
        parts::draw(&mut pen, ghost);
    }
    let a = m.content();
    if a > 0.01 {
        let mut pen = Pen::new(
            Cv::new(&mut pm, s, Some(&clip)),
            m,
            pointer,
            (x0, y0),
            (w, h),
        );
        pen.cv.alpha = a;
        parts::draw(&mut pen, view);
        // What is still fading in or already leaving cannot be meant.
        if a > 0.6 && shown > 0.6 {
            targets.append(&mut pen.targets);
        }
    }
    let (mx, my) = m.mark();
    let place = Place {
        at: (x0 + mx, y0 + my),
        width: m.mark_width(),
        wave: WAVE,
        scale: s,
    };
    let ink = Ink {
        faces: WHITE,
        tint,
        shine: 0.85,
        alpha: 1.0,
    };
    mark::draw(&mut pm, Some(&clip), &m.pose(), &place, &ink);

    if shown < 0.995 {
        let mut faded = Pixmap::new(pm.width(), pm.height())?;
        let how = PixmapPaint {
            opacity: smooth(shown),
            ..PixmapPaint::default()
        };
        faded.draw_pixmap(0, 0, pm.as_ref(), &how, Transform::identity(), None);
        pm = faded;
    }
    Some(Frame {
        pixmap: pm,
        targets,
    })
}
