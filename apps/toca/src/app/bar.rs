//! What the bar shows, and what a press on it does.

use std::time::{Duration, Instant};

use toca_core::RiskClass;
use toca_overlay::bar::Stage;
use toca_overlay::tint::{MOON, RED};
use toca_overlay::{BarEvent, BarState, Hit, Screen, Tint, View};

use super::TocaApp;
use super::pages::Page;
use crate::flight::{Answer, PATIENCE};
use crate::instant::Remind;
use crate::model::Fix;
use crate::sound::Ringing;
use crate::ui::still;
use crate::win::{self, Talk};

/// A question that has just come up takes no answer yet: the press was meant for something else.
const TOO_SOON: Duration = Duration::from_millis(450);

/// The longest an alarm rings when nobody is there.
const RINGS: Duration = Duration::from_secs(60);

/// What a button on the bar does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    Page(Page),
    Fix(Fix),
    /// Windows' own page about the microphone.
    WindowsMicrophone,
}

/// A few words, for a moment.
pub struct Note {
    text: String,
    done: bool,
    button: Option<(&'static str, Do)>,
    until: f64,
}

/// How something ended. It stays until it can have been read.
#[derive(Default)]
pub struct Card {
    pub done: bool,
    pub lead: String,
    pub meta: String,
    pub message: String,
    pub fix: Option<Fix>,
    /// The person can answer by typing.
    pub reply: bool,
    pub copied: Option<Instant>,
    /// When it goes. [`TocaApp::show_card`] sets it.
    pub until: f64,
}

/// Timers and reminders whose time has come. They stay until they are closed.
pub struct Due {
    pub lead: &'static str,
    /// How late it is.
    pub meta: String,
    pub text: String,
    /// The person has gone on to something else: what came up since then shows first.
    pub seen: bool,
    /// An alarm, for as long as nobody has reacted. But not forever.
    pub rings: Option<(Ringing, Instant)>,
}

impl Due {
    fn view(&self) -> View {
        View::Answer {
            done: false,
            lead: self.lead.into(),
            meta: self.meta.clone(),
            message: self.text.clone(),
            primary: Some("10 more minutes".into()),
            copied: None,
            reply: false,
        }
    }
}

impl TocaApp {
    pub(super) fn say(&mut self, words: &str, done: bool) {
        let time = if words.is_empty() {
            0.55
        } else {
            2.2 + words.chars().count() as f64 / 40.0
        };
        self.note = Some(Note {
            text: words.into(),
            done,
            button: None,
            until: self.now() + time,
        });
    }

    pub(super) fn say_with(&mut self, words: &str, button: &'static str, what: Do) {
        self.note = Some(Note {
            text: words.into(),
            done: false,
            button: Some((button, what)),
            until: self.now() + 6.0,
        });
    }

    pub(super) fn show_card(&mut self, mut card: Card) {
        self.note = None;
        // About as long as it takes to read twice.
        let letters = card.lead.chars().count() + card.message.chars().count();
        card.until = self.now() + (6.0 + letters as f64 / 9.0).min(90.0);
        self.card = Some(card);
    }

    /// Clears the bar for something new.
    pub(super) fn make_room(&mut self) {
        self.note = None;
        self.card = None;
        if let Some(due) = &mut self.due {
            due.seen = true;
            due.rings = None;
        }
    }

    /// Whether a reminder shows, and not what else there is to show.
    fn due_on_top(&self) -> bool {
        let other = self.typing.open || self.note.is_some() || self.card.is_some();
        self.due.as_ref().is_some_and(|d| !d.seen || !other)
    }

    /// Another app owns a shortcut: say so once, with the way to other keys.
    pub(super) fn tell_keys_taken(&mut self) {
        if self.told_keys {
            return;
        }
        let ours = [Talk::Text, Talk::Action].map(|t| (t, self.shortcuts.is_ours(t)));
        if ours.iter().any(|(_, o)| o.is_none()) {
            return;
        }
        self.told_keys = true;
        if let Some((talk, _)) = ours.iter().find(|(_, o)| *o == Some(false)) {
            let words = format!("Another app uses {}", self.shortcuts.of(*talk).label());
            self.say_with(&words, "Change", Do::Page(Page::General));
        }
    }

    /// The colours the person has picked for this.
    pub(super) fn glow(&self, talk: Talk) -> Tint {
        match talk {
            Talk::Text => Tint::parse(&self.settings.text_glow).unwrap_or(MOON),
            Talk::Action => Tint::parse(&self.settings.action_glow).unwrap_or(RED),
        }
    }

