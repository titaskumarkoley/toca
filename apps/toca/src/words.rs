//! What happens to a dictated text before it is typed. Sounds of thinking and false starts go,
//! names get the spelling they have in the person's own list or on the screen, spoken line
//! breaks become real ones, and a phrase becomes the text it stands for. No model, no network.
//!
//! Names are compared by how they sound: both spellings are brought down to their sounds, and
//! what is left between them is weighed by how easily an ear confuses it.

use toca_config::Phrase;

/// What to do with a text.
#[derive(Default)]
pub struct Rules<'a> {
    pub fillers: bool,
    /// "New line" and "scratch that" are done, not written.
    pub spoken: bool,
    /// Names and terms the person wants spelled this way.
    pub own: &'a [String],
    /// Names that stand in the window in front.
    pub seen: &'a [String],
    pub phrases: &'a [Phrase],
}

/// How far a heard word may be from a name and still be that name: one from the person's own
/// list, and one that only happens to be on the screen.
const NEAR: f32 = 0.15;
const NEAR_SEEN: f32 = 0.10;
/// The most words that together may be one name: "open a i" for "OpenAI".
const LONGEST: usize = 3;

/// The text as it should be typed. `ordinary` knows whether a word is in a dictionary.
pub fn polish(text: &str, rules: &Rules, ordinary: &dyn Fn(&str) -> bool) -> String {
    let mut out = text.trim().to_string();
    if rules.fillers {
        let less = without_fillers(&out);
        // "Hmm." alone was meant.
        if !less.is_empty() {
            out = less;
        }
    }
    if rules.spoken {
        out = taken_back(&out);
    }
    if !rules.own.is_empty() || !rules.seen.is_empty() {
        out = with_names(&out, rules, ordinary);
    }
    if !rules.phrases.is_empty() {
        out = with_phrases(&out, rules.phrases);
    }
    if rules.spoken {
        out = with_breaks(&out);
    }
    out
}

/// Whether the whole text only takes the last one back.
pub fn is_undo(text: &str) -> bool {
    let words: Vec<String> = text.split_whitespace().map(bare).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    matches!(
        words[..],
        ["scratch", "that"] | ["undo", "that"] | ["cofnij", "to"] | ["streich", "das"]
    )
}

/// A word without what stands around it, in small letters.
fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '”', '’', ')'])
        .ends_with(['.', '?', '!', '…', ':'])
}

fn has_mark(word: &str) -> bool {
    !word.ends_with(char::is_alphanumeric)
}

