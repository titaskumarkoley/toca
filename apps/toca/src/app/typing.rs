//! A command typed on the bar instead of said.

use toca_overlay::View;
use toca_overlay::bar::{Caret, typing::Edit};

use super::TocaApp;
use crate::ui::still;
use crate::win::Talk;

/// Commands that ↑ brings back.
const RECENT: usize = 20;

#[derive(Default)]
pub struct Typing {
    pub open: bool,
    text: String,
    caret: Caret,
    /// When the caret last moved. It shows for a moment before it blinks again.
    moved: f64,
    /// What was written before ↑ put an earlier command there.
    draft: String,
    at: Option<usize>,
    /// The newest first.
    recent: Vec<String>,
}

impl Typing {
    pub fn remember(&mut self, task: &str) {
        self.recent.retain(|r| r != task);
        self.recent.insert(0, task.to_string());
        self.recent.truncate(RECENT);
    }

    fn set(&mut self, text: String) {
        self.caret = Caret::end_of(&text);
        self.text = text;
    }
}

impl TocaApp {
    pub(super) fn open_typing(&mut self) {
        if self.flight.is_some() || self.voice.listening() {
            return;
        }
        if !self.bar_keys {
            self.shortcuts.remember_front();
        }
        self.make_room();
        self.about = Talk::Action;
        self.typing.open = true;
        self.typing.at = None;
        self.typing.set(String::new());
        self.take_keys = true;
    }

    pub(super) fn close_typing(&mut self) {
        self.typing.open = false;
        self.let_go_of_keys();
    }

    pub(super) fn edit_line(&mut self, edit: &Edit) {
        if !self.typing.open {
            return;
        }
        self.typing.moved = self.now();
        let t = &mut self.typing;
        let mut caret = t.caret;
        caret.apply(&mut t.text, edit);
        t.caret = caret;
        if matches!(edit, Edit::Insert(_)) {
            t.at = None;
        }
    }

    /// Copies what is selected, and takes it away if `cut`.
    pub(super) fn copy_line(&mut self, cut: bool) {
        let t = &self.typing;
        let Some(text) = t.text.get(t.caret.selected()).filter(|s| !s.is_empty()) else {
            return;
        };
        self.ctx.copy_text(text.to_string());
        if cut {
            self.edit_line(&Edit::Insert(String::new()));
        }
    }

    /// Like a terminal: up goes back through the commands, down comes forward again and ends at
    /// what was written.
    pub(super) fn recall(&mut self, up: bool) {
        let t = &mut self.typing;
        if !t.open || t.recent.is_empty() {
            return;
        }
        if t.at.is_none() {
            t.draft = t.text.clone();
        }
        t.at = match (t.at, up) {
            (None, true) => Some(0),
            (Some(i), true) => Some((i + 1).min(t.recent.len() - 1)),
            (None | Some(0), false) => None,
            (Some(i), false) => Some(i - 1),
        };
        let text =
            t.at.map_or_else(|| t.draft.clone(), |i| t.recent[i].clone());
        t.set(text);
    }

    pub(super) fn submit_line(&mut self) {
        let text = self.typing.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.close_typing();
        self.typing.remember(&text);
        self.order(&text, None, None);
    }

    pub(super) fn typing_view(&self, now: f64) -> View {
        let t = &self.typing;
        View::Type {
            text: t.text.clone(),
            empty: "Type what to do".into(),
            focused: self.bar_keys,
            caret_on: still() || (now - t.moved).rem_euclid(1.06) < 0.6,
            caret: t.caret,
        }
    }
}
