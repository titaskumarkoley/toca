//! The first run: the two keys, the speech download, Claude, and the leave to act. Each step can
//! be left for later.

use egui::{Align, CornerRadius, Label, Layout, Rect, RichText, Sense, Ui, vec2};
use toca_overlay::tint::RED;
use toca_voice::model;

use super::TocaApp;
use super::accounts::Claude;
use super::pages::Page;
use super::window::{Window, brand};
use crate::style::{c, text, title};
use crate::tray;
use crate::ui::{self, Kind, arrival, big_button, caps, child};
use crate::update;
use crate::win::Talk;

const STEPS: usize = 4;

#[derive(Default)]
pub struct Welcome {
    step: usize,
    since: f64,
    /// Where the person tries the text key.
    trial: String,
    /// Toca should not start with Windows.
    stay_off: bool,
}

impl TocaApp {
    pub(super) fn show_welcome(&mut self) {
        self.welcome = Welcome {
            since: self.now(),
            stay_off: !tray::autostart(),
            ..Welcome::default()
        };
        self.window = Some(Window::Welcome);
        self.window_since = self.now();
    }

    pub(super) fn leave_welcome(&mut self) {
        self.settings.welcomed = true;
        self.save();
        self.window = Some(Window::Pages);
        self.window_since = self.now();
    }

    fn next_step(&mut self) {
        self.welcome.since = self.now();
        self.welcome.step += 1;
        if self.welcome.step >= STEPS {
            self.go_to(Page::Home);
            self.leave_welcome();
        }
    }