/// Makes the first letter a capital.
fn raise(word: &str) -> String {
    let mut done = false;
    word.chars()
        .flat_map(|c| {
            let up = !done && c.is_alphabetic();
            done |= c.is_alphanumeric();
            if up {
                c.to_uppercase().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect()
}

// ---- sounds of thinking, false starts

/// Small words that nobody says twice on purpose, and that are a good sign of English.
const SMALL: &[&str] = &[
    "the", "a", "an", "and", "to", "of", "in", "on", "for", "with", "i", "we", "you", "it", "my",
    "your", "he", "she", "they", "this", "are", "was", "at", "as", "but", "or", "if", "how",
];

/// Whether this is a sound people make while they think. Some of them are words in another
/// language: German "um", for one.
fn is_filler(word: &str, english: bool) -> bool {
    let word = bare(word);
    let long = word.chars().count();
    let mut sound: Vec<char> = word.chars().collect();
    sound.dedup();
    match sound.iter().collect::<String>().as_str() {
        "uh" | "uhm" | "hm" | "mhm" | "ehm" | "ahm" | "erm" | "äh" | "ähm" | "öh" | "öhm"
        | "euh" => true,
        "um" | "er" => english,
        "e" | "y" | "m" => long >= 3,
        _ => false,
    }
}

fn without_fillers(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let small = |w: &str| SMALL.contains(&bare(w).as_str());
    let english = words.iter().filter(|w| small(w)).count() * 8 >= words.len();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut capital = false;
    for (i, word) in words.iter().enumerate() {
        if is_filler(word, english) {
            // Its capital goes to the next word, and its full stop to the one before.
            capital |= word.starts_with(char::is_uppercase);
            if let Some(last) = out.last_mut() {
                // "It, um, works": the two commas were only round the sound.
                let ends = ends_sentence(word);
                if last.ends_with(',') && (ends || word.ends_with(',')) {
                    last.pop();
                }
                if ends && !has_mark(last) {
                    last.extend(word.chars().last());
                }
            }
            continue;
        }
        if let Some(next) = words.get(i + 1) {
            // "the the", "I I": the first one was a start. "wh- what" too.
            let twice = small(word) && !has_mark(word) && bare(next) == bare(word);
            let broken = word.len() > 1
                && word.ends_with('-')
                && !bare(word).is_empty()
                && bare(next).starts_with(&bare(word));
            if twice || broken {
                capital |= word.starts_with(char::is_uppercase);
                continue;
            }
        }
        out.push(if std::mem::take(&mut capital) {
            raise(word)
        } else {
            (*word).to_string()
        });
    }
    out.join(" ")
}

// ---- spoken edits

/// "Scratch that" takes the sentence before it back.
fn taken_back(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut start = false;
    let mut i = 0;
    while i < words.len() {
        let pair = (bare(words[i]), words.get(i + 1).map(|w| bare(w)));
        if pair.0 == "scratch" && pair.1.as_deref() == Some("that") {
            // The end of the sentence that goes, then everything back to the one before it.
            out.pop();
            while out.last().is_some_and(|w| !ends_sentence(w)) {
                out.pop();
            }
            // What follows now begins the text or a sentence.
            start = true;
            i += 2;
            continue;
        }
        out.push(if std::mem::take(&mut start) {
            raise(words[i])
        } else {
            words[i].to_string()
        });
        i += 1;
    }
    out.join(" ")
}

const LINES: &[(&str, &str, &str)] = &[
    ("new", "line", "\n"),
    ("next", "line", "\n"),
    ("new", "paragraph", "\n\n"),
    ("next", "paragraph", "\n\n"),
    ("nowa", "linia", "\n"),
    ("nowy", "akapit", "\n\n"),
    ("neue", "zeile", "\n"),
    ("neuer", "absatz", "\n\n"),
];
/// "A new line of shoes": words around it that make it no command.
const BEFORE: &[&str] = &[
    "a", "an", "the", "this", "that", "our", "my", "your", "their", "his", "her", "its", "one",
    "each", "every", "any", "no", "some", "brand", "ein", "eine", "die", "der", "to", "of", "for",
];
const AFTER: &[&str] = &[
    "of", "for", "in", "on", "is", "was", "are", "were", "will", "that", "which", "from", "with",
    "at", "to", "about", "has", "had", "should", "must", "can", "would",
];

fn with_breaks(text: &str) -> String {
    text.split('\n')
        .map(breaks_in_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn breaks_in_line(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let (mut found, mut start) = (false, false);
    while i < words.len() {
        let line = words.get(i + 1).and_then(|second| {
            let pair = (bare(words[i]), bare(second));
            let hit = LINES.iter().find(|l| l.0 == pair.0 && l.1 == pair.1)?;
            let free =
                |w: Option<&&str>, not: &[&str]| w.is_none_or(|w| !not.contains(&bare(w).as_str()));
            let before = i.checked_sub(1).and_then(|b| words.get(b));
            let marked = before.is_none_or(|w| has_mark(w)) || has_mark(second);
            (marked || (free(before, BEFORE) && free(words.get(i + 2), AFTER))).then_some(hit.2)
        });
        if let Some(line) = line {
            out.truncate(out.trim_end_matches(' ').len());
            out.push_str(line);
            (found, start) = (true, true);
            i += 2;
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        if std::mem::take(&mut start) {
            out.push_str(&raise(words[i]));
        } else {
            out.push_str(words[i]);
        }
        i += 1;
    }
    // The text of a phrase keeps its spaces.
    if found { out } else { text.to_string() }
}

// ---- phrases

/// Writes the text of a phrase wherever the phrase is said.
fn with_phrases(text: &str, phrases: &[Phrase]) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let heard: Vec<String> = words.iter().map(|w| bare(w)).collect();
    let mut known: Vec<(Vec<String>, &str)> = phrases
        .iter()
        .map(|p| (p.say.split_whitespace().map(bare).collect(), &*p.text))
        .filter(|(say, _): &(Vec<String>, _)| say.iter().any(|w| !w.is_empty()))
        .collect();
    // "My work address" before "my work".
    known.sort_by_key(|(say, _)| std::cmp::Reverse(say.len()));
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < words.len() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push(' ');
        }
        let hit = known.iter().find(|(say, _)| heard[i..].starts_with(say));
        let Some((say, full)) = hit else {
            out.push_str(words[i]);
            i += 1;
            continue;
        };
        let last = words[i + say.len() - 1];
        out.push_str(full.trim_end());
        // A mark after it belongs to the sentence round it. A signature or an address that
        // stands alone at the end is none.
        let alone = i + say.len() == words.len() && (i == 0 || ends_sentence(words[i - 1]));
        if !alone && has_mark(last) && !has_mark(full.trim_end()) {
            let end = last.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
            out.push_str(&last[end..]);
        }
        i += say.len();
    }
    out
}

/// What was said is one of these phrases and nothing else: the text it stands for.
pub fn stands_for<'p>(said: &str, phrases: &'p [Phrase]) -> Option<&'p str> {
    let heard = squeezed(said);
    phrases
        .iter()
        .find(|p| !heard.is_empty() && squeezed(&p.say) == heard)
        .map(|p| &*p.text)
}

// ---- names

struct Name<'a> {
    text: &'a str,
    letters: String,
    sounds: Vec<char>,
    near: f32,
}

