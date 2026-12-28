//! Microphone capture: push to talk, mono f32, with what the bars of the voice need to move.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{DeviceId, DeviceType, ErrorKind, InterfaceType};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::bands::{BANDS, Bands};
use crate::endpoint::{Endpoint, State};
use crate::{Result, err};

/// The most sound kept at once; anything after it is dropped until some is taken out with
/// [`Recorder::cut`].
pub const MAX: Duration = Duration::from_secs(120);
/// A microphone that is ready gives sound within milliseconds. If not, it is opened again.
const SOON: Duration = Duration::from_millis(500);
/// One that was just opened may take longer: a wireless one has to connect.
const LATE: Duration = Duration::from_secs(4);

/// The microphone for the next recording: open, but off. Opening one takes up to a second, and
/// the first word would be lost in it. Windows says "microphone in use" only while it is on.
static READY: Mutex<Option<Microphone>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// How loud each part of the voice is right now, as bits of an `f32`.
static LOUD: [AtomicU32; BANDS] = [const { AtomicU32::new(0) }; BANDS];

/// How loud each part of the voice is right now, from low to high, 0 to 1 each. All 0 while
/// nothing is recorded.
pub fn loudness() -> [f32; BANDS] {
    LOUD.each_ref()
        .map(|b| f32::from_bits(b.load(Ordering::Relaxed)))
}

