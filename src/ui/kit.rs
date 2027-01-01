//! Shared UI components.
use super::{App, theme::*};
use crate::model::{Art, Track};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use egui::epaint::RectShape;

pub const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1.0, 1.0),
};

impl App {
    pub fn icon_button(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        icon: Icon,
        center: Pos2,
        size: f32,
        color: Color32,
        label: &str,
    ) -> Response {
        let rect = Rect::from_center_size(center, Vec2::splat((size + 12.0).max(28.0)));
        let response = ui
            .interact(rect, ui.scope_id().with(id), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
        let press = ui.ctx().animate_bool_with_time(
            response.id.with("p"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        if hover > 0.0 {
            ui.painter()
                .circle_filled(center, rect.width() / 2.0, overlay(0.11 * hover));
        }
        self.icons.paint(
            ui.painter(),
            icon,
            center,
            size * (1.0 - 0.08 * press),
            mix_colors(color, fg(), hover * 0.7),
        );
        response
    }

    pub fn round_button(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        icon: Icon,
        center: Pos2,
        radius: f32,
        fill: Color32,
        label: &str,
    ) -> Response {
        let rect = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        let response = ui
            .interact(rect, ui.scope_id().with(id), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
        ui.painter()
            .circle_filled(center, radius, mix_colors(fill, fg(), hover * 0.12));
        self.icons
            .paint(ui.painter(), icon, center, radius * 1.05, fg());
        response
    }

    /// A round one only has room for the icon.
    pub fn pill(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        rect: Rect,
        icon: Option<Icon>,
        text: &str,
        strong: bool,
    ) -> Response {
        let response = ui
            .interact(rect, ui.scope_id().with(id), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
        let press = ui.ctx().animate_bool_with_time(
            response.id.with("p"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        let rect = rect.shrink(press);
        let (fill, ink) = if strong {
            (mix_colors(fg(), dim(), hover * 0.35), bg())
        } else {
            (mix_colors(overlay(0.08), overlay(0.17), hover), fg())
        };
        ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
        if let Some(icon) = icon
            && rect.width() < rect.height() + 1.0
        {
            self.icons
                .paint(ui.painter(), icon, rect.center(), 16.0, ink);
            return response.on_hover_text(text);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), semibold(14.5), ink);
        let gap = if icon.is_some() { 22.0 } else { 0.0 };
        let text_width = galley.size().x + gap;
        let left = rect.center().x - text_width / 2.0;
        let mut room = 1.0;
        if let Some(icon) = icon {
            // On its way to a round one, the text fades and the icon goes to the middle.
            room = egui::remap_clamp(
                rect.width(),
                rect.height()..=rect.height().max(text_width + 12.0) + 1.0,
                0.0..=1.0,
            );
            self.icons.paint(
                ui.painter(),
                icon,
                pos2(
                    egui::lerp(rect.center().x..=left + 7.0, room),
                    rect.center().y,
                ),
                14.0,
                ink,
            );
        }
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .galley_with_override_text_color(
                pos2(left + gap, rect.center().y - galley.size().y / 2.0),
                galley,
                fade(ink, room),
            );
        response
    }

    /// Returns the newly selected index.
    pub fn segmented_control(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        rect: Rect,
        names: &[&str],
        picked: usize,
    ) -> Option<usize> {
        let id = ui.scope_id().with(id);
        ui.painter()
            .rect_filled(rect, rect.height() / 2.0, card_fill());
        let width = rect.width() / names.len() as f32;
        let font = medium(if width < 70.0 { 11.0 } else { 13.0 });
        let slot = |i: f32| {
            Rect::from_min_size(rect.min + vec2(i * width, 0.0), vec2(width, rect.height()))
                .shrink(3.0)
        };
        let at = ui.ctx().animate_value_with_time(id, picked as f32, 0.16);
        ui.painter()
            .rect_filled(slot(at), slot(at).height() / 2.0, selected());
        let mut choice = None;
        for (i, name) in names.iter().enumerate() {
            let response = ui
                .interact(slot(i as f32), id.with(i), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == picked, *name)
            });
            let color = if i == picked || response.hovered() {
                fg()
            } else {
                dim()
            };
            text_line(
                ui,
                slot(i as f32).center(),
                Align2::CENTER_CENTER,
                width - 4.0,
                name,
                font.clone(),
                color,
            );
            if response.clicked() && i != picked {
                choice = Some(i);
            }
        }
        choice
    }

    pub fn toggle(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        center: Pos2,
        on: bool,
        label: &str,
    ) -> bool {
        let rect = Rect::from_center_size(center, vec2(38.0, 22.0));
        let response = ui
            .interact(rect, ui.scope_id().with(id), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
        let t = ui.ctx().animate_bool_with_time(response.id, on, 0.15);
        ui.painter()
            .rect_filled(rect, 11.0, mix_colors(track(), fg(), t));
        ui.painter().circle_filled(
            pos2(
                egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t),
                center.y,
            ),
            8.5,
            mix_colors(fg(), bg(), t),
        );
        response.clicked()
    }

    /// Returns the value while dragging, and whether the pointer was released.
    pub fn slider(
        &mut self,
        ui: &mut Ui,
        id: impl std::hash::Hash + std::fmt::Debug,
        rect: Rect,
        value: f32,
        label: &str,
    ) -> Option<(f32, bool)> {
        let hit = rect.expand2(vec2(4.0, 9.0));
        let response = ui
            .interact(hit, ui.scope_id().with(id), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::slider(true, value as f64, label));
        let held = response.dragged() || response.is_pointer_button_down_on();
        let at = response
            .interact_pointer_pos()
            .map(|p| ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
        let shown = if held { at.unwrap_or(value) } else { value };
        let grow = ui.ctx().animate_bool_with_time(
            response.id.with("g"),
            response.hovered() || held,
            0.12,
        );
        let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0 + 4.0 * grow));
        let radius = bar.height() / 2.0;
        ui.painter().rect_filled(bar, radius, overlay(0.22));
        let fill = Rect::from_min_max(
            bar.min,
            pos2(
                bar.left() + (bar.width() * shown).max(bar.height()),
                bar.bottom(),
            ),
        );
        if shown > 0.001 {
            ui.painter().rect_filled(fill, radius, overlay(0.92));
        }
        let done = response.drag_stopped() || response.clicked();
        (held || done).then_some(())?;
        Some((at.unwrap_or(shown), done))
    }

    /// The large cover, or a smaller one that has loaded already while the large one is on its way.
    pub fn sharpest_cover<'a>(&mut self, art: &'a Art) -> &'a str {
        if self.covers.get(&art.large).is_some() {
            return &art.large;
        }
        let smaller = [&art.medium, &art.small];
        let ready = smaller.into_iter().find(|url| self.covers.is_ready(url));
        ready.unwrap_or(&art.large)
    }

    pub fn cover(&mut self, ui: &Ui, rect: Rect, url: &str, radius: f32) {
        ui.painter().rect_filled(rect, radius, card_fill());
        match self.covers.get(url) {
            Some(cover) => {
                let t = ui.ctx().animate_bool_with_time_and_easing(
                    Id::unique(("cover", url)),
                    true,
                    0.18,
                    ease_out,
                );
                paint_texture(ui, rect, radius, cover.texture.id(), white(t.max(0.05)));
            }
            None => self.icons.paint(
                ui.painter(),
                Icon::Note,
                rect.center(),
                (rect.width() * 0.36).min(64.0),
                faint(),
            ),
        }
    }

    pub fn text_field(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        text: &mut String,
        hint: &str,
        secret: bool,
    ) -> Response {
        ui.painter().rect(
            rect,
            14.0,
            card_high(),
            Stroke::new(1.0, border()),
            StrokeKind::Inside,
        );
        ui.place(
            rect.shrink2(vec2(14.0, 0.0)),
            egui::TextEdit::singleline(text)
                .hint_text(egui::RichText::new(hint).color(dim()))
                .password(secret)
                .font(regular(14.5))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(rect.width() - 28.0),
        )
    }

    pub fn search_field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        text: &mut String,
        hint: &str,
    ) -> Response {
        ui.painter()
            .rect_filled(rect, rect.height() / 2.0, overlay(0.1));
        self.icons.paint(
            ui.painter(),
            Icon::Search,
            pos2(rect.left() + 20.0, rect.center().y),
            14.0,
            dim(),
        );
        ui.place(
            Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(12.0, 0.0)),
            egui::TextEdit::singleline(text)
                .id(id)
                .hint_text(egui::RichText::new(hint).color(dim()))
                .font(regular(13.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER),
        )
    }
}

