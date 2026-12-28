//! Text in Windows' own font, one line at a time, onto a premultiplied RGBA picture.

use std::sync::LazyLock;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};
use tiny_skia::{Mask, Pixmap};

use crate::{Rgb, system_fonts};

struct Cut {
    font: &'static FontRef<'static>,
    bold: bool,
}

impl Cut {
    fn new(weight: f32, optical: f32) -> Self {
        Self {
            font: system_fonts::interface(weight, optical),
            bold: weight >= 550.0,
        }
    }
}

static REGULAR: LazyLock<Cut> = LazyLock::new(|| Cut::new(400.0, 10.5));
static MEDIUM: LazyLock<Cut> = LazyLock::new(|| Cut::new(500.0, 10.5));
static SEMIBOLD: LazyLock<Cut> = LazyLock::new(|| Cut::new(600.0, 14.0));

/// The font at a size, with letter spacing.
pub struct Face {
    cut: &'static Cut,
    pub px: f32,
    track: f32,
}

/// One character, set.
struct Set {
    ch: char,
    font: &'static FontRef<'static>,
    /// `ab_glyph` scales by the font's full height; two fonts at one size need two scales.
    scale: PxScale,
    id: GlyphId,
    /// From the start of the line.
    x: f32,
    advance: f32,
}

/// Pixels per em, as `ab_glyph` wants them.
fn scale(font: &FontRef, px: f32) -> PxScale {
    PxScale::from(px * font.height_unscaled() / font.units_per_em().unwrap_or(1000.0))
}

impl Face {
    pub fn regular(px: f32) -> Self {
        Self::new(&REGULAR, px, 0.0)
    }
    /// Labels and buttons.
    pub fn medium(px: f32) -> Self {
        Self::new(&MEDIUM, px, 0.0)
    }
    /// Headings, set a touch tighter.
    pub fn semibold(px: f32) -> Self {
        Self::new(&SEMIBOLD, px, if px >= 16.0 { -0.012 } else { 0.0 })
    }

    fn new(cut: &'static Cut, px: f32, track_em: f32) -> Self {
        Self {
            cut,
            px,
            track: track_em * px,
        }
    }

    fn find(&self, c: char, px: f32) -> (&'static FontRef<'static>, PxScale, GlyphId) {
        let own = self.cut.font;
        let id = own.glyph_id(c);
        if id.0 == 0
            && let Some(other) = system_fonts::with(c, self.cut.bold)
        {
            return (&other.font, scale(&other.font, px), other.font.glyph_id(c));
        }
        (own, scale(own, px), id)
    }

    /// `s` set in one line, `zoom` times as large.
    fn set(&self, s: &str, zoom: f32) -> impl Iterator<Item = Set> {
        let mut x = 0.0;
        let mut before: Option<(&'static FontRef<'static>, GlyphId)> = None;
        s.chars().map(move |ch| {
            let (font, scale, id) = self.find(ch, self.px * zoom);
            let scaled = font.as_scaled(scale);
            if let Some((f, p)) = before
                && std::ptr::eq(f, font)
            {
                x += scaled.kern(p, id);
            }
            before = Some((font, id));
            let advance = scaled.h_advance(id) + self.track * zoom;
            let set = Set {
                ch,
                font,
                scale,
                id,
                x,
                advance,
            };
            x += advance;
            set
        })
    }

    pub fn width(&self, s: &str) -> f32 {
        let end = self.set(s, 1.0).last().map_or(0.0, |g| g.x + g.advance);
        (end - self.track).max(0.0)
    }

    /// The longest start of `s` that fits in `max_w`, with an ellipsis when cut.
    pub fn fit(&self, s: &str, max_w: f32) -> String {
        if self.width(s) <= max_w {
            return s.to_string();
        }
        let budget = max_w - self.width("…") + self.track;
        let mut end = 0;
        for g in self.set(s, 1.0) {
            if g.x + g.advance > budget {
                break;
            }
            end += g.ch.len_utf8();
        }
        format!("{}…", s[..end].trim_end())
    }

