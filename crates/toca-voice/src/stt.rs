//! Speech to text with NVIDIA Parakeet TDT 0.6B v3 through sherpa-onnx.

use std::path::Path;
use std::time::{Duration, Instant};

use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineRecognizerResult as Heard,
    OfflineTransducerModelConfig,
};

use crate::resample::{RATE, to_16k};
use crate::{Result, err};

/// What the model writes for a sign that it does not have.
const UNKNOWN: &str = "<unk>";
/// Words that follow a number and belong to it.
const LARGE: &[&str] = &[
    "hundred", "thousand", "lakh", "lakhs", "million", "crore", "crores", "billion",
];
/// What the model leaves out after some numbers, as it sounds, and how it is written.
const LOST: &[(&str, &str)] = &[
    ("rupees", " rupees"),
    ("rupee", " rupees"),
    ("rs", " rupees"),
    ("dollars", " dollars"),
    ("dollar", " dollars"),
    ("euros", " euros"),
    ("euro", " euros"),
    ("pounds", " pounds"),
    ("pound", " pounds"),
    ("percent", "%"),
];
/// Between two words that follow each other there is less time than this, in seconds.
const GAP: f32 = 0.25;
/// The longest that a word in such a gap takes.
const WORD: f32 = 1.2;

/// What was said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    pub text: String,
    /// Length of the audio.
    pub audio: Duration,
    /// Time spent recognizing it.
    pub took: Duration,
}

/// A loaded recognizer. Loading takes a second or two; keep it around.
pub struct Parakeet {
    rec: OfflineRecognizer,
}

impl Parakeet {
    /// Load the model from its folder (see [`crate::model::installed`]).
    pub fn load(dir: &Path) -> Result<Self> {
        let file = |f: &str| Some(dir.join(f).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig {
            encoder: file("encoder.int8.onnx"),
            decoder: file("decoder.int8.onnx"),
            joiner: file("joiner.int8.onnx"),
        };
        config.model_config.tokens = file("tokens.txt");
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = threads();
        config.model_config.provider = Some("cpu".into());
        config.decoding_method = Some("greedy_search".into());
        let rec = OfflineRecognizer::create(&config).ok_or_else(|| {
            err(format!(
                "The voice model in {} could not be loaded.",
                dir.display()
            ))
        })?;
        Ok(Self { rec })
    }

    /// Recognize mono audio at any sample rate (it is resampled to 16 kHz).
    pub fn transcribe(&self, rate: u32, samples: &[f32]) -> Transcript {
        let audio = Duration::from_secs_f64(samples.len() as f64 / f64::from(rate.max(1)));
        let t0 = Instant::now();
        // Too short to hold a word (or invalid rate): a click, not speech.
        if rate == 0 || samples.is_empty() || audio < Duration::from_millis(250) {
            return Transcript {
                text: String::new(),
                audio,
                took: t0.elapsed(),
            };
        }
        let sound = to_16k(rate, samples);
        let text = self
            .hear(&sound)
            .map(|h| self.written(&h, &sound))
            .unwrap_or_default();
        Transcript {
            text,
            audio,
            took: t0.elapsed(),
        }
    }

    /// The pieces of the text in a sound at 16 kHz, and when each of them was said.
    fn hear(&self, sound: &[f32]) -> Option<Heard> {
        // A short silent tail lets the decoder finish the last word. An offline stream takes
        // its audio in one call: a second accept_waveform aborts the process.
        let mut sound = sound.to_vec();
        sound.resize(sound.len() + RATE as usize * 3 / 10, 0.0);
        let stream = self.rec.create_stream();
        stream.accept_waveform(RATE as i32, &sound);
        self.rec.decode(&stream);
        stream.get_result()
    }

    /// The text, put together from its pieces. The library does that as well, but it takes away
    /// the space before every sign, as in "costs$5".
    fn written(&self, heard: &Heard, sound: &[f32]) -> String {
        let mut out = String::new();
        for (i, piece) in heard.tokens.iter().enumerate() {
            let rest = &heard.tokens[i + 1..];
            match piece.as_str() {
                UNKNOWN => out.push_str(unknown(&out, rest)),
                " " if closes(rest) => {}
                piece => out.push_str(piece),
            }
            if touches_amount(&out, rest)
                && let Some(lost) = self.lost_after(i, heard, sound)
            {
                let one = out.split_whitespace().last() == Some("1");
                out.push_str(if one {
                    lost.trim_end_matches('s')
                } else {
                    lost
                });
            }
        }
        tidy(&out)
    }

    /// The model has learnt to write amounts with a sign, but it has none for rupees: "500
    /// rupees" comes out as "500", and now and then "200 dollars" as "200". The word is still
    /// in the sound, in the gap after piece `i`. Listening to that alone finds it.
    fn lost_after(&self, i: usize, heard: &Heard, sound: &[f32]) -> Option<&'static str> {
        let (at, long) = (heard.timestamps.as_ref()?, heard.durations.as_ref()?);
        let end = sound.len() as f32 / RATE as f32;
        let from = at.get(i)? + long.get(i)?;
        let to = at.get(i + 1).map_or(end, |t| t.min(end));
        if to - from < GAP {
            return None;
        }
        let cut = |from: f32, to: f32| {
            let place = |secs: f32| ((secs.max(0.0) * RATE as f32) as usize).min(sound.len());
            &sound[place(from)..place(to)]
        };
        let to = to.min(from + WORD);
        // Mostly nobody speaks there.
        if loudness(cut(from, to)) < 0.15 * loudness(sound) {
            return None;
        }
        // The times are not exact: with a little more round it, some words are clearer.
        [0.0, 0.08].iter().find_map(|more| {
            let heard = self.hear(cut(from - more, to + more))?;
            let said = heard.tokens.concat().to_lowercase();
            said.split_whitespace().take(2).find_map(|w| {
                let w = w.trim_matches(|c: char| !c.is_alphanumeric());
                LOST.iter().find(|l| l.0 == w).map(|l| l.1)
            })
        })
    }
}

