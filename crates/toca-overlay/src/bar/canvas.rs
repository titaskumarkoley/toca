//! Drawing in logical pixels: shapes, shadows and text, faded as one.

use crate::Rgb;
use crate::mark::grain;
use crate::text::Face;
use crate::tint::Tint;
pub(super) use crate::tint::smooth;
use std::ops::Range;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap,
    Point, RadialGradient, SpreadMode, Stroke, Transform,
};

pub(super) fn col(c: Rgb, a: f32) -> Color {
    Color::from_rgba8(c.0, c.1, c.2, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub(super) fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.1 || h <= 0.1 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub(super) fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    rrect(cx - r, cy - r, r * 2.0, r * 2.0, r)
}

/// The bar's own shape: round ends while it is a line, and the soft corners of a card, which
/// start turning earlier than a circle would.
pub(super) fn body(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    const REACH: f32 = 1.528_665;
    if w < 2.0 * REACH * r || h < 2.0 * REACH * r {
        return rrect(x, y, w, h, r);
    }
    // One corner, from the end of the edge before it to the start of the one after.
    const CORNER: [[(f32, f32); 3]; 3] = [
        [(1.088_493, 0.0), (0.868_407, 0.0), (0.669_934, 0.065_496)],
        [
            (0.631_494, 0.074_911),
            (0.631_494, 0.074_911),
            (0.631_494, 0.074_911),
        ],
        [
            (0.372_824, 0.169_059),
            (0.169_060, 0.372_824),
            (0.074_911, 0.631_494),
        ],
    ];
    const LAST: [(f32, f32); 3] = [(0.0, 0.868_407), (0.0, 1.088_493), (0.0, REACH)];
    let mut pb = PathBuilder::new();
    // Each corner in its own frame: `along` the edge that arrives and `down` the one that leaves.
    type Pair = (f32, f32);
    let corners: [(Pair, Pair, Pair); 4] = [
        ((x + w, y), (-1.0, 0.0), (0.0, 1.0)),
        ((x + w, y + h), (0.0, -1.0), (-1.0, 0.0)),
        ((x, y + h), (1.0, 0.0), (0.0, -1.0)),
        ((x, y), (0.0, 1.0), (1.0, 0.0)),
    ];
    pb.move_to(x + REACH * r, y);
    for (at, along, down) in corners {
        let p = |(a, d): (f32, f32)| {
            (
                at.0 + (along.0 * a + down.0 * d) * r,
                at.1 + (along.1 * a + down.1 * d) * r,
            )
        };
        let start = p((REACH, 0.0));
        pb.line_to(start.0, start.1);
        for [a, b, c] in CORNER.into_iter().chain([LAST]) {
            let (a, b, c) = (p(a), p(b), p(c));
            pb.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        }
    }
    pb.close();
    pb.finish()
}

/// A light under a box: where along it, how far it reaches sideways, up into the box and out
/// of it, and how bright it is.
pub(super) struct Light {
    pub tint: Tint,
    pub from: f32,
    pub along: f32,
    pub up: f32,
    pub out: f32,
    pub bright: f32,
}

/// The edge of a rounded box, in pixels of the picture.
struct Edge {
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    r: f32,
}

impl Edge {
    fn new((x, y, w, h): (f32, f32, f32, f32), r: f32, s: f32) -> Self {
        let (hw, hh) = (w * s / 2.0, h * s / 2.0);
        Self {
            cx: x * s + hw,
            cy: y * s + hh,
            hw,
            hh,
            r: (r * s).min(hw).min(hh),
        }
    }

    /// How far a point is from it; negative inside.
    fn away(&self, x: f32, y: f32) -> f32 {
        let dx = (x - self.cx).abs() - self.hw + self.r;
        let dy = (y - self.cy).abs() - self.hh + self.r;
        let out = (dx.max(0.0) * dx.max(0.0) + dy.max(0.0) * dy.max(0.0)).sqrt();
        out + dx.max(dy).min(0.0) - self.r
    }

    /// The same between the round ends, where only the height counts.
    fn above_or_below(&self, y: f32) -> f32 {
        (y - self.cy).abs() - self.hh
    }

    /// The rows and columns it has pixels in, with `more` round it.
    fn rows(&self, more: f32, most: usize) -> Range<usize> {
        span(self.cy, self.hh + more, most)
    }

    fn cols(&self, more: f32, most: usize) -> Range<usize> {
        span(self.cx, self.hw + more, most)
    }

    /// The columns between its round ends.
    fn straight(&self, cols: &Range<usize>) -> Range<usize> {
        let half = self.hw - self.r;
        let from = ((self.cx - half - 0.5).ceil().max(0.0) as usize).clamp(cols.start, cols.end);
        let to = ((self.cx + half + 0.5).floor().max(0.0) as usize).clamp(from, cols.end);
        from..to
    }
}

fn span(middle: f32, half: f32, most: usize) -> Range<usize> {
    let from = (middle - half).floor().max(0.0) as usize;
    from.min(most)..((middle + half).ceil().max(0.0) as usize).clamp(from.min(most), most)
}

/// `k` of a colour (in 0 to 255, its alpha last) over a pixel.
#[inline]
fn over(px: [u8; 4], colour: [f32; 4], k: f32) -> [u8; 4] {
    let new: [f32; 4] = std::array::from_fn(|i| {
        let old = f32::from(px[i]);
        old + (colour[i] - old) * k + 0.5
    });
    // SAFETY: between two numbers from 0 to 255, and a half. The checked way takes one number
    // at a time, and this runs a hundred thousand times for a picture.
    new.map(|v| unsafe { v.to_int_unchecked::<i32>() } as u8)
}

/// Draws in logical coordinates: scale, an alpha for fades, and the bar's shape as a clip.
pub(super) struct Cv<'a> {
    pub pm: &'a mut Pixmap,
    pub s: f32,
    pub alpha: f32,
    pub clip: Option<&'a Mask>,
}

