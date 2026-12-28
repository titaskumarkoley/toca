//! What stands in the bar: words, buttons, cards.

use tiny_skia::PathBuilder;

use super::canvas::{Cv, mid};
use super::typing;
use super::{
    BLACK, FAINT, Hit, INK, LINE, MAX_W, Motion, Pointer, SOFT, Stage, Target, View, WAVE, WHITE,
};
use crate::Rgb;
use crate::text::{Face, wrap, wrap_text};

/// The width of the closed mark in a line, and on a card.
const MARK: f32 = 21.0;
const CARD_MARK: f32 = 24.0;
/// The space before the mark and after the last word.
const SIDE: f32 = 16.0;
const TAIL: f32 = 20.0;

/// The type of a line, of what you say, and of the small words beside it.
pub(super) const WORDS: fn() -> Face = || Face::regular(15.0);
const SMALL: fn() -> Face = || Face::regular(12.5);
const TAG: fn() -> Face = || Face::semibold(11.0);
const TAG_H: f32 = 19.0;
/// Between the tag and the words.
const TAG_GAP: f32 = 9.0;

const ASK_W: f32 = 400.0;
const ANSWER_W: f32 = 430.0;
const CARD_PAD: f32 = 20.0;
/// Where the words of a card start.
const CARD_X: f32 = 58.0;
const QUESTION: fn() -> Face = || Face::semibold(16.0);
const DETAIL: fn() -> Face = || Face::regular(13.5);
const MESSAGE: fn() -> Face = || Face::regular(14.5);
const MESSAGE_LINE: f32 = 21.0;
const MESSAGE_LINES: usize = 12;
/// An empty line between paragraphs.
const GAP: f32 = 9.0;

/// Where a view wants the bar to be.
pub(super) struct Shape {
    pub w: f32,
    pub h: f32,
    /// The middle of the mark, from the bar's top left.
    pub mark: (f32, f32),
    pub mark_w: f32,
    /// Where the words start, and the room kept after them.
    pub lead: f32,
    pub after: f32,
}

pub(super) fn shape(view: &View, m: &Motion) -> Shape {
    let line = |words: f32, after: f32| Shape {
        w: (SIDE + MARK + 13.0 + words + after).min(MAX_W),
        h: LINE,
        mark: (SIDE + MARK / 2.0, LINE / 2.0),
        mark_w: MARK,
        lead: SIDE + MARK + 13.0,
        after,
    };
    let card = |w: f32, h: f32| Shape {
        w,
        h,
        mark: (CARD_PAD + CARD_MARK / 2.0, CARD_PAD + 10.0),
        mark_w: CARD_MARK,
        lead: CARD_X,
        after: CARD_PAD,
    };
    match view {
        View::Listen {
            stage,
            empty,
            tag,
            hands_free,
            ..
        } => {
            let said = m.said();
            let words = if said > 0.0 {
                said
            } else {
                WORDS().width(empty)
            };
            let tag = tag_room(tag);
            if *stage == Stage::Thinking {
                let mut shape = line(tag + words, TAIL);
                shape.lead += tag;
                return shape;
            }
            let after = if *hands_free {
                2.0 * 26.0 + 6.0 + 9.0 + 16.0
            } else {
                TAIL
            };
            let lead = SIDE + WAVE.width() + 14.0 + tag;
            Shape {
                w: m.at_least(lead + words + after).min(MAX_W),
                h: LINE,
                mark: (SIDE + WAVE.width() / 2.0, LINE / 2.0),
                mark_w: MARK,
                lead,
                after,
            }
        }
        View::Note { text, button, .. } => {
            if text.is_empty() {
                return Shape {
                    w: LINE + 8.0,
                    h: LINE,
                    mark: (LINE / 2.0 + 4.0, LINE / 2.0),
                    mark_w: MARK,
                    lead: LINE,
                    after: 0.0,
                };
            }
            let after = button.as_ref().map_or(TAIL, |b| 14.0 + button_w(b) + 7.0);
            line(WORDS().width(text), after)
        }
        View::Work { step, hint } => {
            let hint = SMALL().width(hint);
            line(WORDS().width(step), 22.0 + hint + TAIL)
        }
        View::Ask {
            question, detail, ..
        } => {
            let (q, d) = ask_lines(question, detail);
            let detail = if d.is_empty() {
                0.0
            } else {
                5.0 + d.len() as f32 * 18.5
            };
            card(
                ASK_W,
                CARD_PAD - 1.0 + q.len() as f32 * 21.0 + detail + 16.0 + BUTTON_H + 16.0,
            )
        }
        View::Answer {
            message,
            primary,
            copied,
            reply,
            ..
        } => {
            let lines = Message::set(message);
            let words = if lines.lines.is_empty() {
                0.0
            } else {
                6.0 + lines.height()
            };
            let buttons = if copied.is_none() && primary.is_none() && !reply {
                0.0
            } else {
                14.0 + BUTTON_H
            };
            card(ANSWER_W, CARD_PAD - 1.0 + 21.0 + words + buttons + 17.0)
        }
        View::Type { .. } => Shape {
            w: MAX_W,
            h: typing::HEIGHT,
            mark: (typing::HEIGHT / 2.0 + 2.0, typing::HEIGHT / 2.0),
            mark_w: MARK,
            lead: typing::START,
            after: 0.0,
        },
    }
}