    fn view(&self) -> Option<View> {
        if let Some(q) = &self.question {
            let mut detail = q.deed.clone();
            if let Some(app) = q.app.as_ref().filter(|a| !a.is_empty()) {
                detail = format!("{detail} in {app}");
            }
            return Some(View::Ask {
                question: q.question.clone(),
                detail,
                verb: q.class.verb().into(),
                danger: is_danger(q.class),
                ready: q.shown.elapsed() >= TOO_SOON,
            });
        }
        if self.voice.listening() || self.voice.writing() {
            let listening = self.voice.listening();
            return Some(View::Listen {
                stage: if listening {
                    Stage::Listening
                } else {
                    Stage::Thinking
                },
                words: self.voice.words.clone(),
                tag: if self.voice.in_query() { "SQL" } else { "" },
                empty: match (self.voice.hears(), self.voice.talk) {
                    (false, _) => String::new(),
                    (_, Talk::Text) if self.voice.in_query() => "Say a query".into(),
                    (_, Talk::Text) => "Speak to type".into(),
                    (_, Talk::Action) => "Say what to do".into(),
                },
                hands_free: listening && self.voice.hands_free(),
            });
        }
        if let (Some(_), Some(run)) = (&self.flight, &self.run) {
            return Some(View::Work {
                step: run.step.clone(),
                hint: "Esc twice to stop".into(),
            });
        }
        if self.due_on_top() {
            return self.due.as_ref().map(Due::view);
        }
        if self.typing.open {
            return Some(self.typing_view(self.now()));
        }
        if let Some(n) = &self.note {
            return Some(View::Note {
                text: n.text.clone(),
                done: n.done,
                button: n.button.map(|(words, _)| words.to_string()),
            });
        }
        self.card.as_ref().map(|c| View::Answer {
            done: c.done,
            lead: c.lead.clone(),
            meta: c.meta.clone(),
            message: c.message.clone(),
            primary: c.fix.map(|f| f.label().to_string()),
            // Nobody needs a copy of why something went wrong.
            copied: (!c.message.is_empty() && (c.reply || c.fix.is_none()))
                .then(|| c.copied.is_some_and(|t| t.elapsed().as_secs_f32() < 1.6)),
            reply: c.reply,
        })
    }

    /// Lets go of what has been up long enough, and shows the rest.
    pub(super) fn show_bar(&mut self) {
        let now = self.now();
        let mut again: Option<f64> = None;
        let mut wake = |at: f64| again = Some(again.map_or(at, |a| a.min(at)));
        let calm = !self.hovered && !self.bar_keys;
        let covered = self.due_on_top();
        if let Some(until) = self.note.as_ref().map(|n| n.until) {
            if now >= until && (calm || self.note.as_ref().is_some_and(|n| n.button.is_none())) {
                self.note = None;
            } else {
                wake(until.max(now + 0.1));
            }
        }
        if let Some(card) = &mut self.card {
            if !calm || covered {
                // It is being read, or still has to be: a few seconds more after that.
                card.until = card.until.max(now + 4.0);
            }
            if now >= card.until {
                self.card = None;
            } else {
                wake(card.until);
                if card.copied.is_some_and(|t| t.elapsed().as_secs_f32() < 1.7) {
                    wake(now + 0.2);
                }
            }
        }
        if let Some(due) = &mut self.due
            && let Some((_, since)) = due.rings
        {
            if since.elapsed() >= RINGS {
                due.rings = None;
            } else {
                wake(now + 1.0);
            }
        }
        if let Some(q) = &self.question {
            if q.shown.elapsed() >= PATIENCE {
                self.answer(Answer::No);
                if let Some(run) = &mut self.run {
                    run.why = Some("There was no answer for 5 minutes.".into());
                }
            } else {
                wake(
                    now + if q.shown.elapsed() < TOO_SOON {
                        0.05
                    } else {
                        1.0
                    },
                );
            }
        }
        if self.typing.open && self.bar_keys {
            wake(now + 0.1);
        }
        if let Some(at) = again {
            self.ctx
                .request_repaint_after(Duration::from_secs_f64((at - now).max(0.01)));
        }

        let view = self.view();
        if self.shown.is_none() && view.is_some() {
            self.bar_screen = win::screen_in_use();
        }
        // Any other answer is a card, and that shows only when no reminder is on top.
        let due = self.due_on_top() && matches!(view, Some(View::Answer { .. }));
        let about = if due { Talk::Action } else { self.about };
        let state = view.map(|view| BarState {
            view,
            tint: self.glow(about),
            screen: self.bar_screen,
            place: (self.settings.bar_x, self.settings.bar_y),
            animate: !still(),
            passthrough: self.flight.is_some() && self.question.is_none(),
        });
        if state != self.shown {
            match &state {
                Some(s) => self.bar.show(s.clone()),
                None => {
                    self.hovered = false;
                    self.bar_keys = false;
                    self.bar.hide();
                }
            }
            self.shown = state;
        }
        if self.take_keys && self.shown.is_some() {
            self.take_keys = false;
            win::allow_focus();
            self.bar.focus();
        }
    }

