//! The colours of the light: one set for each thing the voice can do, picked by the person.

use crate::Rgb;

/// Three colours that flow into each other, in parts of 1: where the light is strongest, next to
/// it, and where it fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint(pub [[f32; 3]; 3]);

/// The light of the icon.
pub const RED: Tint = of(0xff3a22, 0xe8140a, 0x8a0200);
/// White, as the moon is.
pub const MOON: Tint = of(0xffffff, 0xc9d4f2, 0x5f6f9e);

/// What there is to choose from: the word in the settings, the name, the colours.
pub const TINTS: [(&str, &str, Tint); 10] = [
    ("red", "Red", RED),
    ("sunset", "Sunset", of(0xff8a3c, 0xff2f55, 0x8b2bd9)),
    ("gold", "Gold", of(0xffd25a, 0xff9a0a, 0xa84300)),
    ("green", "Green", of(0x86f7a8, 0x24c869, 0x00604a)),
    ("aurora", "Aurora", of(0x62f5c4, 0x22a7f5, 0x5b4bf0)),
    ("ocean", "Ocean", of(0x6bd3ff, 0x0a7dff, 0x0b2c9c)),
    ("violet", "Violet", of(0xc9a4ff, 0x8455f6, 0x3a1a94)),
    ("rose", "Rose", of(0xffa3c7, 0xff3f86, 0x8c1152)),
    ("moon", "Moon", MOON),
    ("none", "No light", Tint([[0.0; 3]; 3])),
];

const fn of(a: u32, b: u32, c: u32) -> Tint {
    const fn part(v: u32, by: u32) -> f32 {
        ((v >> by) & 0xff) as f32 / 255.0
    }
    const fn rgb(v: u32) -> [f32; 3] {
        [part(v, 16), part(v, 8), part(v, 0)]
    }
    Tint([rgb(a), rgb(b), rgb(c)])
}

impl Tint {
    /// Two colours of the person's own, and the darker one they fade into.
    pub fn from_two(a: Rgb, b: Rgb) -> Self {
        let (a, b) = (float(a), float(b));
        Self([a, b, b.map(|v| v * 0.5)])
    }

    /// Reads a word from the settings: a name from [`TINTS`], or two colours as `#ff8a3c-#ff2f55`.
    pub fn parse(word: &str) -> Option<Self> {
        if let Some((.., tint)) = TINTS.iter().find(|(w, ..)| *w == word) {
            return Some(*tint);
        }
        let colour = |s: &str| {
            let hex = s.trim().strip_prefix('#').filter(|h| h.len() == 6)?;
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
        };
        let (a, b) = word.split_once('-')?;
        Some(Self::from_two(colour(a)?, colour(b)?))
    }

    /// The word for two colours of the person's own.
    pub fn word(a: Rgb, b: Rgb) -> String {
        let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
        format!("{}-{}", hex(a), hex(b))
    }

    /// How much light there is, 0 to 1.
    pub(crate) fn power(&self) -> f32 {
        (self.0[0].into_iter().fold(0.0, f32::max) * 2.0).min(1.0)
    }

    /// How close it is to white, 0 to 1: beside white faces it would not show.
    pub(crate) fn pale(&self) -> f32 {
        let c = self.0[0];
        let most = c.into_iter().fold(0.0, f32::max);
        let least = c.into_iter().fold(1.0, f32::min);
        (1.0 - (most - least) * 4.0).clamp(0.0, 1.0) * self.power()
    }

    /// The colour at `t`, from 0 (strongest) to 1.
    pub fn at(&self, t: f32) -> [f32; 3] {
        let t = t.clamp(0.0, 1.0) * 2.0;
        let i = usize::from(t >= 1.0);
        mix3(self.0[i], self.0[i + 1], t - i as f32)
    }

    /// On the way to another one, `t` of it done.
    pub fn towards(&self, to: &Self, t: f32) -> Self {
        Self([0, 1, 2].map(|i| mix3(self.0[i], to.0[i], t)))
    }
}

/// A colour as parts of 1.
pub(crate) fn float(c: Rgb) -> [f32; 3] {
    [c.0, c.1, c.2].map(|v| f32::from(v) / 255.0)
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| mix(a[i], b[i], t))
}

pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
