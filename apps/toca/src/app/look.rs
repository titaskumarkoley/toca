//! The page about how Toca looks: where the bar stands, the colours of its light for each of the
//! two keys, light or dark, and whether things move.

use egui::{Align, Color32, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use toca_overlay::bar::{self, Motion, Pointer, Stage, Stand};
use toca_overlay::tint::{TINTS, Tint};
use toca_overlay::{Rgb, View};

use super::TocaApp;
use super::window::picture;
use crate::style::c;
use crate::ui::{self, Kind, button, child, group, pick, still};
use crate::win::Talk;

/// How long a sample speaks after something changed.
const SPEAKS: f64 = 3.2;
/// Edges and the middle catch the bar in the small picture from this close, as parts of it.
const MAGNET: f32 = 0.06;

/// A bar that shows a light in the page, drawn by the same hand as the real one.
#[derive(Default)]
struct Sample {
    motion: Motion,
    view: Option<View>,
    tint: Option<Tint>,
    /// It speaks until then, and has come to rest a moment later.
    until: f64,
    picture: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub struct Look {
    samples: [Sample; 2],
    /// The person mixes their own colours for this.
    mixing: [bool; 2],
    /// Something was changed that still has to be written down.
    unsaved: bool,
}

fn colour([r, g, b]: [f32; 3]) -> Color32 {
    let part = |v: f32| (v * 255.0).round() as u8;
    Color32::from_rgb(part(r), part(g), part(b))
}

/// The rainbow, as bright as the light is. `at` goes round from red to red.
fn rainbow(at: f32) -> Rgb {
    let c: egui::ecolor::Hsva = egui::ecolor::Hsva::new(at.min(0.999), 0.96, 1.0, 1.0);
    let [r, g, b] = c.to_srgb();
    Rgb(r, g, b)
}

/// Where a colour is in the rainbow.
fn place_of([r, g, b]: [f32; 3]) -> f32 {
    let part = |v: f32| (v * 255.0).round() as u8;
    egui::ecolor::Hsva::from_srgb([part(r), part(g), part(b)]).h
}

/// What a voice looks like, for a sample that hears none.
fn pretend(now: f64) -> [f32; 5] {
    let t = now as f32;
    let words = (0.55 + 0.45 * (t * 2.3).sin()) * (0.75 + 0.25 * (t * 5.1).sin());
    [(7.1, 0.0), (9.3, 1.7), (6.2, 3.9), (10.7, 2.4), (8.0, 5.2)]
        .map(|(fast, at)| (words * (0.62 + 0.38 * (t * fast + at).sin())).clamp(0.0, 1.0))
}

impl TocaApp {
    pub(super) fn look_page(&mut self, ui: &mut Ui) {
        ui::heading(ui, "Appearance");
        ui::caption(ui, "Where the bar appears");
        let mut save = false;
        group(ui, |g| g.free(|ui| save |= self.place_of_the_bar(ui)));

        for (talk, name) in [
            (Talk::Text, "Light for voice to text"),
            (Talk::Action, "Light for voice to action"),
        ] {
            ui::caption(ui, name);
            group(ui, |g| g.free(|ui| save |= self.light_of(ui, talk)));
        }

        ui::caption(ui, "Window");
        group(ui, |g| {
            for (name, about, words, value) in [
                (
                    "Colours",
                    "",
                    [("System", "system"), ("Light", "light"), ("Dark", "dark")],
                    &mut self.settings.look,
                ),
                (
                    "Animations",
                    "Also those of the bar",
                    [("System", "system"), ("On", "on"), ("Off", "off")],
                    &mut self.settings.animations,
                ),
            ] {
                g.row(name, about, |ui| {
                    let mut at = words.iter().position(|w| w.1 == value).unwrap_or(0);
                    if pick(ui, name, &words.map(|w| w.0), &mut at) {
                        *value = words[at].1.into();
                        save = true;
                    }
                });
            }
        });
        self.look.unsaved |= save;
        // Once, when the hand lets go, and not for every step on the way.
        if self.look.unsaved && !ui.input(|i| i.pointer.any_down()) {
            self.look.unsaved = false;
            self.save();
        }
    }

    /// A small screen with a small bar to put somewhere. Returns whether to write it down.
    fn place_of_the_bar(&mut self, ui: &mut Ui) -> bool {
        let mut save = false;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 22.0;
            save = self.small_screen(ui);
            let room = vec2(ui.available_width(), 0.0);
            ui.allocate_ui_with_layout(room, Layout::top_down(Align::LEFT), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.add_space(4.0);
                ui::body(
                    ui,
                    "Drag the small bar. Or take hold of the real one whenever it is on the \
                     screen, also while it works, and put it where you like.",
                );
                ui::small(ui, "It comes up on the screen you are working on.");
                let usual = toca_config::Settings::default();
                let moved =
                    (self.settings.bar_x, self.settings.bar_y) != (usual.bar_x, usual.bar_y);
                if moved && button(ui, "Back to the top", Kind::Plain) {
                    (self.settings.bar_x, self.settings.bar_y) = (usual.bar_x, usual.bar_y);
                    self.show_place(Talk::Text);
                    save = true;
                }
            });
        });
        save
    }

    fn small_screen(&mut self, ui: &mut Ui) -> bool {
        const WIDE: f32 = 288.0;
        const BAR: egui::Vec2 = vec2(56.0, 13.0);
        const EDGE: f32 = 9.0;
        let area = self.screen.area;
        let tall = (WIDE * area.h as f32 / area.w.max(1) as f32).clamp(120.0, 240.0);
        let (rect, r) = ui.allocate_exact_size(vec2(WIDE, tall), Sense::click_and_drag());
        let free = rect.shrink(EDGE).size() - BAR;
        let mut at = (self.settings.bar_x, self.settings.bar_y);
        r.widget_info(|| {
            let words = format!(
                "Place of the bar: {:.0} percent from the left, {:.0} percent from the top",
                at.0 * 100.0,
                at.1 * 100.0
            );
            egui::WidgetInfo::labeled(egui::Role::Image, true, words)
        });

        let mut new = None;
        if let Some(p) = r.interact_pointer_pos() {
            let to = (p - rect.min - vec2(EDGE, EDGE) - BAR / 2.0) / free;
            let caught = |v: f32| match v.clamp(0.0, 1.0) {
                v if v < MAGNET => 0.0,
                v if v > 1.0 - MAGNET => 1.0,
                v if (v - 0.5).abs() < MAGNET => 0.5,
                v => v,
            };
            new = Some((caught(to.x), caught(to.y)));
        } else if r.has_focus() {
            let step = ui::arrows(ui, &r);
            if step != egui::Vec2::ZERO {
                let on =
                    |v: f32, by: f32| ((v + by * 0.05).clamp(0.0, 1.0) * 100.0).round() / 100.0;
                new = Some((on(at.0, step.x), on(at.1, step.y)));
            }
        }
        if let Some(to) = new.filter(|to| *to != at) {
            at = to;
            (self.settings.bar_x, self.settings.bar_y) = to;
            self.show_place(Talk::Text);
        }

        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(10),
            c().window,
            Stroke::new(1.0, c().line),
            StrokeKind::Inside,
        );
        // Something to work in, so the picture reads as a screen.
        let sheet = Rect::from_center_size(rect.center(), rect.size() * vec2(0.56, 0.52));
        p.rect(
            sheet,
            CornerRadius::same(6),
            c().card,
            Stroke::new(1.0, c().line),
            StrokeKind::Inside,
        );
        for (i, part) in [0.62f32, 0.80, 0.44].into_iter().enumerate() {
            let line = Rect::from_min_size(
                sheet.min + vec2(14.0, 16.0 + 13.0 * i as f32),
                vec2((sheet.width() - 28.0) * part, 4.0),
            );
            p.rect_filled(line, CornerRadius::same(2), c().fill);
        }
        // In the hand it is where the hand is; from the keys or the button it glides.
        let ctx = ui.ctx().clone();
        let length = if r.dragged() || still() { 0.0 } else { 0.22 };
        let x = ctx.animate_value_with_time(r.id.with("x"), at.0, length);
        let y = ctx.animate_value_with_time(r.id.with("y"), at.1, length);
        let held = ctx.animate_bool_with_time(r.id.with("held"), r.dragged(), 0.12);
        let corner = rect.min + vec2(EDGE, EDGE) + free * vec2(x, y);
        let small = Rect::from_min_size(corner, BAR).expand(held);
        let tint = self.glow(Talk::Text);
        let p = ui.painter();
        for (far, strong) in [(5.0, 0.10), (3.0, 0.16), (1.2, 0.30)] {
            p.rect_filled(
                small.expand(far),
                CornerRadius::same((small.height() / 2.0 + far) as u8),
                colour(tint.0[1]).gamma_multiply(strong),
            );
        }
        p.rect_filled(
            small,
            CornerRadius::same((small.height() / 2.0) as u8),
            Color32::BLACK,
        );
        for (i, tall) in [3.0f32, 5.5, 7.0, 5.5, 3.0].into_iter().enumerate() {
            let at = small.center() + vec2((i as f32 - 2.0) * 3.2, 0.0);
            p.rect_filled(
                Rect::from_center_size(at, vec2(1.6, tall)),
                CornerRadius::same(1),
                Color32::WHITE,
            );
        }
        if r.has_focus() {
            p.rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(12),
                Stroke::new(2.0, c().soft),
                StrokeKind::Outside,
            );
        }
        let over = r.hovered() || r.dragged();
        if over {
            ui.ctx().set_cursor_icon(if r.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        r.drag_stopped() || (new.is_some() && !r.dragged())
    }

    /// The colours for one of the two keys. Returns whether another one was picked.
    fn light_of(&mut self, ui: &mut Ui, talk: Talk) -> bool {
        let at = talk as usize;
        let tint = self.glow(talk);
        self.sample(ui, talk, tint);
        let word = match talk {
            Talk::Text => &mut self.settings.text_glow,
            Talk::Action => &mut self.settings.action_glow,
        };
        let known = TINTS.iter().find(|(w, ..)| w == word);
        let mut new: Option<String> = None;
        ui.push_id(("light", at), |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                for (w, name, t) in &TINTS {
                    if ui::swatch(ui, name, t.0.map(colour), w == word) {
                        new = Some((*w).to_string());
                        self.look.mixing[at] = false;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let own = known.is_none();
                    let kind = if own { Kind::Main } else { Kind::Plain };
                    if button(ui, "Your own", kind) {
                        self.look.mixing[at] = !self.look.mixing[at] || !own;
                        if !own {
                            // From where it is, so nothing jumps.
                            let hue = |c| rainbow(place_of(c));
                            new = Some(Tint::word(hue(tint.0[0]), hue(tint.0[1])));
                        }
                    }
                });
            });
            if self.look.mixing[at] && known.is_none() {
                let (mut a, mut b) = (place_of(tint.0[0]), place_of(tint.0[1]));
                ui.add_space(4.0);
                let shown = |t: f32| {
                    let Rgb(r, g, b) = rainbow(t);
                    Color32::from_rgb(r, g, b)
                };
                let one = ui::rainbow(ui, "First colour", &mut a, shown);
                let two = ui::rainbow(ui, "Second colour", &mut b, shown);
                if one || two {
                    new = Some(Tint::word(rainbow(a), rainbow(b)));
                }
            }
        });
        let Some(to) = new.filter(|to| to != word) else {
            return false;
        };
        *word = to;
        true
    }

    /// The bar as it looks in this light. It speaks for a moment when the light changes and
    /// whenever the pointer is over it.
    fn sample(&mut self, ui: &mut Ui, talk: Talk, tint: Tint) {
        const TALL: f32 = 112.0;
        let now = self.now();
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), TALL), Sense::hover());
        // Dark in the light window too: that is where a light shows its colours.
        let ground = if c().ink.r() > 128 {
            c().window
        } else {
            c().ink
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), ground);
        let s = &mut self.look.samples[talk as usize];
        if s.tint != Some(tint) || r.hovered() {
            // The first time too: the page has just been opened.
            s.tint = Some(tint);
            s.until = now + SPEAKS;
        }
        let words = match talk {
            Talk::Text => "See you on Friday at seven",
            Talk::Action => "Open my calendar",
        };
        let view = View::Listen {
            stage: Stage::Listening,
            words: words.into(),
            empty: String::new(),
            tag: "",
            hands_free: false,
        };
        let scale = ui.pixels_per_point();
        let speaks = now < s.until;
        if speaks || now < s.until + 1.0 || s.picture.is_none() {
            if s.view.as_ref() != Some(&view) {
                s.motion.observe(now, s.view.as_ref(), &view);
                s.view = Some(view.clone());
            }
            let voice = if speaks && !still() {
                pretend(now)
            } else {
                [0.0; 5]
            };
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            s.motion
                .tick(now, dt, &view, tint, voice, (false, !still()));
            let shown = bar::render(
                &view,
                &s.motion,
                scale,
                Pointer::default(),
                &Stand::default(),
            );
            if let Some(f) = shown {
                s.picture = Some(picture(ui, "sample", &f.pixmap));
            }
            ui.ctx().request_repaint();
        }
        let Some(p) = &s.picture else { return };
        // The bar hangs from the top middle of its picture.
        let size = p.resolution_vec2() / scale;
        let (_, line) = s.motion.size();
        let left = rect.center().x - size.x / 2.0;
        let top = rect.center().y - bar::PAD.1 - line / 2.0 - 2.0;
        let place = Rect::from_min_size(egui::pos2(left, top), size);
        let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let inside = child(ui, rect, Layout::top_down(Align::LEFT));
        inside
            .painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .image(p.id(), place, whole, Color32::WHITE);
    }

    /// The samples speak again when the page is opened.
    pub(super) fn wake_samples(&mut self) {
        self.look = Look::default();
    }
}
