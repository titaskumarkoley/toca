//! How the window looks: Windows' own typeface, ink on quiet surfaces, light or dark. Red is
//! for what Toca does and for what cannot be undone.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::epaint::text::{FallbackRequest, FontInsert, FontTweak, VariationCoords};
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Visuals};
use toca_overlay::system_fonts::{self, VARIABLE};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

pub struct Palette {
    /// Behind everything.
    pub window: Color32,
    /// The list on the left.
    pub side: Color32,
    pub card: Color32,
    /// Hairlines.
    pub line: Color32,
    pub ink: Color32,
    /// Text that explains.
    pub soft: Color32,
    /// Icons and marks at rest.
    pub faint: Color32,
    /// Buttons and other controls.
    pub fill: Color32,
    /// The same under the pointer.
    pub over: Color32,
    pub red: Color32,
    pub good: Color32,
    pub warn: Color32,
}

const fn grey(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const NIGHT: Palette = Palette {
    window: grey(0x0C0C0D),
    side: grey(0x131315),
    card: grey(0x18181B),
    line: Color32::from_rgba_premultiplied(20, 20, 20, 20),
    ink: grey(0xF5F5F7),
    soft: grey(0x9B9BA1),
    faint: grey(0x6B6B70),
    fill: grey(0x2B2B2F),
    over: grey(0x37373C),
    red: grey(0xFF453A),
    good: grey(0x30D158),
    warn: grey(0xFF9F0A),
};

const DAY: Palette = Palette {
    window: grey(0xF5F5F7),
    side: grey(0xEBEBEE),
    card: grey(0xFFFFFF),
    line: Color32::from_rgba_premultiplied(0, 0, 0, 22),
    ink: grey(0x1D1D1F),
    soft: grey(0x68686D),
    faint: grey(0x929297),
    fill: grey(0xEAEAEE),
    over: grey(0xDFDFE4),
    red: grey(0xD70015),
    good: grey(0x28A745),
    warn: grey(0xC77700),
};

static DARK: AtomicBool = AtomicBool::new(true);

/// The colours in use.
pub fn c() -> &'static Palette {
    if DARK.load(Ordering::Relaxed) {
        &NIGHT
    } else {
        &DAY
    }
}

/// Whether Windows shows its apps dark.
fn windows_is_dark() -> bool {
    let mut light = 1u32;
    let mut len = std::mem::size_of_val(&light) as u32;
    // SAFETY: reads one number of the person's own settings into a local.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut len),
        )
    };
    r.is_ok() && light == 0
}

/// Goes light or dark as `look` says: `light`, `dark`, or as Windows does. Returns whether that
/// changed anything.
pub fn follow(ctx: &egui::Context, look: &str) -> bool {
    let dark = match look {
        "light" => false,
        "dark" => true,
        _ => windows_is_dark(),
    };
    let changed = DARK.swap(dark, Ordering::Relaxed) != dark;
    if changed {
        dress(ctx);
    }
    changed
}

/// Text.
pub fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
/// Text that matters more.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}
/// Headlines.
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::empty();
    let mut add = |family: FontFamily, files: &[&'static str], axes: Option<(f32, f32)>| {
        let Some(font) = files.iter().find_map(|f| system_fonts::open(f)) else {
            return;
        };
        let mut data = FontData::from_static(font.bytes);
        if let Some((weight, optical)) = axes.filter(|_| font.name == VARIABLE) {
            data = data.tweak(FontTweak {
                coords: VariationCoords::new([(b"wght", weight), (b"opsz", optical)]),
                ..FontTweak::default()
            });
        }
        let name = format!("{family}");
        defs.font_data.insert(name.clone(), Arc::new(data));
        defs.families.insert(family, vec![name]);
    };
    let named = |n: &str| FontFamily::Name(n.into());
    let plain = [VARIABLE, "segoeui.ttf"];
    let heavy = [VARIABLE, "seguisb.ttf"];
    add(FontFamily::Proportional, &plain, Some((400.0, 12.0)));
    add(named("strong"), &heavy, Some((600.0, 12.0)));
    add(named("title"), &heavy, Some((600.0, 30.0)));
    add(named("icons"), &["SegoeIcons.ttf", "segmdl2.ttf"], None);
    add(FontFamily::Monospace, &["consola.ttf", "segoeui.ttf"], None);
    ctx.set_fonts(defs);
    // For letters Windows' own typeface does not have.
    ctx.add_font_provider(Arc::new(|r: &FallbackRequest<'_>| {
        let bold = matches!(r.family, FontFamily::Name(_));
        let font = system_fonts::with(r.cluster.chars().next()?, bold)?;
        Some(FontInsert::new(
            font.name,
            FontData::from_static(font.bytes),
            Vec::new(),
        ))
    }));
}

/// The colours, for what egui draws by itself.
fn dress(ctx: &egui::Context) {
    let p = c();
    let dark = DARK.load(Ordering::Relaxed);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(p.ink);
    v.panel_fill = p.window;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = egui::CornerRadius::same(12);
    v.menu_corner_radius = egui::CornerRadius::same(10);
    v.extreme_bg_color = p.window;
    v.hyperlink_color = p.ink;
    v.selection.bg_fill = p.ink.gamma_multiply(0.22);
    v.selection.stroke = Stroke::new(1.0, p.ink);
    v.text_cursor.stroke = Stroke::new(2.0, p.ink);
    let w = &mut v.widgets;
    for wv in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        wv.fg_stroke = Stroke::new(1.0, p.ink);
        wv.bg_stroke = Stroke::NONE;
        wv.bg_fill = p.over;
        wv.weak_bg_fill = p.fill;
        wv.corner_radius = egui::CornerRadius::same(8);
        wv.expansion = 0.0;
    }
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, v);
}

pub fn install(ctx: &egui::Context, look: &str) {
    install_fonts(ctx);
    follow(ctx, look);
    dress(ctx);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, title(24.0)),
            (TextStyle::Body, text(14.0)),
            (TextStyle::Button, strong(13.0)),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
            (TextStyle::Small, text(12.5)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.floating = true;
        s.spacing.scroll.floating_width = 4.0;
        s.spacing.scroll.floating_allocated_width = 0.0;
        s.spacing.scroll.foreground_color = false;
        s.spacing.scroll.bar_outer_margin = 3.0;
        s.interaction.selectable_labels = false;
    });
}
