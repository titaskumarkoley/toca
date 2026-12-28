//! What Toca draws on screen itself: its mark, the bar (see [`bar`]), and the light round the
//! screen while a command runs.

pub mod bar;
mod layered;
mod light;
pub mod mark;
mod pace;
mod screen;
pub mod spring;
mod system;
pub mod system_fonts;
mod text;
pub mod tint;
mod window;

pub use bar::{Hit, Stage, View, typing};
pub use light::Light;
pub use screen::Screen;
pub use system::animations_enabled;
pub use tint::Tint;
pub use tiny_skia::Pixmap;
pub use window::{Bar, BarEvent, BarState, Grip};

/// Red, green, blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);
