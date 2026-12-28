//! Settings kept between runs in `settings.json`. Keys are not here: they live in the operating
//! system's credential store.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths;

/// Something short to say, and what it stands for.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Phrase {
    pub say: String,
    pub text: String,
}

/// Something to tell the person later on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Reminder {
    /// Milliseconds since 1970.
    pub at: i64,
    /// Empty for a timer.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Writes down what the person says, such as `ctrl+space`.
    pub text_key: String,
    /// Does what the person says.
    pub action_key: String,
    /// The microphone's name; empty means the one Windows uses.
    pub microphone: String,
    /// `system` (as Windows says), `light` or `dark`.
    pub look: String,
    /// Whether things move: `system` (as Windows says), `on` or `off`.
    pub animations: String,
    /// Look for a new version when Toca starts.
    pub updates: bool,
    /// The welcome has been seen.
    pub welcomed: bool,
    /// Where the bar stands, as parts of the room that is free on the screen: 0 is left or up,
    /// 1 right or down.
    pub bar_x: f32,
    pub bar_y: f32,
    /// The light of the bar for each of the two keys: a name such as `red`, or two colours as
    /// `#ff8a3c-#ff2f55`.
    pub text_glow: String,
    pub action_glow: String,
    /// Music waits while Toca listens.
    pub hush: bool,

    /// Leave out "um", "uh" and false starts.
    pub fillers: bool,
    /// Do what "new line" and "scratch that" say instead of writing them.
    pub spoken: bool,
    /// Spell names as they stand in the window in front.
    pub names: bool,
    /// A space after each text, so the next one does not stick to it.
    pub space: bool,
    /// Let Claude correct the text before it is typed.
    pub tidy: bool,
    /// Let Claude write SQL from what is said in the query editors of `sql_apps`: names of apps,
    /// and `.sql` for every code editor with such a file open.
    pub sql: bool,
    pub sql_apps: Vec<String>,
    /// Names and terms to spell this way.
    pub words: Vec<String>,
    /// What to write when something short is said.
    pub phrases: Vec<Phrase>,
    /// Keep the last texts and commands on this computer.
    pub history: bool,

    /// The person has allowed Toca to use the mouse and the keyboard.
    pub may_act: bool,
    /// What to do when something short is said.
    pub routines: Vec<Phrase>,
    /// Timers and reminders that are still to come. Kept here so they outlive a restart.
    pub reminders: Vec<Reminder>,
    /// Which Claude does the work: `fast`, `balanced` or `careful`.
    pub model: String,
    /// Every click and key press waits for the person's OK.
    pub ask_always: bool,
    /// Apps, window titles and sites Toca never sees and never touches.
    pub deny: Vec<String>,
    pub max_steps: u32,

    /// How Claude is reached: `account` (the person's own) or `key`.
    pub claude: String,
    /// Stop a command that has cost this much with a key, in US dollars; 0 means no limit.
    pub budget_usd: f64,
    /// Look into the mailbox when the open mail hides a part of the conversation.
    pub mailbox: bool,
}

/// The most steps a command may be given.
pub const MAX_STEPS: u32 = 100;
const SQL_APPS: [&str; 8] = [
    "SQL Server Management Studio",
    "Azure Data Studio",
    "DBeaver",
    "DataGrip",
    "HeidiSQL",
    "MySQL Workbench",
    "pgAdmin",
    ".sql",
];
pub const TEXT_KEY: &str = "ctrl+space";
pub const ACTION_KEY: &str = "ctrl+shift+space";

impl Default for Settings {
    fn default() -> Self {
        Self {
            text_key: TEXT_KEY.into(),
            action_key: ACTION_KEY.into(),
            microphone: String::new(),
            look: "system".into(),
            animations: "system".into(),
            updates: true,
            welcomed: false,
            bar_x: 0.5,
            bar_y: 0.0,
            text_glow: "moon".into(),
            action_glow: "red".into(),
            hush: true,
            fillers: true,
            spoken: true,
            names: true,
            space: true,
            tidy: false,
            sql: true,
            sql_apps: SQL_APPS.map(String::from).into(),
            words: Vec::new(),
            phrases: Vec::new(),
            history: true,
            may_act: false,
            routines: Vec::new(),
            reminders: Vec::new(),
            model: "fast".into(),
            ask_always: false,
            deny: Vec::new(),
            max_steps: 40,
            claude: "account".into(),
            budget_usd: 1.0,
            mailbox: false,
        }
    }
}

impl Settings {
    /// The saved settings, or the defaults. A file that cannot be read is kept beside the new
    /// one as `settings.json.bad`, so nothing the person set is lost for good.
    pub fn load() -> Self {
        paths::settings_file().map_or_else(Self::default, |p| Self::load_from(&p))
    }

    fn load_from(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&text).unwrap_or_else(|e| {
            tracing::warn!("settings.json cannot be read, starting from the defaults: {e}");
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            Self::default()
        })
    }

    fn parse(text: &str) -> serde_json::Result<Self> {
        // Editors on Windows may put a byte order mark at the start.
        let mut s: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        s.tidy_up();
        Ok(s)
    }

    /// Brings hand-edited values back into range.
    fn tidy_up(&mut self) {
        self.max_steps = self.max_steps.clamp(1, MAX_STEPS);
        if !self.budget_usd.is_finite() || self.budget_usd < 0.0 {
            self.budget_usd = Self::default().budget_usd;
        }
        self.deny.retain(|d| !d.trim().is_empty());
        self.words.retain(|w| !w.trim().is_empty());
        self.sql_apps.retain(|a| !a.trim().is_empty());
        for list in [&mut self.phrases, &mut self.routines] {
            list.retain(|p| !p.say.trim().is_empty() && !p.text.trim().is_empty());
        }
        for (part, usual) in [(&mut self.bar_x, 0.5), (&mut self.bar_y, 0.0)] {
            *part = if part.is_finite() {
                part.clamp(0.0, 1.0)
            } else {
                usual
            };
        }
        if self.text_key.trim().is_empty() {
            self.text_key = TEXT_KEY.into();
        }
        if self.action_key.trim().is_empty() || self.action_key == self.text_key {
            self.action_key = ACTION_KEY.into();
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = paths::settings_file()
            .ok_or_else(|| std::io::Error::other("there is no folder for settings"))?;
        self.save_to(&path)
    }

    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        // Whole or not at all: a crash half way must not leave half a file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)
            .and_then(|()| std::fs::rename(&tmp, path))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
    }

    /// Commands go through the person's own Claude account.
    pub fn uses_account(&self) -> bool {
        self.claude != "key"
    }

    /// The spending limit for one command, if there is one.
    pub fn budget(&self) -> Option<f64> {
        (self.budget_usd > 0.0).then_some(self.budget_usd)
    }
}
