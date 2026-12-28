//! Draws egui's triangles on the CPU.
//!
//! The panels are small, still most of the time and shown now and then: a GPU context for them
//! costs over 200 MB of driver memory in a process that is meant to sit in the tray all day.
//!
//! What egui hands over is simple: triangles with premultiplied colours, blended in gamma
//! space, with one texture that holds the glyphs. Edges are already softened in the mesh, so a
//! pixel belongs to a triangle when its centre does (the same rule a GPU follows, so triangles
//! that share an edge neither overlap nor leave a gap).

use std::collections::HashMap;

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{Color32, Rect, TextureId, TexturesDelta};

/// The window's pixels, `0xFFRRGGBB`, row by row.
#[derive(Default)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Default)]
pub struct Painter {
    pub canvas: Canvas,
    textures: HashMap<TextureId, Texture>,
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
}

/// Pixels, as edges: `x0..x1`, `y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clip {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Painter {
    /// Takes over the glyphs egui drew since the last frame.
    pub fn update(&mut self, mut delta: TexturesDelta) {
        for (id, changes) in std::mem::take(&mut delta.set) {
            for change in changes {
                self.set(id, &change);
            }
        }
        for id in std::mem::take(&mut delta.free) {
            self.textures.remove(&id);
        }
    }

    fn set(&mut self, id: TextureId, change: &ImageDelta) {
        let ImageData::Color(image) = &change.image;
        let [w, h] = image.resolution();
        match change.pos {
            None => {
                self.textures.insert(
                    id,
                    Texture {
                        width: w,
                        height: h,
                        pixels: image.pixels().to_vec(),
                    },
                );
            }
            Some([x, y]) => {
                if let Some(t) = self.textures.get_mut(&id)
                    && x + w <= t.width
                    && y + h <= t.height
                {
                    for (row, from) in image.pixels().chunks_exact(w).enumerate() {
                        let at = (y + row) * t.width + x;
                        t.pixels[at..at + w].copy_from_slice(from);
                    }
                }
            }
        }
    }

    /// Draws one frame, `width` × `height` pixels, over `background`.
    pub fn paint(
        &mut self,
        [width, height]: [usize; 2],
        background: Color32,
        shapes: &[ClippedPrimitive],
        pixels_per_point: f32,
    ) {
        let c = &mut self.canvas;
        (c.width, c.height) = (width, height);
        c.pixels.clear();
        c.pixels.resize(width * height, opaque(background));
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in shapes
        {
            // Toca draws nothing with callbacks: they need a GPU.
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let Some(clip) = clip(*clip_rect, pixels_per_point, width, height) else {
                continue;
            };
            if let Some(texture) = self.textures.get(&mesh.texture_id) {
                draw(c, texture, clip, mesh, pixels_per_point);
            }
        }
    }
}

fn clip(r: Rect, scale: f32, width: usize, height: usize) -> Option<Clip> {
    let edge = |v: f32, max: usize| (v * scale).round().clamp(0.0, max as f32) as usize;
    let c = Clip {
        x0: edge(r.min.x, width),
        y0: edge(r.min.y, height),
        x1: edge(r.max.x, width),
        y1: edge(r.max.y, height),
    };
    (c.x0 < c.x1 && c.y0 < c.y1).then_some(c)
}

/// A corner in pixels and texels.
#[derive(Clone, Copy)]
struct Corner {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    color: Color32,
}

fn draw(canvas: &mut Canvas, texture: &Texture, clip: Clip, mesh: &Mesh, scale: f32) {
    let corner = |i: u32| {
        let v: &Vertex = &mesh.vertices[i as usize];
        Corner {
            x: v.pos.x * scale,
            y: v.pos.y * scale,
            u: v.uv.x * texture.width as f32,
            v: v.uv.y * texture.height as f32,
            color: v.color,
        }
    };
    let mut rest = mesh.indices.as_slice();
    while let [a, b, c, tail @ ..] = rest {
        let (a, b, c) = (corner(*a), corner(*b), corner(*c));
        // A glyph (or any upright box) is two triangles over the same four corners.
        if let [c2, b2, d, after @ ..] = tail
            && (*c2, *b2) == (rest[2], rest[1])
        {
            let d = corner(*d);
            if upright(&a, &b, &c, &d) {
                rectangle(canvas, texture, clip, &a, &d);
                rest = after;
                continue;
            }
        }
        triangle(canvas, texture, clip, [a, b, c]);
        rest = tail;
    }
}

