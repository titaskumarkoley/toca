//! Settle detection: after a batch of actions, wait until the screen stops changing instead of
//! a fixed pause.
//!
//! The wait is at least `min` (an app needs a moment to start reacting), then ends once no
//! meaningful change has arrived for `quiet`, and never lasts longer than `ceiling` (a video or
//! a spinner keeps changing forever). A change is meaningful when its dirty rectangles cover
//! more than `tiny` pixels, so a blinking caret does not keep the wait going.

use std::time::{Duration, Instant};

use toca_core::{Result, ScreenSource};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettlePolicy {
    pub min: Duration,
    pub quiet: Duration,
    pub ceiling: Duration,
    /// Changes covering at most this many pixels do not count.
    pub tiny: u64,
}

impl Default for SettlePolicy {
    fn default() -> Self {
        Self {
            min: Duration::from_millis(100),
            quiet: Duration::from_millis(80),
            ceiling: Duration::from_millis(1500),
            tiny: 600,
        }
    }
}

/// How a settle wait went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub waited: Duration,
    /// Meaningful changes seen while waiting.
    pub changes: u32,
    /// The ceiling ended the wait, not quiet.
    pub hit_ceiling: bool,
    /// `stop` asked to end the wait.
    pub stopped: bool,
}

/// How often a wait checks `stop`.
const POLL: Duration = Duration::from_millis(20);
/// Largest repeating identical region treated as a background spinner/ad rather than real progress.
const SPINNER_MAX_AREA: u64 = 25_000;
/// Minimum elapsed time before a repeating spinner can end the wait early.
const SPINNER_MIN_WAIT: Duration = Duration::from_millis(550);
/// Consecutive identical dirty regions required to classify a change as a looping spinner.
const SPINNER_STREAK: u32 = 8;

/// Waits for the screen to settle. `stop` is checked every 20 ms.
pub fn settle<S: ScreenSource + ?Sized>(
    screen: &mut S,
    policy: SettlePolicy,
    mut stop: impl FnMut() -> bool,
) -> Result<Settled> {
    let start = Instant::now();
    let mut last_change = start;
    let mut changes = 0;
    let mut last_dirty: Option<Vec<toca_core::Rect>> = None;
    let mut same_dirty_streak = 0u32;
    let done = |hit_ceiling, stopped, changes| Settled {
        waited: start.elapsed(),
        changes,
        hit_ceiling,
        stopped,
    };
    if policy.ceiling.is_zero() {
        return Ok(done(false, false, 0));
    }
    loop {
        if stop() {
            return Ok(done(false, true, changes));
        }
        let now = Instant::now();
        let since_start = now - start;
        if since_start >= policy.ceiling {
            return Ok(done(true, false, changes));
        }
        if since_start >= policy.min && now - last_change >= policy.quiet {
            return Ok(done(false, false, changes));
        }
        // Wait for the next frame, but not past the moment the wait could end.
        let until_quiet = (last_change + policy.quiet).saturating_duration_since(now);
        let until_min = policy.min.saturating_sub(since_start);
        let wait = until_quiet
            .max(until_min)
            .min(policy.ceiling - since_start)
            .clamp(Duration::from_millis(1), POLL);
        if let Some(frame) = screen.next_frame(wait)? {
            let area: u64 = if frame.dirty.is_empty() {
                u64::MAX
            } else {
                frame
                    .dirty
                    .iter()
                    .map(|r| r.w.max(0) as u64 * r.h.max(0) as u64)
                    .sum()
            };
            if area > policy.tiny {
                if !frame.dirty.is_empty()
                    && area < SPINNER_MAX_AREA
                    && last_dirty.as_deref() == Some(frame.dirty.as_slice())
                {
                    same_dirty_streak += 1;
                    if same_dirty_streak >= SPINNER_STREAK && since_start >= SPINNER_MIN_WAIT {
                        return Ok(done(false, false, changes));
                    }
                } else {
                    last_dirty = (!frame.dirty.is_empty()).then(|| frame.dirty.clone());
                    same_dirty_streak = 1;
                }
                changes += 1;
                last_change = Instant::now();
            }
        }
    }
}
