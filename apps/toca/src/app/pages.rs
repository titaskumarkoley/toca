//! The pages of the window: what was said, and everything that can be set.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::{Align, Label, Layout, Rect, RichText, ScrollArea, Ui, vec2};
use toca_config::{Phrase, Settings, paths};
use toca_core::Result;
use toca_flightlog::{FlightDetail, FlightRow, KEPT, Store, TextRow};
use toca_models::MODELS;
use toca_overlay::tint::RED;
use toca_voice::{Recorder, microphones, model};

use super::TocaApp;
use super::accounts::{Claude, Mail};
use super::window::brand;
use crate::model::shortened;
use crate::shortcut::Keys;
use crate::style::{c, strong, text};
use crate::tray;
use crate::ui::{self, Kind, ago, arrival, button, caps, child, group, icon_button, pick, sign};
use crate::update::{self, Release};
use crate::win::{self, Talk};
use crate::work::Pending;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Home,
    History,
    General,
    Look,
    Writing,
    Acting,
    Accounts,
    Privacy,
    About,
}

impl Page {
    pub const ALL: [Self; 9] = [
        Self::Home,
        Self::History,
        Self::General,
        Self::Look,
        Self::Writing,
        Self::Acting,
        Self::Accounts,
        Self::Privacy,
        Self::About,
    ];
    /// How many of them come before the settings.
    pub const ABOVE_SETTINGS: usize = 2;

    pub fn name(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::History => "History",
            Self::General => "General",
            Self::Look => "Appearance",
            Self::Writing => "Voice to text",
            Self::Acting => "Voice to action",
            Self::Accounts => "Accounts",
            Self::Privacy => "Privacy",
            Self::About => "About",
        }
    }

    pub fn sign(self) -> char {
        match self {
            Self::Home => sign::HOME,
            Self::History => sign::HISTORY,
            Self::General => sign::SETTINGS,
            Self::Look => sign::LOOK,
            Self::Writing => sign::TYPE,
            Self::Acting => sign::ACT,
            Self::Accounts => sign::ACCOUNT,
            Self::Privacy => sign::PRIVACY,
            Self::About => sign::ABOUT,
        }
    }
}

/// The speech download, while it runs.
struct Install {
    got: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    work: Pending<toca_voice::Result<PathBuf>>,
}

/// What is known about a newer version.
#[derive(Default)]
enum News {
    #[default]
    NotAsked,
    UpToDate,
    There(Release),
    Failed(String),
}

#[derive(Default)]
pub struct Pages {
    pub page: Page,
    since: f64,
    /// Something could not be saved.
    pub trouble: Option<String>,

    texts: Vec<TextRow>,
    runs: Vec<FlightRow>,
    /// Texts or commands.
    which: usize,
    /// The command whose steps are shown.
    opened: Option<FlightDetail>,
    confirm_clear: bool,
    copied: Option<(i64, Instant)>,
    /// Kept in memory also when nothing is written down.
    last_text: Option<String>,

    /// The next keys pressed become this shortcut.
    pub recording: Option<Talk>,
    /// Keys that are being tried.
    wanted: Option<(Talk, Keys)>,
    keys_note: Option<String>,
    microphones: Vec<String>,
    /// A look at whether the microphone hears something: on its way, then on.
    test_opens: Option<Pending<toca_voice::Result<Recorder>>>,
    testing: Option<Recorder>,
    starts_with_windows: Option<bool>,

    word: String,
    place: String,
    sql_app: String,
    /// A new phrase and a new command of the person's own.
    phrase: Phrase,
    routine: Phrase,
    install: Option<Install>,
    pub install_trouble: Option<String>,

    asking: Option<Pending<Result<Option<Release>>>>,
    news: News,
}

impl Pages {
    pub fn load_history(&mut self) {
        let Ok(store) = Store::open_default().inspect_err(|e| tracing::warn!("{e}")) else {
            return;
        };
        self.texts = store.texts(KEPT).unwrap_or_default();
        self.runs = store.flights(KEPT).unwrap_or_default();
    }

    /// The window closes: nothing may go on listening.
    pub fn leave(&mut self) {
        self.stop_test();
        self.recording = None;
        self.confirm_clear = false;
        self.keys_note = None;
        self.trouble = None;
    }

    fn stop_test(&mut self) {
        self.test_opens = None;
        self.testing = None;
    }

    /// How much of the speech download is there, 0 to 1, while it runs.
    pub fn install_done(&self) -> Option<f32> {
        let i = self.install.as_ref()?;
        Some(i.got.load(Ordering::Relaxed) as f32 / model::BYTES as f32)
    }

    pub fn install_words(&self) -> String {
        let got = self
            .install
            .as_ref()
            .map_or(0, |i| i.got.load(Ordering::Relaxed));
        format!("{} of {} MB", got / 1_000_000, model::BYTES / 1_000_000)
    }

    pub fn stop_install(&mut self) {
        if let Some(i) = self.install.take() {
            i.cancel.store(true, Ordering::SeqCst);
        }
    }
}

impl TocaApp {
    pub(super) fn go_to(&mut self, page: Page) {
        self.pages.leave();
        if self.pages.page != page {
            self.pages.since = self.now();
        }
        self.pages.page = page;
        match page {
            Page::General => {
                self.pages.microphones = microphones();
                self.pages.starts_with_windows = Some(tray::autostart());
            }
            Page::Home | Page::History => self.pages.load_history(),
            Page::Accounts => self.refresh_claude(),
            Page::Look => self.wake_samples(),
            _ => {}
        }
    }