impl<'a> Cv<'a> {
    pub fn new(pm: &'a mut Pixmap, s: f32, clip: Option<&'a Mask>) -> Self {
        Self {
            pm,
            s,
            alpha: 1.0,
            clip,
        }
    }
    fn tf(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }
    fn paint(&self, c: Rgb, a: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(col(c, a * self.alpha));
        p.anti_alias = true;
        p
    }
    pub fn fill(&mut self, path: &Path, c: Rgb, a: f32) {
        if a * self.alpha <= 0.003 {
            return;
        }
        let p = self.paint(c, a);
        let tf = self.tf();
        self.pm
            .fill_path(path, &p, FillRule::Winding, tf, self.clip);
    }
    pub fn stroke(&mut self, path: &Path, c: Rgb, a: f32, width: f32) {
        if a * self.alpha <= 0.003 {
            return;
        }
        let p = self.paint(c, a);
        let st = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let tf = self.tf();
        self.pm.stroke_path(path, &p, &st, tf, self.clip);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: f32) {
        if let Some(p) = rrect(x, y, w, h, r) {
            self.fill(&p, c, a);
        }
    }
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        if let Some(p) = circle_path(cx, cy, r) {
            self.fill(&p, c, a);
        }
    }
    /// A shadow around a rounded box `(x, y, w, h)`, fading out over `reach`. It goes
    /// under the box, which is drawn over it afterwards.
    pub fn halo(&mut self, at: (f32, f32, f32, f32), r: f32, reach: f32, c: Rgb, a: f32) {
        let (edge, a, reach) = (Edge::new(at, r, self.s), a * self.alpha, reach * self.s);
        let (pw, ph) = (self.pm.width() as usize, self.pm.height() as usize);
        let (rows, cols) = (edge.rows(reach, ph), edge.cols(reach, pw));
        let straight = edge.straight(&cols);
        let ink = [c.0, c.1, c.2, 255].map(f32::from);
        let strong = |away: f32| {
            let fade = (1.0 - away.max(0.0) / reach).max(0.0);
            a * fade * fade * fade
        };
        for (y, row) in self.pm.data_mut().chunks_exact_mut(pw * 4).enumerate() {
            if !rows.contains(&y) {
                continue;
            }
            let at = y as f32 + 0.5;
            // Between the round ends only the height counts, so most pixels are like the one
            // before.
            let k = strong(edge.above_or_below(at));
            let (mut was, mut is) = ([0; 4], over([0; 4], ink, k));
            for px in row[straight.start * 4..straight.end * 4].as_chunks_mut().0 {
                if *px != was {
                    (was, is) = (*px, over(*px, ink, k));
                }
                *px = is;
            }
            for x in (cols.start..straight.start).chain(straight.end..cols.end) {
                let px = &mut row[x * 4..].as_chunks_mut().0[0];
                *px = over(*px, ink, strong(edge.away(x as f32 + 0.5, at)));
            }
        }
    }

    /// Light along the lower edge of a rounded box `(x, y, w, h)`, inside it or, with `out`,
    /// on what is behind it. It is strongest at `from`; sideways its colours follow each other.
    pub fn light(&mut self, at: (f32, f32, f32, f32), r: f32, light: &Light, out: bool) {
        let power = light.tint.power() * light.bright;
        if power <= 0.004 {
            return;
        }
        let (edge, s) = (Edge::new(at, r, self.s), self.s);
        let (up, out_by) = (light.up * s, light.out * s);
        let (from, along) = (light.from * s, light.along * s);
        let (pw, ph) = (self.pm.width() as usize, self.pm.height() as usize);
        let more = if out { out_by } else { 0.0 };
        let foot = edge.cy + edge.hh;
        let rows = ((foot - up).floor().max(0.0) as usize)..edge.rows(more, ph).end;
        let cols = edge.cols(more, pw);
        let straight = edge.straight(&cols);
        // The colour of each column, and how strong it is there.
        let across: Vec<([f32; 4], f32)> = cols
            .clone()
            .map(|x| {
                let t = (x as f32 + 0.5 - from).abs() / along;
                let [r, g, b] = light.tint.at(t * 0.95).map(|v| v * 255.0);
                ([r, g, b, 255.0], power * (-1.5 * t * t).exp())
            })
            .collect();
        let seen = self.clip.map(Mask::data);
        let data = self.pm.data_mut();
        for y in rows {
            let at = y as f32 + 0.5;
            let below = (foot - at) / up;
            let row = data[y * pw * 4..][..pw * 4].as_chunks_mut().0;
            let mut shine = |x: usize, k: f32| {
                let (colour, strong) = across[x - cols.start];
                let k = k * strong;
                if k > 0.002 {
                    // A soft light in 256 steps shows them: grain hides it.
                    let k = (k + grain((x, y)) / 200.0).clamp(0.0, 1.0);
                    row[x] = over(row[x], colour, k);
                }
            };
            if out {
                let risen = smooth(1.1 - below);
                let strong = |away: f32| {
                    let t = 1.0 - (away / out_by).clamp(0.0, 1.0);
                    t * t * t * risen
                };
                for x in (cols.start..straight.start).chain(straight.end..cols.end) {
                    shine(x, strong(edge.away(x as f32 + 0.5, at)));
                }
                // The box covers what is under it.
                let away = edge.above_or_below(at);
                if away > -1.5 {
                    let k = strong(away);
                    straight.clone().for_each(|x| shine(x, k));
                }
            } else {
                let t = (1.0 - below).clamp(0.0, 1.0);
                let k = t * t * (0.35 + 0.65 * t);
                match seen {
                    Some(seen) => {
                        let seen = &seen[y * pw..][..pw];
                        cols.clone()
                            .for_each(|x| shine(x, k * f32::from(seen[x]) / 255.0));
                    }
                    None => cols.clone().for_each(|x| shine(x, k)),
                }
            }
        }
    }

    /// The part of an edge that a light at `at` reaches.
    pub fn rim(&mut self, path: &Path, width: f32, at: (f32, f32), far: f32, tint: &Tint, a: f32) {
        let a = a * tint.power();
        if a <= 0.004 {
            return;
        }
        let stop = |t: f32, a: f32| {
            let [r, g, b] = tint.at(t);
            let c = Color::from_rgba(r, g, b, a.clamp(0.0, 1.0)).unwrap_or(Color::TRANSPARENT);
            GradientStop::new(t, c)
        };
        let from = Point::from_xy(at.0, at.1);
        let stops = vec![stop(0.0, a), stop(0.35, a * 0.62), stop(1.0, 0.0)];
        let shader = RadialGradient::new(
            from,
            0.0,
            from,
            far,
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        );
        let Some(shader) = shader else { return };
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        let tf = self.tf();
        self.pm.stroke_path(path, &paint, &stroke, tf, self.clip);
    }

    /// Text with a colour per logical x (for shimmers); returns the advance.
    pub fn text_by(
        &mut self,
        f: &Face,
        s: &str,
        x: f32,
        baseline: f32,
        color: &dyn Fn(f32) -> (Rgb, f32),
    ) -> f32 {
        let (zoom, alpha) = (self.s, self.alpha);
        let at = (x * zoom, baseline * zoom);
        let went = f.draw(self.pm, self.clip, s, at, zoom, &|px| {
            let (c, a) = color(px / zoom);
            (c, a * alpha)
        });
        went / zoom
    }
    pub fn text(&mut self, f: &Face, s: &str, x: f32, baseline: f32, c: Rgb, a: f32) -> f32 {
        self.text_by(f, s, x, baseline, &|_| (c, a))
    }
}

/// Baseline that centres a font's capitals on `cy`.
pub(super) fn mid(f: &Face, cy: f32) -> f32 {
    cy + f.px * 0.36
}
