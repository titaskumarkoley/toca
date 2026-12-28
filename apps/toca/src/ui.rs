//! The parts the window is built from.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Label, Layout, Margin, Popup,
    Pos2, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    WidgetInfo, pos2, vec2,
};

use crate::style::{c, icons, strong, text, title};

/// Symbols of Windows' own icon font.
pub mod sign {
    pub const HOME: char = '\u{E80F}';
    pub const HISTORY: char = '\u{E81C}';
    pub const SETTINGS: char = '\u{E713}';
    pub const LOOK: char = '\u{E790}';
    pub const TYPE: char = '\u{E8D2}';
    pub const ACT: char = '\u{E8B0}';
    pub const ACCOUNT: char = '\u{E77B}';
    pub const PRIVACY: char = '\u{E72E}';
    pub const ABOUT: char = '\u{E946}';
    pub const CLOSE: char = '\u{E8BB}';
    pub const SMALLER: char = '\u{E921}';
    pub const COPY: char = '\u{E8C8}';
    pub const CHECK: char = '\u{E73E}';
    pub const DELETE: char = '\u{E74D}';
    pub const DOWN: char = '\u{E70D}';
    pub const QUIT: char = '\u{E7E8}';
}

static STILL: AtomicBool = AtomicBool::new(false);

/// Whether things keep still: no easing, no arrivals.
pub fn keep_still(on: bool) {
    STILL.store(on, Ordering::Relaxed);
}

pub fn still() -> bool {
    STILL.load(Ordering::Relaxed)
}

fn secs(s: f32) -> f32 {
    if still() { 0.0 } else { s }
}

/// Fast at first, then settling: how a spring without a bounce looks.
pub fn settle(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// How far something that began to arrive `age` seconds ago has come.
pub fn arrival(ui: &Ui, age: f32) -> f32 {
    let length = secs(0.28);
    if age >= length {
        return 1.0;
    }
    ui.ctx().request_repaint();
    settle(age / length)
}

/// `on` as a number that moves between 0 and 1.
fn eased(ui: &Ui, id: Id, on: bool, length: f32) -> f32 {
    settle(ui.ctx().animate_bool_with_time(id, on, secs(length)))
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// The name of a control for someone who hears the window.
fn named(r: &Response, role: Role, name: &str) {
    r.widget_info(|| WidgetInfo::labeled(role, true, name));
}

fn chosen(r: &Response, role: Role, on: bool, name: &str) {
    r.widget_info(|| WidgetInfo::selected(role, true, on, name));
}

/// Shows which control has the keyboard.
fn ring(ui: &Ui, r: &Response, rect: Rect, radius: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius + 2),
            Stroke::new(2.0, mix(c().ink, c().window, 0.35)),
            StrokeKind::Outside,
        );
    }
}

pub fn child(ui: &mut Ui, rect: Rect, layout: Layout) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
}

// ---------- words ----------

pub fn heading(ui: &mut Ui, words: &str) {
    ui.add(Label::new(
        RichText::new(words)
            .font(title(26.0))
            .extra_letter_spacing(-0.4)
            .color(c().ink),
    ));
}

/// The name of a group of rows.
pub fn caption(ui: &mut Ui, words: &str) {
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.add(Label::new(
            RichText::new(words).font(strong(13.0)).color(c().ink),
        ));
    });
    ui.add_space(1.0);
}

pub fn body(ui: &mut Ui, words: &str) {
    ui.add(Label::new(RichText::new(words).font(text(14.0)).color(c().soft)).wrap());
}

pub fn small(ui: &mut Ui, words: &str) {
    ui.add(Label::new(RichText::new(words).font(text(12.5)).color(c().soft)).wrap());
}

/// Something went wrong here.
pub fn trouble(ui: &mut Ui, words: &str) {
    ui.add(Label::new(RichText::new(words).font(text(12.5)).color(c().red)).wrap());
}

