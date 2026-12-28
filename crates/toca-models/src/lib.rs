//! Claude, by the person's account or by a key, the planner prompt and the action line parser.
#![forbid(unsafe_code)]

pub mod anthropic;
pub mod catalog;
mod lines;
pub mod mailbox;
pub mod parse;
pub mod program;
pub mod prompt;
pub mod select;

pub use anthropic::{Claude, ClaudeConfig};
pub use catalog::{MODELS, ModelInfo};
pub use mailbox::Mailbox;
pub use parse::{ParseError, parse_line, parse_plan};
pub use program::{ClaudeProgram, ProgramConfig};
pub use select::{AnyProvider, Setup};
