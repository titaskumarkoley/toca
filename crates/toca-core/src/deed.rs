//! An action in the words of the person watching.

use crate::{Action, MouseButton, ScrollDir, escape_untrusted_text};

/// The most shown of a typed line, and of a control's name.
const LINE: usize = 44;
const NAME: usize = 32;

/// `text` on one line, in quotes, cut after `most` characters.
fn quoted(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = escape_untrusted_text(&line);
    match line.char_indices().nth(most) {
        Some((end, _)) => format!("“{}…”", line[..end].trim_end()),
        None => format!("“{line}”"),
    }
}

/// `ctrl+shift+s` as people write it: `Ctrl+Shift+S`.
fn keys(chord: &str) -> String {
    let caps = chord.split('+').map(|key| {
        let mut letters = key.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    });
    caps.collect::<Vec<_>>().join("+")
}

impl Action {
    /// What this action does: `Clicks “Send”`. `on` is the name of the control it lands on, if
    /// that has one. With `hide`, typed text is only counted: it may be a password.
    pub fn deed(&self, on: Option<&str>, hide: bool) -> String {
        let on = on.map(str::trim).filter(|n| !n.is_empty());
        let at = |verb: &str| match on {
            Some(name) => format!("{verb} {}", quoted(name, NAME)),
            None => format!("{verb} a spot on the screen"),
        };
        match self {
            Action::Click { button, count, .. } => at(match (button, count) {
                (MouseButton::Right, _) => "Right-clicks",
                (MouseButton::Middle, _) => "Middle-clicks",
                (_, 2) => "Double-clicks",
                _ => "Clicks",
            }),
            Action::Type { text, .. } => {
                let enter = text.ends_with(['\n', '\r']);
                let line = text.trim_end_matches(['\n', '\r']);
                if line.is_empty() {
                    return "Presses Enter".into();
                }
                let what = match (hide, line.chars().count()) {
                    (true, 1) => "1 character".into(),
                    (true, n) => format!("{n} characters"),
                    (false, _) => quoted(line, LINE),
                };
                let into = on.map_or(String::new(), |n| format!(" into {}", quoted(n, NAME)));
                let then = if enter { ", then presses Enter" } else { "" };
                format!("Types {what}{into}{then}")
            }
            Action::Key(chord) => format!("Presses {}", keys(&chord.to_string())),
            Action::Scroll { dir, .. } => format!(
                "Scrolls {}",
                match dir {
                    ScrollDir::Up => "up",
                    ScrollDir::Down => "down",
                    ScrollDir::Left => "left",
                    ScrollDir::Right => "right",
                }
            ),
            Action::Drag { .. } => at("Drags to"),
            Action::Focus(what) => format!("Switches to {}", quoted(what, LINE)),
            Action::Open(what) => format!("Opens {}", quoted(what, LINE)),
            Action::Wait { ms } => format!("Waits {:.1} s", f64::from(*ms) / 1000.0),
            Action::Look => "Looks again".into(),
            Action::Hold { .. } => "Asks before the next action".into(),
            Action::Say(text) => format!("Says {}", quoted(text, LINE)),
            Action::Note(text) => format!("Notes {}", quoted(text, LINE)),
            Action::Tool { name, .. } => format!("Calls {name}"),
            Action::Waypoint(text) => text.clone(),
            Action::Task(_) => "Updates its list".into(),
            Action::Done => "Finishes".into(),
        }
    }
}