/// A state in a word, with a dot in its colour.
pub fn status(ui: &mut Ui, color: Color32, words: &str) {
    let g = ui
        .painter()
        .layout_no_wrap(words.to_string(), text(13.0), c().soft);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 20.0), Sense::hover());
    named(&r, Role::Label, words);
    let y = rect.center().y;
    let p = ui.painter();
    p.circle_filled(pos2(rect.left() + 3.5, y + 0.5), 3.5, color);
    p.galley(pos2(rect.left() + 14.0, y - g.size().y / 2.0), g, c().soft);
}

/// Things next to each other, in the middle. They are drawn once to find out how wide they are.
pub fn middle(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(("middle", name));
    let width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let used = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            ui.scope(add).response.rect.width()
        })
        .inner;
    if (used - width).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_discard("things of another width");
    }
}

// ---------- groups of rows ----------

const ROW: f32 = 52.0;
const AIR: f32 = 11.0;

/// Rows on one surface, with a hairline between them.
pub struct Rows<'a> {
    pub ui: &'a mut Ui,
    first: bool,
}

pub fn group(ui: &mut Ui, add: impl FnOnce(&mut Rows)) {
    Frame::new()
        .fill(c().card)
        .stroke(Stroke::new(1.0, c().line))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(&mut Rows { ui, first: true });
        });
}

impl Rows<'_> {
    fn line(&mut self) {
        if !std::mem::replace(&mut self.first, false) {
            let (rect, _) = self
                .ui
                .allocate_exact_size(vec2(self.ui.available_width(), 1.0), Sense::hover());
            self.ui.painter().rect_filled(
                Rect::from_min_max(rect.min, pos2(rect.right() + 16.0, rect.bottom())),
                CornerRadius::ZERO,
                c().line,
            );
        }
    }

    /// Words on the left, what they are about on the right.
    pub fn row(&mut self, name: &str, about: &str, control: impl FnOnce(&mut Ui)) {
        self.line();
        let ui = &mut *self.ui;
        let id = ui.scope_id().with(("row", name));
        // The control says how large it is once it is drawn: the first time, the row is laid
        // out twice.
        let size: Vec2 = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let width = ui.available_width();
        let words = width - if size.x > 0.0 { size.x + 24.0 } else { 0.0 };
        let tall = |ui: &Ui, s: &str, font| {
            ui.painter()
                .layout(s.to_string(), font, Color32::PLACEHOLDER, words)
                .size()
                .y
        };
        let mut text_h = tall(ui, name, text(14.0));
        if !about.is_empty() {
            text_h += 2.0 + tall(ui, about, text(12.5));
        }
        let h = (text_h.max(size.y) + 2.0 * AIR).max(ROW);
        let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let middle = |h: f32| rect.center().y - h / 2.0;
        let mut left = child(
            ui,
            Rect::from_min_size(pos2(rect.left(), middle(text_h)), vec2(words, text_h)),
            Layout::top_down(Align::LEFT),
        );
        left.spacing_mut().item_spacing.y = 2.0;
        left.add(Label::new(RichText::new(name).font(text(14.0)).color(c().ink)).wrap());
        if !about.is_empty() {
            small(&mut left, about);
        }
        let mut right = child(
            ui,
            Rect::from_min_size(
                pos2(rect.left(), middle(size.y)),
                vec2(width, size.y.max(1.0)),
            ),
            Layout::right_to_left(Align::Center),
        );
        control(&mut right);
        let used = right.min_rect().size();
        if (used - size).abs().max_elem() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("a control of another size");
        }
    }

    /// A row that is on or off. Returns whether that changed.
    pub fn toggle(&mut self, name: &str, about: &str, on: &mut bool) -> bool {
        let before = *on;
        self.row(name, about, |ui| switch(ui, name, on));
        *on != before
    }

    /// A row with whatever goes in it.
    pub fn free(&mut self, add: impl FnOnce(&mut Ui)) {
        self.line();
        self.ui.add_space(AIR + 1.0);
        self.ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            add(ui);
        });
        self.ui.add_space(AIR + 1.0);
    }
}