/// Whether the corners (top left, top right, bottom left, bottom right) are a box of one colour.
fn upright(a: &Corner, b: &Corner, c: &Corner, d: &Corner) -> bool {
    a.y == b.y
        && c.y == d.y
        && a.x == c.x
        && b.x == d.x
        && a.v == b.v
        && c.v == d.v
        && a.u == c.u
        && b.u == d.u
        && a.x <= d.x
        && a.y <= d.y
        && a.color == b.color
        && a.color == c.color
        && a.color == d.color
}

/// The first pixel whose centre is at or past `edge`.
fn first(edge: f32) -> f32 {
    (edge - 0.5).ceil()
}

/// The pixels between two edges, within `lo..hi`.
fn between(from: f32, to: f32, lo: usize, hi: usize) -> std::ops::Range<usize> {
    let from = first(from).clamp(lo as f32, hi as f32) as usize;
    let to = first(to).clamp(lo as f32, hi as f32) as usize;
    from..to.max(from)
}

fn rectangle(canvas: &mut Canvas, texture: &Texture, clip: Clip, a: &Corner, d: &Corner) {
    let xs = between(a.x, d.x, clip.x0, clip.x1);
    let ys = between(a.y, d.y, clip.y0, clip.y1);
    if xs.is_empty() || ys.is_empty() {
        return;
    }
    let (du, dv) = ((d.u - a.u) / (d.x - a.x), (d.v - a.v) / (d.y - a.y));
    let u = a.u + (xs.start as f32 + 0.5 - a.x) * du;
    let v = a.v + (ys.start as f32 + 0.5 - a.y) * dv;
    if du == 0.0 && dv == 0.0 {
        let color = times(a.color, texture.nearest(u, v));
        for y in ys {
            fill(canvas.row(y, &xs), color);
        }
        return;
    }
    // egui puts glyphs on whole pixels: then a texel is a pixel, and nothing needs smoothing.
    let on_pixels = |start: f32, step: f32| {
        (step - 1.0).abs() < 1e-3 && ((start - start.floor()) - 0.5).abs() < 0.05
    };
    let copy = on_pixels(u, du) && on_pixels(v, dv);
    for (j, y) in ys.enumerate() {
        let v = v + j as f32 * dv;
        let row = canvas.row(y, &xs);
        if copy {
            let texels = texture.row(v as usize, u as usize, row.len());
            for (px, t) in row.iter_mut().zip(texels) {
                *px = over(*px, times(a.color, *t));
            }
        } else {
            for (i, px) in row.iter_mut().enumerate() {
                let t = texture.smooth(u + i as f32 * du, v);
                *px = over(*px, times(a.color, t));
            }
        }
    }
}

fn triangle(canvas: &mut Canvas, texture: &Texture, clip: Clip, mut p: [Corner; 3]) {
    // Top to bottom, so an edge gives the same numbers in both triangles that share it.
    p.sort_by(|a, b| a.y.total_cmp(&b.y));
    let [a, b, c] = p;
    let ys = between(a.y, c.y, clip.y0, clip.y1);
    let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
    if ys.is_empty() || area == 0.0 {
        return;
    }
    let edge = |from: &Corner, to: &Corner, y: f32| {
        from.x + (y - from.y) * (to.x - from.x) / (to.y - from.y)
    };
    // How a value given at the corners changes per pixel to the right and per pixel down.
    let slope = |at: fn(&Corner) -> f32| {
        let (ab, ac) = (at(&b) - at(&a), at(&c) - at(&a));
        (
            (ab * (c.y - a.y) - ac * (b.y - a.y)) / area,
            (ac * (b.x - a.x) - ab * (c.x - a.x)) / area,
        )
    };
    let textured = a.u != b.u || a.u != c.u || a.v != b.v || a.v != c.v;
    let flat = a.color == b.color && a.color == c.color;
    let solid = times(a.color, texture.nearest(a.u, a.v));
    let tint = if textured {
        Color32::WHITE
    } else {
        texture.nearest(a.u, a.v)
    };
    let slopes: [(f32, f32); 4] = [
        slope(|p| f32::from(p.color.r())),
        slope(|p| f32::from(p.color.g())),
        slope(|p| f32::from(p.color.b())),
        slope(|p| f32::from(p.color.a())),
    ];
    let from = a.color.to_array().map(f32::from);
    let (su, sv) = (slope(|p| p.u), slope(|p| p.v));
    for y in ys {
        let yc = y as f32 + 0.5;
        let long = edge(&a, &c, yc);
        let short = if yc < b.y {
            edge(&a, &b, yc)
        } else {
            edge(&b, &c, yc)
        };
        let xs = between(long.min(short), long.max(short), clip.x0, clip.x1);
        if xs.is_empty() {
            continue;
        }
        let (dx, dy) = (xs.start as f32 + 0.5 - a.x, yc - a.y);
        let row = canvas.row(y, &xs);
        if flat && !textured {
            fill(row, solid);
            continue;
        }
        let mut color: [f32; 4] =
            std::array::from_fn(|i| from[i] + slopes[i].0 * dx + slopes[i].1 * dy);
        let (mut u, mut v) = (a.u + su.0 * dx + su.1 * dy, a.v + sv.0 * dx + sv.1 * dy);
        for px in row {
            let [r, g, b, alpha] = color.map(|v| (v + 0.5) as u8);
            let c = Color32::from_rgba_premultiplied(r, g, b, alpha);
            let t = if textured { texture.smooth(u, v) } else { tint };
            *px = over(*px, times(c, t));
            for (c, (step, _)) in color.iter_mut().zip(slopes) {
                *c += step;
            }
            u += su.0;
            v += sv.0;
        }
    }
}

