//! The app. The bar listens, works and asks; one window holds what was said, the settings and
//! the welcome.
//!
//! This file has the state and the loop. What the person sees and can do is in the modules below.

mod accounts;
mod at_once;
mod bar;
mod flying;
mod look;
mod pages;
mod typing;
mod voice;
mod welcome;
mod window;

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use egui::Color32;
use toca_config::Settings;
use toca_models::Setup;
use toca_overlay::{Bar, BarState, Light, Screen};

use self::accounts::Accounts;
use self::at_once::Told;
use self::bar::{Card, Due, Note};
use self::look::Look;
use self::pages::{Page, Pages};
use self::typing::Typing;
use self::voice::Voice;
use self::welcome::Welcome;
use self::window::Window;
use crate::flight::{Flight, Question};
use crate::model::Run;
use crate::shell::{App, Start};
use crate::shortcut::Keys;
use crate::style::{self, c};
use crate::tray::{self, TrayCmd};
use crate::ui;
use crate::win::{self, Hwnd, Shortcuts, Talk};
use crate::work::Pending;

pub use self::window::SIZE;

pub struct TocaApp {
    ctx: egui::Context,
    hwnd: Hwnd,
    /// The primary monitor, where the window opens.
    screen: Screen,
    shortcuts: Arc<Shortcuts>,
    tray: Receiver<TrayCmd>,
    /// The light along the edge of the screen while a command runs.
    light: Option<Arc<Light>>,

    settings: Settings,
    /// The way to Claude that the settings lead to.
    setup: Setup,
    accounts: Accounts,
    voice: Voice,

    bar: Bar,
    /// What the bar shows, and on which monitor.
    shown: Option<BarState>,
    bar_screen: Screen,
    /// What it is about, and so which colours its light has.
    about: Talk,
    /// It has the keyboard.
    bar_keys: bool,
    /// It should take it.
    take_keys: bool,
    /// The pointer is over it.
    hovered: bool,
    /// A few words on it, for a moment.
    note: Option<Note>,
    /// How something ended, until it was read.
    card: Option<Card>,
    due: Option<Due>,
    typing: Typing,
    /// Something small that is done beside everything else.
    aside: Option<Pending<Told>>,

    /// The command that runs, or the last one.
    run: Option<Run>,
    flight: Option<Flight>,
    question: Option<Question>,
    /// Commands of this session, summed up for follow-ups ("now send that list to Ann").
    earlier: Vec<(String, Instant)>,

    /// What the window is open for.
    window: Option<Window>,
    window_since: f64,
    /// A field had the keyboard in the last frame.
    had_field: bool,
    pages: Pages,
    look: Look,
    welcome: Welcome,

    /// The person has been told that another app owns a shortcut.
    told_keys: bool,
    /// The first pass of [`App::logic`] is over.
    started: bool,
}

impl TocaApp {
    /// `quietly`: started by Windows, so only the shortcuts are there.
    pub fn new(start: &Start, quietly: bool) -> Self {
        let ctx = start.ctx.clone();
        let hwnd = start.hwnd;
        let settings = Settings::load();
        style::install(&ctx, &settings.look);
        win::style_window(hwnd, rgb(c().over));

        let wake = ctx.clone();
        let bar = match Bar::start(toca_voice::loudness, move || wake.request_repaint()) {
            Ok(b) => b,
            Err(e) => {
                tracing::error!("the bar: {e}");
                win::alert("Toca could not open its bar. Restart Windows and try again.");
                std::process::exit(1);
            }
        };
        let screen = Screen::primary();
        let shortcuts = Arc::new(Shortcuts::new(Keys::from_settings(&settings)));
        let wake = ctx.clone();
        win::spawn_shortcuts(shortcuts.clone(), move || wake.request_repaint());
        let wake = ctx.clone();
        let tray = tray::spawn(
            hwnd,
            shortcuts.clone(),
            toca_overlay::mark::to_rgba(&toca_overlay::mark::app_icon(32)),
            32,
            move || wake.request_repaint(),
        );
        // The first word should not wait for the microphone.
        toca_voice::prepare(&settings.microphone);
        // The first "open Spotify" should not wait for the list of apps.
        std::thread::spawn(toca_input::win::launch::warm_up);

        let window = if !settings.welcomed {
            Some(Window::Welcome)
        } else {
            (!quietly).then_some(Window::Pages)
        };
        let mut app = Self {
            hwnd,
            screen,
            shortcuts,
            tray,
            light: Light::start(screen.area, screen.scale)
                .inspect_err(|e| tracing::warn!("no light round the screen: {e}"))
                .ok()
                .map(Arc::new),
            setup: Setup::new(&settings),
            settings,
            accounts: Accounts::default(),
            voice: Voice::default(),
            bar,
            shown: None,
            bar_screen: screen,
            about: Talk::Text,
            bar_keys: false,
            take_keys: false,
            hovered: false,
            note: None,
            card: None,
            due: None,
            typing: Typing::default(),
            aside: None,
            run: None,
            flight: None,
            question: None,
            earlier: Vec::new(),
            window,
            window_since: 0.0,
            had_field: false,
            pages: Pages::default(),
            look: Look::default(),
            welcome: Welcome::default(),
            told_keys: false,
            started: false,
            ctx,
        };
        app.check_claude();
        app.look_for_update(false);
        app
    }