// ---------- controls ----------

fn switch(ui: &mut Ui, name: &str, on: &mut bool) {
    let (rect, mut r) = ui.allocate_exact_size(vec2(40.0, 24.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    chosen(&r, Role::Switch, *on, name);
    let t = eased(ui, r.id, *on, 0.2);
    let held = eased(ui, r.id.with("held"), r.is_pointer_button_down_on(), 0.12);
    let track = mix(c().over, c().ink, t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(12), track);
    // The knob gets a little wider while it is held, towards where it will go.
    let stretch = 4.0 * held;
    let left = rect.left() + 3.0 + t * (rect.width() - 24.0 - stretch);
    let knob = Rect::from_min_size(pos2(left, rect.top() + 3.0), vec2(18.0 + stretch, 18.0));
    let rest = if c().ink.r() > 128 { c().ink } else { c().card };
    p.rect_filled(knob, CornerRadius::same(9), mix(rest, c().window, t));
    ring(ui, &r, rect, 12);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one thing to do here.
    Main,
    Plain,
    /// Only its words, until the pointer is over it.
    Quiet,
    /// It cannot be undone.
    Danger,
}

pub fn button(ui: &mut Ui, words: &str, kind: Kind) -> bool {
    press(ui, words, kind, 30.0, 0.0).clicked()
}

/// The same, larger: the way on in the welcome.
pub fn big_button(ui: &mut Ui, words: &str, kind: Kind) -> bool {
    press(ui, words, kind, 38.0, 128.0).clicked()
}

fn press(ui: &mut Ui, words: &str, kind: Kind, height: f32, least: f32) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(words.to_string(), strong(13.0), Color32::PLACEHOLDER);
    let pad = if kind == Kind::Quiet { 10.0 } else { 14.0 };
    let size = vec2((g.size().x + 2.0 * pad).max(least), height);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    named(&r, Role::Button, words);
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.12);
    let held = eased(ui, r.id.with("held"), r.is_pointer_button_down_on(), 0.08);
    let (rest, lit, ink) = match kind {
        Kind::Main => (c().ink, mix(c().ink, c().window, 0.12), c().window),
        Kind::Plain => (c().fill, c().over, c().ink),
        Kind::Quiet => (Color32::TRANSPARENT, c().fill, c().ink),
        Kind::Danger => (c().fill, c().over, c().red),
    };
    let shown = rect.shrink2(vec2(rect.width() * 0.015, 0.8) * held);
    let radius = (height * 0.28) as u8;
    let p = ui.painter();
    p.rect_filled(shown, CornerRadius::same(radius), mix(rest, lit, over));
    p.galley_with_override_text_color(rect.center() - g.size() / 2.0, g, ink);
    ring(ui, &r, rect, radius);
    r
}

/// A button that is only a symbol. `name` says what it does.
pub fn icon_button(ui: &mut Ui, sign: char, name: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    named(&r, Role::Button, name);
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.12);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(7), c().fill.gamma_multiply(over));
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        sign,
        icons(13.0),
        mix(c().soft, c().ink, over),
    );
    ring(ui, &r, rect, 7);
    r.on_hover_text(name).clicked()
}

