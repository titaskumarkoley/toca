//! Toca's mark: a folded ribbon with a T of light in it, cut into five upright columns. Open,
//! the columns are the bars of a voice. Bent, they are a tick.
//!
//! Every pixel is worked out from its distance to the shapes. Edges are smooth at any size and
//! at any fraction of a pixel, so slow movements do not step.

use tiny_skia::{Mask, Pixmap, PremultipliedColorU8};

use crate::Rgb;
use crate::tint::{self, Tint, float, mix, mix3, smooth};

/// How many columns the mark is cut into, and so how many bars the voice has.
pub const COLUMNS: usize = 5;

/// The measures of the mark: a column is this wide when a fold is one high (an angle of 30°).
const COLUMN: f32 = 0.866_025_4;
/// Its height, in the same measure.
const TALL: f32 = 4.5;
const WIDE: f32 = COLUMN * COLUMNS as f32;

/// What a part of a column is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The ribbon: how bright this side of it is.
    Face(u8),
    /// The T.
    Light,
}

/// A column of the closed mark: `[left, right]` of its upper and lower edge, and of the folds
/// between its parts, from the top.
struct Column {
    top: [f32; 2],
    bottom: [f32; 2],
    folds: [[f32; 2]; 2],
    parts: [Part; 3],
}

/// No fold: far below everything.
const NONE: [f32; 2] = [99.0, 99.0];
const CLOSED: [Column; COLUMNS] = [
    Column {
        top: [1.5, 1.0],
        bottom: [2.5, 3.0],
        folds: [[1.5, 2.0], NONE],
        parts: [Part::Face(255), Part::Face(222), Part::Face(222)],
    },
    Column {
        top: [1.0, 0.5],
        bottom: [3.0, 3.5],
        folds: [[2.0, 1.5], [3.0, 2.5]],
        parts: [Part::Face(255), Part::Light, Part::Face(178)],
    },
    Column {
        top: [0.5, 0.0],
        bottom: [3.5, 4.0],
        folds: [[1.5, 1.0], NONE],
        parts: [Part::Face(255), Part::Light, Part::Light],
    },
    Column {
        top: [0.0, 0.5],
        bottom: [4.0, 4.5],
        folds: [[1.0, 0.5], [2.0, 1.5]],
        parts: [Part::Face(255), Part::Light, Part::Face(246)],
    },
    Column {
        top: [0.5, 1.0],
        bottom: [2.5, 2.0],
        folds: [NONE, NONE],
        parts: [Part::Face(236), Part::Face(236), Part::Face(236)],
    },
];
/// The T: its bar and its stem.
const LETTER: [[(f32, f32); 4]; 2] = [
    [(1.0, 2.0), (4.0, 0.5), (4.0, 1.5), (1.0, 3.0)],
    [(2.0, 2.5), (3.0, 2.0), (3.0, 4.0), (2.0, 3.5)],
];
/// The tick: where its columns begin and end, the height of their upper edges, and how thick it
/// is, in the same measure.
const TICK_X: [f32; COLUMNS + 1] = [0.10, 0.82, 1.54, 2.46, 3.38, 4.30];
const TICK_Y: [f32; COLUMNS + 1] = [1.62, 2.30, 2.98, 2.13, 1.28, 0.43];
const TICK_THICK: f32 = 1.16;

/// How the columns stand right now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pose {
    /// 0: a part of the mark, 1: a bar of the voice.
    pub open: [f32; COLUMNS],
    /// How tall each bar is, 0 to 1.
    pub level: [f32; COLUMNS],
    /// 0: the mark, 1: a tick.
    pub tick: [f32; COLUMNS],
    /// How far each column is from its place, in heights of a fold.
    pub slide: [f32; COLUMNS],
    /// How bright the T is, 0 to 1.
    pub light: f32,
    /// How much of the light runs along the T instead of filling it, and where it is, from 0 at
    /// the end of the bar to 1 at the foot.
    pub run: (f32, f32),
}

/// The measures of the open mark.
#[derive(Debug, Clone, Copy)]
pub struct Wave {
    pub bar: f32,
    pub pitch: f32,
    pub tall: f32,
}

impl Wave {
    pub const fn width(&self) -> f32 {
        self.pitch * (COLUMNS - 1) as f32 + self.bar
    }
}

/// Where and how large: the middle and the width of the closed mark, and the pixels in one unit
/// of them.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub at: (f32, f32),
    pub width: f32,
    pub wave: Wave,
    pub scale: f32,
}