/// What the tag takes of the line.
fn tag_room(tag: &str) -> f32 {
    if tag.is_empty() {
        0.0
    } else {
        tag_w(tag) + TAG_GAP
    }
}

fn tag_w(tag: &str) -> f32 {
    TAG().width(tag) + 14.0
}

fn ask_lines(question: &str, detail: &str) -> (Vec<String>, Vec<String>) {
    let room = ASK_W - CARD_X - CARD_PAD;
    (
        wrap(&QUESTION(), question, room, 4),
        wrap(&DETAIL(), detail, room, 4),
    )
}

/// The words of an answer, set.
struct Message {
    lines: Vec<String>,
}

impl Message {
    fn set(text: &str) -> Self {
        // More never fits, so it is not even measured.
        const CHARS: usize = 1600;
        let room = ANSWER_W - CARD_X - CARD_PAD;
        let end = text.char_indices().nth(CHARS).map(|(at, _)| at);
        let f = MESSAGE();
        let mut lines = wrap_text(&f, &text[..end.unwrap_or(text.len())], room);
        if end.is_some() || lines.len() > MESSAGE_LINES {
            lines.truncate(MESSAGE_LINES);
            while lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            if let Some(last) = lines.last_mut() {
                *last = f.fit(&format!("{last} …"), room);
            }
        }
        Self { lines }
    }

    fn step(line: &str) -> f32 {
        if line.is_empty() { GAP } else { MESSAGE_LINE }
    }

    fn height(&self) -> f32 {
        self.lines.iter().map(|l| Self::step(l)).sum()
    }
}

/// What a part of the bar is drawn with.
pub(super) struct Pen<'a> {
    pub cv: Cv<'a>,
    pub m: &'a Motion,
    pub pointer: Pointer,
    pub at: (f32, f32),
    pub size: (f32, f32),
    pub targets: Vec<Target>,
}

impl<'a> Pen<'a> {
    pub fn new(
        cv: Cv<'a>,
        m: &'a Motion,
        pointer: Pointer,
        at: (f32, f32),
        size: (f32, f32),
    ) -> Self {
        Self {
            cv,
            m,
            pointer,
            at,
            size,
            targets: Vec::new(),
        }
    }

    /// 0 at rest, 1 under the pointer, 2 pressed.
    pub fn touch(&self, hit: Hit) -> u8 {
        match (self.pointer.pressed, self.pointer.over) {
            (Some(p), Some(o)) if p == hit && o == hit => 2,
            (None, Some(o)) if o == hit => 1,
            _ => 0,
        }
    }

    pub fn target(&mut self, hit: Hit, rect: (f32, f32, f32, f32)) {
        self.targets.push(Target { hit, rect });
    }
}

