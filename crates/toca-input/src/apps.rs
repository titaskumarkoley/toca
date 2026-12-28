//! Finding an installed app by the name a person or a model uses for it. Pure matching; the
//! list comes from the platform.

/// An app the system can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// The name in the Start menu, in the system's language ("Notatnik").
    pub name: String,
    /// The system's own id (`Microsoft.WindowsNotepad_8wekyb3d8bbwe!App`).
    pub id: String,
}

/// English names people use, and a part of the id of the app they mean. They matter where the
/// Start menu speaks another language.
const ALIASES: &[(&str, &str)] = &[
    ("settings", "immersivecontrolpanel"),
    ("windows settings", "immersivecontrolpanel"),
    ("ustawienia", "immersivecontrolpanel"),
    ("file explorer", "microsoft.windows.explorer"),
    ("explorer", "microsoft.windows.explorer"),
    ("control panel", "microsoft.windows.controlpanel"),
    ("task manager", "taskmgr"),
    ("snipping tool", "screensketch"),
    ("terminal", "windowsterminal"),
    ("notepad", "windowsnotepad"),
    ("calculator", "windowscalculator"),
    ("paint", "microsoft.paint"),
    ("photos", "windows.photos"),
    ("camera", "windowscamera"),
    ("clock", "windowsalarms"),
    ("store", "windowsstore"),
    ("microsoft store", "windowsstore"),
    ("word", "winword"),
    ("powerpoint", "powerpnt"),
    ("vs code", "visualstudiocode"),
    ("vscode", "visualstudiocode"),
    ("edge", "msedge"),
    ("teams", "msteams"),
    ("whatsapp", "whatsappdesktop"),
];

/// Start menu entries that are not the app itself.
const NOT_APPS: &[&str] = &[
    "uninstall",
    "odinstaluj",
    "deinstall",
    "désinstaller",
    "desinstalar",
    "readme",
    "help",
    "documentation",
    "website",
    "release notes",
    "manual",
];

fn norm(s: &str) -> String {
    s.trim()
        .trim_end_matches(".exe")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// How well `app` answers to `query`, or `None`.
fn score(query: &str, app: &InstalledApp) -> Option<u32> {
    let name = norm(&app.name);
    let id = app.id.to_lowercase();
    let extra = NOT_APPS
        .iter()
        .any(|w| name.contains(w) && !query.contains(w));
    if extra {
        return None;
    }
    if name == query {
        return Some(100);
    }
    if ALIASES
        .iter()
        .any(|(a, part)| *a == query && id.contains(part))
    {
        return Some(95);
    }
    let (q, n) = (words(query), words(&name));
    if q.is_empty() {
        return None;
    }
    // "Chrome" is "Google Chrome" before it is "Chrome Remote Desktop".
    let vendor_first = n.len() == q.len() + 1 && n.ends_with(&q);
    if vendor_first || id == query {
        return Some(85);
    }
    if n.starts_with(&q) {
        return Some(80);
    }
    if q.iter().all(|w| n.contains(w)) {
        return Some(70);
    }
    // The id often keeps the English name: "...WindowsNotepad...", "...\Chrome.exe".
    let needle = compact(query);
    (needle.len() >= 4 && compact(&id).contains(&needle)).then_some(50)
}

/// The app `query` names: the best match, the shorter name when two match as well.
pub fn best<'a>(query: &str, apps: &'a [InstalledApp]) -> Option<&'a InstalledApp> {
    let query = norm(query);
    apps.iter()
        .filter_map(|a| Some((score(&query, a)?, a)))
        .max_by_key(|(s, a)| (*s, std::cmp::Reverse(a.name.chars().count())))
        .map(|(_, a)| a)
}

/// Whether `s` is a plain web address that may go to the default browser.
pub fn is_web_url(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    let rest = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"));
    rest.is_some_and(|r| r.starts_with(|c: char| c.is_alphanumeric() || c == '['))
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '`'))
}
