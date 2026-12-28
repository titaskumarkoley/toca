//! What the person adds to the built-in rules: more places to stay out of, one app to stay
//! in, or a question before every step. A policy only ever makes the gate stricter.

use toca_core::app_name;

use crate::context::Context;
use crate::risk::is_denied;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    /// Apps, window titles and web hosts Toca never acts in or sees, on top of the
    /// built-in list: `signal.exe`, `signal`, `payroll`, `mybank.com`.
    pub deny: Vec<String>,
    /// Stay in this one app (its executable, `notepad.exe`): no input anywhere else, and
    /// other windows are blacked out in screenshots.
    pub only: Option<String>,
    /// Ask before every click, key and line of text, not only the risky ones.
    pub ask_always: bool,
}

/// `notepad` and `Notepad.exe` both mean `notepad.exe`, and `Word` means `winword.exe`.
fn same_app(app: &str, name: &str) -> bool {
    let bare = |s: &str| s.trim().to_lowercase().trim_end_matches(".exe").to_string();
    let called = |s: &str| app_name(&format!("{}.exe", bare(s))).to_lowercase();
    !name.trim().is_empty() && (bare(app) == bare(name) || called(app) == called(name))
}

impl Policy {
    fn denies(&self, app: &str, title: &str, page: Option<&str>) -> Option<&str> {
        let title = title.to_lowercase();
        let page = page.unwrap_or_default().to_lowercase();
        self.deny.iter().map(|d| d.trim()).find(|d| {
            let low = d.to_lowercase();
            !low.is_empty()
                && (same_app(app, d)
                    || title.contains(&low)
                    || (low.contains('.') && !low.ends_with(".exe") && page.contains(&low)))
        })
    }

    /// Why input is not allowed here, if it is not.
    pub(crate) fn refuses(&self, ctx: &Context) -> Option<String> {
        if let Some(d) = self.denies(&ctx.app, &ctx.title, ctx.page.as_deref()) {
            return Some(format!("\"{d}\" is on your list of places to stay out of"));
        }
        if ctx.page_unknown && self.lists_sites() {
            return Some(
                "Toca cannot tell which page this is, and you have sites to stay out of".into(),
            );
        }
        if let Some(only) = &self.only
            && !same_app(&ctx.app, only)
        {
            return Some(format!(
                "this command stays in {only}, and {} is in front",
                ctx.app_name()
            ));
        }
        None
    }

    /// Whether bringing `query` forward would go against the policy.
    pub(crate) fn refuses_focus(&self, query: &str) -> Option<String> {
        self.denies(query, query, None)
            .map(|d| format!("\"{d}\" is on your list of places to stay out of"))
    }

    /// Whether starting `what` (an app or an address) would go against the policy.
    pub(crate) fn refuses_open(&self, what: &str) -> Option<String> {
        if let Some(only) = &self.only
            && !same_app(what, only)
        {
            return Some(format!("this command stays in {only}"));
        }
        self.denies(what, what, Some(what))
            .map(|d| format!("\"{d}\" is on your list of places to stay out of"))
    }

    /// Whether the web page at `url` must be kept out of screenshots.
    pub fn hides_page(&self, url: &str) -> bool {
        crate::risk::page_is_denied(url) || self.denies("", "", Some(url)).is_some()
    }

    /// Whether the person listed a site, so the address of every page in sight matters.
    pub fn lists_sites(&self) -> bool {
        self.deny.iter().any(|d| {
            let d = d.trim().to_lowercase();
            d.contains('.') && !d.ends_with(".exe")
        })
    }

    /// Whether a window must be kept out of screenshots and its title out of the prompt.
    pub fn hides(&self, app: &str, title: &str) -> bool {
        is_denied(app, title)
            || self.denies(app, title, None).is_some()
            || self.only.as_deref().is_some_and(|o| !same_app(app, o))
    }
}