pub(super) fn draw(p: &mut Pen, view: &View) {
    match view {
        View::Listen {
            stage,
            empty,
            tag,
            hands_free,
            ..
        } => {
            let free = *hands_free && *stage == Stage::Listening;
            let after = if free { 79.0 } else { TAIL };
            if !tag.is_empty() {
                // It stands still and shows where the words, on their way to the right, have
                // left.
                let (f, w, t) = (TAG(), tag_w(tag), p.m.tag());
                let (x, cy) = (p.at.0 + p.m.lead() - tag_room(tag) * t, p.at.1 + LINE / 2.0);
                let a = ((t - 0.6) / 0.4).clamp(0.0, 1.0);
                p.cv.rrect(x, cy - TAG_H / 2.0, w, TAG_H, 6.0, WHITE, 0.16 * a);
                p.cv.text(&f, tag, x + 7.0, mid(&f, cy), WHITE, 0.90 * a);
            }
            live(p, empty, *stage, after);
            if free {
                let (x, cy) = (p.at.0 + p.size.0, p.at.1 + LINE / 2.0);
                round(p, Hit::Finish, (x - 9.0 - 13.0, cy), Sign::Tick);
                round(p, Hit::Close, (x - 9.0 - 13.0 - 32.0, cy), Sign::Cross);
            }
        }
        View::Note { text, button, .. } => {
            let f = WORDS();
            let after = button.as_ref().map_or(TAIL, |b| 14.0 + button_w(b) + 7.0);
            let (x, cy) = (p.at.0 + p.m.lead(), p.at.1 + LINE / 2.0);
            let room = MAX_W - p.m.lead() - after;
            p.cv.text(&f, &f.fit(text, room), x, mid(&f, cy), WHITE, INK);
            if let Some(b) = button {
                let x = p.at.0 + p.size.0 - 7.0 - button_w(b);
                button_at(p, Hit::Primary, b, (x, cy - 15.0), Look::Quiet, true, 30.0);
            }
        }
        View::Work { step, hint } => work(p, step, hint),
        View::Ask {
            question,
            detail,
            verb,
            danger,
            ready,
        } => {
            let (q, d) = ask_lines(question, detail);
            let (qf, df) = (QUESTION(), DETAIL());
            let x = p.at.0 + CARD_X;
            let mut y = p.at.1 + CARD_PAD - 1.0;
            for line in &q {
                p.cv.text(&qf, line, x, mid(&qf, y + 10.5), WHITE, INK);
                y += 21.0;
            }
            if !d.is_empty() {
                y += 5.0;
                for line in &d {
                    p.cv.text(&df, line, x, mid(&df, y + 9.25), WHITE, SOFT);
                    y += 18.5;
                }
            }
            y += 16.0;
            let right = p.at.0 + ASK_W - 16.0;
            let look = if *danger { Look::Danger } else { Look::Main };
            let w = button_w(verb);
            button_at(p, Hit::Allow, verb, (right - w, y), look, *ready, BUTTON_H);
            let skip = "Don’t";
            let x = right - w - 8.0 - button_w(skip);
            button_at(p, Hit::Skip, skip, (x, y), Look::Quiet, true, BUTTON_H);
        }
        View::Answer {
            lead,
            meta,
            message,
            primary,
            copied,
            reply,
            ..
        } => {
            let (lf, sf, mf) = (QUESTION(), SMALL(), MESSAGE());
            let x = p.at.0 + CARD_X;
            let mut y = p.at.1 + CARD_PAD - 1.0;
            let room = ANSWER_W - CARD_X - CARD_PAD - 26.0;
            let lead = lf.fit(lead, room);
            let went = p.cv.text(&lf, &lead, x, mid(&lf, y + 10.5), WHITE, INK);
            if went + 10.0 + sf.width(meta) < room {
                let base = mid(&lf, y + 10.5);
                p.cv.text(&sf, meta, x + went + 10.0, base, WHITE, FAINT);
            }
            let close = (p.at.0 + ANSWER_W - 16.0 - 13.0, y + 10.5);
            round(p, Hit::Close, close, Sign::Cross);
            y += 21.0;
            let message_set = Message::set(message);
            if !message_set.lines.is_empty() {
                y += 6.0;
                for line in &message_set.lines {
                    p.cv.text(&mf, line, x, mid(&mf, y + 10.5), WHITE, 0.84);
                    y += Message::step(line);
                }
            }
            y += 14.0;
            let mut bx = x;
            if let Some(b) = primary {
                button_at(p, Hit::Primary, b, (bx, y), Look::Main, true, BUTTON_H);
                bx += button_w(b) + 8.0;
            }
            if *reply {
                button_at(p, Hit::Reply, "Reply", (bx, y), Look::Quiet, true, BUTTON_H);
                bx += button_w("Reply") + 8.0;
            }
            if let Some(copied) = copied {
                let label = if *copied { "Copied" } else { "Copy" };
                button_at(p, Hit::Copy, label, (bx, y), Look::Quiet, true, BUTTON_H);
            }
        }
        View::Type { .. } => typing::draw(p, view),
    }
}