/// A few choices side by side. Returns whether another one was picked.
pub fn pick(ui: &mut Ui, name: &str, choices: &[&str], at: &mut usize) -> bool {
    let id = ui.scope_id().with(("pick", name));
    let pad = 14.0;
    let widths: Vec<f32> = choices
        .iter()
        .map(|w| {
            let g = ui
                .painter()
                .layout_no_wrap(w.to_string(), strong(12.5), Color32::PLACEHOLDER);
            g.size().x + 2.0 * pad
        })
        .collect();
    let size = vec2(widths.iter().sum::<f32>() + 4.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(9), c().fill);
    let left = |i: usize| rect.left() + 2.0 + widths[..i].iter().sum::<f32>();
    let ctx = ui.ctx().clone();
    let x = ctx.animate_value_with_time(id.with("x"), left(*at) - rect.left(), secs(0.18));
    let w = ctx.animate_value_with_time(id.with("w"), widths[*at], secs(0.18));
    let thumb = Rect::from_min_size(
        pos2(rect.left() + x, rect.top() + 2.0),
        vec2(w, rect.height() - 4.0),
    );
    let lit = if c().ink.r() > 128 {
        mix(c().over, c().ink, 0.14)
    } else {
        c().card
    };
    ui.painter().rect_filled(thumb, CornerRadius::same(7), lit);
    let mut changed = false;
    for (i, words) in choices.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(left(i), rect.top()), vec2(widths[i], rect.height()));
        let r = ui.interact(cell, id.with(i), Sense::click());
        chosen(&r, Role::RadioButton, i == *at, &format!("{name}: {words}"));
        if r.clicked() && i != *at {
            *at = i;
            changed = true;
        }
        let ink = if i == *at || r.hovered() {
            c().ink
        } else {
            c().soft
        };
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            words,
            strong(12.5),
            ink,
        );
        ring(ui, &r, cell.shrink(2.0), 7);
    }
    changed
}

/// One of many, from a menu. Returns the new one.
pub fn choose(ui: &mut Ui, name: &str, now: &str, choices: &[String]) -> Option<usize> {
    let most = 250.0;
    let mut shown = now.to_string();
    let layout = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_string(), text(13.0), Color32::PLACEHOLDER)
    };
    let mut g = layout(&shown);
    while g.size().x > most && shown.pop().is_some() {
        g = layout(&format!("{}…", shown.trim_end()));
    }
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 42.0, 30.0), Sense::click());
    named(&r, Role::ComboBox, &format!("{name}: {now}"));
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.12);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), mix(c().fill, c().over, over));
    p.galley_with_override_text_color(
        pos2(rect.left() + 13.0, rect.center().y - g.size().y / 2.0),
        g,
        c().ink,
    );
    p.text(
        pos2(rect.right() - 16.0, rect.center().y),
        Align2::CENTER_CENTER,
        sign::DOWN,
        icons(9.0),
        c().soft,
    );
    ring(ui, &r, rect, 8);
    let mut picked = None;
    Popup::menu(&r)
        .gap(6.0)
        .frame(
            Frame::new()
                .fill(mix(c().card, c().over, 0.35))
                .stroke(Stroke::new(1.0, c().line))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(5)),
        )
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = choices
                .iter()
                .map(|w| {
                    ui.painter()
                        .layout_no_wrap(w.clone(), text(13.0), Color32::PLACEHOLDER)
                        .size()
                        .x
                })
                .fold(rect.width() - 10.0, f32::max)
                + 44.0;
            for (i, words) in choices.iter().enumerate() {
                let (line, r) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
                chosen(&r, Role::Button, words == now, words);
                if r.hovered() || r.has_focus() {
                    ui.painter()
                        .rect_filled(line, CornerRadius::same(6), c().over);
                }
                let p = ui.painter();
                p.text(
                    pos2(line.left() + 10.0, line.center().y),
                    Align2::LEFT_CENTER,
                    words,
                    text(13.0),
                    c().ink,
                );
                if words == now {
                    p.text(
                        pos2(line.right() - 15.0, line.center().y),
                        Align2::CENTER_CENTER,
                        sign::CHECK,
                        icons(12.0),
                        c().ink,
                    );
                }
                if r.clicked() {
                    picked = Some(i);
                    ui.close();
                }
            }
        });
    picked
}

