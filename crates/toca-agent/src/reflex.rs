//! Tier 0: requests simple enough to need no model. A small grammar (English and Polish)
//! plus a fuzzy match against element names in the current snapshot. Whatever it returns still
//! goes through the safety gate, and the pilot uses it only when every action is `Safe`.

use toca_core::{Action, Chord, Key, Modifier, MouseButton, ScrollDir, Target, UiSnapshot};

fn chord(mods: &[Modifier], key: Key) -> Action {
    Action::Key(Chord::new(mods.to_vec(), key))
}

/// Lowercase, single spaces, no trailing punctuation.
fn normalise(s: &str) -> String {
    s.trim()
        .trim_end_matches(['.', '!', '?'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// `s` without the first of `words` it starts with, in whatever case.
fn after<'a>(s: &'a str, words: &[&str]) -> Option<&'a str> {
    words.iter().find_map(|w| {
        let (head, rest) = s.split_at_checked(w.len())?;
        (head.eq_ignore_ascii_case(w) && !rest.starts_with(char::is_alphanumeric))
            .then(|| rest.trim_start_matches([',', ' ', '.', '!']))
    })
}

/// What is asked for, without the polite words before it: "Toca, could you please open Word".
pub fn asked_for(request: &str) -> &str {
    const POLITE: &[&str] = &[
        "hey toca",
        "okay toca",
        "ok toca",
        "toca",
        "please",
        "can you",
        "could you",
        "would you",
        "will you",
        "i want you to",
        "i'd like you to",
        "proszę",
        "bitte",
    ];
    let mut s = request.trim();
    while let Some(rest) = after(s, POLITE).filter(|r| !r.is_empty()) {
        s = rest;
    }
    s
}

/// The same, also without what is polite at the end: "open Word for me, please".
pub fn plain(request: &str) -> &str {
    const POLITE: &[&str] = &[
        "please",
        "for me",
        "thanks",
        "thank you",
        "right now",
        "now",
    ];
    const MARKS: [char; 5] = ['.', '!', '?', ',', ' '];
    let mut s = asked_for(request).trim_end_matches(MARKS);
    while let Some(rest) = POLITE.iter().find_map(|w| {
        let (rest, tail) = s.split_at_checked(s.len().checked_sub(w.len())?)?;
        (tail.eq_ignore_ascii_case(w) && rest.ends_with(MARKS)).then_some(rest)
    }) {
        s = rest.trim_end_matches(MARKS);
    }
    s
}

fn strip_any<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes
        .iter()
        .find_map(|p| s.strip_prefix(p).and_then(|r| r.strip_prefix(' ')))
        .map(str::trim)
        .filter(|r| !r.is_empty())
}

fn scroll(s: &str) -> Option<Action> {
    let rest = strip_any(s, &["scroll", "przewiń", "przewin"])?;
    let mut words = rest.split_whitespace();
    let dir = match words.next()? {
        "down" | "dół" | "dol" | "w" if !rest.contains("gór") && !rest.contains("gor") => {
            ScrollDir::Down
        }
        "up" => ScrollDir::Up,
        "left" | "lewo" => ScrollDir::Left,
        "right" | "prawo" => ScrollDir::Right,
        _ if rest.contains("gór") || rest.contains("gor") => ScrollDir::Up,
        _ if rest.contains("dół") || rest.contains("dol") => ScrollDir::Down,
        _ => return None,
    };
    let amount = rest
        .split_whitespace()
        .find_map(|w| w.parse::<u32>().ok())
        .unwrap_or(5)
        .clamp(1, 50);
    Some(Action::Scroll {
        target: None,
        dir,
        amount,
    })
}