fn set_loudness(now: [f32; BANDS]) {
    for (to, v) in LOUD.iter().zip(now) {
        to.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// Audio taken from the microphone.
#[derive(Debug, Clone, Default)]
pub struct Recording {
    pub rate: u32,
    pub samples: Vec<f32>,
}

fn name_of(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}

/// The names of the microphones of this computer.
pub fn microphones() -> Vec<String> {
    let mut names: Vec<String> = cpal::default_host()
        .input_devices()
        .map(|all| all.filter_map(|d| name_of(&d)).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}

/// The microphone called `wanted`. When it is not there, or the name is empty, that is the one
/// Windows uses now.
fn find(wanted: &str) -> Result<(cpal::Device, DeviceId)> {
    let host = cpal::default_host();
    let named = (!wanted.is_empty())
        .then(|| host.input_devices().ok())
        .flatten()
        .and_then(|mut all| all.find(|d| name_of(d).as_deref() == Some(wanted)));
    // By its id: what is opened as "the default" moves on by itself when a headset connects.
    named
        .or_else(|| host.device_by_id(&host.default_input_device()?.id().ok()?))
        .and_then(|d| d.id().ok().map(|id| (d, id)))
        .ok_or_else(|| err("No microphone found."))
}

/// Whether it may stay open between recordings. A Bluetooth headset plays music badly for as
/// long as its microphone is open.
fn stays(device: &cpal::Device) -> bool {
    device.description().is_ok_and(|d| {
        d.device_type() == DeviceType::Microphone
            || matches!(
                d.interface_type(),
                InterfaceType::BuiltIn | InterfaceType::Usb
            )
    })
}

/// Opens the microphone called `wanted` and leaves it off, so the next recording starts at once.
pub fn prepare(wanted: &str) {
    let wanted = wanted.to_owned();
    std::thread::spawn(move || {
        let Ok((device, id)) = find(&wanted) else {
            return;
        };
        let there = lock(&READY).as_ref().is_some_and(|m| m.id == id);
        if !there
            && stays(&device)
            && let Ok(mic) = Microphone::open(&device, id)
        {
            mic.switch_off();
        }
    });
}

/// A microphone that is open.
struct Microphone {
    id: DeviceId,
    stream: cpal::Stream,
    sink: Arc<Sink>,
    stays: bool,
}

impl Microphone {
    fn open(device: &cpal::Device, id: DeviceId) -> Result<Self> {
        let supported = device
            .default_input_config()
            .map_err(|e| err(format!("The microphone cannot be opened: {e}")))?;
        let rate = supported.sample_rate();
        let config = supported.config();
        let sink = Arc::new(Sink {
            buf: Mutex::default(),
            level: AtomicU32::new(0),
            state: AtomicU8::new(0),
            spoke: AtomicBool::new(false),
            quiet: AtomicU32::new(0),
            endpoint: Mutex::new(Endpoint::new()),
            bands: Mutex::new(Bands::new(rate)),
            flows: AtomicBool::new(false),
            broken: AtomicBool::new(false),
            rate,
            channels: usize::from(supported.channels()).max(1),
            cap: (rate as usize) * (MAX.as_secs() as usize),
        });
        let to = sink.clone();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(device, config, to),
            SampleFormat::I16 => build::<i16>(device, config, to),
            SampleFormat::I32 => build::<i32>(device, config, to),
            SampleFormat::U16 => build::<u16>(device, config, to),
            SampleFormat::U8 => build::<u8>(device, config, to),
            SampleFormat::I8 => build::<i8>(device, config, to),
            SampleFormat::F64 => build::<f64>(device, config, to),
            other => return Err(err(format!("Unsupported microphone format {other}."))),
        }?;
        Ok(Self {
            id,
            stream,
            sink,
            stays: stays(device),
        })
    }

    /// Returns when there is sound.
    fn switch_on(&self, patience: Duration) -> Result<()> {
        self.sink.clear();
        self.stream
            .play()
            .map_err(|e| err(format!("The microphone cannot start: {e}")))?;
        let since = Instant::now();
        while !self.sink.flows.load(Ordering::Relaxed) {
            if self.sink.broken.load(Ordering::Relaxed) || since.elapsed() > patience {
                return Err(err("The microphone gives no sound."));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// Keeps it ready for the next recording, or closes it.
    fn switch_off(self) {
        let _ = self.stream.pause();
        set_loudness([0.0; BANDS]);
        let gone = if self.stays && !self.sink.broken.load(Ordering::Relaxed) {
            lock(&READY).replace(self)
        } else {
            Some(self)
        };
        if gone.is_some() {
            // Closing one takes a while, too.
            std::thread::spawn(move || drop(gone));
        }
    }
}

/// A live microphone recording. It records from [`Recorder::start`] until
/// [`Recorder::stop`] or until it is dropped.
pub struct Recorder {
    sink: Arc<Sink>,
    /// `None` only once it is switched off.
    mic: Option<Microphone>,
    started: Instant,
}

impl Recorder {
    /// Starts to record with the microphone called `wanted`. When it is not there, or the name
    /// is empty, that is the one Windows uses. Returns when there is sound: at once, or after a
    /// second or more when it has to be opened first.
    pub fn start(wanted: &str) -> Result<Self> {
        let (device, id) = find(wanted)?;
        let ready = lock(&READY).take().filter(|m| m.id == id);
        let mic = match ready {
            Some(m) if m.switch_on(SOON).is_ok() => m,
            _ => {
                let m = Microphone::open(&device, id)?;
                m.switch_on(LATE)?;
                m
            }
        };
        Ok(Self {
            sink: mic.sink.clone(),
            mic: Some(mic),
            started: Instant::now(),
        })
    }

    /// Loudness of the latest audio, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.sink.level.load(Ordering::Relaxed))
    }

    /// Whether the person has stopped talking (see [`crate::endpoint`]).
    pub fn state(&self) -> State {
        match self.sink.state.load(Ordering::Relaxed) {
            1 => State::Ended,
            2 => State::Nothing,
            _ => State::Listening,
        }
    }

    /// Whether real speech has been heard yet (not just a click or the room).
    pub fn heard(&self) -> bool {
        self.sink.spoke.load(Ordering::Relaxed)
    }

    /// Whether the microphone is gone: unplugged, or taken away by Windows.
    pub fn broken(&self) -> bool {
        self.sink.broken.load(Ordering::Relaxed)
    }

    /// How long the person has said nothing.
    pub fn quiet(&self) -> Duration {
        Duration::from_millis(u64::from(self.sink.quiet.load(Ordering::Relaxed)))
    }

    /// How much sound is kept right now.
    pub fn kept(&self) -> Duration {
        Duration::from_secs_f64(
            lock(&self.sink.buf).len() as f64 / f64::from(self.sink.rate.max(1)),
        )
    }

    /// Takes the audio so far out; the recording goes on with what comes next.
    pub fn cut(&self) -> Recording {
        let next = Vec::with_capacity(self.sink.rate as usize * 10);
        Recording {
            rate: self.sink.rate,
            samples: std::mem::replace(&mut *lock(&self.sink.buf), next),
        }
    }

    /// The audio so far, without stopping: for a live transcript while the person talks.
    pub fn snapshot(&self) -> Recording {
        Recording {
            rate: self.sink.rate,
            samples: lock(&self.sink.buf).clone(),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Stop recording and hand over the audio.
    pub fn stop(self) -> Recording {
        Recording {
            rate: self.sink.rate,
            samples: std::mem::take(&mut *lock(&self.sink.buf)),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(mic) = self.mic.take() {
            mic.switch_off();
        }
    }
}

/// What the microphone's own thread writes down.
struct Sink {
    buf: Mutex<Vec<f32>>,
    level: AtomicU32,
    state: AtomicU8,
    spoke: AtomicBool,
    /// Milliseconds without a word.
    quiet: AtomicU32,
    endpoint: Mutex<Endpoint>,
    bands: Mutex<Bands>,
    /// There has been sound since it was switched on.
    flows: AtomicBool,
    broken: AtomicBool,
    rate: u32,
    channels: usize,
    cap: usize,
}

impl Sink {
    /// Forgets the last recording.
    fn clear(&self) {
        *lock(&self.buf) = Vec::with_capacity(self.rate as usize * 10);
        *lock(&self.endpoint) = Endpoint::new();
        *lock(&self.bands) = Bands::new(self.rate);
        self.quiet.store(0, Ordering::Relaxed);
        self.level.store(0, Ordering::Relaxed);
        self.state.store(0, Ordering::Relaxed);
        self.spoke.store(false, Ordering::Relaxed);
        self.flows.store(false, Ordering::Relaxed);
        self.broken.store(false, Ordering::Relaxed);
    }

    fn push<T: SizedSample>(&self, data: &[T])
    where
        f32: FromSample<T>,
    {
        let mut sum = 0.0f32;
        let mut n = 0usize;
        let mut buf = lock(&self.buf);
        let mut bands = lock(&self.bands);
        for frame in data.chunks(self.channels) {
            let mono = frame
                .iter()
                .map(|s| <f32 as FromSample<T>>::from_sample_(*s))
                .sum::<f32>()
                / frame.len() as f32;
            sum += mono * mono;
            n += 1;
            bands.feed(mono);
            if buf.len() < self.cap {
                buf.push(mono);
            }
        }
        if n > 0 {
            self.flows.store(true, Ordering::Relaxed);
            // RMS, lifted so ordinary speech (about 0.05 RMS) fills most of the meter.
            let rms = (sum / n as f32).sqrt();
            let shown = (rms * 8.0).sqrt().min(1.0);
            self.level.store(shown.to_bits(), Ordering::Relaxed);
            let ms = n as f32 * 1000.0 / self.rate.max(1) as f32;
            set_loudness(bands.read(ms));
            let mut ep = lock(&self.endpoint);
            let s = match ep.feed(rms, ms) {
                State::Listening => 0,
                State::Ended => 1,
                State::Nothing => 2,
            };
            if ep.heard() {
                self.spoke.store(true, Ordering::Relaxed);
            }
            self.quiet.store(ep.quiet_ms() as u32, Ordering::Relaxed);
            if self.state.load(Ordering::Relaxed) == 0 {
                self.state.store(s, Ordering::Relaxed);
            }
        }
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    sink: Arc<Sink>,
) -> Result<cpal::Stream>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let seen = sink.clone();
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| sink.push(data),
            move |e| match e.kind() {
                // Windows says this about the first piece of every recording. Nothing is lost.
                ErrorKind::Xrun | ErrorKind::RealtimeDenied => tracing::debug!("microphone: {e}"),
                _ => {
                    tracing::warn!("microphone: {e}");
                    seen.broken.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .map_err(|e| err(format!("The microphone cannot be opened: {e}")))
}