    pub(super) fn welcome_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let (above, below) = rect.split_top_bottom_at_y(rect.bottom() - 58.0);
        let age = (self.now() - self.welcome.since) as f32;
        let t = arrival(ui, age);
        let slide = (1.0 - t) * 14.0;
        let mut page = child(
            ui,
            above.translate(vec2(slide, 0.0)),
            Layout::top_down(Align::Center),
        );
        page.multiply_opacity(t);
        page.spacing_mut().item_spacing.y = 0.0;
        match self.welcome.step {
            0 => self.meet(&mut page),
            1 => self.speech_step(&mut page),
            2 => self.claude_step(&mut page),
            _ => self.act_step(&mut page),
        }
        // Where the person is.
        let gap = 14.0;
        let mut x = below.center().x - gap * (STEPS as f32 - 1.0) / 2.0;
        for i in 0..STEPS {
            let ink = if i == self.welcome.step {
                c().ink
            } else {
                c().over
            };
            ui.painter()
                .circle_filled(egui::pos2(x, below.center().y), 3.0, ink);
            x += gap;
        }
    }

    fn meet(&mut self, ui: &mut Ui) {
        ui.add_space(44.0);
        brand(ui, 64.0, RED);
        ui.add_space(26.0);
        headline(ui, "Speak instead of typing");
        ui.add_space(10.0);
        words(
            ui,
            "Two keys work in every app. Hold one while you speak, then let go.",
        );
        ui.add_space(34.0);
        ui::middle(ui, "cards", |ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            self.key_card(ui, Talk::Text, vec2(300.0, 172.0));
            self.key_card(ui, Talk::Action, vec2(300.0, 172.0));
        });
        ui.add_space(38.0);
        if big_button(ui, "Continue", Kind::Main) {
            self.next_step();
        }
        if update::is_possible() {
            ui.add_space(12.0);
            if ui::link(ui, "By continuing you accept the ", "terms of use") {
                update::read("TERMS.md");
            }
        }
    }

    /// What one of the two keys does.
    pub(super) fn key_card(&self, ui: &mut Ui, talk: Talk, size: egui::Vec2) {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(14),
            c().card,
            egui::Stroke::new(1.0, c().line),
            egui::StrokeKind::Inside,
        );
        let mut ui = child(ui, rect.shrink(18.0), Layout::top_down(Align::LEFT));
        ui.spacing_mut().item_spacing.y = 0.0;
        let (name, about) = match talk {
            Talk::Text => (
                "Voice to text",
                "Your words appear where the cursor is, in any app.",
            ),
            Talk::Action => (
                "Voice to action",
                "Say what to do. Toca does it, and asks before anything that cannot be undone.",
            ),
        };
        brand(&mut ui, 24.0, self.glow(talk));
        ui.add_space(12.0);
        ui.add(Label::new(
            RichText::new(name)
                .font(crate::style::strong(15.0))
                .color(c().ink),
        ));
        ui.add_space(3.0);
        ui::small(&mut ui, about);
        let mut keys = child(
            &mut ui,
            rect.shrink(18.0),
            Layout::left_to_right(Align::Max),
        );
        caps(&mut keys, &self.shortcuts.of(talk).caps(), 12.0);
    }

    fn speech_step(&mut self, ui: &mut Ui) {
        let ready = model::installed().is_some();
        ui.add_space(96.0);
        if ready {
            headline(ui, "Try it");
            ui.add_space(10.0);
            words(
                ui,
                "Click into the field, hold the keys and say a sentence.",
            );
            ui.add_space(22.0);
            ui::middle(ui, "keys", |ui| {
                caps(ui, &self.shortcuts.of(Talk::Text).caps(), 15.0);
            });
            ui.add_space(24.0);
            let trial = &mut self.welcome.trial;
            ui.vertical_centered(|ui| {
                ui.set_max_width(470.0);
                ui::field(ui, "Try it", trial, "Your words appear here", false);
            });
            ui.add_space(40.0);
            if big_button(ui, "Continue", Kind::Main) {
                self.next_step();
            }
            return;
        }
        headline(ui, "Your voice stays on this computer");
        ui.add_space(10.0);
        words(
            ui,
            "Toca turns speech into text by itself, in 25 languages. It needs one download of \
             672 MB for that. No sound ever leaves this computer.",
        );
        ui.add_space(34.0);
        match self.pages.install_done() {
            Some(done) => {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(380.0);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui::progress(ui, done);
                    ui::small(ui, &self.pages.install_words());
                });
                ui.add_space(30.0);
                if big_button(ui, "Continue meanwhile", Kind::Plain) {
                    self.next_step();
                }
            }
            None => {
                if let Some(e) = self.pages.install_trouble.clone() {
                    words(ui, &e);
                    ui.add_space(18.0);
                }
                if big_button(ui, "Download", Kind::Main) {
                    self.start_install();
                }
                ui.add_space(8.0);
                if big_button(ui, "Later", Kind::Quiet) {
                    self.next_step();
                }
            }
        }
    }

    fn claude_step(&mut self, ui: &mut Ui) {
        ui.add_space(96.0);
        headline(ui, "Connect Claude");
        ui.add_space(10.0);
        words(
            ui,
            "Claude works out how to do what you say, with your own account or an API key. \
             Voice to text works without it.",
        );
        ui.add_space(30.0);
        let now = self.claude();
        match &now {
            Claude::SignedIn(email, plan) => {
                ui.add(Label::new(
                    RichText::new(format!("Signed in as {email}"))
                        .font(crate::style::strong(14.0))
                        .color(c().ink),
                ));
                ui.add_space(3.0);
                ui.add(Label::new(
                    RichText::new(plan).font(text(12.5)).color(c().soft),
                ));
            }
            Claude::Key(k) => words(ui, &format!("Your API key {k} is stored.")),
            Claude::Looking => ui::wait(ui),
            Claude::Failed(e) => words(ui, e),
            Claude::NotInstalled => words(
                ui,
                "Your account needs Anthropic’s Claude for the command line.",
            ),
            _ => {}
        }
        ui.add_space(30.0);
        if self.claude_is_ready() {
            if big_button(ui, "Continue", Kind::Main) {
                self.next_step();
            }
            return;
        }
        match now {
            Claude::NotInstalled => {
                if big_button(ui, "Get it", Kind::Main) {
                    self.get_claude();
                }
                ui.add_space(8.0);
                if big_button(ui, "I have it now", Kind::Plain) {
                    self.check_claude();
                }
            }
            Claude::SignedOut if self.accounts.is_signing_in() => {
                words(ui, "Finish signing in, in the window that opened.");
            }
            Claude::SignedOut if big_button(ui, "Sign in", Kind::Main) => self.sign_in(),
            Claude::Failed(_) if big_button(ui, "Check again", Kind::Main) => self.check_claude(),
            _ => {}
        }
        ui.add_space(8.0);
        ui::middle(ui, "other ways", |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if big_button(ui, "Use an API key", Kind::Quiet) {
                self.settings.claude = "key".into();
                self.save();
                self.open_page(Page::Accounts);
            }
            if big_button(ui, "Later", Kind::Quiet) {
                self.next_step();
            }
        });
    }

    fn act_step(&mut self, ui: &mut Ui) {
        ui.add_space(96.0);
        headline(ui, "May Toca use your mouse and keyboard?");
        ui.add_space(10.0);
        words(
            ui,
            "It does so only while it carries out something you said. Press Esc twice and it \
             stops. It asks you before it sends, pays, deletes or runs anything, and only your \
             own click counts as a yes.",
        );
        ui.add_space(12.0);
        words(
            ui,
            "To see where to click, it shows Claude what is on your screens. Password fields and \
             password managers are blacked out.",
        );
        ui.add_space(36.0);
        let yes = big_button(ui, "Allow", Kind::Main);
        ui.add_space(8.0);
        let no = big_button(ui, "Not now", Kind::Quiet);
        ui.add_space(34.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(440.0);
            ui::group(ui, |g| {
                let mut on = !self.welcome.stay_off;
                g.toggle(
                    "Start with Windows",
                    "So the keys work as soon as you are signed in",
                    &mut on,
                );
                self.welcome.stay_off = !on;
            });
        });
        if yes || no {
            self.settings.may_act = yes;
            if let Err(e) = tray::set_autostart(!self.welcome.stay_off) {
                self.pages.trouble = Some(e);
            }
            self.next_step();
        }
    }
}

fn headline(ui: &mut Ui, what: &str) {
    ui.add(Label::new(
        RichText::new(what)
            .font(title(30.0))
            .extra_letter_spacing(-0.6)
            .color(c().ink),
    ));
}

fn words(ui: &mut Ui, what: &str) {
    ui.vertical_centered(|ui| {
        ui.set_max_width(500.0);
        ui.add(
            Label::new(
                RichText::new(what)
                    .font(text(15.0))
                    .line_height(Some(22.0))
                    .color(c().soft),
            )
            .wrap()
            .halign(Align::Center),
        );
    });
}
