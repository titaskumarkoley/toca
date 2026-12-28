//! Settings and secrets. Keys are kept in the operating system's credential store (Windows
//! Credential Manager), never in a file Toca writes.

pub mod paths;
pub mod secrets;
pub mod settings;

pub use secrets::{Secret, mask};
pub use settings::{Phrase, Reminder, Settings};
