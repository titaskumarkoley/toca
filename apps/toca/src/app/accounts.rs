//! The person's Claude, and the Zoho Mail that is connected to it. Toca never sees a password
//! or a sign-in: Anthropic's `claude` program has its own, and Toca only asks it who is signed in.

use std::process::Child;
use std::time::{Duration, Instant};

use toca_config::{Secret, mask};
use toca_core::{Error, Result};
use toca_models::program::{self, Account, MailServer};
use toca_models::{AnyProvider, Setup};

use super::TocaApp;
use crate::win;
use crate::work::Pending;

/// How to get the `claude` program, on its maker's own page.
const GET_CLAUDE: &str = "https://code.claude.com/docs/en/setup";
const GET_KEY: &str = "https://platform.claude.com/settings/keys";
/// Where the person connects apps to their Claude account.
const CONNECTORS: &str = "https://claude.ai/settings/connectors";
/// Who is signed in is asked again after this long.
const FRESH: Duration = Duration::from_secs(10 * 60);

/// What is known about the Zoho Mail connection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mail {
    #[default]
    NotConnected,
    /// It is not among the connections of the Claude account.
    Missing,
    NeedsSignIn,
    Connected,
    Failed(String),
}

/// How Claude is reached right now, for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claude {
    NotInstalled,
    Looking,
    SignedOut,
    /// Email and plan.
    SignedIn(String, String),
    NoKey,
    /// What to show of the key.
    Key(String),
    Failed(String),
}

#[derive(Default)]
pub struct Accounts {
    account: Option<Result<Account>>,
    asked: Option<Instant>,
    asking: Option<Pending<Result<Account>>>,
    /// The sign-in window that is open.
    signing_in: Option<Child>,
    pub mail: Mail,
    looking: Option<Pending<Result<MailServer>>>,
    pub key_input: String,
    /// What came of the last thing done with the key, and whether that is bad.
    pub key_note: Option<(String, bool)>,
    testing: Option<Pending<Result<()>>>,
}

impl Accounts {
    pub fn is_signing_in(&self) -> bool {
        self.signing_in.is_some()
    }

    pub fn is_looking_for_mail(&self) -> bool {
        self.looking.is_some()
    }

    pub fn is_testing(&self) -> bool {
        self.testing.is_some()
    }
}

impl TocaApp {
    pub(super) fn claude(&self) -> Claude {
        if !self.settings.uses_account() {
            return match self.setup.key() {
                Some(k) => Claude::Key(mask(k)),
                None => Claude::NoKey,
            };
        }
        if self.setup.program().is_none() {
            return Claude::NotInstalled;
        }
        match &self.accounts.account {
            None => Claude::Looking,
            Some(Ok(a)) if a.signed_in => Claude::SignedIn(a.email.clone(), a.plan.clone()),
            Some(Ok(_)) => Claude::SignedOut,
            Some(Err(e)) => Claude::Failed(e.to_string()),
        }
    }

    pub(super) fn claude_is_ready(&self) -> bool {
        matches!(self.claude(), Claude::SignedIn(..) | Claude::Key(_))
    }

    /// Asks who is signed in.
    pub(super) fn check_claude(&mut self) {
        self.setup = Setup::new(&self.settings);
        self.accounts.asked = Some(Instant::now());
        if let Ok(Some(_)) = Secret::Mail.get() {
            self.accounts.mail = Mail::Connected;
        }
        let Some(exe) = self.setup.program().cloned() else {
            self.accounts.account = None;
            return;
        };
        self.accounts.asking = Some(Pending::run(&self.ctx, move || program::account(&exe)));
    }

    /// The same, when the last answer is old or was not good. The window has just come up.
    pub(super) fn refresh_claude(&mut self) {
        let fresh = self.accounts.asked.is_some_and(|t| t.elapsed() < FRESH);
        if self.accounts.asking.is_none() && !(fresh && self.claude_is_ready()) {
            self.check_claude();
        }
    }

