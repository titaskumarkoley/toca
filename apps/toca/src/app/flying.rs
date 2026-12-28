//! A command as the app sees it: starting one, following it, stopping it, answering its
//! questions, and the words for how it ended.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use toca_models::AnyProvider;

use super::TocaApp;
use super::bar::Card;
use super::pages::Page;
use crate::flight::{self, Answer, News, Order};
use crate::model::{Ending, Run, shortened};
use crate::tools::Reading;
use crate::win::Talk;

/// How long earlier commands count for the next one, and how many.
const MEMORY: Duration = Duration::from_secs(30 * 60);
const REMEMBERED: usize = 6;

impl TocaApp {
    /// Starts a command. `tools` and `claude` are there when they were got ready while the
    /// person was talking.
    pub(super) fn start(
        &mut self,
        task: String,
        tools: Option<Arc<Reading>>,
        claude: Option<AnyProvider>,
    ) {
        let task = task.trim().to_string();
        if task.is_empty() || self.flight.is_some() {
            return;
        }
        if !self.settings.may_act {
            return self.say_with(
                "Toca may not use the mouse and keyboard yet",
                "Set up",
                super::bar::Do::Page(Page::Acting),
            );
        }
        self.about = Talk::Action;
        self.make_room();
        // Out of the way first: the app the person was in gets the keyboard back, and the
        // command starts from it.
        if self.window.is_some() {
            self.close_window();
        }
        self.bar_keys = false;
        self.shortcuts.give_back_focus();
        if let Some(l) = &self.light {
            l.set_tint(self.glow(Talk::Action));
        }
        self.run = Some(Run::new(task.clone()));
        let c = self.ctx.clone();
        self.flight = Some(flight::start(
            Order {
                task,
                tools: tools.unwrap_or_else(|| Arc::new(Reading::new(&self.settings, &self.setup))),
                settings: self.settings.clone(),
                setup: self.setup.clone(),
                earlier: self.earlier.iter().map(|(s, _)| s.clone()).collect(),
                claude,
                bar: self.bar.grip(),
            },
            self.light.clone(),
            Arc::new(move || c.request_repaint()),
        ));
        self.shortcuts.flying.store(true, Ordering::SeqCst);
    }

    pub(super) fn drain_flight(&mut self) {
        let Some(f) = &self.flight else { return };
        let mut finished = None;
        while let Ok(news) = f.news.try_recv() {
            let Some(run) = &mut self.run else { break };
            match news {
                News::Step(words) => run.step = words,
                News::Why(words) => run.why = Some(words),
                News::Ask(q) => {
                    self.question = Some(q);
                    // Enter says yes and Esc no: the bar takes the keyboard for the question.
                    self.shortcuts.remember_front();
                    self.take_keys = true;
                }
                News::Finished { result, taken_over } => finished = Some((result, taken_over)),
            }
        }
        if let Some((result, taken_over)) = finished {
            self.flight = None;
            self.question = None;
            self.shortcuts.flying.store(false, Ordering::SeqCst);
            self.let_go_of_keys();
            if let Some(mut run) = self.run.take() {
                run.ended = Some(run.started.elapsed().as_secs_f32());
                run.answer = result
                    .as_ref()
                    .map(|r| r.answer.clone())
                    .unwrap_or_default();
                let end = Ending::of(&result, taken_over);
                self.remember_run(&run, &end);
                self.show_end(&run, end);
                self.run = Some(run);
            }
            self.pages.load_history();
        }
    }

    fn show_end(&mut self, run: &Run, end: Ending) {
        if end.done && run.answer.is_empty() {
            return self.say("Done", true);
        }
        // One sentence fits on the first line of the card. What follows it goes below.
        let (lead, more) = end.text.split_once(". ").unwrap_or((&end.text, ""));
        let why = run.why.as_deref().unwrap_or_default();
        let mut parts = vec![why, more, &run.answer];
        parts.retain(|p| !p.is_empty());
        let message = parts.join(" ");
        let secs = run.ended.unwrap_or_default();
        self.show_card(Card {
            done: end.done,
            lead: lead.trim_end_matches('.').into(),
            meta: match secs {
                s if s < 60.0 => format!("{s:.0} s"),
                s => format!("{:.0} min {:.0} s", (s / 60.0).floor(), s % 60.0),
            },
            reply: !run.answer.is_empty(),
            message,
            fix: end.fix,
            ..Card::default()
        });
    }

    /// Keeps a summary for the next command: the newest with its whole answer ("now in
    /// English"), the ones before shorter.
    fn remember_run(&mut self, run: &Run, end: &Ending) {
        for (s, _) in &mut self.earlier {
            *s = shortened(s, 600);
        }
        let mut s = format!("\"{}\": {}.", run.task, end.text.trim_end_matches('.'));
        if !run.answer.is_empty() {
            s.push_str(&format!(" Toca said: {}", shortened(&run.answer, 6000)));
        }
        self.earlier.push((s, Instant::now()));
        self.earlier.retain(|(_, at)| at.elapsed() < MEMORY);
        let extra = self.earlier.len().saturating_sub(REMEMBERED);
        self.earlier.drain(..extra);
    }

    pub(super) fn stop_flight(&mut self) {
        if let Some(f) = &self.flight {
            f.stop();
        }
    }

    pub(super) fn answer(&mut self, a: Answer) {
        let question = self.question.take();
        // The person's window gets its focus back BEFORE the command hears the answer: it looks
        // at that window again, to see that what was approved is still there.
        self.let_go_of_keys();
        if let Some(q) = question {
            q.answer(a);
        }
    }
}
