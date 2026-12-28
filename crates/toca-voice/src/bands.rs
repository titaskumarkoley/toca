//! What the bars of the voice show: how loud its low, middle and high parts are. It measures
//! against the room and the loudest word so far, so a quiet microphone moves the bars as far as
//! a loud one.

/// How many parts.
pub const BANDS: usize = 5;
/// The middle of each part, in hertz: from the pitch of a voice to its hisses.
const MIDDLE: [f32; BANDS] = [170.0, 450.0, 1100.0, 2500.0, 5200.0];
/// Speech is weaker the higher it is. This makes up for it, in decibels.
const TILT: [f32; BANDS] = [0.0, 0.0, 5.0, 11.0, 15.0];
/// What counts as silence before the room has been heard, and the least distance from there to
/// a loud word.
const SILENCE: f32 = -66.0;
const LEAST: f32 = 30.0;
/// A sound has to be this much over the room to show.
const OVER: f32 = 7.0;

/// Lets one part of the sound through.
#[derive(Clone, Copy, Default)]
struct Filter {
    b0: f32,
    a1: f32,
    a2: f32,
    x: [f32; 2],
    y: [f32; 2],
}

impl Filter {
    fn new(middle: f32, rate: f32) -> Self {
        let turn = std::f32::consts::TAU * (middle / rate).min(0.45);
        let wide = turn.sin() / (2.0 * 0.9);
        let all = 1.0 + wide;
        Self {
            b0: wide / all,
            a1: -2.0 * turn.cos() / all,
            a2: (1.0 - wide) / all,
            ..Self::default()
        }
    }

    fn pass(&mut self, x: f32) -> f32 {
        let y = self.b0 * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

pub struct Bands {
    filters: [Filter; BANDS],
    sums: [f32; BANDS],
    n: usize,
    /// How loud the room is in each part, and the loudest sound of late, in decibels.
    room: [f32; BANDS],
    top: f32,
}

impl Bands {
    pub fn new(rate: u32) -> Self {
        Self {
            filters: MIDDLE.map(|m| Filter::new(m, rate.max(8_000) as f32)),
            sums: [0.0; BANDS],
            n: 0,
            room: [SILENCE; BANDS],
            top: SILENCE + LEAST,
        }
    }

    pub fn feed(&mut self, sample: f32) {
        for (f, sum) in self.filters.iter_mut().zip(&mut self.sums) {
            *sum += f.pass(sample).powi(2);
        }
        self.n += 1;
    }

    /// How loud each part was since the last call, `ms` ago: 0 to 1.
    pub fn read(&mut self, ms: f32) -> [f32; BANDS] {
        let n = self.n.max(1) as f32;
        self.n = 0;
        let secs = (ms / 1000.0).min(0.2);
        let mut now = [0.0; BANDS];
        for (i, v) in now.iter_mut().enumerate() {
            let sum = std::mem::take(&mut self.sums[i]);
            // A broken sample must not stay in the filters.
            if !sum.is_finite() {
                self.filters[i].x = [0.0; 2];
                self.filters[i].y = [0.0; 2];
            }
            let sum = if sum.is_finite() { sum } else { 0.0 };
            *v = 10.0 * (sum / n + 1e-12).log10() + TILT[i];
            // The room: down to every quiet moment at once, up again over seconds.
            let room = &mut self.room[i];
            let rate = if *v < *room { 12.0 } else { 0.06 };
            *room += (*v - *room) * (1.0 - (-rate * secs).exp());
            *room = room.max(SILENCE - 20.0);
        }
        let loudest = now.into_iter().fold(f32::MIN, f32::max);
        let floor = self.room.into_iter().fold(f32::MIN, f32::max);
        self.top = (self.top - 2.5 * secs).max(loudest).max(floor + LEAST);
        let mut out = [0.0; BANDS];
        for (i, v) in out.iter_mut().enumerate() {
            let from = self.room[i].max(SILENCE) + OVER;
            let part = ((now[i] - from) / (self.top - from).max(8.0)).clamp(0.0, 1.0);
            *v = part.powf(1.25);
        }
        out
    }
}
