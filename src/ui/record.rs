//! The record and tonearm from Ghostly for Android. The drawing comes from
//! ReChord (https://github.com/dabestakoh/ReChord, GPLv3).
use super::{motion::Slide, *};
use crate::store::Finish;
use eframe::egui::{
    ColorImage, Pos2, TextureId,
    epaint::{Mesh, Vertex},
};

/// How far the arm extends past the record, relative to its radius.
pub const ARM_OVERHANG: f32 = 0.3;
/// The arm's position in the song when it waits beside the record.
pub const ARM_AT_REST: f32 = -0.35;
const LABEL_RATIO: f32 = 0.513;
const ARM_LENGTH: f32 = 1.24;
const DEGREES_PER_SECOND: f32 = 28.0;
const SWATCH_STEP: f32 = 54.0;

#[derive(Clone, Copy)]
pub struct RecordLayout {
    pub center: Pos2,
    pub radius: f32,
    pivot: Pos2,
}

impl RecordLayout {
    pub fn new(area: Rect) -> Self {
        let (center, radius) = (area.center(), area.size().min_elem() / 2.0);
        Self {
            center,
            radius,
            pivot: center + vec2(1.11, -0.62) * radius,
        }
    }

    pub fn area_for_label(label: Rect) -> Rect {
        let radius = label.width() / 2.0 / LABEL_RATIO;
        Rect::from_center_size(label.center(), Vec2::splat(radius * 2.0))
    }

    pub fn label(&self) -> Rect {
        Rect::from_center_size(self.center, Vec2::splat(self.radius * LABEL_RATIO * 2.0))
    }

    /// The arm's angle when `part` of the song has played.
    fn arm_angle(&self, part: f32) -> f32 {
        let groove = self.radius * egui::lerp(0.952..=0.565, part.clamp(ARM_AT_REST, 1.0));
        let (reach, to) = (self.radius * ARM_LENGTH, self.center - self.pivot);
        let cosine = (reach * reach + to.length_sq() - groove * groove)
            / (2.0 * reach * to.length()).max(1.0);
        to.angle() - cosine.clamp(-1.0, 1.0).acos()
    }

    fn needle_position(&self, part: f32) -> Pos2 {
        self.pivot + Vec2::angled(self.arm_angle(part)) * self.radius * ARM_LENGTH
    }

    fn song_fraction_at(&self, at: Pos2) -> f32 {
        ((0.952 - at.distance(self.center) / self.radius) / (0.952 - 0.565)).clamp(0.0, 1.0)
    }
}