/// What it is painted with.
#[derive(Debug, Clone, Copy)]
pub struct Ink {
    pub faces: Rgb,
    pub tint: Tint,
    /// How far the light shines past the T: 1 on black, 0 on paper.
    pub shine: f32,
    pub alpha: f32,
}

/// How far `p` is from a shape with corners; negative inside.
fn away<const N: usize>(p: (f32, f32), corners: &[(f32, f32); N]) -> f32 {
    let (mut least, mut inside) = (f32::MAX, false);
    let mut before = corners[N - 1];
    for &at in corners {
        let (ex, ey) = (before.0 - at.0, before.1 - at.1);
        let (wx, wy) = (p.0 - at.0, p.1 - at.1);
        let along = ((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-9)).clamp(0.0, 1.0);
        let (dx, dy) = (wx - ex * along, wy - ey * along);
        least = least.min(dx * dx + dy * dy);
        if (at.1 > p.1) != (before.1 > p.1) && p.0 < ex * (p.1 - at.1) / (before.1 - at.1) + at.0 {
            inside = !inside;
        }
        before = at;
    }
    let d = least.sqrt();
    if inside { -d } else { d }
}

/// A column as it stands now, in units of the picture.
struct Slice {
    corners: [(f32, f32); 4],
    round: f32,
    open: f32,
    tick: f32,
    /// Fully open, with nothing of the mark left in its shape.
    upright: bool,
}

impl Slice {
    fn new(i: usize, pose: &Pose, place: &Place) -> Self {
        let unit = place.width / WIDE;
        let (left, up) = (
            place.at.0 - place.width / 2.0,
            place.at.1 - TALL * unit / 2.0,
        );
        let closed = &CLOSED[i];
        let (open, tick) = (pose.open[i], pose.tick[i]);
        let slide = pose.slide[i];
        let x = |side: usize| mix((i + side) as f32 * COLUMN, TICK_X[i + side], tick);
        let y = |edge: &[f32; 2], more: f32, side: usize| {
            mix(edge[side] + slide, TICK_Y[i + side] + more, tick)
        };
        let half = {
            let least = place.wave.bar / 2.0;
            let most = place.wave.tall / 2.0;
            mix(least, most, pose.level[i].clamp(0.0, 1.0))
        };
        let middle = place.at.0 + (i as f32 - (COLUMNS - 1) as f32 / 2.0) * place.wave.pitch;
        let corner = |side: usize, low: bool| {
            let edge = if low { &closed.bottom } else { &closed.top };
            let more = if low { TICK_THICK } else { 0.0 };
            let shut = (left + x(side) * unit, up + y(edge, more, side) * unit);
            let out = (
                middle + place.wave.bar * (side as f32 - 0.5),
                place.at.1 + if low { half } else { -half },
            );
            (mix(shut.0, out.0, open), mix(shut.1, out.1, open))
        };
        Self {
            corners: [
                corner(0, false),
                corner(1, false),
                corner(1, true),
                corner(0, true),
            ],
            round: place.wave.bar / 2.0 * open.clamp(0.0, 1.0),
            open: open.clamp(0.0, 1.0),
            tick: tick.clamp(0.0, 1.0),
            upright: open == 1.0,
        }
    }

    /// How far `p` is from its edge; negative inside. `core` is what [`Slice::core`] says.
    #[inline]
    fn away(&self, p: (f32, f32), core: &[(f32, f32); 4]) -> f32 {
        if !self.upright {
            return away(p, core) - self.round;
        }
        // A bar of the voice: a line, as thick as it is round.
        let dx = p.0 - core[0].0;
        let dy = p.1 - p.1.clamp(core[0].1, core[3].1);
        (dx * dx + dy * dy).sqrt() - self.round
    }

    /// The same shape, smaller by the roundness of its corners.
    fn core(&self) -> [(f32, f32); 4] {
        let [a, b, c, d] = self.corners;
        let r = self.round;
        if r < 0.01 {
            return self.corners;
        }
        let wide = (b.0 - a.0).max(1e-3);
        let r_x = r.min(wide / 2.0 - 1e-3).max(0.0);
        let (up, down) = ((b.1 - a.1) / wide, (c.1 - d.1) / wide);
        let edge = |y: f32, slope: f32, by: f32| {
            let lift = by * (1.0 + slope * slope).sqrt();
            (y + slope * r_x + lift, y + slope * (wide - r_x) + lift)
        };
        let (mut t0, mut t1) = edge(a.1, up, r);
        let (mut b0, mut b1) = edge(d.1, down, -r);
        // Too thin for its corners there: a point.
        if t0 > b0 {
            t0 = (t0 + b0) / 2.0;
            b0 = t0;
        }
        if t1 > b1 {
            t1 = (t1 + b1) / 2.0;
            b1 = t1;
        }
        let (x0, x1) = (a.0 + r_x, b.0 - r_x);
        [(x0, t0), (x1, t1), (x1, b1), (x0, b0)]
    }
}