    pub(super) fn last_text(&self) -> Option<String> {
        self.pages
            .last_text
            .clone()
            .or_else(|| self.pages.texts.first().map(|t| t.text.clone()))
    }

    /// A text was dictated.
    pub(super) fn keep_text(&mut self, text: &str, app: &str) {
        self.pages.last_text = Some(text.to_string());
        if !self.settings.history {
            return;
        }
        match Store::open_default().and_then(|s| s.add_text(text, app)) {
            Ok(()) => self.pages.load_history(),
            Err(e) => tracing::warn!("{e}"),
        }
    }

    pub(super) fn start_install(&mut self) {
        if self.pages.install.is_some() {
            return;
        }
        self.pages.install_trouble = None;
        let (got, cancel) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (g, stop, ctx) = (got.clone(), cancel.clone(), self.ctx.clone());
        let work = Pending::run(&self.ctx, move || {
            let mut shown = 0;
            model::install(
                |now, _| {
                    g.store(now, Ordering::Relaxed);
                    let percent = now * 200 / model::BYTES;
                    if percent != shown {
                        shown = percent;
                        ctx.request_repaint();
                    }
                },
                &stop,
            )
        });
        self.pages.install = Some(Install { got, cancel, work });
    }

    /// Asks for a newer version: when Toca starts, or because the person wants to know.
    pub(super) fn look_for_update(&mut self, wanted: bool) {
        if !update::is_possible() || (!wanted && !self.settings.updates) {
            return;
        }
        if self.pages.asking.is_none() {
            self.pages.asking = Some(Pending::run(&self.ctx, update::check));
        }
    }

    pub(super) fn poll_pages(&mut self) {
        if let Some(r) = self.pages.install.as_ref().and_then(|i| i.work.take()) {
            self.pages.install = None;
            match r {
                Ok(_) => self.say("Voice to text is ready", true),
                Err(e) => {
                    tracing::warn!("the speech download: {e}");
                    self.pages.install_trouble = Some(e.to_string());
                }
            }
        }
        if let Some(r) = self.pages.asking.as_ref().and_then(Pending::take) {
            self.pages.asking = None;
            self.pages.news = match r {
                Ok(Some(new)) => News::There(new),
                Ok(None) => News::UpToDate,
                Err(e) => {
                    tracing::warn!("{e}");
                    News::Failed(e.to_string())
                }
            };
        }
        if let Some((talk, keys)) = self.pages.wanted {
            match self.shortcuts.is_ours(talk) {
                None => {}
                Some(_) if self.shortcuts.of(talk) == keys => {
                    self.pages.wanted = None;
                    match talk {
                        Talk::Text => self.settings.text_key = keys.setting(),
                        Talk::Action => self.settings.action_key = keys.setting(),
                    }
                    self.save();
                    tray::refresh_tip();
                }
                Some(_) => {
                    self.pages.wanted = None;
                    self.pages.keys_note = Some(format!(
                        "Another app uses {}. Try other keys.",
                        keys.label()
                    ));
                }
            }
        }
        if let Some(opened) = self.pages.test_opens.as_ref().and_then(Pending::take) {
            self.pages.test_opens = None;
            match opened {
                Ok(rec) => self.pages.testing = Some(rec),
                Err(e) => self.pages.trouble = Some(e.to_string()),
            }
        }
        if let Some(t) = &self.pages.testing {
            if t.elapsed() > Duration::from_secs(12) || t.broken() {
                self.pages.testing = None;
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
    }

    // ---------- the pages ----------

    pub(super) fn page_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let age = (self.now() - self.pages.since) as f32;
        let t = arrival(ui, age);
        let page = self.pages.page;
        let mut ui = child(ui, rect, Layout::top_down(Align::LEFT));
        ui.multiply_opacity(t);
        ScrollArea::vertical()
            .id_salt(page.name())
            .auto_shrink(false)
            .show(&mut ui, |ui| {
                ui.add_space((1.0 - t) * 8.0);
                if let Some(e) = self.pages.trouble.clone() {
                    ui::trouble(ui, &e);
                }
                match page {
                    Page::Home => self.home(ui),
                    Page::History => self.history(ui),
                    Page::General => self.general(ui),
                    Page::Look => self.look_page(ui),
                    Page::Writing => self.writing(ui),
                    Page::Acting => self.acting(ui),
                    Page::Accounts => self.accounts_page(ui),
                    Page::Privacy => self.privacy(ui),
                    Page::About => self.about(ui),
                }
                ui.add_space(36.0);
            });
    }

    fn home(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Home");
        ui::body(
            ui,
            "Hold a key while you speak, in any app. Or tap it, speak, and tap it again.",
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let size = vec2((ui.available_width() - 14.0) / 2.0, 172.0);
            self.key_card(ui, Talk::Text, size);
            self.key_card(ui, Talk::Action, size);
        });
        ui::caption(ui, "Status");
        let (claude, mail) = (self.claude(), self.accounts.mail.clone());
        let mut to = None;
        group(ui, |g| {
            if let News::There(new) = &self.pages.news {
                g.row(
                    &format!("Toca {} is available", new.version),
                    "Your settings stay as they are.",
                    |ui| {
                        if button(ui, "Get it", Kind::Main) {
                            win::open_url(&new.page);
                        }
                    },
                );
            }
            g.row("Speech recognition", "Runs on this computer", |ui| {
                if let Some(done) = self.pages.install_done() {
                    ui::status(ui, c().warn, &format!("Downloading, {:.0} %", done * 100.0));
                } else if model::installed().is_some() {
                    ui::status(ui, c().good, "Ready");
                } else if button(ui, "Set up", Kind::Main) {
                    to = Some(Page::Writing);
                }
            });
            g.row(
                "Claude",
                "Works out how to do what you say",
                |ui| match &claude {
                    Claude::SignedIn(..) | Claude::Key(_) => ui::status(ui, c().good, "Connected"),
                    Claude::Looking => ui::wait(ui),
                    _ => {
                        if button(ui, "Connect", Kind::Main) {
                            to = Some(Page::Accounts);
                        }
                    }
                },
            );
            g.row(
                "Zoho Mail",
                "Shows Toca the mails that the open page hides",
                |ui| match mail {
                    Mail::Connected if self.settings.mailbox => {
                        ui::status(ui, c().good, "Connected");
                    }
                    Mail::Connected => ui::status(ui, c().faint, "Off"),
                    _ => {
                        if button(ui, "Connect", Kind::Plain) {
                            to = Some(Page::Accounts);
                        }
                    }
                },
            );
        });
        if !self.pages.texts.is_empty() {
            ui::caption(ui, "Last texts");
            let texts: Vec<TextRow> = self.pages.texts.iter().take(3).cloned().collect();
            group(ui, |g| {
                for t in &texts {
                    self.text_row(g, t);
                }
            });
        }
        if let Some(page) = to {
            self.go_to(page);
        }
    }

