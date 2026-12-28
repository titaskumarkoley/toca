//! What a command can read besides the picture of the screen: the whole page in front, and the
//! mailbox when the open mail hides a part of the conversation. Both only read.

use std::pin::Pin;
use std::time::{Duration, Instant};

use toca_a11y::{Caret, PageText, Selected, UiaTree};
use toca_config::{Secret, Settings};
use toca_core::{Error, Foreground, Result, ToolInfo, Tools, UiTree};
use toca_models::{Mailbox, Setup};
use toca_overlay::Screen;
use toca_safety::lists::BROWSERS;
use toca_safety::{Context, Policy};

use crate::spelling::is_ordinary;
use crate::sql;
use crate::words::names_in;

/// Letters of a page that go to Claude, at most.
const MOST: usize = 60_000;
/// Letters of a page that are looked through for names, and how many names count.
const NAMES_FROM: usize = 12_000;
const NAMES: usize = 300;
/// The longest selected text that can be changed by voice.
const SELECTED: usize = 12_000;
/// Letters of a query that are looked through.
const QUERY: usize = 200_000;

#[derive(Debug, Clone)]
pub struct Reading {
    policy: Policy,
    mailbox: Option<Mailbox>,
}

impl Reading {
    pub fn new(settings: &Settings, setup: &Setup) -> Self {
        let mailbox = || {
            if !settings.mailbox {
                return None;
            }
            Some(Mailbox {
                claude: setup.quick_config()?,
                server: Secret::Mail.get().ok()??,
                guard: std::env::current_exe().ok()?,
            })
        };
        Self {
            policy: Policy {
                deny: settings.deny.clone(),
                ..Policy::default()
            },
            mailbox: mailbox(),
        }
    }

    /// The window in front, unless it is one Toca stays out of.
    fn front(&self) -> Result<(UiaTree, Context)> {
        let front = toca_input::foreground()
            .ok_or_else(|| Error::Other("There is no window in front.".into()))?;
        if self.policy.hides(&front.app, &front.title) {
            return Err(private());
        }
        let tree = UiaTree::new()?;
        let mut around = Context::new(&front.app, &front.title);
        around.page = tree.front_page();
        if around
            .page
            .as_ref()
            .is_some_and(|u| self.policy.hides_page(u))
        {
            return Err(private());
        }
        Ok((tree, around))
    }

    /// Reads the page in front.
    fn page(&self) -> Result<PageText> {
        let (mut tree, around) = self.front()?;
        let page = tree.read_page(around.is_mail(), MOST)?;
        // The person may have gone on to another page meanwhile.
        if self.policy.hides_page(&page.url) {
            return Err(private());
        }
        Ok(page)
    }

    /// The names that stand in the window in front, to spell them the same way. They stay on
    /// this computer.
    pub fn names(&self) -> Vec<String> {
        let Ok((mut tree, _)) = self.front() else {
            return Vec::new();
        };
        let words = tree.front_words(NAMES_FROM);
        names_in(words.iter().map(String::as_str), NAMES, &is_ordinary)
    }

    /// The window in front as [`Self::front`] gives it, but quicker: only a browser is asked
    /// which page it shows.
    fn app_in_front(&self) -> Option<(UiaTree, Foreground)> {
        let front = toca_input::foreground()?;
        if BROWSERS.contains(&&*front.app) {
            return Some((self.front().ok()?.0, front));
        }
        let hidden = self.policy.hides(&front.app, &front.title);
        Some((UiaTree::new().ok().filter(|_| !hidden)?, front))
    }

    /// Whether the keyboard is where queries are written, in a window that Toca may read. An
    /// app made of web pages first has to wake up: it gets up to `most` to say what is there.
    pub fn in_query(&self, most: Duration) -> bool {
        let Some((mut tree, front)) = self.app_in_front() else {
            return false;
        };
        let scale = Screen::of_window(front.handle).scale;
        let until = Instant::now() + most;
        loop {
            let field = tree.focused().ok().flatten();
            if Instant::now() >= until || field.as_ref().is_some_and(|f| !sql::is_mute(&f.role)) {
                return field
                    .is_none_or(|f| sql::takes(&front.app, &f, || tree.around_focus(), scale));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The tables and columns in the window in front, and the query there without its values.
    /// They go to Claude with what is said.
    pub fn tables(&self) -> (Vec<String>, String) {
        let Some((tree, front)) = self.app_in_front() else {
            return Default::default();
        };
        let trees: Option<fn(&[String]) -> bool> =
            sql::is_workbench(&front.app).then_some(sql::shows_tables);
        let (window, query) = tree.tables(QUERY, trees);
        let query = query.map(|(text, before)| sql::outline(&text, before));
        (sql::names(&window), query.unwrap_or_default())
    }

    /// Where the next letter goes in the query.
    pub fn caret(&self) -> Caret {
        let caret = self.app_in_front().and_then(|(tree, front)| {
            if sql::is_workbench(&front.app) {
                tree.caret_at_foot()
            } else {
                tree.caret()
            }
        });
        caret.unwrap_or_default()
    }

    /// What the person has selected.
    pub fn selected(&self) -> Option<Selected> {
        let selected = UiaTree::new().ok()?.selection(SELECTED)?;
        self.front().ok()?;
        Some(selected)
    }
}

fn private() -> Error {
    Error::Other("This page is private: Toca does not read it.".into())
}

/// Runs `work` on its own thread: what reads a page is bound to the thread it started on.
async fn aside<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (done, result) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || done.send(work()));
    result
        .await
        .unwrap_or_else(|_| Err(Error::Other("The page could not be read.".into())))
}

impl Tools for Reading {
    fn list(&self) -> Vec<ToolInfo> {
        let mut all = vec![ToolInfo {
            name: "page.read".into(),
            about: "the whole text of the page, mail or document in front, also what is \
                    scrolled away or folded up"
                .into(),
            args: "{}".into(),
            trusted: true,
        }];
        if self.mailbox.is_some() {
            all.push(ToolInfo {
                name: "mail.thread".into(),
                about: "the whole conversation of the mail in front, from the mailbox. Only when \
                        page.read leaves mails of it out"
                    .into(),
                args: "{subject: text, people: text}".into(),
                trusted: true,
            });
        }
        all
    }

    fn call<'a>(
        &'a self,
        name: &'a str,
        args: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
        Box::pin(async move {
            let this = self.clone();
            let page = aside(move || this.page()).await?;
            match (name, &self.mailbox) {
                ("page.read", _) => {
                    let mut text = String::new();
                    if !page.url.is_empty() {
                        text.push_str(&format!("Address: {}\n\n", page.url));
                    }
                    text.push_str(&page.text);
                    if page.cut {
                        text.push_str("\n\n(The page goes on. This is as much as fits.)");
                    }
                    Ok(text)
                }
                ("mail.thread", Some(mailbox)) => {
                    let args: serde_json::Value = serde_json::from_str(args)
                        .map_err(|e| Error::Other(format!("the arguments make no sense: {e}")))?;
                    let word = |key: &str| args[key].as_str().unwrap_or_default().trim();
                    if word("subject").is_empty() {
                        return Err(Error::Other("mail.thread needs the subject".into()));
                    }
                    mailbox
                        .conversation(word("subject"), word("people"), &page.text)
                        .await
                }
                _ => Err(Error::Other(format!("there is no tool {name}"))),
            }
        })
    }
}
