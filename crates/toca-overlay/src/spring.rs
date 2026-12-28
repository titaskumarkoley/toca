//! What moves the bar: springs. They start from wherever a thing is and however fast it goes,
//! so a change half way is never a jump.

use std::f32::consts::TAU;

/// How long a spring takes, about, in seconds; and its damping: with 1 it arrives without going
/// past, a little less gives it life.
pub type Feel = (f32, f32);

#[derive(Debug, Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, v: 0.0 }
    }

    /// Goes on for `dt` seconds; `near` is a difference nobody sees. True while it moves.
    pub fn step(&mut self, target: f32, dt: f32, (response, damping): Feel, near: f32) -> bool {
        let w = TAU / response;
        let away = self.x - target;
        let left = (-w * damping * dt).exp();
        if damping >= 1.0 {
            let push = self.v + w * away;
            self.x = target + (away + push * dt) * left;
            self.v = (self.v - push * w * dt) * left;
        } else {
            let turn = w * (1.0 - damping * damping).sqrt();
            let b = (self.v + damping * w * away) / turn;
            let (sin, cos) = (turn * dt).sin_cos();
            self.x = target + (away * cos + b * sin) * left;
            self.v = ((b * turn - damping * w * away) * cos
                - (away * turn + damping * w * b) * sin)
                * left;
        }
        if (self.x - target).abs() < near && self.v.abs() < near * 20.0 {
            *self = Self::at(target);
            return false;
        }
        true
    }
}