    /// One dictated text, with what can be done with it.
    fn text_row(&mut self, g: &mut ui::Rows, t: &TextRow) {
        let app = if t.app.is_empty() {
            ago(t.at_ms)
        } else {
            format!("{}, {}", t.app, ago(t.at_ms).to_lowercase())
        };
        let mut gone = false;
        g.free(|ui| {
            ui.horizontal_top(|ui| {
                let words = ui.available_width() - 72.0;
                ui.vertical(|ui| {
                    ui.set_width(words);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.add(
                        Label::new(
                            RichText::new(t.text.trim_end())
                                .font(text(14.0))
                                .color(c().ink),
                        )
                        .wrap()
                        .selectable(true),
                    );
                    ui::small(ui, &app);
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    gone = icon_button(ui, sign::DELETE, "Delete");
                    let copied = self.pages.copied.is_some_and(|(id, at)| {
                        id == t.id && at.elapsed() < Duration::from_millis(1400)
                    });
                    let symbol = if copied { sign::CHECK } else { sign::COPY };
                    if copied {
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                    if icon_button(ui, symbol, "Copy") {
                        ui.ctx().copy_text(t.text.clone());
                        self.pages.copied = Some((t.id, Instant::now()));
                    }
                });
            });
        });
        if gone {
            if let Err(e) = Store::open_default().and_then(|s| s.delete_text(t.id)) {
                tracing::warn!("{e}");
            }
            self.pages.load_history();
        }
    }

    fn history(&mut self, ui: &mut Ui) {
        ui::heading(ui, "History");
        ui::body(
            ui,
            &format!("The last {KEPT} texts and commands, kept on this computer only."),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            pick(ui, "Show", &["Texts", "Commands"], &mut self.pages.which);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.pages.texts.is_empty() && self.pages.runs.is_empty() {
                    return;
                }
                if !self.pages.confirm_clear {
                    if button(ui, "Clear", Kind::Plain) {
                        self.pages.confirm_clear = true;
                    }
                    return;
                }
                if button(ui, "Delete everything", Kind::Danger) {
                    self.clear_history();
                }
                if button(ui, "Keep", Kind::Quiet) {
                    self.pages.confirm_clear = false;
                }
            });
        });
        ui.add_space(6.0);
        if self.pages.which == 0 {
            let texts = self.pages.texts.clone();
            if texts.is_empty() {
                return self.nothing(ui, "What you dictate shows up here.");
            }
            group(ui, |g| {
                for t in &texts {
                    self.text_row(g, t);
                }
            });
        } else {
            let runs = self.pages.runs.clone();
            if runs.is_empty() {
                return self.nothing(ui, "What Toca does for you shows up here, step by step.");
            }
            group(ui, |g| {
                for r in &runs {
                    self.run_row(g, r);
                }
            });
        }
    }

    fn nothing(&mut self, ui: &mut Ui, words: &str) {
        ui.add_space(8.0);
        let mut on = false;
        group(ui, |g| {
            if self.settings.history {
                g.free(|ui| ui::body(ui, words));
            } else {
                on = g.toggle(
                    "Keep history",
                    "It is off: nothing is written down.",
                    &mut self.settings.history,
                );
            }
        });
        if on {
            self.save();
        }
    }

    fn clear_history(&mut self) {
        self.pages.confirm_clear = false;
        self.pages.opened = None;
        self.pages.last_text = None;
        if let Err(e) = Store::open_default().and_then(|s| s.clear()) {
            tracing::warn!("{e}");
            self.pages.trouble = Some(e.to_string());
        }
        self.pages.load_history();
    }

    /// One command. A press on it shows its steps.
    fn run_row(&mut self, g: &mut ui::Rows, r: &FlightRow) {
        let open = self
            .pages
            .opened
            .as_ref()
            .is_some_and(|d| d.flight.id == r.id);
        let how = match r.outcome.as_deref() {
            Some("done") => "Done",
            Some("error") => "Did not work",
            Some("you took the controls") => "Stopped",
            Some("declined") => "Cancelled",
            Some("step limit" | "stuck" | "spending limit") => "Not finished",
            _ => "Broke off",
        };
        let secs = r.ended_ms.map(|e| (e - r.started_ms) / 1000);
        let mut about = format!("{how}, {}", ago(r.started_ms).to_lowercase());
        if let Some(s) = secs {
            about = format!("{about}, took {s} s");
        }
        let mut flip = false;
        g.row(&r.task, &about, |ui| {
            let words = if open { "Hide steps" } else { "Show steps" };
            flip = button(ui, words, Kind::Quiet);
        });
        if flip {
            self.pages.opened = if open {
                None
            } else {
                Store::open_default()
                    .and_then(|s| s.detail(r.id))
                    .unwrap_or_default()
            };
        }
        if let Some(d) = self.pages.opened.as_ref().filter(|d| d.flight.id == r.id) {
            let mut gone = false;
            g.free(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                if d.actions.is_empty() {
                    ui::small(ui, "It touched nothing.");
                }
                for a in &d.actions {
                    let mut line = if a.deed.is_empty() {
                        a.line.clone()
                    } else {
                        a.deed.clone()
                    };
                    match a.status.as_str() {
                        "skipped" => line = format!("{line} (left out)"),
                        "declined" => line = format!("{line} (you said no)"),
                        "refused" => line = format!("{line} (Toca does not do this)"),
                        _ if a.verdict == "approved" => line = format!("{line} (you said yes)"),
                        _ => {}
                    }
                    ui::small(ui, &line);
                }
                if !d.flight.answer.is_empty() {
                    ui.add_space(4.0);
                    ui.add(
                        Label::new(
                            RichText::new(&d.flight.answer)
                                .font(text(13.5))
                                .color(c().ink),
                        )
                        .wrap()
                        .selectable(true),
                    );
                }
                if let Some(e) = &d.flight.error {
                    ui::trouble(ui, e);
                }
                ui.add_space(2.0);
                gone = button(ui, "Delete", Kind::Plain);
            });
            if gone {
                if let Err(e) = Store::open_default().and_then(|s| s.delete_flight(r.id)) {
                    tracing::warn!("{e}");
                }
                self.pages.opened = None;
                self.pages.load_history();
            }
        }
    }

    fn general(&mut self, ui: &mut Ui) {
        self.record_keys(ui);
        ui::heading(ui, "General");
        ui::caption(ui, "Shortcuts");
        group(ui, |g| {
            for (talk, name, about) in [
                (Talk::Text, "Voice to text", "Types what you say"),
                (Talk::Action, "Voice to action", "Does what you say"),
            ] {
                let recording = self.pages.recording == Some(talk);
                let mut keys = about.to_string();
                if self.shortcuts.is_ours(talk) == Some(false) {
                    keys = "Another app uses these keys. Pick others.".into();
                }
                if recording {
                    keys = "Press the new keys, or Esc to keep the old ones.".into();
                }
                g.row(name, &keys, |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if recording {
                        if button(ui, "Cancel", Kind::Plain) {
                            self.pages.recording = None;
                        }
                        return;
                    }
                    if button(ui, "Change", Kind::Plain) {
                        self.pages.recording = Some(talk);
                        self.pages.keys_note = None;
                    }
                    let usual = Keys::from_settings(&Settings::default())[talk as usize];
                    if self.shortcuts.of(talk) != usual && button(ui, "Reset", Kind::Quiet) {
                        self.take_keys(talk, usual);
                    }
                    caps(ui, &self.shortcuts.of(talk).caps(), 12.0);
                });
            }
        });
        if let Some(n) = &self.pages.keys_note {
            ui::trouble(ui, n);
        }

        ui::caption(ui, "Microphone");
        let mut save = false;
        group(ui, |g| {
            let mut names = vec!["Same as Windows".to_string()];
            names.extend(self.pages.microphones.iter().cloned());
            let now = if self.settings.microphone.is_empty() {
                names[0].clone()
            } else {
                self.settings.microphone.clone()
            };
            g.row("Input", "", |ui| {
                if let Some(i) = ui::choose(ui, "Microphone", &now, &names) {
                    self.settings.microphone = if i == 0 {
                        String::new()
                    } else {
                        names[i].clone()
                    };
                    self.pages.stop_test();
                    toca_voice::prepare(&self.settings.microphone);
                    save = true;
                }
            });
            let opens = self.pages.test_opens.as_ref().map(|_| 0.0);
            let level = self.pages.testing.as_ref().map(Recorder::level).or(opens);
            save |= g.toggle(
                "Pause music while you speak",
                "It goes on as soon as you are done.",
                &mut self.settings.hush,
            );
            g.row("Test", "Speak, and the line moves.", |ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                match level {
                    Some(level) => {
                        if button(ui, "Stop", Kind::Plain) {
                            self.pages.stop_test();
                        }
                        ui.allocate_ui(vec2(180.0, 4.0), |ui| ui::progress(ui, level));
                    }
                    None => {
                        if button(ui, "Start", Kind::Plain) {
                            let name = self.settings.microphone.clone();
                            self.pages.test_opens =
                                Some(Pending::run(&self.ctx, move || Recorder::start(&name)));
                        }
                    }
                }
            });
        });

        ui::caption(ui, "Toca");
        group(ui, |g| {
            let mut on = self.pages.starts_with_windows.unwrap_or_default();
            if g.toggle(
                "Start with Windows",
                "So the keys work as soon as you are signed in",
                &mut on,
            ) {
                if let Err(e) = tray::set_autostart(on) {
                    self.pages.trouble = Some(e);
                }
                self.pages.starts_with_windows = Some(tray::autostart());
            }
        });
        if save {
            self.save();
        }
    }

    /// Takes the next keys as the new shortcut.
    fn record_keys(&mut self, ui: &Ui) {
        let Some(talk) = self.pages.recording else {
            return;
        };
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if *key != egui::Key::Escape => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, held)) = pressed else { return };
        let Some(keys) = Keys::from_press(key, held) else {
            self.pages.keys_note = Some("Hold Ctrl or Alt together with another key. F1 to F24, ` and Pause also work alone.".into());
            return;
        };
        self.take_keys(talk, keys);
    }

    /// Tries these keys for `talk`. They count once Windows has given them to Toca.
    fn take_keys(&mut self, talk: Talk, keys: Keys) {
        let mut both = self.shortcuts.keys();
        self.pages.recording = None;
        if both[1 - talk as usize] == keys {
            self.pages.keys_note = Some(format!("{} is your other shortcut.", keys.label()));
            return;
        }
        self.pages.keys_note = None;
        both[talk as usize] = keys;
        self.pages.wanted = Some((talk, keys));
        self.shortcuts.switch_to(both);
    }

    fn writing(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Voice to text");
        ui::caption(ui, "Speech recognition");
        let mut save = false;
        group(ui, |g| {
            let here = model::installed().is_some();
            let about = match (self.pages.install_done(), here) {
                (Some(_), _) => self.pages.install_words(),
                (None, true) => "On this computer. Understands 25 European languages.".into(),
                (None, false) => format!(
                    "Understands 25 European languages. {} MB, once.",
                    model::BYTES / 1_000_000
                ),
            };
            g.row("Parakeet v3 by NVIDIA", &about, |ui| {
                if self.pages.install.is_some() {
                    if button(ui, "Cancel", Kind::Plain) {
                        self.pages.stop_install();
                    }
                } else if here {
                    if button(ui, "Remove", Kind::Plain) {
                        self.voice.engine.forget();
                        if let Err(e) = model::uninstall() {
                            self.pages.install_trouble = Some(e.to_string());
                        }
                    }
                    ui.add_space(6.0);
                    ui::status(ui, c().good, "Ready");
                } else if button(ui, "Download", Kind::Main) {
                    self.start_install();
                }
            });
            if let Some(done) = self.pages.install_done() {
                g.free(|ui| ui::progress(ui, done));
            }
            if let Some(e) = &self.pages.install_trouble {
                g.free(|ui| ui::trouble(ui, e));
            }
        });

        ui::caption(ui, "Text");
        let claude = self.claude_is_ready();
        group(ui, |g| {
            save |= g.toggle(
                "Leave out filler words",
                "\u{201C}um\u{201D}, \u{201C}uh\u{201D} and words said three times in a row",
                &mut self.settings.fillers,
            );
            save |= g.toggle(
                "Do what you say about the text",
                "\u{201C}New line\u{201D}, \u{201C}new paragraph\u{201D}, and \u{201C}scratch \
                 that\u{201D} to take the last sentence back",
                &mut self.settings.spoken,
            );
            save |= g.toggle(
                "Spell names as on the screen",
                "Looks for them in the window you are in. They stay on this computer.",
                &mut self.settings.names,
            );
            save |= g.toggle(
                "Space after each text",
                "So the next text does not stick to it.",
                &mut self.settings.space,
            );
            let about = if claude {
                "Corrects grammar and punctuation. Takes a second or two longer, and the text \
                 goes to Claude."
            } else {
                "Corrects grammar and punctuation. Connect Claude first, under Accounts."
            };
            save |= g.toggle("Correct with Claude", about, &mut self.settings.tidy);
        });

        ui::caption(ui, "SQL");
        group(ui, |g| {
            let about = if claude {
                "Say a query or a question. Claude writes the SQL at your cursor and never runs it."
            } else {
                "Say a query or a question. Connect Claude first, under Accounts."
            };
            save |= g.toggle("Write SQL in SQL apps", about, &mut self.settings.sql);
            if !self.settings.sql {
                return;
            }
            g.free(|ui| {
                ui::small(
                    ui,
                    "The query editors of these apps get SQL. Everywhere else you get your \
                     words. \u{201C}.sql\u{201D} means VS Code and other code editors while such \
                     a file is open.",
                );
                save |= list(
                    ui,
                    "sql app",
                    "Add an app by its name",
                    &mut self.settings.sql_apps,
                    &mut self.pages.sql_app,
                );
            });
        });

        ui::caption(ui, "Your words");
        group(ui, |g| {
            g.free(|ui| {
                ui::small(ui, "Names and terms Toca should spell your way.");
                save |= list(
                    ui,
                    "word",
                    "Add a word",
                    &mut self.settings.words,
                    &mut self.pages.word,
                );
            });
        });

        ui::caption(ui, "Phrases");
        group(ui, |g| {
            save |= pairs(
                g,
                "phrase",
                (
                    "Say a few words, and Toca writes the whole text.",
                    "You say, such as \u{201C}my address\u{201D}",
                    "Toca writes",
                ),
                &mut self.settings.phrases,
                &mut self.pages.phrase,
            );
        });
        if save {
            self.save();
        }
    }

    fn acting(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Voice to action");
        ui.add_space(14.0);
        let mut save = false;
        group(ui, |g| {
            save |= g.toggle(
                "Toca may use the mouse and keyboard",
                "Only while it carries out something you said. Esc twice stops it.",
                &mut self.settings.may_act,
            );
            save |= g.toggle(
                "Ask before every step",
                "Without this, Toca asks before it sends, pays, deletes or runs something.",
                &mut self.settings.ask_always,
            );
        });

        ui::caption(ui, "Your commands");
        group(ui, |g| {
            save |= pairs(
                g,
                "command",
                (
                    "Say a few words, and Toca does something longer.",
                    "You say, such as \u{201C}start work\u{201D}",
                    "Toca does, such as: open Outlook, Teams and github.com",
                ),
                &mut self.settings.routines,
                &mut self.pages.routine,
            );
        });

        ui::caption(ui, "Try saying");
        group(ui, |g| {
            for (say, about) in [
                (
                    "Make this friendlier",
                    "Select a text first, in any app. Shorten, correct or translate it, or ask \
                     about it. With Claude.",
                ),
                (
                    "Remind me in 20 minutes to call Ann",
                    "Timers and reminders. They outlive a restart.",
                ),
                (
                    "Volume to 30",
                    "Also mute, pause the music, next song. Without Claude, at once.",
                ),
                (
                    "Snap this window to the left",
                    "Also maximize, show the desktop, take a screenshot, lock the computer.",
                ),
                (
                    "Open Word, Excel and github.com",
                    "Apps and sites, several at once.",
                ),
            ] {
                g.row(&format!("\u{201C}{say}\u{201D}"), about, |_| {});
            }
        });

        ui::caption(ui, "Model");
        group(ui, |g| {
            let mut at = MODELS
                .iter()
                .position(|m| m.word == self.settings.model)
                .unwrap_or(0);
            let about = [
                "Quickest. Enough for most things.",
                "Takes a little longer and gets harder things right.",
                "Thinks longest. For work with many steps.",
            ][at.min(2)];
            g.row(MODELS[at].name, about, |ui| {
                if pick(ui, "Model", &MODELS.each_ref().map(|m| m.label), &mut at) {
                    self.settings.model = MODELS[at].word.into();
                    save = true;
                }
            });
        });

        ui::caption(ui, "Stay out of");
        group(ui, |g| {
            g.free(|ui| {
                ui::small(
                    ui,
                    "Apps, window titles and sites that Toca never sees and never touches. \
                     Password managers are always on this list.",
                );
                save |= list(
                    ui,
                    "place",
                    "Add an app or a site, such as mybank.com",
                    &mut self.settings.deny,
                    &mut self.pages.place,
                );
            });
        });
        if save {
            self.save();
        }
    }

    fn accounts_page(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Accounts");
        ui::caption(ui, "Claude");
        let mut save = false;
        group(ui, |g| {
            let mut at = usize::from(!self.settings.uses_account());
            let about = if at == 0 {
                "Toca uses Anthropic’s own program on this computer. What it does counts towards \
                 the limits of your plan."
            } else {
                "Anthropic bills what Toca does to your key."
            };
            g.row("Connect with", about, |ui| {
                if pick(ui, "Connect with", &["Claude account", "API key"], &mut at) {
                    self.settings.claude = if at == 0 { "account" } else { "key" }.into();
                    save = true;
                }
            });
            if self.settings.uses_account() {
                self.account_rows(g);
            } else {
                save |= self.key_rows(g);
            }
        });

        ui::caption(ui, "Zoho Mail");
        group(ui, |g| save |= self.mail_rows(g));
        ui.add_space(4.0);
        ui::small(
            ui,
            "Toca reads the page first. Only when mails of the conversation are still missing \
             does it look into the mailbox. It never sends, changes or deletes a mail.",
        );
        if save {
            self.save();
            self.check_claude();
        }
    }

    fn account_rows(&mut self, g: &mut ui::Rows) {
        match self.claude() {
            Claude::SignedIn(email, plan) => g.row(&email, &plan, |ui| {
                ui::status(ui, c().good, "Signed in");
            }),
            Claude::Looking => g.row("Claude account", "Asking who is signed in", ui::wait),
            Claude::SignedOut if self.accounts.is_signing_in() => {
                g.row(
                    "Signing in",
                    "Go on in the window that opened. This page follows by itself.",
                    ui::wait,
                );
            }
            Claude::SignedOut => g.row(
                "Not signed in",
                "Anthropic’s own sign-in opens. Toca does not see your password.",
                |ui| {
                    if button(ui, "Sign in", Kind::Main) {
                        self.sign_in();
                    }
                },
            ),
            Claude::Failed(e) => g.row("Claude did not answer", &e, |ui| {
                if button(ui, "Check again", Kind::Plain) {
                    self.check_claude();
                }
            }),
            _ => g.row(
                "Claude for the command line is missing",
                "Anthropic’s own program, apart from the Claude app. Install it and come back.",
                |ui| {
                    if button(ui, "Check again", Kind::Plain) {
                        self.check_claude();
                    }
                    if button(ui, "Get it", Kind::Main) {
                        self.get_claude();
                    }
                },
            ),
        }
    }

    /// Returns whether a setting changed.
    fn key_rows(&mut self, g: &mut ui::Rows) -> bool {
        const LIMITS: [(&str, f64); 4] = [("$0.25", 0.25), ("$1", 1.0), ("$5", 5.0), ("None", 0.0)];
        let mut save = false;
        if let Claude::Key(shown) = self.claude() {
            g.row(&shown, "Kept in Windows Credential Manager", |ui| {
                if button(ui, "Remove", Kind::Danger) {
                    self.remove_key();
                }
                if self.accounts.is_testing() {
                    ui::wait(ui);
                } else if button(ui, "Test", Kind::Plain) {
                    self.test_key();
                }
            });
        } else {
            g.free(|ui| {
                line(ui, |ui| {
                    if button(ui, "Get a key", Kind::Plain) {
                        self.get_key();
                    }
                    let save = button(ui, "Save", Kind::Main);
                    let enter = ui::field(
                        ui,
                        "API key",
                        &mut self.accounts.key_input,
                        "Paste your key, it starts with sk-ant-",
                        true,
                    );
                    if save || enter {
                        self.save_key();
                    }
                });
            });
        }
        if let Some((words, bad)) = &self.accounts.key_note {
            g.free(|ui| {
                if *bad {
                    ui::trouble(ui, words);
                } else {
                    ui::small(ui, words);
                }
            });
        }
        g.row(
            "Most a command may cost",
            "Toca stops when a command gets there.",
            |ui| {
                let mut at = LIMITS
                    .iter()
                    .position(|(_, v)| *v == self.settings.budget_usd)
                    .unwrap_or(1);
                if pick(ui, "Limit", &LIMITS.map(|(w, _)| w), &mut at) {
                    self.settings.budget_usd = LIMITS[at].1;
                    save = true;
                }
            },
        );
        save
    }

    /// Returns whether a setting changed.
    fn mail_rows(&mut self, g: &mut ui::Rows) -> bool {
        if !self.settings.uses_account() {
            g.row(
                "Needs your Claude account",
                "The mailbox is reached through it. An API key has no connections.",
                |_| {},
            );
            return false;
        }
        if self.accounts.is_looking_for_mail() {
            g.row(
                "Looking for Zoho Mail",
                "In the connections of your Claude account. This takes a few seconds.",
                ui::wait,
            );
            return false;
        }
        if self.accounts.mail == Mail::Connected {
            let changed = g.toggle(
                "Read the mailbox when a page hides mails",
                "Connected through your Claude account",
                &mut self.settings.mailbox,
            );
            g.row(
                "Zoho Mail",
                "Toca forgets it. Your Claude account keeps it.",
                |ui| {
                    if button(ui, "Disconnect", Kind::Plain) {
                        self.disconnect_mail();
                    }
                },
            );
            return changed;
        }
        let failed;
        let (name, about, open) = match &self.accounts.mail {
            Mail::Missing => (
                "Not in your Claude account yet",
                "Add Zoho Mail on Claude’s page of connections, then check again.",
                true,
            ),
            Mail::NeedsSignIn => (
                "Zoho Mail wants you to sign in again",
                "Do that on Claude’s page of connections, then check again.",
                true,
            ),
            Mail::Failed(e) => {
                failed = e.clone();
                ("Zoho Mail did not answer", failed.as_str(), false)
            }
            _ => (
                "Not connected",
                "Toca uses the Zoho Mail connection of your Claude account.",
                false,
            ),
        };
        let ready = matches!(self.claude(), Claude::SignedIn(..));
        g.row(name, about, |ui| {
            if !ready {
                return ui::small(ui, "Sign in to Claude first");
            }
            let words = if open { "Check again" } else { "Connect" };
            let kind = if open { Kind::Plain } else { Kind::Main };
            if button(ui, words, kind) {
                self.look_for_mail();
            }
            if open && button(ui, "Open the page", Kind::Main) {
                self.open_connectors();
            }
        });
        false
    }

    fn privacy(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Privacy");
        ui::caption(ui, "What goes where");
        group(ui, |g| {
            for (name, about) in [
                (
                    "Your voice",
                    "Turned into text on this computer. The sound goes nowhere and is not kept.",
                ),
                (
                    "Voice to text",
                    "The text and the names Toca looks for on the screen stay here. \
                     \u{201C}Correct with Claude\u{201D} sends the text to Claude.",
                ),
                (
                    "SQL in SQL apps",
                    "What you say in a query editor goes to Claude, with the names of tables and \
                     columns in that window and the query you are in. Its values stay here, and so \
                     do results and passwords.",
                ),
                (
                    "Voice to action",
                    "What you said, pictures of your screens, the text of the window in front and \
                     the titles of the others go to Claude. Password fields and private apps are \
                     blacked out. To change a selected text, only that text goes. Simple commands \
                     such as \u{201C}open Notepad\u{201D} stay here.",
                ),
                (
                    "Keys and connections",
                    "Kept in Windows Credential Manager.",
                ),
                (
                    "Updates and downloads",
                    "When it starts, Toca asks GitHub for a newer version. You can turn that off \
                     under About. The speech model comes from Hugging Face, once.",
                ),
            ] {
                g.row(name, about, |_| {});
            }
        });

        ui::caption(ui, "On this computer");
        let mut save = false;
        group(ui, |g| {
            save |= g.toggle(
                "Keep history",
                "Your last 50 texts and commands, to copy or to look up again",
                &mut self.settings.history,
            );
            g.row("Delete history", "Texts, commands and their steps", |ui| {
                if !self.pages.confirm_clear {
                    if button(ui, "Delete", Kind::Danger) {
                        self.pages.confirm_clear = true;
                    }
                    return;
                }
                if button(ui, "Delete everything", Kind::Danger) {
                    self.clear_history();
                }
                if button(ui, "Keep", Kind::Quiet) {
                    self.pages.confirm_clear = false;
                }
            });
            g.row(
                "Toca’s folder",
                "History, the speech model and the log",
                |ui| {
                    if button(ui, "Open", Kind::Plain)
                        && let Some(dir) = paths::data_dir()
                    {
                        win::open_path(&dir);
                    }
                },
            );
        });
        if save {
            self.save();
        }
    }

    fn about(&mut self, ui: &mut Ui) {
        ui::heading(ui, "About");
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            brand(ui, 44.0, RED);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(3.0);
                ui.label(RichText::new("Toca").font(strong(16.0)).color(c().ink));
                ui::small(ui, &format!("Version {}", update::VERSION));
            });
        });
        ui.add_space(12.0);
        let mut save = false;
        let mut look = false;
        group(ui, |g| {
            let (author, mail) = update::author();
            let page = update::GITHUB.trim_start_matches("https://");
            g.row(author, &format!("Author. {mail}, {page}"), |ui| {
                if button(ui, "GitHub", Kind::Plain) {
                    win::open_url(update::GITHUB);
                }
                if button(ui, "Email", Kind::Plain) {
                    win::write_to(mail);
                }
            });
            if update::is_possible() {
                g.row("Source code", "Free and open source, on GitHub", |ui| {
                    if button(ui, "Open", Kind::Plain) {
                        win::open_url(update::HOME);
                    }
                });
                let about = match &self.pages.news {
                    News::NotAsked => "Asks GitHub for a newer version, nothing else.".to_string(),
                    News::UpToDate => "This is the newest version.".into(),
                    News::There(new) => format!("Toca {} is available.", new.version),
                    News::Failed(e) => e.clone(),
                };
                g.row("Updates", &about, |ui| {
                    if self.pages.asking.is_some() {
                        ui::wait(ui);
                    } else if let News::There(new) = &self.pages.news {
                        if button(ui, "Get it", Kind::Main) {
                            win::open_url(&new.page);
                        }
                    } else {
                        look = button(ui, "Check now", Kind::Plain);
                    }
                });
                save |= g.toggle(
                    "Check when Toca starts",
                    "You decide whether to install it.",
                    &mut self.settings.updates,
                );
                g.row(
                    "Something is wrong",
                    "Report it on GitHub. Everybody can read it there.",
                    |ui| {
                        if button(ui, "Report it", Kind::Plain) {
                            win::open_url(&format!("{}/issues/new/choose", update::HOME));
                        }
                    },
                );
            }
            g.row(
                "Log",
                "What went wrong, and when. Your texts are not in it.",
                |ui| {
                    if button(ui, "Open", Kind::Plain)
                        && let Some(log) = paths::app_log()
                    {
                        win::open_path(log.parent().unwrap_or(&log));
                    }
                },
            );
            g.row("Welcome", "The first steps once more", |ui| {
                if button(ui, "Show", Kind::Plain) {
                    self.show_welcome();
                }
            });
        });
        if look {
            self.look_for_update(true);
        }
        if save {
            self.save();
        }

        ui::caption(ui, "Terms and licences");
        group(ui, |g| {
            if update::is_possible() {
                for (name, about, file) in [
                    (
                        "Terms of use",
                        "Toca is free and comes without a warranty.",
                        "TERMS.md",
                    ),
                    (
                        "Privacy policy",
                        "What stays here, what goes out, and to whom",
                        "PRIVACY.md",
                    ),
                ] {
                    g.row(name, about, |ui| {
                        if button(ui, "Read", Kind::Plain) {
                            update::read(file);
                        }
                    });
                }
            }
            g.row(
                "Parakeet TDT 0.6B v3",
                "Speech recognition by NVIDIA. CC BY 4.0.",
                |_| {},
            );
            g.row("Licences", "Toca and everything in it", |ui| {
                if button(ui, "Open", Kind::Plain)
                    && let Ok(exe) = std::env::current_exe()
                {
                    win::open_path(&exe.with_file_name("Licences.html"));
                }
            });
        });
    }
}

