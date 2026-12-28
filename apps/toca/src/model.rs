//! What Toca shows about a command, kept apart from how it is drawn.

use std::time::Instant;

use toca_agent::{FlightReport, Outcome};
use toca_core::{Error, Trouble};

/// What the person can do about how a command ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fix {
    TryAgain,
    /// Goes on where it stopped: the next run knows what this one did.
    GoOn,
    OpenAccounts,
    OpenActions,
}

impl Fix {
    pub fn label(self) -> &'static str {
        match self {
            Self::TryAgain => "Try again",
            Self::GoOn => "Continue",
            Self::OpenAccounts | Self::OpenActions => "Settings",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Ending {
    pub text: String,
    /// It got to the end.
    pub done: bool,
    pub fix: Option<Fix>,
}

impl Ending {
    fn new(text: impl Into<String>, fix: Fix) -> Self {
        Self {
            text: text.into(),
            done: false,
            fix: Some(fix),
        }
    }

    pub fn of(result: &Result<FlightReport, Error>, taken_over: bool) -> Self {
        let r = match result {
            Ok(r) => r,
            Err(e) => return Self::of_error(e),
        };
        match r.outcome {
            Outcome::Done => Self {
                text: "Done".into(),
                done: true,
                fix: None,
            },
            Outcome::MaxSteps => Self::new(format!("Stopped after {} steps", r.steps), Fix::GoOn),
            Outcome::Stopped => Self::new("Stopped", Fix::TryAgain),
            Outcome::Declined if taken_over => Self::new("Stopped", Fix::TryAgain),
            Outcome::Declined => Self::new("Cancelled", Fix::TryAgain),
            Outcome::Stuck => Self::new(
                "This did not work. Try saying it another way.",
                Fix::TryAgain,
            ),
            Outcome::OverBudget => Self::new("Stopped at your spending limit", Fix::OpenAccounts),
        }
    }

    fn of_error(e: &Error) -> Self {
        match e {
            Error::Service(s) => Self::new(
                s.text.clone(),
                match s.trouble {
                    Trouble::Key | Trouble::Credit => Fix::OpenAccounts,
                    Trouble::Model => Fix::OpenActions,
                    _ => Fix::TryAgain,
                },
            ),
            Error::Capture(_) => Self::new("The screen could not be read.", Fix::TryAgain),
            Error::Input(_) => Self::new(
                "Windows did not let Toca use this window. It may run as administrator.",
                Fix::TryAgain,
            ),
            e => Self::new(e.to_string(), Fix::TryAgain),
        }
    }
}

/// The command that runs, or the last one.
pub struct Run {
    pub task: String,
    /// What it does right now, for a person.
    pub step: String,
    pub started: Instant,
    pub ended: Option<f32>,
    /// What Claude told the person at the end.
    pub answer: String,
    /// Why Toca itself said no in the person's place.
    pub why: Option<String>,
}

impl Run {
    pub fn new(task: String) -> Self {
        Self {
            task,
            step: "Looking at the screen".into(),
            started: Instant::now(),
            ended: None,
            answer: String::new(),
            why: None,
        }
    }
}

/// `text`, or its first `max` characters.
pub fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}