/// A line to write in. Returns whether Enter was pressed in it.
pub fn field(ui: &mut Ui, name: &str, words: &mut String, hint: &str, hide: bool) -> bool {
    let edit = egui::TextEdit::singleline(words).password(hide);
    let r = write_in(ui, name, edit, hint);
    r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// A few lines to write in.
pub fn area(ui: &mut Ui, name: &str, words: &mut String, hint: &str) {
    let edit = egui::TextEdit::multiline(words).desired_rows(2);
    write_in(ui, name, edit, hint);
}

fn write_in(ui: &mut Ui, name: &str, edit: egui::TextEdit<'_>, hint: &str) -> Response {
    let width = ui.available_width();
    let back = ui.painter().add(Shape::Noop);
    let r = ui.add(
        edit.id(ui.scope_id().with(("field", name)))
            .font(text(13.5))
            .hint_text(RichText::new(hint).font(text(13.5)).color(c().faint))
            .desired_width(width)
            .frame(Frame::new().inner_margin(Margin::symmetric(11, 7))),
    );
    let on = eased(ui, r.id.with("on"), r.has_focus(), 0.12);
    ui.painter().set(
        back,
        egui::epaint::RectShape::new(
            r.rect,
            CornerRadius::same(8),
            c().window,
            Stroke::new(1.0 + 0.5 * on, mix(c().line, c().soft, on)),
            StrokeKind::Inside,
        ),
    );
    r
}

/// A round sample of colours that flow into each other from the top left. Returns whether it was
/// picked.
pub fn swatch(ui: &mut Ui, name: &str, colours: [Color32; 3], on: bool) -> bool {
    const SIZE: f32 = 30.0;
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
    chosen(&r, Role::RadioButton, on, name);
    let on = eased(ui, r.id.with("on"), on, 0.18);
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.12);
    let middle = rect.center();
    let radius = SIZE / 2.0 - 1.0 - 3.5 * on + 0.8 * over * (1.0 - on);
    disc(ui, middle, radius, colours);
    ui.painter().circle_stroke(
        middle,
        SIZE / 2.0 - 1.0,
        Stroke::new(1.6 * on, c().ink.gamma_multiply(on)),
    );
    if r.has_focus() {
        ui.painter()
            .circle_stroke(middle, SIZE / 2.0 + 2.0, Stroke::new(2.0, c().soft));
    }
    r.on_hover_text(name).clicked()
}