impl Canvas {
    fn row(&mut self, y: usize, xs: &std::ops::Range<usize>) -> &mut [u32] {
        let at = y * self.width;
        &mut self.pixels[at + xs.start..at + xs.end]
    }
}

impl Texture {
    fn texel(&self, x: usize, y: usize) -> Color32 {
        let (x, y) = (x.min(self.width - 1), y.min(self.height - 1));
        self.pixels[y * self.width + x]
    }

    fn nearest(&self, u: f32, v: f32) -> Color32 {
        self.texel(u.max(0.0) as usize, v.max(0.0) as usize)
    }

    fn row(&self, y: usize, x: usize, n: usize) -> &[Color32] {
        let at = y.min(self.height - 1) * self.width;
        &self.pixels[at + x.min(self.width)..at + (x + n).min(self.width)]
    }

    /// The four texels around a point, weighted by how near they are.
    fn smooth(&self, u: f32, v: f32) -> Color32 {
        let (u, v) = ((u - 0.5).max(0.0), (v - 0.5).max(0.0));
        let (x, y) = (u as usize, v as usize);
        let (fx, fy) = (u - x as f32, v - y as f32);
        let near = [
            (self.texel(x, y), (1.0 - fx) * (1.0 - fy)),
            (self.texel(x + 1, y), fx * (1.0 - fy)),
            (self.texel(x, y + 1), (1.0 - fx) * fy),
            (self.texel(x + 1, y + 1), fx * fy),
        ];
        let mut sum = [0.5f32; 4];
        for (c, weight) in near {
            for (s, v) in sum.iter_mut().zip(c.to_array()) {
                *s += f32::from(v) * weight;
            }
        }
        let [r, g, b, a] = sum.map(|v| v as u8);
        Color32::from_rgba_premultiplied(r, g, b, a)
    }
}

fn opaque(c: Color32) -> u32 {
    0xff00_0000 | u32::from(c.r()) << 16 | u32::from(c.g()) << 8 | u32::from(c.b())
}

/// `a * b / 255`, rounded.
fn mul(a: u8, b: u8) -> u8 {
    let v = u32::from(a) * u32::from(b) + 128;
    ((v + (v >> 8)) >> 8) as u8
}

/// A colour seen through a texel.
fn times(c: Color32, t: Color32) -> Color32 {
    if t == Color32::WHITE {
        return c;
    }
    if t == Color32::TRANSPARENT {
        return t;
    }
    Color32::from_rgba_premultiplied(
        mul(c.r(), t.r()),
        mul(c.g(), t.g()),
        mul(c.b(), t.b()),
        mul(c.a(), t.a()),
    )
}

fn fill(row: &mut [u32], c: Color32) {
    if c.a() == 255 {
        row.fill(opaque(c));
    } else if c != Color32::TRANSPARENT {
        for px in row {
            *px = over(*px, c);
        }
    }
}

/// `c` (premultiplied) on top of an opaque pixel.
fn over(under: u32, c: Color32) -> u32 {
    if c.a() == 255 {
        return opaque(c);
    }
    if c == Color32::TRANSPARENT {
        return under;
    }
    let rest = 255 - c.a();
    let channel = |shift: u32, add: u8| {
        u32::from(mul((under >> shift) as u8, rest).saturating_add(add)) << shift
    };
    0xff00_0000 | channel(16, c.r()) | channel(8, c.g()) | channel(0, c.b())
}