/// Things in a line, from the right. The last one gets the room that is left.
fn line(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let size = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}

/// Words with a cross each, and a line to add one. Returns whether the list changed.
fn list(ui: &mut Ui, name: &str, hint: &str, words: &mut Vec<String>, new: &mut String) -> bool {
    let mut gone = None;
    if !words.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (i, w) in words.iter().enumerate() {
                if ui::chip(ui, w) {
                    gone = Some(i);
                }
            }
        });
    }
    let mut add = false;
    line(ui, |ui| {
        add = button(ui, "Add", Kind::Plain);
        add |= ui::field(ui, name, new, hint, false);
    });
    if let Some(i) = gone {
        words.remove(i);
        return true;
    }
    let word = new.trim();
    if !add || word.is_empty() {
        return false;
    }
    if !words.iter().any(|w| w.eq_ignore_ascii_case(word)) {
        words.push(word.to_string());
    }
    new.clear();
    true
}

/// Short words and what they stand for, and two fields to add more. `words` says what it is
/// for, and what goes into the fields. Returns whether the list changed.
fn pairs(
    g: &mut ui::Rows,
    name: &str,
    (about, say, does): (&str, &str, &str),
    all: &mut Vec<Phrase>,
    new: &mut Phrase,
) -> bool {
    let mut gone = None;
    for (i, p) in all.iter().enumerate() {
        let text = shortened(&p.text, 160);
        g.row(&format!("\u{201C}{}\u{201D}", p.say), &text, |ui| {
            if icon_button(ui, sign::DELETE, &format!("Remove {}", p.say)) {
                gone = Some(i);
            }
        });
    }
    let mut add = false;
    g.free(|ui| {
        ui::small(ui, about);
        let say_it = line_of(ui, |ui| ui::field(ui, name, &mut new.say, say, false));
        ui.push_id(name, |ui| ui::area(ui, "text", &mut new.text, does));
        line(ui, |ui| add = button(ui, "Add", Kind::Plain) || say_it);
    });
    if let Some(i) = gone {
        all.remove(i);
        return true;
    }
    let p = Phrase {
        say: new.say.trim().to_string(),
        text: new.text.trim().to_string(),
    };
    if !add || p.say.is_empty() || p.text.is_empty() {
        return false;
    }
    // Said the same way, the new one counts.
    all.retain(|o| !o.say.eq_ignore_ascii_case(&p.say));
    all.push(p);
    *new = Phrase::default();
    true
}

/// A field with the whole line to itself.
fn line_of(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    ui.allocate_ui(vec2(ui.available_width(), 34.0), add).inner
}