/// A disc in these colours. With none of them it is a crossed-out ring: no light at all.
fn disc(ui: &Ui, middle: Pos2, radius: f32, [a, b, last]: [Color32; 3]) {
    let p = ui.painter();
    if a == Color32::BLACK {
        let pen = Stroke::new(1.4, c().faint);
        p.circle_stroke(middle, radius - 0.7, pen);
        let half = Vec2::angled(-std::f32::consts::FRAC_PI_4) * (radius - 0.7);
        p.line_segment([middle - half, middle + half], pen);
        return;
    }
    let colour = |at: Vec2| {
        let t = (0.5 + (at.x + at.y) / (2.0 * std::f32::consts::SQRT_2 * radius)).clamp(0.0, 1.0);
        if t < 0.5 {
            mix(a, b, t * 2.0)
        } else {
            mix(b, last, t * 2.0 - 1.0)
        }
    };
    // Rings of a fan, and a last one that fades: the edge is smooth.
    const AROUND: u32 = 48;
    let soft = 0.5 / ui.pixels_per_point();
    let rings = [0.0, radius * 0.5, radius - soft, radius + soft];
    let mut mesh = egui::Mesh::default();
    for (i, far) in rings.into_iter().enumerate() {
        for step in 0..AROUND {
            let angle = step as f32 / AROUND as f32 * std::f32::consts::TAU;
            let at = Vec2::angled(angle) * far;
            let ink = if i == 3 {
                Color32::TRANSPARENT
            } else {
                colour(at)
            };
            mesh.colored_vertex(middle + at, ink);
        }
    }
    for ring in 0..3 {
        for step in 0..AROUND {
            let next = (step + 1) % AROUND;
            let (from, to) = (ring * AROUND, (ring + 1) * AROUND);
            mesh.add_triangle(from + step, to + step, to + next);
            mesh.add_triangle(from + step, to + next, from + next);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// One colour out of the rainbow, `at` from 0 to 1. Returns whether it changed.
pub fn rainbow(ui: &mut Ui, name: &str, at: &mut f32, colour: impl Fn(f32) -> Color32) -> bool {
    let (rect, r) =
        ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::slider(true, f64::from(*at), name));
    let line = Rect::from_center_size(rect.center(), vec2(rect.width() - 16.0, 8.0));
    let mut changed = false;
    if let Some(p) = r.interact_pointer_pos() {
        *at = ((p.x - line.left()) / line.width()).clamp(0.0, 1.0);
        changed = true;
    }
    if r.has_focus() {
        let step = arrows(ui, &r).x;
        if step != 0.0 {
            *at = (*at + step * 0.02).clamp(0.0, 1.0);
            changed = true;
        }
    }
    const PARTS: usize = 36;
    let mut mesh = egui::Mesh::default();
    for i in 0..=PARTS {
        let t = i as f32 / PARTS as f32;
        let x = line.left() + t * line.width();
        mesh.colored_vertex(pos2(x, line.top()), colour(t));
        mesh.colored_vertex(pos2(x, line.bottom()), colour(t));
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    let p = ui.painter();
    for (x, t) in [(line.left(), 0.0), (line.right(), 1.0)] {
        p.circle_filled(pos2(x, line.center().y), 4.0, colour(t));
    }
    p.add(Shape::mesh(mesh));
    let knob = pos2(line.left() + *at * line.width(), line.center().y);
    let held = eased(ui, r.id.with("held"), r.dragged() || r.has_focus(), 0.12);
    let p = ui.painter();
    p.circle_filled(knob, 9.0 + held, Color32::WHITE);
    p.circle_stroke(
        knob,
        9.0 + held,
        Stroke::new(1.0, Color32::from_black_alpha(50)),
    );
    p.circle_filled(knob, 6.0 + held, colour(*at));
    changed
}

/// The arrow keys pressed on a control that has the keyboard, as steps to the right and down.
pub fn arrows(ui: &Ui, r: &Response) -> Vec2 {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            r.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    ui.input(|i| {
        let n = |k| i.num_presses(k) as f32;
        vec2(
            n(Key::ArrowRight) - n(Key::ArrowLeft),
            n(Key::ArrowDown) - n(Key::ArrowUp),
        )
    })
}

/// The keys of a shortcut, as they are on the keyboard.
pub fn caps(ui: &mut Ui, keys: &[String], size: f32) {
    let on_the_right = ui.layout().prefer_right_to_left();
    ui.spacing_mut().item_spacing.x = 4.0;
    let mut draw = |key: &String| {
        let g = ui
            .painter()
            .layout_no_wrap(key.clone(), strong(size), c().ink);
        let h = size * 2.0;
        let (rect, _) =
            ui.allocate_exact_size(vec2((g.size().x + size * 1.3).max(h), h), Sense::hover());
        let radius = CornerRadius::same((size * 0.5) as u8);
        let p = ui.painter();
        // The side of the key, then its top.
        p.rect_filled(rect, radius, mix(c().over, c().ink, 0.10));
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 2.0));
        p.rect_filled(top.shrink2(vec2(1.0, 0.0)), radius, c().fill);
        p.galley(top.center() - g.size() / 2.0, g, c().ink);
    };
    if on_the_right {
        keys.iter().rev().for_each(&mut draw);
    } else {
        keys.iter().for_each(&mut draw);
    }
}

/// A small line whose last words lead somewhere.
pub fn link(ui: &mut Ui, before: &str, words: &str) -> bool {
    let part = |color, underline| TextFormat {
        font_id: text(12.5),
        color,
        underline,
        ..TextFormat::default()
    };
    let mut line = LayoutJob::default();
    line.append(before, 0.0, part(c().soft, Stroke::NONE));
    line.append(words, 0.0, part(c().ink, Stroke::new(1.0, c().soft)));
    let g = ui.painter().layout_job(line);
    let (rect, r) = ui.allocate_exact_size(g.size() + vec2(12.0, 8.0), Sense::click());
    named(&r, Role::Link, words);
    let at = rect.center() - g.size() / 2.0;
    ui.painter().galley(at, g, c().soft);
    ring(ui, &r, rect, 6);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A word that can be taken away. Returns whether it was.
pub fn chip(ui: &mut Ui, words: &str) -> bool {
    let g = ui
        .painter()
        .layout_no_wrap(words.to_string(), text(13.0), c().ink);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 38.0, 28.0), Sense::click());
    named(&r, Role::Button, &format!("Remove {words}"));
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.12);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(14), mix(c().fill, c().over, over));
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        c().ink,
    );
    p.text(
        pos2(rect.right() - 15.0, rect.center().y),
        Align2::CENTER_CENTER,
        sign::CLOSE,
        icons(8.0),
        mix(c().soft, c().ink, over),
    );
    ring(ui, &r, rect, 14);
    r.clicked()
}

