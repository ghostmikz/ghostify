//! Ghostly's record and tonearm, as on the phone. The drawing comes from
//! ReChord (https://github.com/dabestakoh/ReChord, GPLv3).
use super::*;
use eframe::egui::{ColorImage, Pos2, TextureId, epaint::{Mesh, Vertex}};

/// How wide the record and its arm are together, against the record's radius.
pub const WIDE: f32 = 2.26;
const LABEL: f32 = 0.513;
const REACH: f32 = 1.24;
const SPIN: f32 = 28.0;

/// Where the record and its arm sit.
#[derive(Clone, Copy)]
pub struct Place { pub center: Pos2, pub radius: f32, pivot: Pos2 }
impl Place {
    pub fn new(area: Rect) -> Self {
        let radius = (area.height() * 0.5).min(area.width() / WIDE);
        let center = pos2(area.center().x - radius * (WIDE / 2.0 - 1.0), area.center().y);
        Self { center, radius, pivot: center + vec2(1.11, -0.62) * radius }
    }
    /// The space for a record whose label is `label`.
    pub fn around(label: Rect) -> Rect {
        let radius = label.width() / 2.0 / LABEL;
        Rect::from_center_size(label.center() + vec2(radius * (WIDE / 2.0 - 1.0), 0.0), vec2(WIDE, 2.0) * radius)
    }
    pub fn label(&self) -> Rect { Rect::from_center_size(self.center, Vec2::splat(self.radius * LABEL * 2.0)) }
    /// The arm's direction with the needle `part` of the way through the song.
    fn angle(&self, part: f32) -> f32 {
        let groove = self.radius * egui::lerp(0.952..=0.565, part.clamp(-0.35, 1.0));
        let (reach, to) = (self.radius * REACH, self.center - self.pivot);
        let cosine = (reach * reach + to.length_sq() - groove * groove) / (2.0 * reach * to.length()).max(1.0);
        to.angle() - cosine.clamp(-1.0, 1.0).acos()
    }
    fn tip(&self, part: f32) -> Pos2 { self.pivot + Vec2::angled(self.angle(part)) * self.radius * REACH }
    fn part(&self, at: Pos2) -> f32 { ((0.952 - at.distance(self.center) / self.radius) / (0.952 - 0.565)).clamp(0.0, 1.0) }
}

