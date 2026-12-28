//! Puts Toca on a computer, and takes it off again. With Toca's files inside, this program is
//! the installer: one double click, no questions, and Toca opens. Without them it is the
//! uninstaller. `--quiet` asks nothing and shows nothing, for scripts and package managers.

#![windows_subsystem = "windows"]

mod files;

use std::fs;
use std::path::{Path, PathBuf};

use toca_config::Secret;
use windows::Win32::Foundation::{CloseHandle, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::LibraryLoader::{
    FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteKeyValueW, RegDeleteKeyW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDCBF_CANCEL_BUTTON,
    TDF_ALLOW_DIALOG_CANCELLATION, TaskDialogIndirect,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, FOLDERID_UserProgramFiles,
    IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW,
    PostMessageW, WM_APP,
};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, w};

/// Toca's entry under Settings > Apps.
const ENTRY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Toca");
/// What starts with Windows. Toca itself adds its line there.
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

type Done<T = ()> = Result<T, String>;

fn main() {
    let quiet = std::env::args().any(|a| a == "--quiet");
    let done = match packed().map(files::unpack) {
        Some(Some(files)) => {
            install(&files, quiet).map_err(|e| ("Toca could not be installed.", e))
        }
        Some(None) => Err((
            "This installer is damaged.",
            "Download it again and try once more.".into(),
        )),
        None if quiet => uninstall(false).map_err(|e| ("Toca could not be removed.", e)),
        None => match ask() {
            Some(all) => uninstall(all).map_err(|e| ("Toca could not be removed.", e)),
            None => Ok(()),
        },
    };
    let Err((what, why)) = done else { return };
    if !quiet {
        let text = HSTRING::from(format!("{what} {why}"));
        // SAFETY: plain strings that live through the call.
        unsafe { MessageBoxW(None, &text, w!("Toca"), MB_ICONERROR | MB_SETFOREGROUND) };
    }
    std::process::exit(1);
}

/// Toca's files inside this program, if it is the installer.
fn packed() -> Option<&'static [u8]> {
    // SAFETY: a resource is a part of the running program and stays where it is.
    unsafe {
        let found = FindResourceW(None, files::NAME, files::KIND);
        if found.is_invalid() {
            return None;
        }
        let at = LockResource(LoadResource(None, found).ok()?);
        let size = SizeofResource(None, found) as usize;
        (!at.is_null()).then(|| std::slice::from_raw_parts(at.cast(), size))
    }
}

fn folder(id: &GUID) -> Done<PathBuf> {
    // SAFETY: Windows allocates the path; it is freed after it has been copied.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).map_err(|e| e.message())?;
        let path = p.to_string().map(PathBuf::from);
        CoTaskMemFree(Some(p.0.cast()));
        path.map_err(|e| e.to_string())
    }
}

/// Where Toca goes: the person's own programs, so no administrator is needed.
fn home() -> Done<PathBuf> {
    Ok(folder(&FOLDERID_UserProgramFiles)?.join("Toca"))
}

fn start_menu() -> Done<PathBuf> {
    Ok(folder(&FOLDERID_Programs)?.join("Toca.lnk"))
}

fn install(files: &[(String, Vec<u8>)], quiet: bool) -> Done {
    let home = home()?;
    let failed = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&home).map_err(failed)?;
    // All of it is written before anything is replaced: a full disk leaves the old version whole.
    for (name, bytes) in files {
        fs::write(home.join(format!("{name}.new")), bytes).map_err(failed)?;
    }
    ask_to_leave()?;
    for (name, _) in files {
        fs::rename(home.join(format!("{name}.new")), home.join(name)).map_err(failed)?;
    }
    let exe = home.join("toca.exe");
    shortcut(&exe).map_err(|e| e.message())?;
    register(&home, files.iter().map(|(_, b)| b.len()).sum())?;
    if !quiet {
        std::process::Command::new(&exe).spawn().map_err(failed)?;
    }
    Ok(())
}

/// Asks a Toca that runs to quit, and waits until it has.
fn ask_to_leave() -> Done {
    // SAFETY: a message to Toca's own window; the handle is closed after the wait.
    unsafe {
        let Ok(window) = FindWindowW(w!("Toca.Tray"), None) else {
            return Ok(());
        };
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id).map_err(|e| e.message())?;
        let _ = PostMessageW(Some(window), WM_APP + 3, WPARAM(0), LPARAM(0));
        let gone = WaitForSingleObject(process, 10_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        gone.then_some(())
            .ok_or_else(|| "Toca is still running. Quit it and try again.".into())
    }
}