/// Fixed phrases that map to one shortcut.
fn shortcut(s: &str) -> Option<Action> {
    use Modifier::*;
    let a = match s {
        "page down" | "next page" => chord(&[], Key::PageDown),
        "page up" | "previous page" => chord(&[], Key::PageUp),
        "go to the top" | "scroll to the top" | "na górę" | "na gore" => {
            chord(&[Ctrl], Key::Home)
        }
        "go to the bottom" | "scroll to the bottom" | "na dół" | "na dol" => {
            chord(&[Ctrl], Key::End)
        }
        "close this tab" | "close tab" | "close the tab" | "zamknij kartę" | "zamknij karte" => {
            chord(&[Ctrl], Key::Char('w'))
        }
        "new tab" | "open a new tab" | "nowa karta" => chord(&[Ctrl], Key::Char('t')),
        "reopen the tab" | "reopen closed tab" => chord(&[Ctrl, Shift], Key::Char('t')),
        "go back" | "back" | "wstecz" | "cofnij stronę" => chord(&[Alt], Key::Left),
        "go forward" | "forward" | "dalej" => chord(&[Alt], Key::Right),
        "refresh" | "reload" | "odśwież" | "odswiez" => chord(&[], Key::F(5)),
        "copy" | "copy that" | "kopiuj" | "skopiuj" => chord(&[Ctrl], Key::Char('c')),
        "paste" | "paste it" | "wklej" => chord(&[Ctrl], Key::Char('v')),
        "cut" | "wytnij" => chord(&[Ctrl], Key::Char('x')),
        "undo" | "cofnij" => chord(&[Ctrl], Key::Char('z')),
        "redo" | "ponów" | "ponow" => chord(&[Ctrl], Key::Char('y')),
        "select all" | "zaznacz wszystko" => chord(&[Ctrl], Key::Char('a')),
        "save" | "save it" | "save this" | "zapisz" => chord(&[Ctrl], Key::Char('s')),
        "find" | "search this page" | "znajdź" | "znajdz" => chord(&[Ctrl], Key::Char('f')),
        "zoom in" | "powiększ" | "powieksz" => chord(&[Ctrl], Key::Char('=')),
        "zoom out" | "pomniejsz" => chord(&[Ctrl], Key::Char('-')),
        "next tab" | "następna karta" | "nastepna karta" => chord(&[Ctrl], Key::Tab),
        "previous tab" | "poprzednia karta" => chord(&[Ctrl, Shift], Key::Tab),
        "escape" | "press escape" | "cancel that" => chord(&[], Key::Esc),
        _ => return None,
    };
    Some(a)
}

fn typed(s: &str, original: &str) -> Option<Action> {
    // Keep the person's own casing for the text.
    // "write" and "napisz" mostly mean a message to someone ("napisz do Feza na Discordzie"):
    // those need the planner. They type here only with the text in quotes.
    let (rest, quotes_only) = match strip_any(s, &["type", "wpisz"]) {
        Some(r) => (r, false),
        None => (strip_any(s, &["write", "napisz"])?, true),
    };
    // One word of the original goes with the verb; the rest is the text, spaces and all.
    let (_, text) = original.trim().split_once(char::is_whitespace)?;
    let text = text.trim();
    let quoted = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
    let text = match quoted {
        Some(t) => t,
        // Unquoted text that names a person, an app or a place is a task, not text to type.
        None if quotes_only || names_a_target(rest) => return None,
        None => text,
    };
    (!text.is_empty()).then(|| Action::Type {
        target: None,
        text: text.to_string(),
    })
}

/// `text` reads like "to Anna in Slack" or "do Feza na Discordzie": where or to whom, not
/// what to type.
fn names_a_target(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "to", "into", "in", "on", "at", "for", "do", "na", "w", "we", "dla", "przez",
    ];
    text.split_whitespace()
        .any(|w| WORDS.contains(&w.trim_matches(|c: char| !c.is_alphanumeric())))
}

