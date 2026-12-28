//! Physical pixels ↔ the normalised 0..=65535 units `SendInput` uses for absolute moves over
//! the whole virtual desktop.

use toca_core::{Point, Rect};

/// Physical pixel → normalised units. `desk` is the virtual desktop (it can start at a
/// negative origin when a monitor sits left of or above the primary).
pub fn to_normalized(desk: Rect, p: Point) -> (i32, i32) {
    let span = |len: i32| (len - 1).max(1) as f64;
    let nx = ((p.x - desk.x) as f64 * 65535.0 / span(desk.w)).round() as i32;
    let ny = ((p.y - desk.y) as f64 * 65535.0 / span(desk.h)).round() as i32;
    (nx.clamp(0, 65535), ny.clamp(0, 65535))
}
