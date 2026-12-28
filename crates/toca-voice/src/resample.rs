//! From the microphone's sample rate to the 16 kHz the recognizer listens at.
//!
//! sherpa-onnx can do this too, but it prints three lines to the terminal for every sentence.

use std::borrow::Cow;
use std::f64::consts::PI;

pub const RATE: u32 = 16_000;

/// Zero crossings of the filter on each side: enough that nothing of the hiss above 8 kHz
/// folds back into the voice.
const CROSSINGS: f64 = 24.0;
/// The filter starts to close a little before the highest pitch the new rate can hold.
const CUTOFF: f64 = 0.97;

/// `samples` at 16 kHz.
pub fn to_16k(rate: u32, samples: &[f32]) -> Cow<'_, [f32]> {
    if rate == RATE || rate == 0 || samples.is_empty() {
        return Cow::Borrowed(samples);
    }
    // One new sample every `down / up` old ones, so there are only `up` places between two old
    // samples where a new one can fall.
    let common = gcd(rate, RATE);
    let (up, down) = ((RATE / common) as usize, (rate / common) as usize);
    // Going up there is nothing to filter out: the old rate sets the limit.
    let cut = CUTOFF * (f64::from(RATE) / f64::from(rate)).min(1.0);
    let reach = CROSSINGS / cut;
    let side = reach.ceil() as usize;
    let filters: Vec<Vec<f32>> = (0..up)
        .map(|place| filter(place as f64 / up as f64, side, reach, cut))
        .collect();
    let heard = (samples.len() * up).div_ceil(down);
    let out = (0..heard).map(|i| {
        let (at, place) = (i * down / up, i * down % up);
        // The old sample under the first weight; before and after the recording is silence.
        let first = (at + 1).checked_sub(side);
        let skip = if first.is_some() { 0 } else { side - at - 1 };
        let from = first.unwrap_or(0).min(samples.len());
        filters[place][skip..]
            .iter()
            .zip(&samples[from..])
            .map(|(w, s)| w * s)
            .sum()
    });
    Cow::Owned(out.collect())
}

/// The weights of the `2 * side` old samples round a new one that falls `place` after the one
/// in the middle. They add up to 1.
fn filter(place: f64, side: usize, reach: f64, cut: f64) -> Vec<f32> {
    let weights: Vec<f64> = (0..2 * side)
        .map(|k| {
            let d = k as f64 + 1.0 - side as f64 - place;
            if d.abs() >= reach {
                return 0.0;
            }
            sinc(d * cut) * (0.5 + 0.5 * (PI * d / reach).cos())
        })
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| (w / sum) as f32).collect()
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}