/// What you say, on one line: the newest words always show, older ones leave on the left.
fn live(p: &mut Pen, empty: &str, stage: Stage, after: f32) {
    const FADE: f32 = 34.0;
    let f = WORDS();
    let x = p.at.0 + p.m.lead();
    let base = mid(&f, p.at.1 + LINE / 2.0);
    // Words end before the buttons, also while the bar still grows.
    let end = p.at.0 + p.size.0 - after + 7.0;
    let far = |gx: f32| ((end - gx) / 14.0).clamp(0.0, 1.0);
    if p.m.words.is_empty() {
        p.cv.text_by(&f, empty, x, base, &|gx| (WHITE, FAINT * far(gx)));
        return;
    }
    let scroll = p.m.scroll();
    let ink = if stage == Stage::Listening { INK } else { SOFT };
    for word in &p.m.words {
        let at = x + word.x - scroll;
        if at + word.w < x || at > end + 40.0 {
            continue;
        }
        let (shown, below) = p.m.word_shown(word);
        let a = shown * ink;
        p.cv.text_by(&f, &word.text, at, base + below, &|gx| {
            let near = if scroll > 0.5 {
                (gx - x + 6.0) / FADE
            } else {
                1.0
            };
            (WHITE, a * near.min(far(gx)).max(0.0))
        });
    }
}

/// The step that runs: a new one rises into place while the one before leaves upwards.
fn work(p: &mut Pen, step: &str, hint: &str) {
    let (f, sf) = (WORDS(), SMALL());
    let x = p.at.0 + p.m.lead();
    let base = mid(&f, p.at.1 + LINE / 2.0);
    let hint_w = sf.width(hint);
    let hint_x = p.at.0 + p.size.0 - TAIL - hint_w;
    let room = MAX_W - p.m.lead() - 22.0 - hint_w - TAIL;
    let (before, t) = p.m.step_change();
    // The bar may still be growing to the length of the new step.
    let shown = |gx: f32| ((hint_x - 10.0 - gx) / 16.0).clamp(0.0, 1.0);
    if t < 1.0 && !before.is_empty() {
        let a = (1.0 - t * 1.8).max(0.0) * INK;
        let before = f.fit(before, room);
        p.cv.text_by(&f, &before, x, base - 11.0 * t, &|gx| {
            (WHITE, a * shown(gx))
        });
    }
    let now = f.fit(step, room);
    p.cv.text_by(&f, &now, x, base + 11.0 * (1.0 - t), &|gx| {
        (WHITE, t * INK * shown(gx))
    });
    p.cv.text(
        &sf,
        hint,
        hint_x,
        mid(&sf, p.at.1 + LINE / 2.0),
        WHITE,
        FAINT,
    );
}

/// For what cannot be taken back.
const RED: Rgb = Rgb(0xff, 0x2d, 0x1e);
const BUTTON_H: f32 = 32.0;
const BUTTON: fn() -> Face = || Face::medium(13.5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    /// What most people press.
    Main,
    Quiet,
    /// Something that cannot be taken back.
    Danger,
}

