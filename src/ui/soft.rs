//! The visualizer drawn soft: painted small in memory, blurred, and stretched back.
use eframe::egui::{Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, epaint::RectShape, pos2, vec2};
use eframe::egui;

/// A see-through white picture covering `area`, `step` points to a pixel.
pub struct Soft { area: Rect, step: f32, sigma: f32, width: usize, height: usize, light: Vec<f32> }
impl Soft {
    /// `blur` counts the way Ghostly on the phone does. The picture reaches past
    /// `rect` on every side, so the blur has somewhere to go.
    pub fn new(rect: Rect, blur: u8) -> Self {
        let sigma = blur as f32 * 0.577 + 0.5;
        let step = (sigma / 1.8).max(1.0);
        let area = rect.expand(sigma * 3.0);
        let (width, height) = ((area.width() / step).ceil() as usize, (area.height() / step).ceil() as usize);
        Self { area: Rect::from_min_size(area.min, vec2(width as f32, height as f32) * step), step, sigma: sigma / step, width, height, light: vec![0.0; width * height] }
    }
    /// Lights the strip from `left` to `right`, by `shade(y)`, below `top`.
    pub fn strip(&mut self, left: f32, right: f32, top: f32, shade: impl Fn(f32) -> f32) {
        let covered = |i: usize, start: f32, end: f32| (end.min(i as f32 + 1.0) - start.max(i as f32)).clamp(0.0, 1.0);
        let (left, right) = (((left - self.area.left()) / self.step).max(0.0), ((right - self.area.left()) / self.step).min(self.width as f32));
        let first = ((top - self.area.top()) / self.step).max(0.0);
        for row in first as usize..self.height {
            let light = shade(self.area.top() + (row as f32 + 0.5) * self.step) * covered(row, first, f32::MAX);
            for column in left as usize..(right.max(0.0).ceil() as usize) {
                self.light[row * self.width + column] += light * covered(column, left, right);
            }
        }
    }
    /// The line of the wave with the shade under it.
    pub fn wave(&mut self, points: &[Pos2], thick: f32, line: impl Fn(f32) -> f32, fill: impl Fn(f32) -> f32) {
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let steps = ((b.x - a.x) / self.step).ceil().max(1.0) as usize;
            let tall = thick * ((b - a).length() / (b.x - a.x).max(0.01)).min(6.0);
            for i in 0..steps {
                let (p, q) = (a.lerp(b, i as f32 / steps as f32), a.lerp(b, (i + 1) as f32 / steps as f32));
                let y = (p.y + q.y) / 2.0;
                self.strip(p.x, q.x, y, &fill);
                let bright = line(y);
                self.strip(p.x, q.x, y - tall / 2.0, |_| bright);
                self.strip(p.x, q.x, y + tall / 2.0, |_| -bright);
            }
        }
    }
    fn blur(&mut self) {
        let reach = (self.sigma * 3.0).ceil() as usize;
        let mut kernel: Vec<f32> = (0..=reach).map(|i| (-((i * i) as f32) / (2.0 * self.sigma * self.sigma)).exp()).collect();
        let sum = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
        kernel.iter_mut().for_each(|k| *k /= sum);
        let (w, h) = (self.width, self.height);
        let mut half = vec![0.0f32; w * h];
        let add = |to: &mut [f32], from: &[f32], k: f32| to.iter_mut().zip(from).for_each(|(t, f)| *t += f * k);
        for y in 0..h {
            let (to, from) = (&mut half[y * w..][..w], &self.light[y * w..][..w]);
            add(to, from, kernel[0]);
            for (i, k) in kernel.iter().enumerate().skip(1).filter(|(i, _)| *i < w) {
                add(&mut to[i..], from, *k);
                add(to, &from[i..], *k);
            }
        }
        self.light.fill(0.0);
        for y in 0..h {
            let to = &mut self.light[y * w..][..w];
            for (i, k) in kernel.iter().enumerate() {
                if y >= i { add(to, &half[(y - i) * w..][..w], *k); }
                // The light goes on below the edge, so the foot doesn't darken.
                if i > 0 { add(to, &half[(y + i).min(h - 1) * w..][..w], *k); }
            }
        }
    }
    pub fn paint(mut self, ui: &egui::Ui) {
        self.blur();
        let image = ColorImage::new([self.width, self.height], self.light.iter().map(|v| Color32::from_white_alpha((v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect());
        // Each window keeps one picture and repaints it.
        let id = egui::Id::unique(("soft", ui.ctx().viewport_id()));
        let kept = ui.ctx().data(|d| d.get_temp::<TextureHandle>(id));
        let texture = match kept {
            Some(mut texture) => { texture.set(image, TextureOptions::LINEAR); texture }
            None => {
                let texture = ui.ctx().load_texture("soft", image, TextureOptions::LINEAR);
                ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
                texture
            }
        };
        ui.painter().add(RectShape::filled(self.area, 0.0, Color32::WHITE).with_round_to_pixels(false).with_texture(texture.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blur_spreads_the_light_without_losing_any() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 100.0));
        for blur in [1, 6, 24] {
            let mut soft = Soft::new(rect, blur);
            soft.strip(140.0, 160.0, 40.0, |y| if y < 60.0 { 0.5 } else { 0.0 });
            let (before, peak) = (soft.light.iter().sum::<f32>(), soft.light.iter().copied().fold(0.0, f32::max));
            soft.blur();
            let (after, softer) = (soft.light.iter().sum::<f32>(), soft.light.iter().copied().fold(0.0, f32::max));
            assert!((before - after).abs() < before * 0.02, "{blur}: {before} {after}");
            assert!(softer <= peak + 1e-4);
        }
    }
    #[test]
    #[ignore = "a stopwatch, for a release build"]
    fn real_time_for_a_wide_window() {
        for blur in [1, 4, 24] {
            let start = std::time::Instant::now();
            for _ in 0..50 {
                let mut soft = Soft::new(Rect::from_min_size(pos2(0.0, 0.0), vec2(1536.0, 180.0)), blur);
                for i in 0..170 { soft.strip(i as f32 * 9.0, i as f32 * 9.0 + 4.5, 60.0, |_| 0.4); }
                soft.blur();
                std::hint::black_box(&soft.light);
            }
            println!("blur {blur}: {:.2} ms a frame", start.elapsed().as_secs_f32() * 20.0);
        }
    }
}
