//! Toca for Windows. One shortcut writes down what you say, the other does it: a bar at the top
//! of the screen listens, shows each step and asks before anything that cannot be undone.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod change;
mod flight;
mod instant;
mod logfile;
mod model;
mod shell;
mod shortcut;
mod sound;
mod spelling;
mod sql;
mod style;
mod tools;
mod tray;
mod ui;
mod update;
mod win;
mod words;
mod work;

use std::io::Read;

fn main() -> Result<(), winit::error::EventLoopError> {
    let option = std::env::args().nth(1).unwrap_or_default();
    if option == "mail-guard" {
        // The `claude` program asks here before every call of a mail session. Anything that goes wrong
        // ends in an answer that is not a yes.
        let mut call = String::new();
        let _ = std::io::stdin().read_to_string(&mut call);
        println!("{}", toca_models::mailbox::guard(&call));
        return Ok(());
    }
    logfile::start();
    // One Toca per session: a second launch shows the first and leaves.
    if !tray::claim_single_instance() {
        return Ok(());
    }
    toca_models::mailbox::clean_up();
    let icon = toca_overlay::mark::app_icon(64);
    let options = shell::Options {
        title: "Toca",
        size: app::SIZE,
        icon: (toca_overlay::mark::to_rgba(&icon), 64),
    };
    let quietly = option == "--background";
    shell::run(options, |s| app::TocaApp::new(s, quietly))
}