    /// The longest end of `s` that fits (an input field showing its newest text).
    pub fn tail_fit<'s>(&self, s: &'s str, max_w: f32) -> &'s str {
        let set: Vec<Set> = self.set(s, 1.0).collect();
        let end = set.last().map_or(0.0, |g| g.x + g.advance) - self.track;
        let mut from = 0;
        for g in &set {
            if end - g.x <= max_w {
                break;
            }
            from += g.ch.len_utf8();
        }
        &s[from..]
    }

    /// Draws `s` from `x` (its baseline at `y`, all in pixels) and returns how far it went.
    /// `color` gives each character's colour and alpha for the pixel it starts at.
    pub fn draw(
        &self,
        pm: &mut Pixmap,
        clip: Option<&Mask>,
        s: &str,
        (x, y): (f32, f32),
        zoom: f32,
        color: &dyn Fn(f32) -> (Rgb, f32),
    ) -> f32 {
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let clip = clip.map(Mask::data);
        let data = pm.data_mut();
        let mut end = 0.0;
        for g in self.set(s, zoom) {
            end = g.x + g.advance;
            let (c, alpha) = color(x + g.x);
            if alpha <= 0.003 {
                continue;
            }
            let glyph = g.id.with_scale_and_position(g.scale, point(x + g.x, y));
            let Some(outline) = g.font.outline_glyph(glyph) else {
                continue;
            };
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cover| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px >= w || py >= h {
                    return;
                }
                let at = py as usize * w as usize + px as usize;
                let seen = clip.map_or(1.0, |m| f32::from(m[at]) / 255.0);
                let a = (cover * alpha * seen).clamp(0.0, 1.0);
                if a <= 0.0 {
                    return;
                }
                let ink = [c.0, c.1, c.2, 255];
                for (d, ink) in data[at * 4..at * 4 + 4].iter_mut().zip(ink) {
                    *d = (f32::from(ink) * a + f32::from(*d) * (1.0 - a)).round() as u8;
                }
            });
        }
        end
    }
}

/// Words broken into lines that fit `max_w`; each line keeps its words' indices.
fn wrap_words(f: &Face, words: &[&str], max_w: f32) -> Vec<Vec<usize>> {
    let space = f.width(" ");
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut w = 0.0;
    for (i, word) in words.iter().enumerate() {
        let ww = f.width(word);
        let need = if cur.is_empty() { ww } else { w + space + ww };
        if !cur.is_empty() && need > max_w {
            lines.push(std::mem::take(&mut cur));
            w = ww;
        } else {
            w = need;
        }
        cur.push(i);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Plain text wrapped to at most `max_lines` (the last one ends in "…" when cut).
pub fn wrap(f: &Face, text: &str, max_w: f32, max_lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cut = false;
    for para in text.split('\n') {
        let words: Vec<&str> = para
            .split_whitespace()
            .flat_map(|w| pieces(f, w, max_w))
            .collect();
        for line in wrap_words(f, &words, max_w) {
            if out.len() == max_lines {
                cut = true;
                break;
            }
            let s = line.iter().map(|&i| words[i]).collect::<Vec<_>>().join(" ");
            out.push(f.fit(&s, max_w));
        }
    }
    if cut && let Some(last) = out.last_mut() {
        *last = f.fit(&format!("{last} …"), max_w);
    }
    out
}

/// Text to read: every line of it, with an empty one where the text has one.
pub fn wrap_text(f: &Face, text: &str, max_w: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for para in text.trim().split('\n') {
        if para.trim().is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(String::new());
            }
        } else {
            out.extend(wrap(f, para, max_w, usize::MAX));
        }
    }
    out
}

/// A word too long for a line (a path, a link, a sentence in Chinese), in parts that fit.
fn pieces<'s>(f: &Face, word: &'s str, max_w: f32) -> Vec<&'s str> {
    if f.width(word) <= max_w {
        return vec![word];
    }
    let mut out = Vec::new();
    let (mut from, mut at, mut from_x) = (0, 0, 0.0);
    for g in f.set(word, 1.0) {
        if at > from && g.x + g.advance - from_x > max_w {
            out.push(&word[from..at]);
            (from, from_x) = (at, g.x);
        }
        at += g.ch.len_utf8();
    }
    out.push(&word[from..]);
    out
}
