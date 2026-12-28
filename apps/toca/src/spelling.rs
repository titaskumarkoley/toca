//! Whether a word is in one of the dictionaries that Windows has on this computer.

use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Every dictionary costs memory. More than these nobody types in at once.
const MOST: usize = 6;

thread_local! {
    static DICTIONARIES: Vec<ISpellChecker> = open().unwrap_or_else(|e| {
        tracing::debug!("no dictionaries: {e}");
        Vec::new()
    });
}

fn open() -> windows::core::Result<Vec<ISpellChecker>> {
    let mut found = Vec::new();
    // SAFETY: plain COM calls on this thread; every string Windows hands out is freed.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: ISpellCheckerFactory =
            CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
        let languages = factory.SupportedLanguages()?;
        let mut one = [PWSTR::null()];
        while found.len() < MOST && languages.Next(&mut one, None).is_ok() && !one[0].is_null() {
            if let Ok(d) = factory.CreateSpellChecker(PCWSTR(one[0].0)) {
                found.push(d);
            }
            windows::Win32::System::Com::CoTaskMemFree(Some(one[0].0.cast()));
            one[0] = PWSTR::null();
        }
    }
    Ok(found)
}

/// Without a dictionary every word counts as an ordinary one.
pub fn is_ordinary(word: &str) -> bool {
    DICTIONARIES.with(|all| {
        all.is_empty()
            || all.iter().any(|d| {
                // SAFETY: the string lives for the call.
                unsafe {
                    d.Check(&HSTRING::from(word)).is_ok_and(|wrong| {
                        let mut one = None;
                        wrong.Next(&mut one).is_err() || one.is_none()
                    })
                }
            })
    })
}