    pub(super) fn bar_events(&mut self) {
        while let Some(event) = self.bar.try_recv() {
            match event {
                BarEvent::Hover(on) => self.hovered = on,
                BarEvent::FocusChanged(on) => self.bar_keys = on,
                BarEvent::Click(hit) => self.on_hit(hit),
                BarEvent::Moved((x, y), screen) => {
                    (self.settings.bar_x, self.settings.bar_y) = (x, y);
                    self.bar_screen = screen;
                    self.save();
                }
                BarEvent::Edit(edit) => self.edit_line(&edit),
                BarEvent::Copy(cut) => self.copy_line(cut),
                BarEvent::HistoryUp => self.recall(true),
                BarEvent::HistoryDown => self.recall(false),
                BarEvent::Submit => match &self.question {
                    // What cannot be undone takes a click, not a key someone may be typing.
                    Some(q) if !is_danger(q.class) => self.approve(),
                    Some(_) => {}
                    None if self.typing.open && !self.due_on_top() => self.submit_line(),
                    None => {}
                },
                BarEvent::Escape => {
                    if self.question.is_some() {
                        self.answer(Answer::No);
                    } else if self.voice.listening() {
                        self.cancel_listening();
                    } else {
                        self.dismiss();
                    }
                }
            }
        }
    }

    /// Closes what shows on the bar.
    fn dismiss(&mut self) {
        if self.due_on_top() {
            self.due = None;
            if self.typing.open {
                return;
            }
        } else if self.typing.open {
            return self.close_typing();
        } else if self.note.take().is_none() {
            self.card = None;
        }
        self.let_go_of_keys();
    }

    /// Shows the bar where it stands now, in the colours for this.
    pub(super) fn show_place(&mut self, talk: Talk) {
        if self.voice.listening() || self.voice.writing() || self.flight.is_some() {
            return;
        }
        self.about = talk;
        self.say("The bar appears here", false);
    }

    /// The monitor the bar is on, as it is now: resolutions and scales change while Toca runs.
    pub(super) fn follow_screen(&mut self) {
        let a = self.bar_screen.area;
        self.bar_screen = Screen::at(a.x + a.w / 2, a.y + a.h / 2);
    }

    /// The person said yes, unless the question came up only just now.
    fn approve(&mut self) {
        if self
            .question
            .as_ref()
            .is_some_and(|q| q.shown.elapsed() >= TOO_SOON)
        {
            self.answer(Answer::Yes);
        }
    }

    fn on_hit(&mut self, hit: Hit) {
        match hit {
            Hit::Finish => self.finish_listening(),
            Hit::Close if self.voice.listening() => self.cancel_listening(),
            Hit::Close => self.dismiss(),
            Hit::Allow => self.approve(),
            Hit::Skip => self.answer(Answer::No),
            Hit::Primary => {
                if self.due_on_top() {
                    let Some(due) = self.due.take() else { return };
                    self.remind(Remind {
                        after: Duration::from_secs(600),
                        what: due.text,
                    });
                    if !self.typing.open {
                        self.let_go_of_keys();
                    }
                    return;
                }
                let what = match self.note.take() {
                    Some(n) => n.button.map(|(_, what)| what),
                    None => self.card.take().and_then(|c| c.fix).map(Do::Fix),
                };
                self.let_go_of_keys();
                if let Some(what) = what {
                    self.carry_out(what);
                }
            }
            Hit::Copy => {
                if let Some(card) = &mut self.card {
                    self.ctx.copy_text(card.message.clone());
                    card.copied = Some(Instant::now());
                }
            }
            Hit::Reply => {
                self.card = None;
                self.open_typing();
            }
            Hit::Input => self.take_keys = true,
            Hit::Send => self.submit_line(),
            Hit::Body => {}
        }
    }

    pub(super) fn carry_out(&mut self, what: Do) {
        match what {
            Do::Page(page) => self.open_page(page),
            Do::WindowsMicrophone => win::open_settings("privacy-microphone"),
            Do::Fix(Fix::TryAgain | Fix::GoOn) => {
                if let Some(run) = &self.run {
                    self.start(run.task.clone(), None, None);
                }
            }
            Do::Fix(Fix::OpenAccounts) => self.open_page(Page::Accounts),
            Do::Fix(Fix::OpenActions) => self.open_page(Page::Acting),
        }
    }
}

fn is_danger(class: RiskClass) -> bool {
    matches!(class, RiskClass::Delete | RiskClass::Pay | RiskClass::Run)
}
