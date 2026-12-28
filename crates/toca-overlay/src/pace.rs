//! When to draw the next picture: in step with the monitor, and no more often than it is worth.
//!
//! `SetTimer` only knows the system's tick of 15.6 ms. Pictures timed by it come 64 times a
//! second at best and never in step with the screen, which shows as stutter.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
    GetCurrentThread, INFINITE, SetThreadPriority, SetWaitableTimer, THREAD_PRIORITY_HIGHEST,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
};
use windows::core::{PCWSTR, w};

/// Up to 144 Hz every refresh gets its picture; a faster monitor gets one for every second or
/// third. Nobody sees the difference, the processor would.
const SHORTEST: Duration = Duration::from_micros(6_900);
/// 60 pictures a second: below this motion stops looking smooth.
pub const SMOOTH: Duration = Duration::from_micros(16_700);

/// The time between two pictures while something moves. Drawing one takes `cost`: when that is
/// more than half of the time there is, fewer come, down to 60 a second.
pub fn moving(refresh: Duration, cost: Duration) -> Duration {
    let mut n = 1;
    while refresh * n < SHORTEST {
        n += 1;
    }
    while refresh * n < cost * 2 && refresh * (n + 1) <= SMOOTH {
        n += 1;
    }
    refresh * n
}

/// How the monitor refreshes: once at `at`, and again after each `every`.
#[derive(Debug, Clone, Copy)]
pub struct Refresh {
    at: Instant,
    pub every: Duration,
}

impl Refresh {
    /// What Windows says, or 60 a second when it does not.
    pub fn read() -> Self {
        Self::ask().unwrap_or_else(|| Self {
            at: Instant::now(),
            every: Duration::from_nanos(16_666_667),
        })
    }

    fn ask() -> Option<Self> {
        let mut t = DWM_TIMING_INFO {
            cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        let (mut freq, mut now) = (0i64, 0i64);
        // SAFETY: fills three locals; the size of the first is set.
        unsafe {
            DwmGetCompositionTimingInfo(HWND::default(), &mut t).ok()?;
            QueryPerformanceFrequency(&mut freq).ok()?;
            QueryPerformanceCounter(&mut now).ok()?;
        }
        let here = Instant::now();
        let (period, blank) = (t.qpcRefreshPeriod, t.qpcVBlank);
        let time = |ticks: u64| Duration::try_from_secs_f64(ticks as f64 / freq as f64).ok();
        let every = time(period)?;
        if !(Duration::from_millis(1)..=Duration::from_millis(100)).contains(&every) {
            return None;
        }
        // The last refresh is behind us, or the next one just ahead.
        let away = time((now as u64).abs_diff(blank))?;
        let at = if now as u64 >= blank {
            here.checked_sub(away)?
        } else {
            here.checked_add(away)?
        };
        Some(Self { at, every })
    }

    /// The refresh that began last. Every picture stands for one, however late this thread woke
    /// up for it: then what moves goes on by the time a picture stays on the screen.
    pub fn begun(&self, now: Instant) -> Instant {
        let every = self.every.as_secs_f64();
        let since = (-secs(now, self.at)).rem_euclid(every);
        // An alarm that rings a touch early still means the refresh it was set for.
        if every - since < 0.001 {
            return now + Duration::from_secs_f64(every - since);
        }
        now.checked_sub(Duration::from_secs_f64(since))
            .unwrap_or(now)
    }

    /// The refresh closest to `gap` after `last`; when that is over, the next one from `now`.
    pub fn after(&self, last: Instant, gap: Duration, now: Instant) -> Instant {
        let (every, first) = (self.every.as_secs_f64(), secs(now, self.at));
        let wanted = secs(now, last + gap).max(0.0);
        let mut at = first + ((wanted - first) / every).round() * every;
        if at <= 0.0 {
            at += every;
        }
        now + Duration::from_secs_f64(at.max(0.0))
    }
}

/// The seconds from `now` to `t`; negative when it is over.
fn secs(now: Instant, t: Instant) -> f64 {
    match t.checked_duration_since(now) {
        Some(ahead) => ahead.as_secs_f64(),
        None => -now.duration_since(t).as_secs_f64(),
    }
}

/// Puts this thread before all others for the few milliseconds a picture takes. Otherwise it
/// waits behind whatever keeps the processor busy, such as the voice model, and what moves
/// stutters.
pub fn come_first() {
    let mut task = 0;
    // SAFETY: both change how Windows schedules this thread, until it ends.
    unsafe {
        if let Err(e) = AvSetMmThreadCharacteristicsW(w!("Window Manager"), &mut task) {
            tracing::debug!("multimedia class: {e}");
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
    }
}

/// Waits for a moment or for a message, whichever is first.
pub struct Alarm {
    /// `None` before Windows 10 1803: then the wait keeps to the system's tick.
    timer: Option<HANDLE>,
}

impl Alarm {
    pub fn new() -> Self {
        // SAFETY: an unnamed timer that this struct owns and closes.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        };
        Self {
            timer: timer
                .inspect_err(|e| tracing::debug!("no exact timer: {e}"))
                .ok(),
        }
    }

    /// Returns at `until`, or as soon as this thread has a message. With `None` only a message
    /// ends the wait.
    pub fn wait(&self, until: Option<Instant>) {
        let left = until.map(|t| t.saturating_duration_since(Instant::now()));
        if left == Some(Duration::ZERO) {
            return;
        }
        let ms = left.map_or(INFINITE, |d| d.as_millis().min(60_000) as u32 + 1);
        // SAFETY: our own timer, and a wait for it and for this thread's messages. Negative
        // means "from now on", in steps of 100 ns.
        unsafe {
            if let (Some(timer), Some(left)) = (self.timer, left) {
                let due = -((left.as_nanos() / 100).min(i64::MAX as u128) as i64);
                if SetWaitableTimer(timer, &due, 0, None, None, false).is_ok() {
                    MsgWaitForMultipleObjectsEx(
                        Some(&[timer]),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                    return;
                }
            }
            MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some(t) = self.timer {
            // SAFETY: closes our own timer, once.
            unsafe {
                let _ = CloseHandle(t);
            }
        }
    }
}
