//! What Toca understands by itself: the volume, music, windows, the time, timers and reminders.
//! These need neither Claude nor the network, so they happen the moment they are said.

use std::time::Duration;

use toca_agent::reflex::plain;

#[derive(Debug, Clone, PartialEq)]
pub enum Instant {
    Volume(Volume),
    Music(Music),
    Window(Put),
    Desktop,
    Lock,
    Screenshot,
    Time,
    Date,
    Remind(Remind),
    /// Takes every timer and reminder back.
    Forget,
    /// Which ones there are.
    Reminders,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Volume {
    /// In percent.
    To(f32),
    By(f32),
    Mute(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Music {
    Play,
    Pause,
    Next,
    Back,
}

/// Where the window goes that the person is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Away,
    Full,
    Restored,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remind {
    pub after: Duration,
    /// What of. Empty for a timer.
    pub what: String,
}

/// What `said` asks for, if it is one of these. `now` is the time of day, in seconds.
pub fn parse(said: &str, now: u32) -> Option<Instant> {
    let all: Vec<&str> = plain(said).split_whitespace().collect();
    // Longer ones say more than these commands can hold, but a reminder may.
    let words: Vec<String> = all.iter().flat_map(|w| parts(w)).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let Some(r) = timers(&words) {
        return Some(r);
    }
    if let Some(r) = remind(&all, now) {
        return Some(Instant::Remind(r));
    }
    if words.len() > 12 {
        return None;
    }
    let words: Vec<&str> = words
        .into_iter()
        .filter(|w| !matches!(*w, "the" | "this" | "my" | "that" | "current" | "a" | "an"))
        .collect();
    volume(&words)
        .map(Instant::Volume)
        .or_else(|| music(&words).map(Instant::Music))
        .or_else(|| window(&words))
        .or_else(|| rest(&words))
}

/// A word in small letters and without marks: `"10-minute,"` is `10 minute`, `5 p.m.` is `5 pm`.
fn parts(word: &str) -> Vec<String> {
    word.to_lowercase()
        .split('-')
        .map(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '%');
            match w {
                "a.m" => "am".into(),
                "p.m" => "pm".into(),
                w => w.replace('’', "'"),
            }
        })
        .filter(|w| !w.is_empty())
        .flat_map(|w| match w.strip_suffix('%') {
            Some(n) => vec![n.to_string(), "percent".to_string()],
            None => vec![w],
        })
        .collect()
}

/// Whether every word is one of `known`, and there is at least one.
fn only(words: &[&str], known: &[&str]) -> bool {
    !words.is_empty() && words.iter().all(|w| known.contains(w))
}

fn any(words: &[&str], of: &[&str]) -> bool {
    words.iter().any(|w| of.contains(w))
}

fn volume(words: &[&str]) -> Option<Volume> {
    const KNOWN: &[&str] = &[
        "volume", "sound", "speakers", "music", "computer", "pc", "it", "set", "turn", "put",
        "make", "change", "up", "down", "to", "at", "by", "percent", "raise", "increase", "lower",
        "reduce", "decrease", "louder", "quieter", "softer", "off", "on", "mute", "unmute", "max",
        "maximum", "full", "half", "little", "bit",
    ];
    // The number may stand anywhere in it.
    let at = (0..words.len()).find_map(|i| number(&words[i..]).map(|(n, used)| (i, n, used)));
    let mut rest: Vec<&str> = words.to_vec();
    if let Some((i, _, used)) = at {
        rest.drain(i..i + used);
    }
    let names_it = any(&rest, &["volume", "sound", "speakers"]);
    let says_it = any(&rest, &["mute", "unmute", "louder", "quieter", "softer"]);
    let turns_it = rest.first() == Some(&"turn")
        && any(&rest, &["it", "music"])
        && any(&rest, &["up", "down"]);
    if !only(&rest, KNOWN) || !(names_it || says_it || turns_it) {
        return None;
    }
    let up = any(&rest, &["up", "raise", "increase", "louder"]);
    let down = any(
        &rest,
        &["down", "lower", "reduce", "decrease", "quieter", "softer"],
    );
    let step = if any(&rest, &["little", "bit"]) {
        5.0
    } else {
        10.0
    };
    Some(match at {
        Some((_, n, _)) if any(&rest, &["by"]) && (up || down) => {
            Volume::By(if down { -n } else { n })
        }
        Some((_, n, _)) => Volume::To(n.clamp(0.0, 100.0)),
        None if any(&rest, &["unmute", "on"]) => Volume::Mute(false),
        None if any(&rest, &["mute", "off"]) => Volume::Mute(true),
        None if any(&rest, &["max", "maximum", "full"]) => Volume::To(100.0),
        None if any(&rest, &["half"]) => Volume::To(50.0),
        None if up => Volume::By(step),
        None if down => Volume::By(-step),
        None => return None,
    })
}

fn music(words: &[&str]) -> Option<Music> {
    const KNOWN: &[&str] = &[
        "play", "pause", "resume", "continue", "stop", "skip", "next", "previous", "last", "music",
        "song", "track", "video", "it", "playing", "playback", "back", "go", "to", "some", "one",
    ];
    if !only(words, KNOWN) {
        return None;
    }
    let song = any(words, &["song", "track"]);
    let plays = song || any(words, &["music", "video", "playing", "playback"]);
    let first = words[0];
    // "Next" and "skip" alone are buttons as well.
    if song && any(words, &["next", "skip"]) {
        Some(Music::Next)
    } else if song && any(words, &["previous", "last", "back"]) {
        Some(Music::Back)
    } else if (first == "pause" && (plays || words.len() == 1 || words == ["pause", "it"]))
        || (first == "stop" && plays)
    {
        Some(Music::Pause)
    } else if (first == "play" && (plays || words.len() == 1))
        || (matches!(first, "resume" | "continue") && plays)
    {
        Some(Music::Play)
    } else {
        None
    }
}

fn window(words: &[&str]) -> Option<Instant> {
    const KNOWN: &[&str] = &[
        "minimise",
        "minimize",
        "maximise",
        "maximize",
        "restore",
        "snap",
        "move",
        "put",
        "show",
        "go",
        "window",
        "windows",
        "it",
        "me",
        "everything",
        "all",
        "to",
        "on",
        "of",
        "left",
        "right",
        "side",
        "half",
        "screen",
        "desktop",
    ];
    if !only(words, KNOWN) {
        return None;
    }
    let names_it = any(words, &["window"]);
    let it = names_it || any(words, &["it"]) || words.len() == 1;
    let side = match (any(words, &["left"]), any(words, &["right"])) {
        (true, false) => Some(Put::Left),
        (false, true) => Some(Put::Right),
        _ => None,
    };
    Some(match words[0] {
        "minimise" | "minimize" if any(words, &["everything", "all", "windows"]) => {
            Instant::Desktop
        }
        "minimise" | "minimize" if it => Instant::Window(Put::Away),
        "maximise" | "maximize" if it => Instant::Window(Put::Full),
        "restore" if names_it => Instant::Window(Put::Restored),
        "show" | "go" if any(words, &["desktop"]) => Instant::Desktop,
        "snap" => Instant::Window(side?),
        "move" | "put" if names_it => Instant::Window(side?),
        _ => return None,
    })
}

fn rest(words: &[&str]) -> Option<Instant> {
    const ASKS: &[&str] = &[
        "what", "what's", "whats", "is", "it", "tell", "me", "do", "you", "know", "today",
        "today's", "of", "week",
    ];
    let asks = |about: &[&str]| {
        any(words, about) && words.iter().all(|w| ASKS.contains(w) || about.contains(w))
    };
    if words.len() > 1 && asks(&["time"]) {
        return Some(Instant::Time);
    }
    if words.len() > 1 && asks(&["date", "day"]) {
        return Some(Instant::Date);
    }
    if words.len() == 2
        && words[0] == "lock"
        && any(words, &["computer", "pc", "screen", "laptop", "it"])
    {
        return Some(Instant::Lock);
    }
    let shot = ["take", "make", "of", "screen", "whole", "screenshot"];
    if any(words, &["screenshot"]) && only(words, &shot) {
        return Some(Instant::Screenshot);
    }
    None
}

// ---- timers and reminders

const CLOCKS: &[&str] = &[
    "timer",
    "timers",
    "reminder",
    "reminders",
    "alarm",
    "alarms",
];

/// Taking them back, and asking for them.
fn timers(words: &[&str]) -> Option<Instant> {
    if !any(words, CLOCKS) {
        return None;
    }
    let first = *words.first()?;
    let known = |more: &[&str]| words.iter().all(|w| CLOCKS.contains(w) || more.contains(w));
    if matches!(first, "cancel" | "delete" | "stop" | "clear" | "remove")
        && known(&[first, "the", "my", "all", "of", "and", "every"])
    {
        return Some(Instant::Forget);
    }
    if matches!(first, "what" | "which" | "show" | "how" | "list" | "are")
        && known(&[
            first, "the", "my", "me", "all", "do", "i", "have", "are", "is", "there", "set",
            "long", "much", "time", "left", "on", "any",
        ])
    {
        return Some(Instant::Reminders);
    }
    None
}

/// "Set a timer for 10 minutes", "Remind me at 5 to call Ann", "In an hour, remind me to eat".
fn remind(all: &[&str], now: u32) -> Option<Remind> {
    // Each word as it was said, and what it means.
    let words: Vec<(&str, String)> = all
        .iter()
        .flat_map(|w| parts(w).into_iter().map(|p| (*w, p)))
        .collect();
    let low: Vec<&str> = words.iter().map(|(_, p)| p.as_str()).collect();
    let is = |i: usize, w: &str| low.get(i) == Some(&w);

    if let Some(at) = low
        .iter()
        .position(|w| matches!(*w, "timer" | "alarm" | "wake"))
        .filter(|_| low.len() <= 14 && !low.contains(&"remind"))
    {
        const AROUND: &[&str] = &[
            "set", "start", "make", "create", "a", "an", "the", "timer", "alarm", "wake", "up",
            "me", "new", "for", "of", "at", "in",
        ];
        // What is left has to be a time, and nothing else.
        let from = low
            .iter()
            .position(|w| !AROUND.contains(w))
            .or(low.get(at + 1).map(|_| at + 1))?;
        // Who wants to be woken at six does not mean the evening.
        let part = if low[at] == "timer" {
            Day::Any
        } else {
            Day::Morning
        };
        let time = |from: usize| {
            let (time, used) = length(&low[from..])
                .or_else(|| clock(&low[from..], now, part))
                .or_else(|| when(&low[from..], now))?;
            Some((time, from + used))
        };
        // "A" may belong to the time: "for an hour".
        let (after, end) = time(from).or_else(|| time(from.checked_sub(1)?))?;
        return low[end..]
            .iter()
            .all(|w| AROUND.contains(w))
            .then_some(Remind {
                after,
                what: String::new(),
            });
    }

    let at = (0..low.len()).find(|i| is(*i, "remind") && is(i + 1, "me"))?;
    // The time stands before "remind me", right after it, or at the very end.
    let (before, after) = (&low[..at], &low[at + 2..]);
    if let Some((time, _)) = when(before, now).filter(|(_, used)| *used == before.len()) {
        return told(time, &words[at + 2..]);
    }
    if !before.is_empty() {
        return None;
    }
    if let Some((time, used)) = when(after, now) {
        return told(time, &words[at + 2 + used..]);
    }
    let (from, time) = (0..after.len()).find_map(|i| {
        let (time, used) = when(&after[i..], now)?;
        (i + used == after.len()).then_some((i, time))
    })?;
    told(time, &words[at + 2..at + 2 + from])
}

/// The words of a reminder: "to call Ann" becomes "Call Ann".
fn told(after: Duration, words: &[(&str, String)]) -> Option<Remind> {
    let skip = usize::from(
        words
            .first()
            .is_some_and(|(_, w)| matches!(w.as_str(), "to" | "that" | "about" | "of")),
    );
    let mut said: Vec<&str> = Vec::new();
    for (word, _) in &words[skip..] {
        // A word of two parts was counted twice.
        if !said.last().is_some_and(|l| std::ptr::eq(*l, *word)) {
            said.push(word);
        }
    }
    let what = said.join(" ");
    let what = what.trim_matches([',', '.', ' ']);
    let mut letters = what.chars();
    let first = letters.next()?;
    Some(Remind {
        after,
        what: first.to_uppercase().chain(letters).collect(),
    })
}

/// When in the day a time is meant to be that could be in the morning or in the evening.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Day {
    /// Whichever comes next.
    Any,
    Morning,
    Evening,
}

