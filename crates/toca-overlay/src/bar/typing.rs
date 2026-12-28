//! The bar as a line to type in: the text, its caret and what is selected.

use std::ops::Range;

use super::canvas::mid;
use super::parts::{Pen, Sign, round_if};
use super::{FAINT, Hit, INK, MAX_W, View, WHITE};
use crate::text::Face;

/// Where the caret goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
    /// To this byte of the text: a click.
    To(usize),
}

/// One change to the line, or to where its caret is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// In place of what is selected.
    Insert(String),
    /// Take away what is selected, or from the caret to there.
    Erase(Step),
    /// With `true`, what is passed over gets selected.
    Move(Step, bool),
    SelectAll,
}

/// The caret, and the other end of the selection (the same place when nothing is selected).
/// Both are byte positions in the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    pub at: usize,
    pub from: usize,
}

impl Caret {
    pub fn end_of(text: &str) -> Self {
        Self {
            at: text.len(),
            from: text.len(),
        }
    }

    pub fn selected(self) -> Range<usize> {
        self.at.min(self.from)..self.at.max(self.from)
    }

    /// Inside `text` and between two of its characters, whatever happened to the text.
    fn kept_in(self, text: &str) -> Self {
        let fit = |i: usize| text.floor_char_boundary(i.min(text.len()));
        Self {
            at: fit(self.at),
            from: fit(self.from),
        }
    }

    pub fn apply(&mut self, text: &mut String, edit: &Edit) {
        *self = self.kept_in(text);
        let mut cut = self.selected();
        match edit {
            Edit::Insert(new) => {
                text.replace_range(cut.clone(), new);
                self.at = cut.start + new.len();
                self.from = self.at;
            }
            Edit::Erase(step) => {
                if cut.is_empty() {
                    let to = go(text, self.at, *step);
                    cut = to.min(self.at)..to.max(self.at);
                }
                self.at = cut.start;
                self.from = self.at;
                text.replace_range(cut, "");
            }
            Edit::Move(step, select) => {
                self.at = match step {
                    // An arrow without Shift leaves a selection at its near side.
                    Step::Left if !select && !cut.is_empty() => cut.start,
                    Step::Right if !select && !cut.is_empty() => cut.end,
                    _ => go(text, self.at, *step),
                };
                if !select {
                    self.from = self.at;
                }
            }
            Edit::SelectAll => {
                *self = Self {
                    at: text.len(),
                    from: 0,
                }
            }
        }
    }
}

fn go(text: &str, at: usize, step: Step) -> usize {
    let before = || text[..at].chars().rev();
    let after = || text[at..].chars();
    let len = |it: &mut dyn Iterator<Item = char>| it.map(char::len_utf8).sum::<usize>();
    match step {
        Step::Left => at - len(&mut before().take(1)),
        Step::Right => at + len(&mut after().take(1)),
        Step::WordLeft => {
            let gap = len(&mut before().take_while(|c| !c.is_alphanumeric()));
            let word = text[..at - gap].chars().rev();
            at - gap - len(&mut word.take_while(|c| c.is_alphanumeric()))
        }
        Step::WordRight => {
            let word = len(&mut after().take_while(|c| c.is_alphanumeric()));
            let gap = text[at + word..].chars();
            at + word + len(&mut gap.take_while(|c| !c.is_alphanumeric()))
        }
        Step::Start => 0,
        Step::End => text.len(),
        Step::To(i) => text.floor_char_boundary(i.min(text.len())),
    }
}

/// The height of the bar while you type, and where the words start.
pub(super) const HEIGHT: f32 = 52.0;
pub(super) const START: f32 = 54.0;
/// The middle of the round button that sends, from the right end.
const SEND: f32 = HEIGHT / 2.0;
/// A line longer than the field fades out over this much of its ends.
const FADE: f32 = 22.0;

/// The line of words: its type and its room.
struct Field {
    face: Face,
    w: f32,
}

fn field() -> Field {
    Field {
        face: Face::regular(16.0),
        w: MAX_W - START - 2.0 * SEND,
    }
}

impl Field {
    /// The part of a long line that shows: always the caret, with some of what follows it.
    fn seen(&self, text: &str, at: usize) -> Range<usize> {
        let f = &self.face;
        if f.width(text) <= self.w {
            return 0..text.len();
        }
        let ahead = f.width(&text[at..]).min(self.w * 0.25);
        let start = at - f.tail_fit(&text[..at], self.w - ahead).len();
        let mut end = start;
        for c in text[start..].chars() {
            let next = end + c.len_utf8();
            if next > at && f.width(&text[start..next]) > self.w {
                break;
            }
            end = next;
        }
        start..end
    }
}

/// The place in the text nearest to `x`, counted from the bar's left edge.
pub fn text_at(view: &View, x: f32) -> Option<usize> {
    let View::Type { text, caret, .. } = view else {
        return None;
    };
    let fld = field();
    let seen = fld.seen(text, caret.kept_in(text).at);
    let mut before = 0.0;
    for (i, c) in text[seen.clone()].char_indices() {
        let next = i + c.len_utf8();
        let after = fld.face.width(&text[seen.start..seen.start + next]);
        if x - START < (before + after) / 2.0 {
            return Some(seen.start + i);
        }
        before = after;
    }
    Some(seen.end)
}

pub(super) fn draw(p: &mut Pen, view: &View) {
    let View::Type {
        text,
        empty,
        focused,
        caret_on,
        caret,
    } = view
    else {
        return;
    };
    let fld = field();
    let f = &fld.face;
    let (x, cy) = (p.at.0 + START, p.at.1 + HEIGHT / 2.0);
    if text.is_empty() {
        p.cv.text(f, &f.fit(empty, fld.w), x, mid(f, cy), WHITE, FAINT);
    }
    let caret = caret.kept_in(text);
    let seen = fld.seen(text, caret.at);
    let shown = &text[seen.clone()];
    let place = |i: usize| x + f.width(&text[seen.start..i.clamp(seen.start, seen.end)]);
    let sel = caret.selected();
    if !sel.is_empty() {
        let (a, b) = (place(sel.start), place(sel.end));
        p.cv.rrect(a - 1.0, cy - 11.5, b - a + 2.0, 23.0, 4.0, WHITE, 0.24);
    }
    let (more_before, more_after) = (seen.start > 0, seen.end < text.len());
    p.cv.text_by(f, shown, x, mid(f, cy), &|gx| {
        let before = if more_before { (gx - x) / FADE } else { 1.0 };
        let after = if more_after {
            (x + fld.w - gx) / FADE
        } else {
            1.0
        };
        (WHITE, INK * before.min(after).clamp(0.12, 1.0))
    });
    if *focused && *caret_on {
        p.cv.rrect(place(caret.at), cy - 10.0, 1.6, 20.0, 0.8, WHITE, 1.0);
    }
    p.target(
        Hit::Input,
        (x - 6.0, p.at.1 + 4.0, fld.w + 6.0, HEIGHT - 8.0),
    );
    let ready = !text.trim().is_empty();
    let at = (p.at.0 + p.size.0 - SEND, cy);
    round_if(p, Hit::Send, at, 16.0, Sign::Up, ready);
}
