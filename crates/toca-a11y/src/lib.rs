//! Accessibility-tree snapshots: the controls, pages and windows of other programs.

#[cfg(windows)]
pub mod win;

#[cfg(windows)]
pub use win::{Caret, PageText, Selected, UiaTree, list_windows};

use toca_core::Rect;

/// Most elements a snapshot lists.
pub const MAX_ELEMENTS: usize = 300;

/// Returns `true` when `el`'s center lies inside `container`.
/// When `container` is empty, returns `true` so callers do not drop elements blindly.
pub fn center_inside(el: Rect, container: Rect) -> bool {
    if container.w <= 0 || container.h <= 0 {
        return true;
    }
    let cx = el.x + el.w / 2;
    let cy = el.y + el.h / 2;
    cx >= container.x
        && cx <= container.x + container.w
        && cy >= container.y
        && cy <= container.y + container.h
}