    fn now(&self) -> f64 {
        self.ctx.input(|i| i.time)
    }

    /// Writes the settings down and works out the way to Claude again.
    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            tracing::error!("saving the settings: {e}");
            self.pages.trouble = Some(format!("The settings could not be saved: {e}"));
        }
        self.setup = Setup::new(&self.settings);
    }

    /// Hands the keyboard back to the app the person was in, if the bar has it.
    fn let_go_of_keys(&mut self) {
        self.take_keys = false;
        if std::mem::take(&mut self.bar_keys) {
            self.shortcuts.give_back_focus();
        }
    }

    /// Follows what can change while Toca runs: the screen, light or dark, animations.
    fn follow_windows(&mut self) {
        self.follow_screen();
        let now = Screen::primary();
        if now != self.screen {
            self.screen = now;
            if let Some(l) = &self.light {
                l.set_monitor(now.area, now.scale);
            }
        }
        if style::follow(&self.ctx, &self.settings.look) {
            win::set_border(self.hwnd, rgb(c().over));
        }
        ui::keep_still(match self.settings.animations.as_str() {
            "on" => false,
            "off" => true,
            _ => !toca_overlay::animations_enabled(),
        });
    }

    fn tray_commands(&mut self) {
        while let Ok(cmd) = self.tray.try_recv() {
            match cmd {
                TrayCmd::Open => self.open_window(),
                TrayCmd::Settings => self.open_page(Page::General),
                TrayCmd::Type => self.open_typing(),
                TrayCmd::Stop => self.stop_flight(),
                TrayCmd::CopyLast => match self.last_text() {
                    Some(text) => {
                        self.ctx.copy_text(text);
                        self.say("Copied", true);
                    }
                    None => self.say("There is no text yet", false),
                },
            }
        }
    }
}

fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

impl App for TocaApp {
    fn background(&self) -> Color32 {
        c().window
    }

    fn on_exit(&mut self) {
        self.bar.hide();
        if let Some(f) = &self.flight {
            f.stop();
        }
        self.pages.stop_install();
        tray::remove();
    }

    fn logic(&mut self, ctx: &egui::Context) {
        if !std::mem::replace(&mut self.started, true) && self.window.is_some() {
            self.pages.load_history();
            self.present_window();
        }
        self.follow_windows();
        self.drain_flight();
        self.bar_events();
        self.tray_commands();
        self.poll_accounts();
        self.poll_pages();
        while let Some(p) = self.shortcuts.next() {
            self.on_press(p);
        }
        self.poll_voice();
        self.poll_at_once();
        self.tell_keys_taken();
        self.show_bar();

        // Closing the window (Alt+F4) leaves Toca running; Quit really quits.
        if ctx.input(|i| i.viewport().close_requested())
            && !tray::QUITTING.load(std::sync::atomic::Ordering::SeqCst)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_window();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.window_ui(ui);
    }
}
