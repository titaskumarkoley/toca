//! Starting installed apps by name and opening web addresses, without the Run dialog.

use std::sync::Mutex;

use toca_core::{Error, Result};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, BHID_EnumItems,
    FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::apps::{InstalledApp, best, is_web_url};

fn name_of(item: &IShellItem, form: SIGDN) -> Option<String> {
    // SAFETY: the returned string is ours; it is copied, then freed.
    unsafe {
        let p = item.GetDisplayName(form).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Everything in the Start menu's app list: desktop and store apps, by their local names.
pub fn installed_apps() -> Result<Vec<InstalledApp>> {
    let com = |e: windows::core::Error| Error::Other(format!("could not list the apps: {e}"));
    // SAFETY: COM on this thread, then read-only enumeration of a system folder.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let folder: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None).map_err(com)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems).map_err(com)?;
        let mut out = Vec::new();
        loop {
            let mut next = [None];
            let mut got = 0u32;
            if items.Next(&mut next, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let Some(item) = next[0].take() else { break };
            if let (Some(name), Some(id)) = (
                name_of(&item, SIGDN_NORMALDISPLAY),
                name_of(&item, SIGDN_PARENTRELATIVEPARSING),
            ) {
                out.push(InstalledApp { name, id });
            }
        }
        Ok(out)
    }
}

/// The app list from the last time it was read: listing takes a moment, and it rarely changes.
static KNOWN: Mutex<Vec<InstalledApp>> = Mutex::new(Vec::new());

/// Finds an installed app, reading the list again if the one at hand does not have it.
pub fn find_app(query: &str) -> Result<Option<InstalledApp>> {
    let mut known = KNOWN.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(a) = best(query, &known) {
        return Ok(Some(a.clone()));
    }
    *known = installed_apps()?;
    Ok(best(query, &known).cloned())
}

/// Reads the app list ahead of time, so the first `open` does not wait for it.
pub fn warm_up() {
    if let Err(e) = find_app("\u{0}") {
        tracing::debug!("app list: {e}");
    }
}

fn start(file: &str) -> Result<()> {
    let file = HSTRING::from(file);
    // SAFETY: strings are valid for the call; ShellExecuteW reports failure as a value of 32
    // or less.
    let r = unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        ShellExecuteW(
            None,
            w!("open"),
            &file,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err(Error::Other(format!(
            "Windows could not open it (code {})",
            r.0 as usize
        )))
    }
}

/// The name of the browser the person chose in Windows.
fn default_browser() -> Option<String> {
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer and its length are locals; the call writes at most `len` letters.
    let r = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_FRIENDLYAPPNAME,
            w!("https"),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    };
    let name = String::from_utf16_lossy(&buf[..(len as usize).clamp(1, buf.len()) - 1]);
    (r.is_ok() && !name.is_empty()).then_some(name)
}

/// Opens a web address, or starts the installed app `what` names. Nothing else: no files, no
/// other schemes, no arguments.
pub fn open(what: &str) -> Result<Option<String>> {
    let browser = matches!(
        what.trim().to_lowercase().as_str(),
        "browser" | "the browser" | "my browser" | "web browser" | "internet browser" | "internet"
    )
    .then(default_browser)
    .flatten();
    let what = browser.as_deref().unwrap_or(what);
    if is_web_url(what) {
        start(what)?;
        return Ok(Some(what.to_string()));
    }
    if what.contains(['\\', '/', ':']) {
        return Err(Error::Other(
            "open takes an app's name or an https address".into(),
        ));
    }
    let Some(app) = find_app(what)? else {
        return Ok(None);
    };
    start(&format!("shell:AppsFolder\\{}", app.id))?;
    Ok(Some(app.name))
}