impl App {
    pub fn record(&mut self, ui: &mut Ui, id: &str, area: Rect, track: &Track) {
        let place = RecordLayout::new(area);
        if place.radius < 8.0 {
            return;
        }
        self.update_record_swap(ui, id, track);
        let (far, is_arm_away) = self.advance_record(track);
        let raised = ui.ctx().animate_bool_with_time(
            Id::unique((id, "raised")),
            !self.playback.playing || far || is_arm_away,
            0.25,
        );
        if self.playback.playing || self.record_speed > 0.01 || far || self.record_swap.is_running()
        {
            self.request_next_frame(ui.ctx(), FrameRate::of_window(ui.ctx()));
        }

        let grooves = self.cached_texture(ui.ctx(), "grooves", || render_grooves(960));
        let mount = self.cached_texture(ui.ctx(), "mount", || {
            theme::rasterize_svg(include_bytes!("../../assets/images/mount.svg"), 400, 600)
                .unwrap_or_default()
        });
        let arm = self.cached_texture(ui.ctx(), "arm", || {
            theme::rasterize_svg(include_bytes!("../../assets/images/arm.svg"), 1680, 390)
                .unwrap_or_default()
        });
        self.paint_records(ui, place, track, grooves);

        let press = ui
            .interact(
                place.label(),
                ui.scope_id().with((id, "label")),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Play or pause"));
        if press.clicked() {
            self.play_pause();
        }
        self.needle(ui, id, place, track);
        self.paint_arm(ui, place, raised, mount, arm);
    }

    /// Turns the record and moves the arm. Returns whether the arm has far to go, and whether it is
    /// off the record.
    fn advance_record(&mut self, track: &Track) -> (bool, bool) {
        // Both windows may draw the record, so advance time only once.
        let dt = self.record_updated_at.elapsed().as_secs_f32().min(0.1);
        self.record_updated_at = Instant::now();
        self.record_speed += (if self.playback.playing { 1.0 } else { 0.0 } - self.record_speed)
            * (dt * 3.5).min(1.0);
        self.record_angle = (self.record_angle
            + dt * DEGREES_PER_SECOND.to_radians() * self.record_speed)
            % std::f32::consts::TAU;
        let is_arm_away = self.record_swap.is_arm_away();
        let along = self.seeking.unwrap_or_else(|| {
            if is_arm_away {
                ARM_AT_REST
            } else if track.duration_ms == 0 {
                0.0
            } else {
                self.position() as f32 / track.duration_ms as f32
            }
        });
        let far = (along - self.arm_position).abs() > 0.012;
        self.arm_position += (along - self.arm_position)
            * if self.seeking.is_some() {
                1.0
            } else {
                (dt * if is_arm_away { 10.0 } else { 5.0 }).min(1.0)
            };
        (far, is_arm_away)
    }

    /// Dragging the needle seeks.
    fn needle(&mut self, ui: &mut Ui, id: &str, place: RecordLayout, track: &Track) {
        let RecordLayout { radius, pivot, .. } = place;
        let tip = place.needle_position(self.arm_position);
        let head = ui
            .interact(
                Rect::from_center_size(
                    tip + (pivot - tip) * 0.07,
                    Vec2::splat((radius * 0.3).max(26.0)),
                ),
                ui.scope_id().with((id, "needle")),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::Grab)
            .on_hover_text("Drag to move through the song");
        if head.dragged()
            && let Some(at) = head.interact_pointer_pos()
        {
            self.start_seeking(ui, place.song_fraction_at(at));
            self.needle_held = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if head.drag_stopped() {
            self.needle_held = false;
            if let Some(at) = self.seeking.take() {
                self.arm_position = at;
                self.seek((at as f64 * track.duration_ms as f64) as u64);
            }
        }
    }

    fn paint_arm(
        &self,
        ui: &Ui,
        place: RecordLayout,
        raised: f32,
        mount: TextureId,
        arm: TextureId,
    ) {
        let RecordLayout { radius, pivot, .. } = place;
        // The arm artwork uses 1000 units, the scale used on Android.
        let unit = radius / 0.703 / 1000.0;
        let angle = place.arm_angle(self.arm_position);
        ui.painter().add(rotated_mesh(
            pivot,
            0.0,
            vec2(200.0, 300.0) * unit,
            vec2(90.0, 100.0) * unit,
            mount,
            fg(),
        ));
        let (size, hold) = (vec2(1120.0, 260.0) * unit, vec2(160.0, 130.0) * unit);
        let drop = radius * (0.02 + 0.026 * raised);
        for i in 0..3 {
            let spread = i as f32 * radius * 0.006;
            ui.painter().add(rotated_mesh(
                pivot + vec2(drop + spread, drop * 1.45 + spread),
                angle,
                size,
                hold,
                arm,
                Color32::from_black_alpha(26),
            ));
        }
        let lift = 1.0 + raised * 0.022;
        ui.painter().add(rotated_mesh(
            pivot,
            angle,
            size * lift,
            hold * lift,
            arm,
            fg(),
        ));
    }
}

impl App {
    /// Slides the old record out when a new album starts while the record is on screen.
    fn update_record_swap(&mut self, ui: &Ui, id: &str, track: &Track) {
        let drawn = Id::unique((id, "record drawn"));
        let pass = ui.ctx().cumulative_pass_nr();
        let last_pass = ui.ctx().data_mut(|d| {
            let last_pass = d.get_temp::<u64>(drawn);
            d.insert_temp(drawn, pass);
            last_pass
        });
        let is_visible = last_pass.is_some_and(|last| pass.saturating_sub(last) <= 2);
        let wax = &self.wax;
        self.record_swap
            .update(&track.album.uri, is_visible, || wax.current());
    }

    fn paint_records(&mut self, ui: &Ui, place: RecordLayout, track: &Track, grooves: TextureId) {
        let cover = self.covers.get(&track.art.large);
        let wax = self.wax.texture(
            ui.ctx(),
            self.settings.finish,
            self.settings.wax_color,
            cover.as_ref().map(|c| c.tint),
            &track.album.uri,
        );
        if let Some((old, slide)) = self.record_swap.outgoing() {
            let wax = old.wax.as_ref().map(|w| w.id());
            self.paint_disc(ui, place, slide, old.cover.as_ref(), wax, grooves);
        }
        let slide = self.record_swap.incoming();
        self.paint_disc(ui, place, slide, cover.as_ref(), wax, grooves);
        self.record_swap.remember_cover(cover);
    }

    fn paint_disc(
        &self,
        ui: &Ui,
        place: RecordLayout,
        slide: Slide,
        cover: Option<&Arc<Cover>>,
        wax: Option<TextureId>,
        grooves: TextureId,
    ) {
        let radius = place.radius;
        let center = place.center + vec2(slide.offset * radius, 0.0);
        let turned = self.record_angle + slide.turn;
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(slide.opacity);
        painter.add(
            egui::Shadow {
                offset: [0, (radius * 0.06) as i8],
                blur: (radius * 0.22) as u8,
                spread: 0,
                color: Color32::from_black_alpha(150),
            }
            .as_shape(
                Rect::from_center_size(center, Vec2::splat(radius * 2.0)),
                (radius as u32).min(255) as u8,
            ),
        );
        let finish = self.settings.finish;
        if finish == Finish::Picture
            && let Some(cover) = cover
        {
            for (texture, angle, tint) in [
                (cover.texture.id(), turned, fg()),
                (grooves, 0.0, white(0.58)),
            ] {
                painter.add(disc_mesh(center, radius, texture, angle, tint));
            }
            return;
        }
        if wax.is_none() {
            painter.circle_filled(center, radius, wax::BLACK_WAX);
        }
        let turn = if finish.is_turning() { turned } else { 0.0 };
        for (texture, angle) in wax.map(|w| (w, turn)).into_iter().chain([(grooves, 0.0)]) {
            painter.add(disc_mesh(center, radius, texture, angle, fg()));
        }

        let label = radius * LABEL_RATIO;
        match cover {
            Some(cover) => {
                let texture = cover.texture.id();
                painter.add(disc_mesh(center, label, texture, turned, fg()));
            }
            None => {
                painter.circle_filled(center, label, card_fill());
            }
        }
        painter.circle_stroke(
            center,
            label - 0.8,
            Stroke::new(1.6, Color32::from_black_alpha(71)),
        );
        painter.circle_stroke(center, label * 0.94, Stroke::new(1.0, white(0.14)));
    }

    /// All finishes as little records. Returns the height used.
    pub fn finish_swatches(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let columns = swatch_columns(area.width());
        let color = self.settings.wax_color;
        let grooves = self.cached_texture(ui.ctx(), "grooves", || render_grooves(960));
        for (i, finish) in Finish::ALL.into_iter().enumerate() {
            let cell = vec2((i % columns) as f32, (i / columns) as f32) * SWATCH_STEP;
            let rect = Rect::from_min_size(area.min + cell, Vec2::splat(SWATCH_STEP));
            let response = ui
                .interact(rect, ui.scope_id().with(("finish", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(finish.name());
            let picked = finish == self.settings.finish;
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, picked, finish.name())
            });
            let (center, radius) = (rect.center(), SWATCH_STEP / 2.0 - 6.0);
            let texture = self.cached_texture(ui.ctx(), ("swatch", finish, color), || {
                wax::swatch(finish, color)
            });
            let cover = self
                .playback
                .track
                .as_ref()
                .filter(|_| finish == Finish::Picture)
                .map(|t| t.art.large.clone())
                .and_then(|url| self.covers.get(&url));
            let texture = cover.as_ref().map_or(texture, |c| c.texture.id());
            for texture in [texture, grooves] {
                ui.painter()
                    .add(disc_mesh(center, radius, texture, 0.0, Color32::WHITE));
            }
            if cover.is_none() {
                ui.painter()
                    .circle_filled(center, radius * 0.42, Color32::from_rgb(96, 84, 74));
            }
            if picked || response.hovered() {
                ui.painter().circle_stroke(
                    center,
                    radius + 3.0,
                    Stroke::new(2.0, overlay(if picked { 0.9 } else { 0.3 })),
                );
            }
            if response.clicked() {
                self.settings.finish = finish;
                self.save_settings();
            }
        }
        swatches_height(area.width())
    }
}

fn swatch_columns(width: f32) -> usize {
    // Rows of 16, 8 or 4 have no gap at the end.
    [16, 8]
        .into_iter()
        .find(|n| *n as f32 * SWATCH_STEP <= width)
        .unwrap_or(4)
}

pub fn swatches_height(width: f32) -> f32 {
    Finish::ALL.len().div_ceil(swatch_columns(width)) as f32 * SWATCH_STEP
}

/// Rotates around `hold`, a point inside the image.
fn rotated_mesh(
    at: Pos2,
    angle: f32,
    size: Vec2,
    hold: Vec2,
    texture: TextureId,
    tint: Color32,
) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    let turn = egui::emath::Rot2::from_angle(angle);
    for uv in [
        pos2(0.0, 0.0),
        pos2(1.0, 0.0),
        pos2(0.0, 1.0),
        pos2(1.0, 1.0),
    ] {
        mesh.vertices.push(Vertex {
            pos: at + turn * (uv.to_vec2() * size - hold),
            uv,
            color: tint,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    mesh
}

/// Cuts a circle out of a square texture.
fn disc_mesh(center: Pos2, radius: f32, texture: TextureId, angle: f32, tint: Color32) -> Mesh {
    const N: u32 = 128;
    let mut mesh = Mesh::with_texture(texture);
    let mut put = |r: f32, a: f32, color: Color32| {
        let ((sin, cos), (su, cu)) = (a.sin_cos(), (a - angle).sin_cos());
        let reach = 0.5 * (r / radius).min(1.0);
        mesh.vertices.push(Vertex {
            pos: center + vec2(cos, sin) * r,
            uv: pos2(0.5 + cu * reach, 0.5 + su * reach),
            color,
        });
    };
    put(0.0, 0.0, tint);
    // Fade the outer pixel for a smooth edge.
    for i in 0..=N {
        let a = i as f32 / N as f32 * std::f32::consts::TAU;
        put(radius - 0.6, a, tint);
        put(radius + 0.6, a, Color32::TRANSPARENT);
    }
    for i in 0..N {
        let (a, b) = (1 + i * 2, 3 + i * 2);
        mesh.add_triangle(0, a, b);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    mesh
}

/// `stops` are (position, value) pairs.
fn interpolate_stops(stops: &[(f32, f32)], at: f32) -> f32 {
    let i = stops
        .partition_point(|s| s.0 <= at)
        .clamp(1, stops.len() - 1);
    let ((a, x), (b, y)) = (stops[i - 1], stops[i]);
    x + (y - x) * ((at - a) / (b - a).max(1e-6)).clamp(0.0, 1.0)
}

/// The shine and shadows of the grooves, transparent so any wax can go below. Values below zero are
/// shadow, above are highlight.
fn render_grooves(pixels: usize) -> ColorImage {
    let half = pixels as f32 / 2.0;
    let sheen = [
        (0.0, 0.0),
        (0.10, -0.24),
        (0.22, 0.0),
        (0.34, 0.20),
        (0.44, 0.0),
        (0.64, -0.18),
        (0.82, 0.16),
        (0.92, 0.0),
        (1.0, 0.0),
    ];
    let rim = [
        (0.0, 0.04),
        (0.32, 0.28),
        (0.50, 0.04),
        (0.82, 0.22),
        (1.0, 0.04),
    ];
    let within = |r: f32, middle: f32, width: f32| {
        (((width / 2.0 - (r - middle).abs()) * half) + 0.5).clamp(0.0, 1.0)
    };
    let picture = (0..pixels * pixels)
        .map(|i| {
            let (x, y) = (
                (i % pixels) as f32 + 0.5 - half,
                (i / pixels) as f32 + 0.5 - half,
            );
            let (distance, turn) = (
                x.hypot(y) / half,
                (y.atan2(x) / std::f32::consts::TAU).rem_euclid(1.0),
            );
            let (mut white, mut opacity) = (0.0f32, 0.0f32);
            let mut lay = |shade: f32| {
                let strength = shade.abs().min(1.0);
                let ink = if shade < 0.0 { 0.0 } else { strength };
                white = ink + white * (1.0 - strength);
                opacity = strength + opacity * (1.0 - strength);
            };
            let light = interpolate_stops(&sheen, turn);
            let wax = within(distance, 0.755, 0.415);
            lay(light * wax);
            let step = (distance - 0.56) / 0.408 * 90.0;
            let slow = 0.5 + 0.5 * (step * 0.29 + 1.5 * (step * 0.07).sin()).sin();
            lay(-(0.04 + 0.16 * slow) * wax);
            let fine = (distance * 130.0).fract();
            lay(-0.16 * (1.0 - (fine - 0.5).abs() * 2.0) * wax);
            for i in 0..6 {
                let gap = 0.585 + i as f32 * 0.064;
                lay(-0.30 * within(distance, gap, 0.004));
                lay(light * within(distance, gap + 0.004, 0.005));
            }
            lay(-0.42 * within(distance, 0.534, 0.042));
            lay(-0.72 * within(distance, 0.992, 0.015));
            lay(interpolate_stops(&rim, turn) * within(distance, 0.985, 0.014));
            let [white, opacity] = [white, opacity].map(|v| (v * 255.0).round() as u8);
            Color32::from_rgba_premultiplied(white, white, white, opacity)
        })
        .collect();
    ColorImage::new([pixels; 2], picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needle_crosses_the_grooves_from_edge_to_label() {
        let place = RecordLayout::new(Rect::from_min_size(pos2(10.0, 20.0), vec2(700.0, 500.0)));
        for part in [0.0, 0.3, 0.7, 1.0] {
            let tip = place.needle_position(part);
            assert!(
                (place.song_fraction_at(tip) - part).abs() < 0.01,
                "{part}: {tip:?}"
            );
            assert!(tip.x > place.center.x);
        }
        let again = RecordLayout::new(RecordLayout::area_for_label(place.label()));
        assert!(
            (again.radius - place.radius).abs() < 0.01
                && again.center.distance(place.center) < 0.01
        );
        assert!(place.needle_position(ARM_AT_REST).distance(place.center) > place.radius);
    }
}