    /// The program's own sign-in, in its own window.
    pub(super) fn sign_in(&mut self) {
        if self.accounts.is_signing_in() {
            return;
        }
        let Some(exe) = self.setup.program() else {
            return;
        };
        match program::open_sign_in(exe) {
            Ok(window) => self.accounts.signing_in = Some(window),
            Err(e) => self.accounts.account = Some(Err(e)),
        }
    }

    pub(super) fn get_claude(&self) {
        win::open_url(GET_CLAUDE);
    }

    pub(super) fn get_key(&self) {
        win::open_url(GET_KEY);
    }

    /// Looks for Zoho Mail among the connections of the Claude account. Takes some seconds.
    pub(super) fn look_for_mail(&mut self) {
        if self.accounts.is_looking_for_mail() {
            return;
        }
        let Some(exe) = self.setup.program().cloned() else {
            return;
        };
        self.accounts.looking = Some(Pending::run(&self.ctx, move || program::mail_server(&exe)));
    }

    pub(super) fn open_connectors(&self) {
        win::open_url(CONNECTORS);
    }

    /// Toca forgets where the mailbox is. The connection itself stays in the Claude account.
    pub(super) fn disconnect_mail(&mut self) {
        if let Err(e) = Secret::Mail.delete() {
            tracing::warn!("forgetting the mailbox: {e}");
        }
        self.accounts.mail = Mail::NotConnected;
        self.settings.mailbox = false;
        self.save();
    }

    pub(super) fn poll_accounts(&mut self) {
        let a = &mut self.accounts;
        if let Some(r) = a.asking.as_ref().and_then(Pending::take) {
            a.asking = None;
            if let Err(e) = &r {
                tracing::warn!("asking who is signed in: {e}");
            }
            a.account = Some(r);
        }
        if let Some(w) = &mut a.signing_in {
            if matches!(w.try_wait(), Ok(None)) {
                self.ctx.request_repaint_after(Duration::from_millis(400));
            } else {
                a.signing_in = None;
                self.check_claude();
                if self.window.is_some() {
                    win::bring_to_front(self.hwnd);
                }
            }
        }
        if let Some(r) = self.accounts.looking.as_ref().and_then(Pending::take) {
            self.accounts.looking = None;
            self.found_mail(r);
        }
        if let Some(r) = self.accounts.testing.as_ref().and_then(Pending::take) {
            self.accounts.testing = None;
            self.accounts.key_note = Some(match r {
                Ok(()) => ("The key works.".into(), false),
                Err(e) => (e.to_string(), true),
            });
        }
    }

    fn found_mail(&mut self, r: Result<MailServer>) {
        self.accounts.mail = match r {
            Ok(MailServer::Ready(address)) => match Secret::Mail.set(&address) {
                Ok(()) => {
                    self.settings.mailbox = true;
                    self.save();
                    Mail::Connected
                }
                Err(e) => Mail::Failed(e.to_string()),
            },
            Ok(MailServer::NeedsSignIn) => Mail::NeedsSignIn,
            Ok(MailServer::Missing) => Mail::Missing,
            Err(e) => Mail::Failed(e.to_string()),
        };
    }

    pub(super) fn save_key(&mut self) {
        let key = self.accounts.key_input.trim().to_string();
        if key.is_empty() {
            return;
        }
        match Secret::Claude.set(&key) {
            Ok(()) => {
                self.accounts.key_input.clear();
                self.setup = Setup::new(&self.settings);
                self.test_key();
            }
            Err(e) => self.accounts.key_note = Some((e.to_string(), true)),
        }
    }

    pub(super) fn test_key(&mut self) {
        let setup = self.setup.clone();
        self.accounts.key_note = None;
        self.accounts.testing = Some(Pending::ask(&self.ctx, move || async move {
            match setup.connect()? {
                AnyProvider::Key(k) => k.test_key().await,
                _ => Err(Error::Other("There is no key to test.".into())),
            }
        }));
    }

    pub(super) fn remove_key(&mut self) {
        self.accounts.key_note = match Secret::Claude.delete() {
            Ok(_) => None,
            Err(e) => Some((e.to_string(), true)),
        };
        self.setup = Setup::new(&self.settings);
    }
}