impl<'a> Name<'a> {
    fn new(text: &'a str, near: f32) -> Self {
        Self {
            text,
            letters: squeezed(text),
            sounds: sounds(text),
            near,
        }
    }
}

fn with_names(text: &str, rules: &Rules, ordinary: &dyn Fn(&str) -> bool) -> String {
    let names: Vec<Name> = rules
        .own
        .iter()
        .map(|t| Name::new(t, NEAR))
        .chain(rules.seen.iter().map(|t| Name::new(t, NEAR_SEEN)))
        .filter(|n| !n.letters.is_empty())
        .collect();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        // Several words together first: "zoho mail" before "zoho".
        let hit = (1..=LONGEST.min(words.len() - i)).rev().find_map(|n| {
            let run = &words[i..i + n];
            // Marks inside the run mean that it is not one name.
            if run[..n - 1].iter().any(|w| has_mark(w)) {
                return None;
            }
            let begins = i == 0 || ends_sentence(words[i - 1]);
            best(run, begins, &names, ordinary).map(|name| (n, name))
        });
        let Some((n, name)) = hit else {
            out.push(words[i].to_string());
            i += 1;
            continue;
        };
        let (first, last) = (words[i], words[i + n - 1]);
        let before = &first[..first.find(char::is_alphanumeric).unwrap_or(0)];
        let end = last.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
        // "Anna's" stays hers.
        let tail = &last[end..];
        let own = ["'s", "’s"]
            .into_iter()
            .find(|s| last[..end].ends_with(s) && !name.ends_with(s))
            .unwrap_or("");
        out.push(format!("{before}{name}{own}{tail}"));
        i += n;
    }
    out.join(" ")
}

/// The name that these words are, if they are one.
fn best<'n>(
    run: &[&str],
    begins: bool,
    names: &'n [Name],
    ordinary: &dyn Fn(&str) -> bool,
) -> Option<&'n str> {
    let whole = run.concat();
    let whole = ["'s", "’s"].into_iter().fold(&*whole, |w, s| {
        w.trim_end_matches(|c: char| !c.is_alphanumeric())
            .strip_suffix(s)
            .unwrap_or(w)
    });
    let letters = squeezed(whole);
    if letters.is_empty() {
        return None;
    }
    if let Some(same) = names.iter().find(|n| n.letters == letters) {
        return Some(same.text);
    }
    let heard = sounds(whole);
    let (far, name) = names
        .iter()
        .filter_map(|n| {
            let far = distance(&heard, &n.sounds)?;
            (far <= n.near).then_some((far, n))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    // A capital inside a sentence: whoever wrote the words down took it for a name as well.
    let capital = run
        .iter()
        .enumerate()
        .any(|(i, w)| (i > 0 || !begins) && w.trim_start().starts_with(char::is_uppercase));
    // Dictionaries let short words without a vowel pass.
    let is_word = run.iter().all(|w| {
        let w = bare(w);
        w.chars().map(plain).any(is_vowel) && ordinary(&w)
    });
    // One wrong sound in a short word makes another word of it.
    let sure = far == 0.0 || name.sounds.len() >= 4;
    (sure && (capital || !is_word)).then_some(name.text)
}

fn squeezed(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A letter without its accent.
fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' | 'æ' => 'e',
        'ì'..='ï' | 'ī' | 'į' | 'ı' => 'i',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' | 'œ' => 'o',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'i',
        'ñ' | 'ń' | 'ň' | 'ņ' => 'n',
        'ł' | 'ľ' | 'ļ' => 'l',
        'ś' | 'š' | 'ş' | 'ș' => 'S',
        'ć' | 'č' => 'C',
        'ç' | 'ß' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'đ' | 'ď' => 'd',
        'ť' | 'ţ' | 'ț' => 't',
        'ř' => 'r',
        'ğ' => 'g',
        c => c,
    }
}