impl App {
    pub fn record(&mut self, ui: &mut Ui, id: &str, area: Rect, track: &Track) {
        let place = Place::new(area);
        let Place { center, radius, pivot } = place;
        if radius < 8.0 { return; }
        // Both windows may show the record; time passes once for the two.
        let dt = self.spun.elapsed().as_secs_f32().min(0.05);
        self.spun = Instant::now();
        // It gathers speed and runs down like a real one.
        self.speed += (if self.now.playing { 1.0 } else { 0.0 } - self.speed) * (dt * 3.5).min(1.0);
        self.turned = (self.turned + dt * SPIN.to_radians() * self.speed) % std::f32::consts::TAU;
        let along = self.seeking.unwrap_or_else(|| if track.duration_ms == 0 { 0.0 } else { self.position() as f32 / track.duration_ms as f32 });
        let far = (along - self.arm).abs() > 0.012;
        self.arm += (along - self.arm) * if self.seeking.is_some() { 1.0 } else { (dt * 5.0).min(1.0) };
        let raised = ui.ctx().animate_bool_with_time(Id::unique((id, "raised")), !self.now.playing || far, 0.25);
        if self.now.playing || self.speed > 0.01 || far { ui.ctx().request_repaint(); }

        let disc = self.kept(ui.ctx(), "disc", || disc(960));
        let mount = self.kept(ui.ctx(), "mount", || theme::draw(include_bytes!("../../assets/images/mount.svg"), 400, 600).unwrap_or_default());
        let arm = self.kept(ui.ctx(), "arm", || theme::draw(include_bytes!("../../assets/images/arm.svg"), 1680, 390).unwrap_or_default());
        let body = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        ui.painter().add(egui::Shadow { offset: [0, (radius * 0.06) as i8], blur: (radius * 0.22) as u8, spread: 0, color: Color32::from_black_alpha(150) }.as_shape(body, (radius as u32).min(255) as u8));
        ui.painter().add(round_picture(center, radius, disc, 0.0, 0.5, fg()));
        let label = radius * LABEL;
        match self.covers.get(&track.art.large) {
            Some(cover) => { ui.painter().add(round_picture(center, label, cover.texture.id(), self.turned, 0.5, fg())); }
            None => { ui.painter().circle_filled(center, label, card_fill()); }
        }
        ui.painter().circle_stroke(center, label - 0.8, Stroke::new(1.6, Color32::from_black_alpha(71)));
        ui.painter().circle_stroke(center, label * 0.94, Stroke::new(1.0, white(0.14)));

        let press = ui.interact(place.label(), ui.scope_id().with((id, "label")), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Play or pause"));
        if press.clicked() { self.play_pause(); }
        // The needle can be picked up and put down anywhere in the song.
        let tip = place.tip(self.arm);
        let head = ui.interact(Rect::from_center_size(tip + (pivot - tip) * 0.07, Vec2::splat((radius * 0.3).max(26.0))), ui.scope_id().with((id, "needle")), Sense::drag())
            .on_hover_cursor(CursorIcon::Grab).on_hover_text("Drag to move through the song");
        if head.dragged() && let Some(at) = head.interact_pointer_pos() {
            self.seeking = Some(place.part(at));
            self.needle = true;
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if head.drag_stopped() {
            self.needle = false;
            if let Some(at) = self.seeking.take() { self.arm = at; self.seek((at as f64 * track.duration_ms as f64) as u64); }
        }

        // The arm, drawn on a scale of 1000 to the unit the phone uses.
        let unit = radius / 0.703 / 1000.0;
        let angle = place.angle(self.arm);
        ui.painter().add(turned(pivot, 0.0, vec2(200.0, 300.0) * unit, vec2(90.0, 100.0) * unit, mount, fg()));
        let (size, hold) = (vec2(1120.0, 260.0) * unit, vec2(160.0, 130.0) * unit);
        let drop = radius * (0.02 + 0.026 * raised);
        for i in 0..3 {
            let spread = i as f32 * radius * 0.006;
            ui.painter().add(turned(pivot + vec2(drop + spread, drop * 1.45 + spread), angle, size, hold, arm, Color32::from_black_alpha(26)));
        }
        let lift = 1.0 + raised * 0.022;
        ui.painter().add(turned(pivot, angle, size * lift, hold * lift, arm, fg()));
    }
}

/// A picture turned around the point `hold` inside it.
fn turned(at: Pos2, angle: f32, size: Vec2, hold: Vec2, texture: TextureId, tint: Color32) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    let turn = egui::emath::Rot2::from_angle(angle);
    for uv in [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(0.0, 1.0), pos2(1.0, 1.0)] {
        mesh.vertices.push(Vertex { pos: at + turn * (uv.to_vec2() * size - hold), uv, color: tint });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    mesh
}
/// A disc cut from the middle of a picture, turned by `angle`.
fn round_picture(center: Pos2, radius: f32, texture: TextureId, angle: f32, part: f32, tint: Color32) -> Mesh {
    const N: u32 = 128;
    let mut mesh = Mesh::with_texture(texture);
    let mut put = |r: f32, a: f32, color: Color32| {
        let ((sin, cos), (su, cu)) = (a.sin_cos(), (a - angle).sin_cos());
        let reach = part * (r / radius).min(1.0);
        mesh.vertices.push(Vertex { pos: center + vec2(cos, sin) * r, uv: pos2(0.5 + cu * reach, 0.5 + su * reach), color });
    };
    put(0.0, 0.0, tint);
    // The last ring fades out over a pixel, for a smooth edge.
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

/// Between the stops (place, shade) of a gradient.
fn along(stops: &[(f32, f32)], at: f32) -> f32 {
    let i = stops.partition_point(|s| s.0 <= at).clamp(1, stops.len() - 1);
    let ((a, x), (b, y)) = (stops[i - 1], stops[i]);
    x + (y - x) * ((at - a) / (b - a).max(1e-6)).clamp(0.0, 1.0)
}
/// Black wax with grooves and a still shine. Below zero is shade, above is light.
fn disc(pixels: usize) -> ColorImage {
    let half = pixels as f32 / 2.0;
    let sheen = [(0.0, 0.0), (0.10, -0.24), (0.22, 0.0), (0.34, 0.20), (0.44, 0.0), (0.64, -0.18), (0.82, 0.16), (0.92, 0.0), (1.0, 0.0)];
    let rim = [(0.0, 0.04), (0.32, 0.28), (0.50, 0.04), (0.82, 0.22), (1.0, 0.04)];
    let within = |r: f32, middle: f32, width: f32| (((width / 2.0 - (r - middle).abs()) * half) + 0.5).clamp(0.0, 1.0);
    let picture = (0..pixels * pixels).map(|i| {
        let (x, y) = ((i % pixels) as f32 + 0.5 - half, (i / pixels) as f32 + 0.5 - half);
        let (r, turn) = (x.hypot(y) / half, (y.atan2(x) / std::f32::consts::TAU).rem_euclid(1.0));
        let mut color = [23.0f32, 24.0, 26.0];
        let mut lay = |shade: f32| {
            let to = if shade < 0.0 { 0.0 } else { 255.0 };
            for c in &mut color { *c += (to - *c) * shade.abs().min(1.0); }
        };
        let light = along(&sheen, turn);
        let wax = within(r, 0.755, 0.415);
        lay(light * wax);
        let step = (r - 0.56) / 0.408 * 90.0;
        let slow = 0.5 + 0.5 * (step * 0.29 + 1.5 * (step * 0.07).sin()).sin();
        lay(-(0.04 + 0.16 * slow) * wax);
        let fine = (r * 130.0).fract();
        lay(-0.16 * (1.0 - (fine - 0.5).abs() * 2.0) * wax);
        for i in 0..6 {
            let gap = 0.585 + i as f32 * 0.064;
            lay(-0.30 * within(r, gap, 0.004));
            lay(light * within(r, gap + 0.004, 0.005));
        }
        lay(-0.42 * within(r, 0.534, 0.042));
        lay(-0.72 * within(r, 0.992, 0.015));
        lay(along(&rim, turn) * within(r, 0.985, 0.014));
        Color32::from_rgb(color[0] as u8, color[1] as u8, color[2] as u8)
    }).collect();
    ColorImage::new([pixels; 2], picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_needle_crosses_the_grooves_from_edge_to_label() {
        let place = Place::new(Rect::from_min_size(pos2(10.0, 20.0), vec2(700.0, 500.0)));
        for part in [0.0, 0.3, 0.7, 1.0] {
            let tip = place.tip(part);
            assert!((place.part(tip) - part).abs() < 0.01, "{part}: {tip:?}");
            assert!(tip.x > place.center.x);
        }
        let again = Place::new(Place::around(place.label()));
        assert!((again.radius - place.radius).abs() < 0.01 && again.center.distance(place.center) < 0.01);
        assert!(place.tip(-0.35).distance(place.center) > place.radius);
    }
}