/// "In 20 minutes", "at half past five", "tomorrow at 9": how long until then, and how many
/// words that took.
fn when(w: &[&str], now: u32) -> Option<(Duration, usize)> {
    const DAY: u32 = 24 * 3600;
    match *w.first()? {
        "in" => length(&w[1..]).map(|(d, n)| (d, n + 1)),
        "at" => clock(&w[1..], now, Day::Any).map(|(d, n)| (d, n + 1)),
        "tomorrow" => {
            let at = usize::from(w.get(1) == Some(&"morning"));
            let (time, used) = match w.get(1 + at) {
                Some(&"at") => {
                    let (h, m, half, n) = hour(&w[2 + at..])?;
                    // Nobody means one to six in the night.
                    let h = match half {
                        Some(pm) => h % 12 + if pm { 12 } else { 0 },
                        None if (1..=6).contains(&h) => h + 12,
                        None => h,
                    };
                    (h * 3600 + m * 60, 2 + at + n)
                }
                _ => (9 * 3600, 1 + at),
            };
            let left = DAY - now + time;
            Some((Duration::from_secs(u64::from(left)), used))
        }
        "tonight" if w.get(1) == Some(&"at") => {
            clock(&w[2..], now, Day::Evening).map(|(d, n)| (d, n + 2))
        }
        "today" if w.get(1) == Some(&"at") => {
            clock(&w[2..], now, Day::Any).map(|(d, n)| (d, n + 2))
        }
        _ => None,
    }
}