/// Draws the mark, and its light around it, on what is there.
pub fn draw(pm: &mut Pixmap, clip: Option<&Mask>, pose: &Pose, place: &Place, ink: &Ink) {
    let s = place.scale;
    let unit = place.width / WIDE;
    let slices: [Slice; COLUMNS] = std::array::from_fn(|i| Slice::new(i, pose, place));
    let cores = slices.each_ref().map(Slice::core);
    let (left, up) = (
        place.at.0 - place.width / 2.0,
        place.at.1 - TALL * unit / 2.0,
    );
    let letter = LETTER.map(|part| part.map(|(x, y)| (left + x * COLUMN * unit, up + y * unit)));

    let (runs, at) = (pose.run.0.clamp(0.0, 1.0), pose.run.1);
    let power = ink.tint.power();
    let open = slices.iter().map(|c| c.open).sum::<f32>() / COLUMNS as f32;
    let ticked = slices.iter().map(|c| c.tick).sum::<f32>() / COLUMNS as f32;
    let shut = (1.0 - open) * (1.0 - ticked);
    let light = pose.light.clamp(0.0, 1.4);
    let faces = float(ink.faces);
    // Next to a white light, a white ribbon steps back.
    let bright = f32::from(u8::from(faces.iter().sum::<f32>() > 1.8));
    let step_back = 1.0 - (0.60 - 0.22 * runs) * ink.tint.pale() * bright;
    let [near, far] = [ink.tint.at(0.0), ink.tint.at(0.5)];
    let shine = ink.shine * light * power;
    let reach = place.width * 0.62;
    let spots = spots(at).map(|(x, y)| (left + x * COLUMN * unit, up + y * unit));

    // The whole of it, with its light.
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in slices.iter().flat_map(|c| c.corners) {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    let room = if shine > 0.0 { reach } else { 1.0 } + 1.0 / s;
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let first = |v: f32| ((v - room) * s).floor().max(0.0) as usize;
    let last = |v: f32, most: usize| (((v + room) * s).ceil().max(0.0) as usize).min(most);
    let (cols, rows) = (first(x0)..last(x1, w), first(y0)..last(y1, h));
    let seen = clip.map(Mask::data);
    let px = pm.pixels_mut();

    for row in rows {
        for col in cols.clone() {
            let i = row * w + col;
            let cover = seen.map_or(1.0, |m| f32::from(m[i]) / 255.0) * ink.alpha;
            if cover <= 0.0 {
                continue;
            }
            let p = ((col as f32 + 0.5) / s, (row as f32 + 0.5) / s);
            let mut sum = [0.0f32; 3];
            let mut whole = 0.0f32;
            let mut nearest = f32::MAX;
            for (k, slice) in slices.iter().enumerate() {
                let d = slice.away(p, &cores[k]);
                nearest = nearest.min(d);
                let a = (0.5 - d * s).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let mut c = faces;
                let mut a = a;
                if slice.open < 1.0 && slice.tick < 1.0 {
                    // Where the pixel is on the closed mark; the column takes its part along.
                    let g = (
                        (p.0 - left) / (COLUMN * unit),
                        (p.1 - up) / unit - pose.slide[k],
                    );
                    let (shut, there) = part_at(k, g, unit * s, |part| match part {
                        Part::Face(bright) => {
                            let k = f32::from(bright) / 255.0 * step_back;
                            (faces.map(|v| v * k), 1.0)
                        }
                        // Without a light the T is a gap.
                        Part::Light => (letter_colour(g, near, far, light, (runs, at)), power),
                    });
                    c = mix3(shut, faces, slice.tick);
                    a *= mix(there, 1.0, slice.open.max(slice.tick));
                }
                if slice.open > 0.0 {
                    // Lit from below: white at the top, the colour of the light at the foot.
                    let [top, _, foot, _] = slice.corners;
                    let t = ((p.1 - top.1) / (foot.1 - top.1).max(0.1)).clamp(0.0, 1.0);
                    let side = k as f32 / (COLUMNS - 1) as f32 * 0.55;
                    let lit = smooth(t * 1.15 - 0.05) * power;
                    c = mix3(c, mix3(faces, ink.tint.at(side), lit), slice.open);
                }
                for j in 0..3 {
                    sum[j] += c[j] * a;
                }
                whole += a;
            }
            // Columns that touch share a pixel: together they cover it once.
            let over = whole.max(1.0);
            let whole = whole.min(1.0);
            let sum = sum.map(|v| v / over);

            let mut add = [0.0f32; 3];
            if shine > 0.0 && whole < 1.0 {
                let fall = |d: f32| {
                    let t = (1.0 - d.max(0.0) / reach).max(0.0);
                    t * t * t
                };
                let from_letter = if shut > 0.01 {
                    away(p, &letter[0]).min(away(p, &letter[1]))
                } else {
                    f32::MAX
                };
                // It goes with the light that runs along the T.
                let spot = |q: (f32, f32)| {
                    let d = (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2);
                    (-d / (reach * reach * 0.30)).exp()
                };
                let runs = if runs > 0.0 {
                    let [bar, stem] = spots.map(spot);
                    mix(1.0, 0.10 + 1.05 * bar.max(stem), runs)
                } else {
                    1.0
                };
                let glow = shut * 0.50 * runs * fall(from_letter)
                    + open * 0.36 * fall(nearest)
                    + (1.0 - open) * ticked * 0.20 * fall(nearest);
                // Deeper in colour the further it gets.
                let c = mix3(far, near, smooth(glow * 2.4));
                add = c.map(|v| v * glow * shine);
            }
            put(
                &mut px[i],
                sum,
                whole * cover,
                add.map(|v| v * cover * (1.0 - whole)),
                (col, row),
            );
        }
    }
}

/// The colour of column `k` at `g` of the closed mark, and how much of it is there. Folds are as
/// soft as one pixel.
fn part_at(
    k: usize,
    g: (f32, f32),
    pixels: f32,
    colour: impl Fn(Part) -> ([f32; 3], f32),
) -> ([f32; 3], f32) {
    let column = &CLOSED[k];
    let u = (g.0 - k as f32).clamp(0.0, 1.0);
    let (mut c, mut a) = colour(column.parts[0]);
    for (fold, part) in column.folds.iter().zip(&column.parts[1..]) {
        let y = mix(fold[0], fold[1], u);
        // Folds run at 30°.
        let t = ((g.1 - y) * pixels * COLUMN + 0.5).clamp(0.0, 1.0);
        if t > 0.0 {
            let (next, there) = colour(*part);
            c = mix3(c, next, t);
            a = mix(a, there, t);
        }
    }
    (c, a)
}

/// Where the running light is on the closed mark: from the end of the bar to its middle, and on
/// from there both ways.
pub(crate) fn spots(at: f32) -> [(f32, f32); 2] {
    let along = at * 3.4;
    let x = (4.0 - along).max(1.0);
    let bar = (x, 1.0 + (4.0 - x) * 0.5);
    let stem = if along > 1.5 {
        (2.5, (1.75 + along - 1.5).min(3.75))
    } else {
        bar
    };
    [bar, stem]
}

/// The T at `g`: hot at its foot, deeper towards the end of its bar, with the light that runs
/// along it.
fn letter_colour(
    g: (f32, f32),
    near: [f32; 3],
    far: [f32; 3],
    light: f32,
    (runs, at): (f32, f32),
) -> [f32; 3] {
    // How far along the T: 0 at the right end of the bar, the stem leaves in its middle.
    let under = g.1 - (3.0 - (g.0 - 1.0) * 0.5);
    let along = if under > 0.0 { 1.5 + under } else { 4.0 - g.0 } / 3.4;
    let steady = mix3(far, near, smooth(g.1 / 3.6));
    let d = (along - at) / 0.30;
    let spot = (-d * d).exp();
    let lit = mix(1.0, 0.22 + 0.95 * spot, runs) * light.clamp(0.12, 1.0);
    let hot = (spot * runs * 0.34 + (light - 1.0).max(0.0) * 0.5).min(0.6);
    mix3(steady.map(|v| v * lit), [lit.min(1.0); 3], hot)
}

/// Grain that the eye does not see, instead of the steps it would see in a soft light.
pub(crate) fn grain((x, y): (usize, usize)) -> f32 {
    // SAFETY: a place in a picture times less than one, and 53 at most: never near the end of
    // an `i32`, never negative. `fract` takes many times as long.
    let part = |v: f32| v - unsafe { v.to_int_unchecked::<i32>() } as f32;
    part(part(0.067_110_56 * x as f32 + 0.005_837_15 * y as f32) * 52.982_918) - 0.5
}

/// Puts `c` over a pixel with `a`, and adds a light to it.
pub(crate) fn put(
    px: &mut PremultipliedColorU8,
    c: [f32; 3],
    a: f32,
    add: [f32; 3],
    at: (usize, usize),
) {
    let alpha = mix(f32::from(px.alpha()), 255.0, a);
    let grain = grain(at);
    let under = [px.red(), px.green(), px.blue()];
    let [r, g, b] = [0, 1, 2].map(|i| {
        let v = c[i] * a * 255.0 + f32::from(under[i]) * (1.0 - a);
        // Light on light: it comes closer to full, and never past it.
        let lit = v + add[i] * (alpha - v).max(0.0);
        (lit + if add[i] > 0.0 { grain } else { 0.0 } + 0.5).clamp(0.0, 255.0)
    });
    let alpha = (alpha + 0.5).min(255.0) as u8;
    let of = |v: f32| (v as u8).min(alpha);
    if let Some(p) = PremultipliedColorU8::from_rgba(of(r), of(g), of(b), alpha) {
        *px = p;
    }
}

const STILL: Wave = Wave {
    bar: 0.0,
    pitch: 0.0,
    tall: 0.0,
};

/// The app's icon: the mark on black, and its light on the ground under it.
pub fn app_icon(size: u32) -> Pixmap {
    let mut pm = Pixmap::new(size, size).expect("an icon has a size");
    let s = size as f32;
    // Room at the edges of the large sizes, as Windows' own icons have; none to spare in small ones.
    let edge = if size >= 48 { s * 0.045 } else { 0.0 };
    let side = s - 2.0 * edge;
    let half = side / 2.0;
    let w = size as usize;
    for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
        // A square with the soft, continuous corners of a modern icon.
        let (u, v) = ((x - s / 2.0).abs() / half, (y - s / 2.0).abs() / half);
        let d = (u.powi(5) + v.powi(5)).powf(0.2);
        let a = ((1.0 - d) * half + 0.5).clamp(0.0, 1.0);
        if a <= 0.0 {
            continue;
        }
        let down = ((y - edge) / side).clamp(0.0, 1.0);
        let ground = mix(0.115, 0.0, smooth(down * 1.25));
        let (dx, dy) = (
            (x - s / 2.0) / (side * 0.82),
            (y - edge - side * 1.05) / (side * 0.62),
        );
        let t = (1.0 - (dx * dx + dy * dy).sqrt()).max(0.0);
        let deep = mix3(tint::RED.at(0.9), tint::RED.at(0.45), smooth(t * 1.5));
        let glow = mix3(deep, [1.0, 0.36, 0.22], smooth(t * 1.35 - 0.35));
        let k = 1.0 - (-4.4 * t * t).exp();
        let c = [0, 1, 2].map(|j| ground + glow[j] * k * (1.0 - ground));
        put(px, c, a, [0.0; 3], (i % w, i / w));
    }
    let width = side
        * match size {
            0..=20 => 0.80,
            21..=32 => 0.74,
            33..=47 => 0.68,
            _ => 0.615,
        };
    let place = Place {
        at: (s / 2.0, edge + side * 0.492),
        width,
        wave: STILL,
        scale: 1.0,
    };
    let pose = Pose {
        light: 1.0,
        ..Pose::default()
    };
    let ink = Ink {
        faces: Rgb(255, 255, 255),
        tint: tint::RED,
        shine: 0.7,
        alpha: 1.0,
    };
    draw(&mut pm, None, &pose, &place, &ink);
    pm
}

/// The mark alone, on nothing, `size` wide: for paper and for windows.
pub fn picture(size: u32, faces: Rgb, tint: Tint) -> Pixmap {
    let mut pm = Pixmap::new(size, size).expect("a mark has a size");
    let s = size as f32;
    let place = Place {
        at: (s / 2.0, s / 2.0),
        width: s * WIDE / TALL,
        wave: STILL,
        scale: 1.0,
    };
    let pose = Pose {
        light: 1.0,
        ..Pose::default()
    };
    let ink = Ink {
        faces,
        tint,
        shine: 0.0,
        alpha: 1.0,
    };
    draw(&mut pm, None, &pose, &place, &ink);
    pm
}

/// Straight (not premultiplied) RGBA bytes, as window icons and textures expect.
pub fn to_rgba(pm: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pm.data().len());
    for p in pm.pixels() {
        let c = p.demultiply();
        out.extend([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    out
}