/// "open Spotify", "open Word, Excel and allegro.pl": starting apps or websites by name. If one
/// of them is not installed, the planner takes over.
fn open(s: &str, original: &str) -> Option<Vec<Action>> {
    let rest = strip_any(
        s,
        &[
            "open up",
            "open",
            "launch",
            "start",
            "go to",
            "otwórz",
            "otworz",
            "uruchom",
            "włącz",
            "wlacz",
            "odpal",
            "wejdź na",
            "wejdz na",
            "öffne",
            "starte",
            "abre",
            "ouvre",
        ],
    )?;
    // Keep the person's own casing for the names.
    let o = original.trim();
    let own = o.len().checked_sub(rest.len()).and_then(|at| o.get(at..));
    let own = own.filter(|n| n.to_lowercase() == rest).unwrap_or(rest);
    let parts = parts(rest);
    let several = parts.len() > 1;
    parts
        .into_iter()
        .map(|p| {
            let (name, own) = (rest.get(p.clone())?, own.get(p)?);
            // "Open Word and open Excel" says the same as "open Word and Excel". "Open Word
            // and write a letter" does not.
            let again = if several {
                after(name, &["open"])
            } else {
                None
            };
            let name = again.unwrap_or(name);
            let verb = name.split_whitespace().next()?;
            if several && (VERBS.contains(&verb) || name.split_whitespace().count() > 2) {
                return None;
            }
            one(name, own.get(own.len() - name.len()..)?)
        })
        .collect()
}

/// Where the names in "word, excel and allegro.pl" are.
fn parts(names: &str) -> Vec<std::ops::Range<usize>> {
    const BETWEEN: [&str; 5] = [", and ", ", ", " and ", " oraz ", " und "];
    let (mut parts, mut from) = (Vec::new(), 0);
    while let Some((at, len)) = BETWEEN
        .iter()
        .filter_map(|b| Some((from + names[from..].find(b)?, b.len())))
        .min_by_key(|(at, len)| (*at, usize::MAX - len))
    {
        parts.push(from..at);
        from = at + len;
    }
    parts.push(from..names.len());
    parts
}

/// What someone wants done next, rather than one more app.
const VERBS: &[&str] = &[
    "add",
    "answer",
    "ask",
    "book",
    "buy",
    "call",
    "change",
    "check",
    "click",
    "close",
    "compose",
    "copy",
    "create",
    "delete",
    "do",
    "download",
    "draft",
    "fill",
    "find",
    "get",
    "give",
    "go",
    "log",
    "look",
    "make",
    "move",
    "order",
    "pay",
    "paste",
    "pick",
    "play",
    "press",
    "print",
    "put",
    "read",
    "remove",
    "rename",
    "reply",
    "run",
    "save",
    "scroll",
    "search",
    "select",
    "send",
    "set",
    "share",
    "show",
    "sign",
    "start",
    "summarize",
    "take",
    "tell",
    "then",
    "turn",
    "type",
    "upload",
    "write",
];

/// One app or website, named by the person.
fn one(rest: &str, own: &str) -> Option<Action> {
    let rest = rest.trim_start_matches("the ").trim_end_matches(" app");
    // In a browser or a document these mean something in it, not an app.
    const NOT_APPS: &[&str] = &[
        "tab",
        "file",
        "folder",
        "menu",
        "link",
        "page",
        "settings",
        "it",
        "this",
        "that",
        "new",
        "window",
        "document",
        "search",
        "karta",
        "kartę",
        "karte",
        "plik",
        "folder",
        "stronę",
        "strone",
        "ustawienia",
        "to",
        "nowa",
        "nową",
        "nowe",
        "okno",
        "dokument",
        "first",
        "last",
        "and",
        "then",
        "i",
        "oraz",
        "potem",
        "my",
        "moje",
        "mój",
        "email",
        "mail",
        "poczta",
        "pocztę",
        "muzykę",
        "music",
        "timer",
        "download",
    ];
    let words: Vec<&str> = rest.split_whitespace().collect();
    if words.is_empty()
        || words.len() > 3
        || rest.contains([',', '"', ';', '\\', ':'])
        || names_a_target(rest)
        || words.iter().any(|w| NOT_APPS.contains(w))
    {
        return None;
    }
    if let [one] = words.as_slice()
        && is_site(one)
    {
        return Some(Action::Open(format!("https://{one}")));
    }
    if rest.contains(['/', '.']) {
        return None;
    }
    let at = own.to_lowercase().find(rest)?;
    let name = own.get(at..at + rest.len()).unwrap_or(rest);
    Some(Action::Open(name.to_string()))
}