/// A time of day, as the time until it is that late the next time.
fn clock(w: &[&str], now: u32, part: Day) -> Option<(Duration, usize)> {
    const HALF: u32 = 12 * 3600;
    let (h, m, half, used) = hour(w)?;
    let every = if half.is_none() && part == Day::Any && (1..=12).contains(&h) {
        // "At five" is the next five o'clock, in the morning or in the afternoon.
        HALF
    } else {
        2 * HALF
    };
    let h = match half {
        Some(pm) => h % 12 + if pm { 12 } else { 0 },
        None if part == Day::Evening && h < 12 => h + 12,
        None => h,
    };
    let then = (h * 3600 + m * 60) % every;
    let left = (then + every - now % every) % every;
    let left = if left == 0 { every } else { left };
    // DST: a change of the clocks before then moves it by an hour.
    Some((Duration::from_secs(u64::from(left)), used))
}

/// "17:30", "five thirty pm", "half past five", "noon": the hour, the minute, whether it was
/// said to be in the afternoon, and how many words that took.
fn hour(w: &[&str]) -> Option<(u32, u32, Option<bool>, usize)> {
    let first = *w.first()?;
    let (h, m, mut used) = if first == "noon" {
        return Some((12, 0, Some(true), 1));
    } else if first == "midnight" {
        return Some((0, 0, Some(false), 1));
    } else if let Some((h, m)) = first.split_once([':', '.']) {
        (h.parse().ok()?, m.parse().ok()?, 1)
    } else if let Some(t) = beside(w) {
        t
    } else {
        // "5pm" in one word.
        let glued = first
            .strip_suffix("pm")
            .or_else(|| first.strip_suffix("am"))
            .and_then(|h| h.parse::<u32>().ok());
        if let Some(h) = glued.filter(|h| (1..=12).contains(h)) {
            return Some((h, 0, Some(first.ends_with("pm")), 1));
        }
        // "Five thirty" is a time, "thirty five" is not.
        let (h, n) = whole(&w[..1]).filter(|(h, _)| *h <= 24)?;
        match whole(&w[n..]) {
            Some((m, more)) if (10..60).contains(&m) => (h, m, n + more),
            _ => (h, 0, n),
        }
    };
    if w.get(used) == Some(&"o'clock") {
        used += 1;
    }
    let half = match w.get(used) {
        Some(&"am") => Some(false),
        Some(&"pm") => Some(true),
        _ => None,
    };
    used += usize::from(half.is_some());
    (h <= 24 && m < 60 && (half.is_none() || h <= 12)).then_some((h % 24, m, half, used))
}