fn button_w(label: &str) -> f32 {
    (BUTTON().width(label) + 30.0).max(64.0)
}

fn button_at(
    p: &mut Pen,
    hit: Hit,
    label: &str,
    (x, y): (f32, f32),
    look: Look,
    ready: bool,
    h: f32,
) {
    let f = BUTTON();
    let w = button_w(label);
    let touch = if ready { p.touch(hit) } else { 0 };
    let (bg, bg_a, ink) = match (look, touch) {
        (Look::Main, 0) => (WHITE, 1.0, BLACK),
        (Look::Main, 1) => (WHITE, 0.90, BLACK),
        (Look::Main, _) => (WHITE, 0.76, BLACK),
        (Look::Quiet, 0) => (WHITE, 0.13, WHITE),
        (Look::Quiet, 1) => (WHITE, 0.19, WHITE),
        (Look::Quiet, _) => (WHITE, 0.26, WHITE),
        (Look::Danger, 0) => (RED, 1.0, WHITE),
        (Look::Danger, 1) => (RED, 0.90, WHITE),
        (Look::Danger, _) => (RED, 0.76, WHITE),
    };
    let a = if ready { 1.0 } else { 0.45 };
    let grow = if touch == 2 { -1.0 } else { 0.0 };
    let (bx, by) = (x - grow, y - grow);
    let (bw, bh) = (w + 2.0 * grow, h + 2.0 * grow);
    p.cv.rrect(bx, by, bw, bh, bh / 2.0, bg, bg_a * a);
    let tx = x + (w - f.width(label)) / 2.0;
    p.cv.text(&f, label, tx, mid(&f, y + h / 2.0), ink, a);
    if ready {
        p.target(hit, (x, y, w, h));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sign {
    Cross,
    Tick,
    Up,
}

/// A round button with a sign in it, `cx, cy` its middle.
pub(super) fn round(p: &mut Pen, hit: Hit, (cx, cy): (f32, f32), sign: Sign) {
    round_if(p, hit, (cx, cy), 13.0, sign, true);
}

pub(super) fn round_if(
    p: &mut Pen,
    hit: Hit,
    (cx, cy): (f32, f32),
    r: f32,
    sign: Sign,
    ready: bool,
) {
    let touch = if ready { p.touch(hit) } else { 0 };
    let main = sign != Sign::Cross && ready;
    let a = match (main, touch) {
        (true, 0) => 1.0,
        (true, 1) => 0.90,
        (true, _) => 0.76,
        (false, 0) => 0.13,
        (false, 1) => 0.20,
        (false, _) => 0.28,
    };
    let r_now = if touch == 2 { r - 0.8 } else { r };
    p.cv.circle(cx, cy, r_now, WHITE, a);
    let (ink, ink_a): (Rgb, f32) = match (main, ready) {
        (true, _) => (BLACK, 1.0),
        (false, true) => (WHITE, 0.88),
        (false, false) => (WHITE, 0.4),
    };
    let k = r / 13.0;
    let lines: &[&[(f32, f32)]] = match sign {
        Sign::Cross => &[&[(-3.6, -3.6), (3.6, 3.6)], &[(3.6, -3.6), (-3.6, 3.6)]],
        Sign::Tick => &[&[(-4.6, 0.3), (-1.5, 3.4), (4.6, -3.3)]],
        Sign::Up => &[
            &[(0.0, 4.9), (0.0, -4.4)],
            &[(-4.0, -0.7), (0.0, -4.7), (4.0, -0.7)],
        ],
    };
    let mut pb = PathBuilder::new();
    for line in lines {
        for (i, (dx, dy)) in line.iter().enumerate() {
            if i == 0 {
                pb.move_to(cx + dx * k, cy + dy * k);
            } else {
                pb.line_to(cx + dx * k, cy + dy * k);
            }
        }
    }
    if let Some(path) = pb.finish() {
        p.cv.stroke(&path, ink, ink_a, 1.7);
    }
    if ready {
        let r = r + 3.0;
        p.target(hit, (cx - r, cy - r, 2.0 * r, 2.0 * r));
    }
}
