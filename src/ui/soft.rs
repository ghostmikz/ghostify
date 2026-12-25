//! The blurred visualizer. The bars are drawn small in memory and scaled up.
use super::theme::white;
use eframe::egui;
use eframe::egui::{
    Color32, ColorImage, Mesh, Pos2, Rect, TextureHandle, TextureOptions, epaint::RectShape, pos2,
    vec2,
};
use std::f32::consts::TAU;

/// How far the blur spreads, on the scale of Ghostly for Android.
fn spread(blur: u8) -> f32 {
    blur as f32 * 0.577 + 0.5
}

/// A blurred wave, made of triangles that get dimmer away from the line. That takes far less time
/// than blurring an image. `line` and `fill` give the light at a height.
pub fn wave_mesh(
    points: &[Pos2],
    bottom: f32,
    blur: u8,
    thick: f32,
    line: impl Fn(f32) -> f32,
    fill: impl Fn(f32) -> f32,
) -> Mesh {
    const ROWS: [f32; 13] = [
        -3.0, -2.2, -1.6, -1.1, -0.7, -0.35, 0.0, 0.35, 0.7, 1.1, 1.6, 2.2, 3.0,
    ];
    let sigma = spread(blur);
    let mut mesh = Mesh::default();
    for (i, point) in points.iter().enumerate() {
        let (before, after) = (
            points[i.saturating_sub(1)],
            points[(i + 1).min(points.len() - 1)],
        );
        let slope = (after.y - before.y) / (after.x - before.x).max(0.01);
        // A steep line is taller, so its blur is as well.
        let tall = sigma * (1.0 + slope * slope).sqrt();
        let light = |y: f32| {
            let away = (y - point.y) / tall;
            let glow = (-away * away / 2.0).exp() * thick / (sigma * TAU.sqrt());
            line(point.y) * glow + fill(y) * part_below(away)
        };
        let rows = ROWS.iter().map(|row| (point.y + row * tall).min(bottom));
        for y in rows.chain([bottom]) {
            mesh.colored_vertex(pos2(point.x, y), white(light(y).clamp(0.0, 1.0)));
        }
    }
    let rows = ROWS.len() as u32 + 1;
    for column in 1..points.len() as u32 {
        for row in 1..rows {
            let i = column * rows + row;
            mesh.add_triangle(i - rows - 1, i - rows, i - 1);
            mesh.add_triangle(i - rows, i - 1, i);
        }
    }
    mesh
}
/// How much of a blurred edge has begun `away` from it: from 0 above to 1 below.
fn part_below(away: f32) -> f32 {
    1.0 / (1.0 + (-1.7 * away).exp())
}