/// "Half past five", "ten to six".
fn beside(w: &[&str]) -> Option<(u32, u32, usize)> {
    let (minutes, n) = match *w.first()? {
        "half" => (30, 1),
        "quarter" => (15, 1),
        _ => whole(w).filter(|(m, _)| (1..60).contains(m))?,
    };
    // "At five to pick up the kids" is no time before an hour.
    let (h, more) = whole(w.get(n + 1..)?).filter(|(h, _)| *h <= 24)?;
    match w[n] {
        "past" => Some((h, minutes, n + 1 + more)),
        "to" => Some(((h + 23) % 24, 60 - minutes, n + 1 + more)),
        _ => None,
    }
}

/// A number without a fraction.
fn whole(w: &[&str]) -> Option<(u32, usize)> {
    number(w)
        .filter(|(n, _)| n.fract() == 0.0 && *n >= 0.0)
        .map(|(n, used)| (n as u32, used))
}

/// The longest anything can wait: a year, in seconds.
const FARTHEST: f32 = 366.0 * 86_400.0;

/// "20 minutes", "an hour and a half", "1 hour and 10 minutes".
fn length(w: &[&str]) -> Option<(Duration, usize)> {
    let unit = |w: Option<&&str>| match w.copied()? {
        "second" | "seconds" | "sec" => Some(1.0),
        "minute" | "minutes" | "min" | "mins" => Some(60.0),
        "hour" | "hours" => Some(3600.0),
        "day" | "days" => Some(86400.0),
        _ => None,
    };
    let (mut secs, mut used, mut last) = (0.0f32, 0, 0.0f32);
    loop {
        // "And" only goes on when a length follows.
        let from = used + usize::from(used > 0 && w.get(used) == Some(&"and"));
        let rest = &w[from..];
        let (n, len, size) = match rest {
            ["a", "half", ..] if last > 0.0 => (0.5, 2, last),
            ["half", "a" | "an", rest @ ..] => (0.5, 3, unit(rest.first())?),
            ["a", "quarter", "of", "an", rest @ ..] => (0.25, 5, unit(rest.first())?),
            ["a" | "an", rest @ ..] => match unit(rest.first()) {
                Some(size) => (1.0, 2, size),
                None => break,
            },
            rest => {
                let Some((n, used)) = number(rest) else { break };
                let half = rest[used..].starts_with(&["and", "a", "half"]);
                let n = n + if half { 0.5 } else { 0.0 };
                let used = used + if half { 3 } else { 0 };
                match unit(rest.get(used)) {
                    Some(size) => (n, used + 1, size),
                    None => break,
                }
            }
        };
        secs += n * size;
        last = size;
        used = from + len;
    }
    (1.0..=FARTHEST)
        .contains(&secs)
        .then(|| (Duration::from_secs_f32(secs.round()), used))
}