/// "switch to Chrome": bringing an app forward that is open already.
fn switch(s: &str) -> Option<Action> {
    let rest = strip_any(
        s,
        &["switch to", "switch over to", "go back to", "przełącz na"],
    )?;
    match one(rest, rest)? {
        Action::Open(name) if !name.contains('/') => Some(Action::Focus(name)),
        _ => None,
    }
}

/// `allegro.pl`, `docs.rust-lang.org/book`: a host with a letters-only ending.
fn is_site(w: &str) -> bool {
    let host = w.split('/').next().unwrap_or_default();
    let Some((name, tld)) = host.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && (2..=12).contains(&tld.len())
        && tld.bytes().all(|b| b.is_ascii_lowercase())
        && !matches!(
            tld,
            "exe" | "txt" | "pdf" | "doc" | "docx" | "xlsx" | "png" | "jpg" | "zip"
        )
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.'))
}

/// How well `query` names `name`, from 0 to 1.
fn score(query: &str, name: &str) -> f32 {
    let name = normalise(name);
    if name.is_empty() {
        return 0.0;
    }
    if name == query {
        return 1.0;
    }
    let starts = name
        .strip_prefix(query)
        .is_some_and(|r| r.starts_with(|c: char| !c.is_alphanumeric()));
    if starts {
        return 0.9;
    }
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
    let qwords: Vec<&str> = query.split_whitespace().collect();
    if qwords.iter().all(|q| words.contains(q)) {
        return 0.8;
    }
    // Small typos in longer names: "save az" for "save as".
    if strsim(query, &name) >= 0.85 {
        0.76
    } else {
        0.0
    }
}

/// Normalised Levenshtein similarity.
fn strsim(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f32 / a.len().max(b.len()) as f32
}

fn click(s: &str, snap: &UiSnapshot) -> Option<Action> {
    let (rest, double) = match strip_any(s, &["double click", "double-click", "kliknij dwukrotnie"])
    {
        Some(r) => (r, true),
        None => (
            strip_any(
                s,
                &[
                    "click on",
                    "click",
                    "press the",
                    "press",
                    "kliknij w",
                    "kliknij",
                    "naciśnij",
                    "nacisnij",
                ],
            )?,
            false,
        ),
    };
    let rest = rest
        .trim_start_matches("the ")
        .trim_end_matches(" button")
        .trim_end_matches(" przycisk")
        .trim_matches('"');
    let mut best: Vec<(f32, u32)> = snap
        .elements
        .iter()
        .filter(|e| e.enabled && e.actionable())
        .map(|e| (score(rest, &e.name), e.id))
        .filter(|(sc, _)| *sc >= 0.75)
        .collect();
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (top, id) = *best.first()?;
    // Ambiguous ("click OK" with two OKs): let the planner decide.
    if best.get(1).is_some_and(|(second, _)| top - second < 0.05) {
        return None;
    }
    Some(Action::Click {
        target: Target::Element(id),
        button: MouseButton::Left,
        count: if double { 2 } else { 1 },
    })
}

/// The actions for `request`, if it is a reflex.
pub fn reflex(request: &str, snap: &UiSnapshot) -> Option<Vec<Action>> {
    let s = normalise(plain(request));
    if s.is_empty() || s.len() > 80 {
        return None;
    }
    if let Some(a) = shortcut(&s).or_else(|| scroll(&s)).or_else(|| switch(&s)) {
        return Some(vec![a]);
    }
    if let Some(all) = open(&s, plain(request)) {
        return Some(all);
    }
    // "Please" at the end may be a part of what to type.
    let asked = asked_for(request);
    let exact = asked.trim_end_matches(['.', '!', '?']);
    if let Some(a) = typed(&normalise(asked), exact) {
        return Some(vec![a]);
    }
    click(&s, snap).map(|a| vec![a])
}
