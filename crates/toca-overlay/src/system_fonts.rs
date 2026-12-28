//! Windows' fonts: the one its own windows are set in, and others for letters that one lacks:
//! a command said in Ukrainian or Greek, a contact called 小林.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use ab_glyph::{Font, FontRef, VariableFont};

/// A font of the system, mapped from its file: its pages are shared with every other program
/// that shows it, and only the ones in use are in memory at all.
pub struct SystemFont {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub font: FontRef<'static>,
}

/// Regular and bold files, in the order they are asked. The first two answer for most of the
/// world; the rest are for one script each.
const FILES: &[(&str, &str)] = &[
    ("segoeui.ttf", "seguisb.ttf"),
    ("seguisym.ttf", "seguisym.ttf"),
    ("msyh.ttc", "msyhbd.ttc"),
    ("YuGothR.ttc", "YuGothB.ttc"),
    ("malgun.ttf", "malgunbd.ttf"),
    ("msjh.ttc", "msjhbd.ttc"),
    ("Nirmala.ttc", "Nirmala.ttc"),
    ("Nirmala.ttf", "NirmalaB.ttf"),
    ("LeelawUI.ttf", "LeelaUIb.ttf"),
    ("ebrima.ttf", "ebrimabd.ttf"),
    ("gadugi.ttf", "gadugib.ttf"),
    ("mmrtext.ttf", "mmrtextb.ttf"),
    ("msgothic.ttc", "msgothic.ttc"),
    ("simsun.ttc", "simsun.ttc"),
    ("himalaya.ttf", "himalaya.ttf"),
    ("seguiemj.ttf", "seguiemj.ttf"),
];

type Slot = OnceLock<Option<SystemFont>>;
/// Which of [`FILES`] has a character, regular or bold.
type Found = HashMap<(char, bool), Option<usize>>;

fn slot(i: usize, bold: bool) -> Option<&'static SystemFont> {
    static REGULAR: [Slot; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    static BOLD: [Slot; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    let (slots, name) = if bold {
        (&BOLD, FILES[i].1)
    } else {
        (&REGULAR, FILES[i].0)
    };
    slots[i].get_or_init(|| open(name)).as_ref()
}

/// The font of Windows' own interface: Segoe UI Variable, or Segoe UI on Windows 10.
/// `optical` is the size it is drawn for.
pub fn interface(weight: f32, optical: f32) -> &'static FontRef<'static> {
    let font = open(VARIABLE)
        .map(|f| {
            let mut font = f.font;
            font.set_variation(b"wght", weight);
            font.set_variation(b"opsz", optical);
            font
        })
        .or_else(|| {
            let name = if weight >= 550.0 {
                FILES[0].1
            } else {
                FILES[0].0
            };
            open(name).map(|f| f.font)
        })
        .expect("Windows has its own font");
    Box::leak(Box::new(font))
}

/// Segoe UI Variable: every weight and optical size in one file.
pub const VARIABLE: &str = "SegUIVar.ttf";

/// A font file of Windows, by its name.
pub fn open(name: &'static str) -> Option<SystemFont> {
    let windows = std::env::var_os("WINDIR")?;
    let path = std::path::Path::new(&windows).join("Fonts").join(name);
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: Windows keeps its font files as they are while it runs; a changed one could only
    // draw wrong glyphs, as every read of a font is checked against the length of the slice.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let bytes: &'static [u8] = Box::leak(Box::new(map));
    Some(SystemFont {
        name,
        bytes,
        font: FontRef::try_from_slice(bytes).ok()?,
    })
}

/// A system font that has `c`, if there is one.
pub fn with(c: char, bold: bool) -> Option<&'static SystemFont> {
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    if c.is_control() {
        return None;
    }
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    let i = *found
        .get_or_insert_default()
        .entry((c, bold))
        .or_insert_with(|| {
            (0..FILES.len()).find(|i| slot(*i, bold).is_some_and(|f| f.font.glyph_id(c).0 != 0))
        });
    slot(i?, bold)
}