/// Toca's place in the Start menu.
fn shortcut(exe: &Path) -> windows::core::Result<()> {
    let menu =
        start_menu().map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e))?;
    // SAFETY: COM on this thread, with strings that live through the calls.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetDescription(w!("Writes down what you say, or does it"))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(menu.as_path()), true)
    }
}

/// Toca's entry in the list of installed apps, with the way to remove it.
fn register(home: &Path, bytes: usize) -> Done {
    let uninstall = format!("\"{}\"", home.join("uninstall.exe").display());
    let page = env!("CARGO_PKG_REPOSITORY");
    let (author, mail) = env!("CARGO_PKG_AUTHORS")
        .trim_end_matches('>')
        .split_once(" <")
        .unwrap_or_default();
    let entry = [
        ("DisplayName", "Toca".to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("DisplayIcon", home.join("toca.exe").display().to_string()),
        ("Publisher", author.into()),
        ("Contact", mail.into()),
        ("URLInfoAbout", page.into()),
        ("HelpLink", format!("{page}/issues")),
        ("InstallLocation", home.display().to_string()),
        ("QuietUninstallString", format!("{uninstall} --quiet")),
        ("UninstallString", uninstall),
    ];
    let set = |name: &str, kind, bytes: &[u8]| {
        let name = HSTRING::from(name);
        let (at, len) = (Some(bytes.as_ptr().cast()), bytes.len() as u32);
        // SAFETY: the value is copied during the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, ENTRY, &name, kind, at, len) }
            .ok()
            .map_err(|e| e.message())
    };
    for (name, value) in entry {
        let wide = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
        set(name, REG_SZ.0, &wide.collect::<Vec<u8>>())?;
    }
    for (name, value) in [
        ("EstimatedSize", (bytes / 1024) as u32),
        ("NoModify", 1),
        ("NoRepair", 1),
    ] {
        set(name, REG_DWORD.0, &value.to_le_bytes())?;
    }
    Ok(())
}

/// Asks whether Toca should go. `Some(true)`: with everything the person has in it.
fn ask() -> Option<bool> {
    const REMOVE: i32 = 100;
    let button = TASKDIALOG_BUTTON {
        nButtonID: REMOVE,
        pszButtonText: w!("Remove"),
    };
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        // SAFETY: this program itself.
        hInstance: unsafe { GetModuleHandleW(None) }.unwrap_or_default().into(),
        // The first icon in this program.
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: PCWSTR(std::ptr::without_provenance(1)),
        },
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: w!("Toca"),
        pszMainInstruction: w!("Remove Toca from this computer?"),
        pszContent: w!(
            "Your settings, your history and the speech download stay, in case you come back."
        ),
        cButtons: 1,
        pButtons: &button,
        nDefaultButton: REMOVE,
        pszVerificationText: w!("Delete those too"),
        ..Default::default()
    };
    let (mut pressed, mut all) = (0, BOOL(0));
    // SAFETY: everything the dialog points to lives through the call.
    unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut all)) }.ok()?;
    (pressed == REMOVE).then(|| all.as_bool())
}

/// Takes Toca off. `all`: also what the person has in it.
fn uninstall(all: bool) -> Done {
    ask_to_leave()?;
    let home = home()?;
    // SAFETY: deletes Toca's own entries for this person.
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Toca"));
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, ENTRY);
    }
    let _ = fs::remove_file(start_menu()?);
    if all {
        for id in [&FOLDERID_LocalAppData, &FOLDERID_RoamingAppData] {
            let _ = fs::remove_dir_all(folder(id)?.join("Toca"));
        }
        let _ = Secret::Claude.delete();
        let _ = Secret::Mail.delete();
    }
    // A program that runs cannot be deleted, but it can be moved. Windows clears its folder for
    // temporary files.
    if let Ok(me) = std::env::current_exe()
        && me.parent() == Some(&home)
    {
        let aside = format!("toca-uninstall-{}.exe", std::process::id());
        let _ = fs::rename(&me, std::env::temp_dir().join(aside));
    }
    for name in files::FILES {
        let _ = fs::remove_file(home.join(name));
        let _ = fs::remove_file(home.join(format!("{name}.new")));
    }
    // Stays when somebody put something else in it.
    let _ = fs::remove_dir(&home);
    if home.join("toca.exe").exists() {
        return Err("Its files are in use. Restart Windows and try again.".into());
    }
    Ok(())
}