/// How much of something is done, 0 to 1.
pub fn progress(ui: &mut Ui, done: f32) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    r.widget_info(|| {
        let percent = format!("{:.0} percent", done * 100.0);
        WidgetInfo::labeled(Role::ProgressIndicator, true, percent)
    });
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(2), c().fill);
    let full = Rect::from_min_size(rect.min, vec2(rect.width() * done.clamp(0.0, 1.0), 4.0));
    p.rect_filled(full, CornerRadius::same(2), c().ink);
}

/// Something is being found out.
pub fn wait(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    let p = ui.painter();
    p.circle_stroke(rect.center(), 6.5, Stroke::new(1.8, c().over));
    let turn = if still() {
        0.0
    } else {
        ui.ctx().request_repaint();
        ui.input(|i| i.time * 5.2 % std::f64::consts::TAU) as f32
    };
    let arc: Vec<Pos2> = (0..=14)
        .map(|i| rect.center() + 6.5 * Vec2::angled(turn + i as f32 * 0.11))
        .collect();
    p.add(Shape::line(arc, Stroke::new(1.8, c().ink)));
}

/// A line of the list on the left.
pub fn side_item(ui: &mut Ui, sign: char, words: &str, active: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    chosen(&r, Role::Tab, active, words);
    let on = eased(ui, r.id.with("on"), active, 0.14);
    let over = eased(ui, r.id.with("over"), r.hovered(), 0.10);
    let p = ui.painter();
    let lit = c().ink.gamma_multiply((0.09 * on).max(0.045 * over));
    p.rect_filled(rect, CornerRadius::same(8), lit);
    let ink = mix(c().soft, c().ink, on.max(over));
    p.text(
        pos2(rect.left() + 20.0, rect.center().y),
        Align2::CENTER_CENTER,
        sign,
        icons(15.0),
        ink,
    );
    p.text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        words,
        if active { strong(13.5) } else { text(13.5) },
        ink,
    );
    ring(ui, &r, rect, 8);
    r.on_hover_cursor(CursorIcon::Default).clicked()
}

/// "Just now", "4 min ago", "3 h ago", "Yesterday", "5 days ago".
pub fn ago(ms: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let min = (now - ms).max(0) / 60_000;
    match min {
        0 => "Just now".into(),
        1..=59 => format!("{min} min ago"),
        60..=1439 => format!("{} h ago", min / 60),
        1440..=2879 => "Yesterday".into(),
        _ => format!("{} days ago", min / 1440),
    }
}