/// How a word sounds, about: spellings for the same sound become the same sign. `S` is the
/// sound in "shoe", `C` the one in "chair".
fn sounds(word: &str) -> Vec<char> {
    let w: Vec<char> = word
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect();
    let mut out: Vec<char> = Vec::with_capacity(w.len() + 2);
    let mut i = 0;
    while i < w.len() {
        let rest = &w[i..];
        let two = (rest[0], rest.get(1).copied().unwrap_or(' '));
        let third = rest.get(2).copied().unwrap_or(' ');
        let (sound, used): (&[char], usize) = match two {
            ('s', 'c') if third == 'h' => (&['S'], 3),
            ('t', 'c') if third == 'h' => (&['C'], 3),
            ('p', 'h') => (&['f'], 2),
            ('s', 'h' | 'z') => (&['S'], 2),
            ('c', 'h' | 'z') => (&['C'], 2),
            ('c', 'k') => (&['k'], 2),
            ('t', 'h') => (&['t'], 2),
            ('w', 'h') => (&['w'], 2),
            ('g', 'h') => (&[], 2),
            ('d', 'g') => (&['j'], 2),
            ('q', 'u') => (&['k', 'w'], 2),
            ('k', 'n') if i == 0 => (&['n'], 2),
            ('w', 'r') if i == 0 => (&['r'], 2),
            ('e', 'e' | 'a') | ('i', 'e') => (&['i'], 2),
            ('o', 'o' | 'u') => (&['u'], 2),
            ('c', 'e' | 'i' | 'y') => (&['s'], 1),
            ('c' | 'q', _) => (&['k'], 1),
            ('x', _) => (&['k', 's'], 1),
            ('y', _) => (&['i'], 1),
            // Silent at the end: "Claude", "Zoe" keeps its own.
            ('e', ' ') if i > 1 && !is_vowel(w[i - 1]) => (&[], 1),
            ('h', _) if i > 0 && is_vowel(w[i - 1]) && !is_vowel(two.1) => (&[], 1),
            _ => (std::slice::from_ref(&rest[0]), 1),
        };
        for s in sound {
            // A double letter is one sound.
            if out.last() != Some(s) || s.is_ascii_digit() {
                out.push(*s);
            }
        }
        i += used;
    }
    out
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// What it costs to hear one sound for another, and to miss one.
fn swap(a: char, b: char) -> f32 {
    const ALIKE: [&str; 9] = ["kg", "td", "pb", "fv", "vw", "szSC", "CjS", "gj", "mn"];
    if a == b {
        0.0
    } else if is_vowel(a) && is_vowel(b) {
        0.45
    } else if ALIKE.iter().any(|set| set.contains(a) && set.contains(b)) {
        0.35
    } else {
        1.1
    }
}

fn miss(c: char) -> f32 {
    match c {
        'h' => 0.25,
        c if is_vowel(c) => 0.5,
        _ => 1.0,
    }
}

/// How differently two words sound, from 0 (the same). `None`: too different to compare.
fn distance(a: &[char], b: &[char]) -> Option<f32> {
    let (long, short) = (a.len().max(b.len()), a.len().min(b.len()));
    if short == 0 || long > 40 || long - short > 1 + long / 4 {
        return None;
    }
    let mut row: Vec<f32> = std::iter::once(0.0)
        .chain(b.iter().scan(0.0, |sum, c| {
            *sum += miss(*c);
            Some(*sum)
        }))
        .collect();
    for x in a {
        let mut corner = row[0];
        row[0] += miss(*x);
        for (j, y) in b.iter().enumerate() {
            let same = corner + swap(*x, *y);
            corner = row[j + 1];
            row[j + 1] = same.min(row[j] + miss(*y)).min(corner + miss(*x));
        }
    }
    Some(row[b.len()] / long as f32)
}

// ---- names in a window

/// The names among `texts`: words with capitals inside, and words with a capital where a sentence
/// does not ask for one, or that are no words without it.
pub fn names_in<'t>(
    texts: impl Iterator<Item = &'t str>,
    most: usize,
    ordinary: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in texts.flat_map(str::lines) {
        let words: Vec<&str> = line.split_whitespace().collect();
        // Every word of a title has a capital, which says nothing about names.
        let capitals = words.iter().filter(|w| w.starts_with(char::is_uppercase));
        let title = words.len() > 3 && capitals.count() * 10 > words.len() * 7;
        for (i, word) in words.iter().enumerate() {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let word = word.strip_suffix("'s").unwrap_or(word);
            let word = word.strip_suffix("’s").unwrap_or(word);
            let long = word.chars().count();
            let odd = |c: char| !c.is_alphanumeric() && c != '-';
            if !(4..=24).contains(&long) || word.contains(odd) {
                continue;
            }
            let first = word.starts_with(char::is_uppercase);
            let inside = word.chars().skip(1).any(char::is_uppercase);
            let small = word.chars().any(char::is_lowercase);
            let begins = i == 0 || ends_sentence(words[i - 1]);
            if !small || !(first || inside) || found.iter().any(|f| f == word) {
                continue;
            }
            // The dictionaries know many names too, but only with their capital.
            if inside || !(begins || title) || !ordinary(&word.to_lowercase()) {
                found.push(word.to_string());
                if found.len() >= most {
                    return found;
                }
            }
        }
    }
    found
}
