//! The sound of the computer: how loud it is, the music that plays, and the bell of a reminder.
//! Everything here waits for Windows, so it runs on threads of its own.

use std::sync::mpsc::{self, Sender};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Player,
    GlobalSystemMediaTransportControlsSessionManager as Players,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, PlaySoundW, SND_ALIAS, SND_ASYNC, SND_FLAGS, SND_LOOP,
    SND_NODEFAULT, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{PCWSTR, Result, w};

use crate::instant::{Music, Volume};

fn com() {
    // SAFETY: no preconditions; a thread that already has COM keeps what it has.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// Changes how loud the computer is, and says how loud it is now.
pub fn volume(change: Volume) -> std::result::Result<String, String> {
    com();
    // SAFETY: plain COM calls on this thread, on the speakers Windows uses now.
    let set = || unsafe {
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
        let out: IAudioEndpointVolume = all
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)?;
        let to = match change {
            Volume::Mute(on) => {
                out.SetMute(on, std::ptr::null())?;
                if on {
                    return Result::Ok("Muted".into());
                }
                out.GetMasterVolumeLevelScalar()?
            }
            Volume::To(percent) => percent / 100.0,
            Volume::By(percent) => out.GetMasterVolumeLevelScalar()? + percent / 100.0,
        }
        .clamp(0.0, 1.0);
        out.SetMasterVolumeLevelScalar(to, std::ptr::null())?;
        if to > 0.0 {
            out.SetMute(false, std::ptr::null())?;
        }
        Ok(format!("Volume {:.0} %", to * 100.0))
    };
    set().map_err(|e| {
        tracing::warn!("volume: {e}");
        "Windows did not change the volume".into()
    })
}

fn players() -> Result<Players> {
    com();
    Players::RequestAsync()?.join()
}

fn playing() -> Vec<Player> {
    let find = || {
        let all = players()?.GetSessions()?;
        Result::Ok(
            (0..all.Size()?)
                .filter_map(|i| all.GetAt(i).ok())
                .filter(|p| {
                    p.GetPlaybackInfo()
                        .and_then(|i| i.PlaybackStatus())
                        .is_ok_and(|s| s == Status::Playing)
                })
                .collect(),
        )
    };
    find().unwrap_or_else(|e| {
        tracing::debug!("music: {e}");
        Vec::new()
    })
}

/// Does what is asked with the music, whichever app plays it.
pub fn music(what: Music) -> std::result::Result<String, String> {
    if what == Music::Pause {
        for p in playing() {
            let _ = p.TryPauseAsync().and_then(|w| w.join());
        }
        return Ok("Paused".into());
    }
    let ask = || {
        let p = players()?.GetCurrentSession()?;
        let asked = match what {
            Music::Next => p.TrySkipNextAsync()?,
            Music::Back => p.TrySkipPreviousAsync()?,
            Music::Play | Music::Pause => p.TryPlayAsync()?,
        };
        asked.join()
    };
    if ask().unwrap_or(false) {
        Ok(match what {
            Music::Next => "Next song",
            Music::Back => "Previous song",
            Music::Play | Music::Pause => "Playing",
        }
        .into())
    } else {
        Err("No app has music ready".into())
    }
}

/// Music that waits while Toca listens. It goes on when this is dropped.
pub struct Hush(Sender<()>);

impl Hush {
    pub fn begin() -> Self {
        let (stay, told) = mpsc::channel();
        std::thread::spawn(move || {
            let paused: Vec<Player> = playing()
                .into_iter()
                .filter(|p| p.TryPauseAsync().and_then(|w| w.join()).unwrap_or(false))
                .collect();
            if told.recv().is_err() {
                for p in paused {
                    let _ = p.TryPlayAsync().and_then(|w| w.join());
                }
            }
        });
        Self(stay)
    }

    /// The person wants it to stay quiet.
    pub fn stay(self) {
        let _ = self.0.send(());
    }
}

/// An alarm that rings until this is dropped.
pub struct Ringing(());

impl Ringing {
    pub fn begin() -> Self {
        play(w!("Notification.Looping.Alarm"), SND_LOOP);
        Self(())
    }
}

impl Drop for Ringing {
    fn drop(&mut self) {
        play(PCWSTR::null(), SND_ASYNC);
    }
}

/// The sound Windows has for a reminder.
pub fn chime() {
    play(w!("Notification.Reminder"), SND_ASYNC);
}

fn play(name: PCWSTR, how: SND_FLAGS) {
    let how = how | SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
    // SAFETY: the name of one of Windows' own sounds, or none to stop.
    let _ = unsafe { PlaySoundW(name, None, how) };
}