fn loudness(sound: &[f32]) -> f32 {
    (sound.iter().map(|s| s * s).sum::<f32>() / sound.len().max(1) as f32).sqrt()
}

/// The sign that the model does not have, from what stands round it: "Johnson & Johnson", "R&D"
/// and "C++" are the ones people say.
fn unknown(before: &str, after: &[String]) -> &'static str {
    let next = after.first().map_or("", String::as_str);
    let alone = before.ends_with(' ') && next.starts_with(' ');
    let inside = before.ends_with(char::is_alphanumeric) && next.starts_with(char::is_alphabetic);
    if alone || inside {
        "&"
    } else if before.split_whitespace().last() == Some("C") && !before.ends_with(' ') {
        "++"
    } else {
        ""
    }
}

/// Whether a mark comes next that stands close to the word before it. The point of ".5" does
/// not.
fn closes(after: &[String]) -> bool {
    let starts = |i: usize, with: fn(char) -> bool| {
        after.get(i).is_some_and(|p: &String| p.starts_with(with))
    };
    starts(0, |c| ".,?!:%'".contains(c)) && !starts(1, |c| c.is_ascii_digit())
}

/// Whether a number or an amount like "5 lakh" ends here, or a number begins next. One that has
/// its sign lacks nothing.
fn touches_amount(before: &str, after: &[String]) -> bool {
    let digit = |p: Option<&String>| {
        p.is_some_and(|p| p.trim_start().starts_with(|c: char| c.is_ascii_digit()))
    };
    let mark = after.first().is_some_and(|p| p == "," || p == ".");
    if digit(after.first()) && !after[0].starts_with(' ') || mark && digit(after.get(1)) {
        // In the middle of a number, or right before it: then the space before it was asked.
        return false;
    }
    let mut words = before.split_whitespace().rev();
    let last = words.next().unwrap_or_default();
    let number = |w: &str| w.contains(|c: char| c.is_ascii_digit()) && !w.contains(['$', '€', '£']);
    let ends = (last.ends_with(|c: char| c.is_ascii_digit()) && number(last))
        || (LARGE.contains(&last) && words.next().is_some_and(number));
    let begins = !before.ends_with(' ')
        && (digit(after.first()) || after.first().is_some_and(|p| p == " ") && digit(after.get(1)));
    ends || begins
}

/// More than four only wait for each other: the slowest core sets the pace, and all of them turn
/// in circles until it is done.
pub(crate) fn threads() -> i32 {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    (n / 2).clamp(1, 4) as i32
}

/// Collapse runs of whitespace, drop control/hidden format chars, and trim.
fn tidy(s: &str) -> String {
    s.chars()
        .filter(|&c| c.is_whitespace() || (!c.is_control() && !toca_core::is_hidden_format_char(c)))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