/// Truncates with an ellipsis when the text doesn't fit.
pub fn text_line(
    ui: &Ui,
    at: Pos2,
    align: Align2,
    width: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace('\n', " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let galley = ui.painter().layout_job(job);
    let rect = align.anchor_size(at, galley.size());
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// The name of a song, with an E after it if the song is explicit.
pub fn song_name(ui: &Ui, at: Pos2, width: f32, track: &Track, font: FontId, color: Color32) {
    const MARK_SIZE: f32 = 14.0;
    const GAP: f32 = 6.0;
    let room = if track.explicit { MARK_SIZE + GAP } else { 0.0 };
    let align = Align2::LEFT_CENTER;
    let name = text_line(ui, at, align, width - room, &track.name, font, color);
    if track.explicit {
        let center = pos2(name.right() + GAP + MARK_SIZE / 2.0, at.y);
        let mark = Rect::from_center_size(center, Vec2::splat(MARK_SIZE));
        ui.painter().rect_filled(mark, 3.5, overlay(0.16));
        let align = Align2::CENTER_CENTER;
        text_line(ui, center, align, MARK_SIZE, "E", bold(9.5), mild());
    }
}

pub fn text_link(
    ui: &mut Ui,
    id: Id,
    at: Pos2,
    width: f32,
    text: &str,
    font: FontId,
    color: Color32,
) -> Response {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), font, Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let galley = ui.painter().layout_job(job);
    let rect = Rect::from_min_size(at, galley.size());
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let color = if response.hovered() { fg() } else { color };
    ui.painter().galley(at, galley, color);
    if response.hovered() {
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
    }
    response
}

/// The part of a square picture that fills a place of this size without stretching.
pub fn filling_part(size: Vec2) -> Rect {
    let ratio = size.x / size.y;
    Rect::from_center_size(pos2(0.5, 0.5), vec2(ratio.min(1.0), (1.0 / ratio).min(1.0)))
}

/// The largest size up to `max` that fits the text in `width`. Below `min` it gets cut off instead.
pub fn fitting_size(
    ui: &Ui,
    text: &str,
    font: fn(f32) -> FontId,
    (min, max): (f32, f32),
    width: f32,
) -> f32 {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font(max), fg());
    // Half steps, as every size of a letter takes up memory.
    let size = (max * width / full.size().x.max(1.0) * 2.0).floor() / 2.0;
    size.min(max).max(min)
}

pub fn fade(color: Color32, alpha: f32) -> Color32 {
    color.gamma_multiply(alpha.clamp(0.0, 1.0))
}

pub fn mix_colors(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (2.0 - 2.0 * t).powi(3) / 2.0
    }
}

pub fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::from_min_max(a.min.lerp(b.min, t), a.max.lerp(b.max, t))
}

pub fn paint_texture(
    ui: &Ui,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    texture: egui::TextureId,
    tint: Color32,
) {
    ui.painter()
        .add(RectShape::filled(rect, radius, tint).with_texture(texture, UV));
}
