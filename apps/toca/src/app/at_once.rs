//! What is done the moment it is said, without Claude: the volume, music, windows, the time. And
//! timers and reminders, which wait for their time.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use toca_config::Reminder;

use super::TocaApp;
use super::bar::{Card, Due};
use super::voice::Ahead;
use crate::instant::{self, Instant, Music, Remind};
use crate::sound::{self, Hush, Ringing};
use crate::ui::ago;
use crate::win::{self, Talk};
use crate::words::stands_for;
use crate::work::Pending;

/// How a small job ended: what the bar says about it.
pub type Told = Result<String, String>;

/// The computer may have slept: the clock on the wall counts, and it is looked at this often.
const LOOK: Duration = Duration::from_secs(20);

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl TocaApp {
    /// Does what was said or typed: at once if it can, or else as a command.
    pub(super) fn order(&mut self, said: &str, ahead: Option<Ahead>, hush: Option<Hush>) {
        self.about = Talk::Action;
        // The person's own words for something longer.
        let own = toca_agent::reflex::plain(said);
        let task = stands_for(own, &self.settings.routines)
            .unwrap_or(said)
            .to_string();
        match instant::parse(&task, win::seconds_today()) {
            Some(what) => self.at_once(what, hush),
            None => {
                let (tools, claude) = ahead.map_or((None, None), Ahead::for_command);
                self.start(task, tools, claude);
            }
        }
    }

    fn at_once(&mut self, what: Instant, hush: Option<Hush>) {
        // It would go on by itself as soon as the listening is over.
        if what == Instant::Music(Music::Pause)
            && let Some(h) = hush
        {
            h.stay();
        }
        let front = self.shortcuts.previous();
        match what {
            Instant::Volume(v) => self.do_aside(move || sound::volume(v)),
            Instant::Music(m) => self.do_aside(move || sound::music(m)),
            Instant::Window(to) => self.do_aside(move || win::put(front, to)),
            Instant::Lock => self.do_aside(win::lock),
            Instant::Desktop => {
                win::show_desktop();
                self.say("", true);
            }
            Instant::Screenshot => {
                win::take_screenshot();
                self.say("Saved in your pictures, under Screenshots", true);
            }
            Instant::Time => self.say(&win::time_in(0), true),
            Instant::Date => self.say(&win::today(), true),
            Instant::Remind(r) => self.remind(r),
            Instant::Forget => {
                let none = self.settings.reminders.is_empty();
                self.settings.reminders.clear();
                self.save();
                self.say(if none { "Nothing was set" } else { "Cancelled" }, !none);
            }
            Instant::Reminders => self.list_reminders(),
        }
    }

    pub(super) fn do_aside(&mut self, work: impl FnOnce() -> Told + Send + 'static) {
        self.aside = Some(Pending::run(&self.ctx, work));
    }

    pub(super) fn poll_at_once(&mut self) {
        if let Some(told) = self.aside.as_ref().and_then(Pending::take) {
            self.aside = None;
            match told {
                Ok(words) => self.say(&words, true),
                Err(words) => self.say(&words, false),
            }
        }
        self.look_at_the_clock();
    }

    // ---- timers and reminders

    pub(super) fn remind(&mut self, r: Remind) {
        let at = unix_ms() + r.after.as_millis() as i64;
        let secs = r.after.as_secs() as u32;
        let words = if r.what.is_empty() && secs < 12 * 3600 {
            format!("Timer for {}", instant::in_words(r.after))
        } else {
            let time = win::time_in(secs);
            match (win::seconds_today() + secs) / 86_400 {
                0 => format!("Reminder for {time}"),
                1 => format!("Reminder for tomorrow, {time}"),
                days => format!("Reminder in {days} days, {time}"),
            }
        };
        self.settings.reminders.push(Reminder { at, text: r.what });
        self.settings.reminders.sort_by_key(|r| r.at);
        self.save();
        self.say(&words, true);
    }

    fn list_reminders(&mut self) {
        let now = unix_ms();
        let lines: Vec<String> = self
            .settings
            .reminders
            .iter()
            .map(|r| {
                let left = Duration::from_millis((r.at - now).max(0) as u64);
                let what = if r.text.is_empty() {
                    "Timer"
                } else {
                    r.text.as_str()
                };
                format!("{what}, in {}", instant::in_words(left))
            })
            .collect();
        if lines.is_empty() {
            return self.say("No timers and no reminders", true);
        }
        self.show_card(Card {
            done: true,
            lead: "Still to come".into(),
            message: lines.join("\n"),
            ..Card::default()
        });
    }

    /// Shows the next reminder when its time has come.
    fn look_at_the_clock(&mut self) {
        let Some(next) = self.settings.reminders.first() else {
            return;
        };
        let left = next.at - unix_ms();
        if left > 0 {
            let wait = Duration::from_millis(left as u64).min(LOOK);
            self.ctx.request_repaint_after(wait);
            return;
        }
        if self.voice.listening() || self.voice.writing() {
            // The microphone would hear it.
            self.ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        // The next one may be due as well.
        self.ctx.request_repaint();
        let r = self.settings.reminders.remove(0);
        self.save();
        let timer = r.text.is_empty();
        let lead = if timer { "Time is up" } else { "Reminder" };
        // While a command is at work only that shows, and nothing there would stop an alarm.
        let working = self.flight.is_some();
        let mut rings = (timer && !working).then(|| (Ringing::begin(), std::time::Instant::now()));
        if rings.is_none() {
            sound::chime();
        }
        // One that is still there stays, above the new one.
        let (lead, text) = match self.due.take() {
            Some(d) => {
                rings = rings.or(d.rings);
                let before = if d.text.is_empty() {
                    d.lead.into()
                } else {
                    d.text
                };
                let new = if timer { lead.into() } else { r.text };
                ("Reminders", format!("{before}\n{new}"))
            }
            None => (lead, r.text),
        };
        self.due = Some(Due {
            lead,
            meta: if left < -90_000 {
                ago(r.at).to_lowercase()
            } else {
                String::new()
            },
            text,
            seen: working,
            rings,
        });
    }
}