/// A white image covering `area`, with `step` points per pixel.
pub struct SoftCanvas {
    area: Rect,
    step: f32,
    sigma: f32,
    width: usize,
    height: usize,
    light: Vec<f32>,
    /// Rows above this one are still blank.
    first_lit_row: usize,
}
impl SoftCanvas {
    /// The image extends past `rect` to leave room for the blur.
    pub fn new(rect: Rect, blur: u8) -> Self {
        let sigma = spread(blur);
        let step = (sigma / 1.8).max(1.0);
        let area = rect.expand(sigma * 3.0);
        let (width, height) = (
            (area.width() / step).ceil() as usize,
            (area.height() / step).ceil() as usize,
        );
        Self {
            area: Rect::from_min_size(area.min, vec2(width as f32, height as f32) * step),
            step,
            sigma: sigma / step,
            width,
            height,
            light: vec![0.0; width * height],
            first_lit_row: height,
        }
    }
    pub fn fill_strip(&mut self, left: f32, right: f32, top: f32, shade: impl Fn(f32) -> f32) {
        let covered = |i: usize, start: f32, end: f32| {
            (end.min(i as f32 + 1.0) - start.max(i as f32)).clamp(0.0, 1.0)
        };
        let (left, right) = (
            ((left - self.area.left()) / self.step).max(0.0),
            ((right - self.area.left()) / self.step).min(self.width as f32),
        );
        let first = ((top - self.area.top()) / self.step).max(0.0);
        self.first_lit_row = self.first_lit_row.min(first as usize);
        for row in first as usize..self.height {
            let light = shade(self.area.top() + (row as f32 + 0.5) * self.step)
                * covered(row, first, f32::MAX);
            for column in left as usize..(right.max(0.0).ceil() as usize) {
                self.light[row * self.width + column] += light * covered(column, left, right);
            }
        }
    }
    fn blur(&mut self) {
        let reach = (self.sigma * 3.0).ceil() as usize;
        let mut kernel: Vec<f32> = (0..=reach)
            .map(|i| (-((i * i) as f32) / (2.0 * self.sigma * self.sigma)).exp())
            .collect();
        let sum = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let (width, height) = (self.width, self.height);
        let add_pair = |to: &mut [f32], a: &[f32], b: &[f32], k: f32| {
            for ((to, a), b) in to.iter_mut().zip(a).zip(b) {
                *to += (a + b) * k;
            }
        };
        let mut half = vec![0.0f32; width * height];
        for y in self.first_lit_row..height {
            let to = &mut half[y * width..][..width];
            let from = &self.light[y * width..][..width];
            for (to, from) in to.iter_mut().zip(from) {
                *to = from * kernel[0];
            }
            for (i, &k) in kernel.iter().enumerate().skip(1) {
                if i * 2 >= width {
                    break;
                }
                for x in 0..i {
                    to[x] += from[x + i] * k;
                    to[width - 1 - x] += from[width - 1 - x - i] * k;
                }
                add_pair(&mut to[i..width - i], from, &from[i * 2..], k);
            }
        }
        self.light.fill(0.0);
        for y in self.first_lit_row.saturating_sub(reach)..height {
            let to = &mut self.light[y * width..][..width];
            let row = |y: usize| &half[y * width..][..width];
            for (to, from) in to.iter_mut().zip(row(y)) {
                *to = from * kernel[0];
            }
            for (i, &k) in kernel.iter().enumerate().skip(1) {
                // Extend past the bottom edge so it doesn't darken.
                let below = row((y + i).min(height - 1));
                if y >= i {
                    add_pair(to, row(y - i), below, k);
                } else {
                    to.iter_mut().zip(below).for_each(|(to, b)| *to += b * k);
                }
            }
        }
    }
    pub fn paint(mut self, ui: &egui::Ui, id: &str) {
        self.blur();
        let image = ColorImage::new(
            [self.width, self.height],
            self.light
                .iter()
                .map(|v| Color32::from_white_alpha((v.clamp(0.0, 1.0) * 255.0).round() as u8))
                .collect(),
        );
        // Reuse one texture per visualizer.
        let id = egui::Id::unique(("soft", id));
        let kept = ui.ctx().data(|d| d.get_temp::<TextureHandle>(id));
        let texture = match kept {
            Some(mut texture) => {
                texture.set(image, TextureOptions::LINEAR);
                texture
            }
            None => {
                let texture = ui.ctx().load_texture("soft", image, TextureOptions::LINEAR);
                ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
                texture
            }
        };
        ui.painter().add(
            RectShape::filled(self.area, 0.0, Color32::WHITE)
                .with_round_to_pixels(false)
                .with_texture(
                    texture.id(),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_blurred_wave_is_brightest_at_its_line_and_dark_above_it() {
        let points = [pos2(0.0, 50.0), pos2(10.0, 50.0), pos2(20.0, 50.0)];
        let mesh = wave_mesh(&points, 100.0, 3, 1.6, |_| 0.5, |_| 0.1);
        let light = |row: usize| mesh.vertices[row].color.a();
        assert!(light(0) <= 1);
        assert!(light(6) > light(3) && light(6) > light(9));
        assert_eq!(light(13), white(0.1).a());
        assert!(mesh.is_valid());
    }
    #[test]
    fn blur_spreads_the_light_without_losing_any() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 100.0));
        for blur in [1, 6, 24] {
            let mut soft = SoftCanvas::new(rect, blur);
            soft.fill_strip(140.0, 160.0, 40.0, |y| if y < 60.0 { 0.5 } else { 0.0 });
            let (before, peak) = (
                soft.light.iter().sum::<f32>(),
                soft.light.iter().copied().fold(0.0, f32::max),
            );
            soft.blur();
            let (after, softer) = (
                soft.light.iter().sum::<f32>(),
                soft.light.iter().copied().fold(0.0, f32::max),
            );
            assert!(
                (before - after).abs() < before * 0.02,
                "{blur}: {before} {after}"
            );
            assert!(softer <= peak + 1e-4);
        }
    }
    #[test]
    fn the_fast_blur_matches_a_plain_one() {
        for (blur, size) in [
            (1, vec2(90.0, 40.0)),
            (6, vec2(200.0, 60.0)),
            (24, vec2(30.0, 90.0)),
        ] {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), size);
            let mut soft = SoftCanvas::new(rect, blur);
            soft.fill_strip(2.0, 9.0, 25.0, |y| y / 90.0);
            soft.fill_strip(size.x - 6.0, size.x, 31.0, |_| 0.7);
            let (width, height) = (soft.width as isize, soft.height as isize);
            let light = soft.light.clone();
            let sigma = soft.sigma;
            let reach = (sigma * 3.0).ceil() as isize;
            let weight = |i: isize| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp();
            let sum: f32 = (-reach..=reach).map(weight).sum();
            soft.blur();
            for y in 0..height {
                for x in 0..width {
                    let mut plain = 0.0;
                    for j in (-reach..=reach).filter(|j| y + j >= 0) {
                        for i in (-reach..=reach).filter(|i| (0..width).contains(&(x + i))) {
                            let at = (y + j).min(height - 1) * width + x + i;
                            plain += light[at as usize] * weight(i) * weight(j) / (sum * sum);
                        }
                    }
                    let fast = soft.light[(y * width + x) as usize];
                    assert!(
                        (plain - fast).abs() < 1e-3,
                        "{blur} at {x},{y}: {plain} {fast}"
                    );
                }
            }
        }
    }
    #[test]
    #[ignore = "a stopwatch, for a release build"]
    fn real_time_for_a_wide_window() {
        for blur in [1, 4, 24] {
            let start = std::time::Instant::now();
            for _ in 0..50 {
                let mut soft = SoftCanvas::new(
                    Rect::from_min_size(pos2(0.0, 0.0), vec2(1536.0, 180.0)),
                    blur,
                );
                for i in 0..170 {
                    soft.fill_strip(i as f32 * 9.0, i as f32 * 9.0 + 4.5, 60.0, |_| 0.4);
                }
                soft.blur();
                std::hint::black_box(&soft.light);
            }
            println!(
                "blur {blur}: {:.2} ms a frame",
                start.elapsed().as_secs_f32() * 20.0
            );
        }
    }
}
