//! The window: a list on the left, one page at a time on the right, or the welcome. It has no
//! frame of Windows' own; the empty top of it moves it.

use egui::{Align, CornerRadius, Id, Key, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use toca_overlay::tint::RED;
use toca_overlay::{Pixmap, Rgb, Tint, mark};

use super::TocaApp;
use super::pages::Page;
use crate::style::{c, strong};
use crate::tray;
use crate::ui::{self, arrival, child, side_item, sign};
use crate::win;

/// Logical pixels. On a low screen the window is less tall.
pub const SIZE: [f32; 2] = [880.0, 690.0];
const SIDE: f32 = 204.0;
/// The top of the window, where its buttons are.
const TOP: f32 = 46.0;
/// Left and right of what is on a page.
const EDGE: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Window {
    Pages,
    Welcome,
}

impl TocaApp {
    /// Opens the window where it was left.
    pub(super) fn open_window(&mut self) {
        if self.window.is_some() {
            return win::bring_to_front(self.hwnd);
        }
        self.window = Some(if self.settings.welcomed {
            Window::Pages
        } else {
            Window::Welcome
        });
        self.window_since = self.now();
        self.pages.load_history();
        self.refresh_claude();
        self.present_window();
    }

    pub(super) fn open_page(&mut self, page: Page) {
        self.go_to(page);
        if self.window == Some(Window::Welcome) {
            self.leave_welcome();
        } else {
            self.open_window();
        }
    }

    /// Puts the window on screen, in the middle.
    pub(super) fn present_window(&self) {
        win::place(
            self.hwnd,
            self.screen.work,
            self.window_size(self.screen.scale),
        );
        win::bring_to_front(self.hwnd);
    }

    /// The window's size in pixels, `scale` of them to a logical one.
    fn window_size(&self, scale: f32) -> (i32, i32) {
        let room = self.screen.work.h as f32 / self.screen.scale - 2.0 * 40.0;
        let px = |v: f32| (v * scale).round() as i32;
        (px(SIZE[0]), px(SIZE[1].min(room).max(420.0)))
    }

    pub(super) fn close_window(&mut self) {
        if self.window == Some(Window::Welcome) {
            self.settings.welcomed = true;
            self.save();
        }
        self.window = None;
        self.pages.leave();
        win::hide(self.hwnd);
        self.shortcuts.give_back_focus();
    }

    pub(super) fn window_ui(&mut self, ui: &mut Ui) {
        let Some(window) = self.window else { return };
        win::resize(self.hwnd, self.window_size(ui.pixels_per_point()));
        let all = ui.max_rect();
        let age = (self.now() - self.window_since) as f32;
        ui.multiply_opacity(arrival(ui, age));
        match window {
            Window::Pages => {
                let (side, page) = all.split_left_right_at_x(all.left() + SIDE);
                let p = ui.painter();
                p.rect_filled(side, CornerRadius::ZERO, c().side);
                p.vline(
                    side.right(),
                    side.y_range(),
                    egui::Stroke::new(1.0, c().line),
                );
                self.move_by(ui, all);
                self.side(ui, side);
                let page = page.with_min_y(page.top() + TOP - 8.0);
                self.page_ui(ui, page.shrink2(vec2(EDGE, 0.0)));
            }
            Window::Welcome => {
                self.move_by(ui, all);
                self.welcome_ui(ui, all.with_min_y(all.top() + TOP).shrink2(vec2(60.0, 0.0)));
            }
        }
        let close = self.buttons(ui, all);

        // Esc leaves a field first, then the window.
        let esc = ui.input(|i| i.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ui.ctx());
        let focused = ui.memory(|m| m.focused().is_some());
        let had_field = std::mem::replace(&mut self.had_field, focused);
        if esc && self.pages.recording.take().is_some() {
            return;
        }
        if close || (esc && !had_field && !self.voice.listening()) {
            self.close_window();
        }
    }

    /// The top of the window moves it.
    fn move_by(&self, ui: &mut Ui, all: Rect) {
        let top = all.with_max_y(all.top() + TOP);
        let r = ui.interact(top, Id::unique("window-top"), Sense::drag());
        if r.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    /// Its two buttons, where Windows has them. Returns whether it should close.
    fn buttons(&self, ui: &mut Ui, all: Rect) -> bool {
        let at = Rect::from_min_max(
            pos2(all.right() - 90.0, all.top() + 9.0),
            pos2(all.right() - 10.0, all.top() + 37.0),
        );
        let mut ui = child(ui, at, Layout::right_to_left(Align::Center));
        ui.spacing_mut().item_spacing.x = 4.0;
        let close = ui::icon_button(&mut ui, sign::CLOSE, "Close");
        if ui::icon_button(&mut ui, sign::SMALLER, "Minimize") {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        close
    }

    fn side(&mut self, ui: &mut Ui, rect: Rect) {
        let mut ui = child(
            ui,
            rect.shrink2(vec2(12.0, 0.0)),
            Layout::top_down(Align::LEFT),
        );
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(15.0);
        ui.horizontal(|ui| {
            ui.add_space(9.0);
            brand(ui, 20.0, RED);
            ui.add_space(-1.0);
            ui.label(RichText::new("Toca").font(strong(15.0)).color(c().ink));
        });
        ui.add_space(18.0);
        let mut to = None;
        for (i, page) in Page::ALL.into_iter().enumerate() {
            if i == Page::ABOVE_SETTINGS {
                ui.add_space(14.0);
            }
            if side_item(ui, page.sign(), page.name(), self.pages.page == page) {
                to = Some(page);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.add_space(12.0);
            if side_item(ui, sign::QUIT, "Quit Toca", false) {
                tray::QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        if let Some(page) = to {
            self.go_to(page);
        }
    }
}

/// Toca's mark, with this light in it.
pub fn brand(ui: &mut Ui, size: f32, tint: Tint) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::hover());
    let ink = c().ink;
    let px = (size * ui.pixels_per_point()).round().max(1.0) as u32;
    let id = Id::unique((
        "mark",
        px,
        ink.to_array(),
        tint.0.map(|c| c.map(f32::to_bits)),
    ));
    let kept = ui.data(|d| d.get_temp::<egui::TextureHandle>(id));
    let picture = kept.unwrap_or_else(|| {
        let mark = mark::picture(px, Rgb(ink.r(), ink.g(), ink.b()), tint);
        let t = picture(ui, "mark", &mark);
        ui.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter()
        .image(picture.id(), rect, whole, egui::Color32::WHITE);
}

/// Something that was drawn outside of the window, to show it there.
pub fn picture(ui: &Ui, name: &str, pm: &Pixmap) -> egui::TextureHandle {
    let size = [pm.width() as usize, pm.height() as usize];
    let image = egui::ColorImage::from_rgba_premultiplied(size, pm.data());
    ui.ctx()
        .load_texture(name, image, egui::TextureOptions::LINEAR)
}