/// A number in digits or in words, and how many words it took.
fn number(w: &[&str]) -> Option<(f32, usize)> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let first = *w.first()?;
    if first.starts_with(|c: char| c.is_ascii_digit()) {
        return first.parse::<f32>().ok().map(|n| (n, 1));
    }
    let ones = |w: &str| ONES.iter().position(|o| *o == w);
    if let Some(n) = ones(first) {
        return Some(if n == 1 && w.get(1) == Some(&"hundred") {
            (100.0, 2)
        } else {
            (n as f32, 1)
        });
    }
    if first == "hundred" {
        return Some((100.0, 1));
    }
    let tens = 20 + 10 * TENS.iter().position(|t| *t == first)?;
    match w.get(1).and_then(|w| ones(w)) {
        Some(n @ 1..=9) => Some(((tens + n) as f32, 2)),
        _ => Some((tens as f32, 1)),
    }
}

/// A length of time in words: "1 hour 30 minutes".
pub fn in_words(time: Duration) -> String {
    let secs = time.as_secs();
    let (d, h) = (secs / 86_400, secs / 3600 % 24);
    let (m, s) = (secs / 60 % 60, secs % 60);
    let part = |n: u64, unit: &str| match n {
        0 => None,
        1 => Some(format!("1 {unit}")),
        n => Some(format!("{n} {unit}s")),
    };
    // Nobody counts the seconds of an hour, or the minutes of a day.
    let parts = [
        part(d, "day"),
        part(h, "hour"),
        part(m, "minute").filter(|_| d == 0),
        part(s, "second").filter(|_| secs < 600),
    ];
    let words: Vec<String> = parts.into_iter().flatten().collect();
    if words.is_empty() {
        return "a moment".into();
    }
    words.join(" ")
}
