//! The bars, wave or glow that move with the music.
use super::*;

const MAX_BLUR: u8 = 24;

impl App {
    pub fn visualizer_menu(&mut self, ui: &mut Ui) {
        let _menu = on_cover(false);
        ui.set_min_width(220.0);
        for style in Visualizer::ALL {
            if ui
                .selectable_label(self.settings.visualizer == style, style.name())
                .clicked()
            {
                self.settings.visualizer = style;
                self.save_settings();
            }
        }
        if self.settings.visualizer == Visualizer::Off {
            return;
        }
        ui.separator();
        let (rect, _) = ui.allocate_exact_size(vec2(220.0, 30.0), Sense::hover());
        text_line(
            ui,
            rect.left_center() + vec2(6.0, 0.0),
            Align2::LEFT_CENTER,
            50.0,
            "Blur",
            medium(13.0),
            fg(),
        );
        self.blur_slider(
            ui,
            Rect::from_min_max(rect.min + vec2(52.0, 0.0), rect.max - vec2(6.0, 0.0)),
        );
    }

    pub fn blur_slider(&mut self, ui: &mut Ui, area: Rect) {
        const MOST: f32 = 24.0;
        let bar = Rect::from_min_max(
            pos2(area.left(), area.center().y - 2.5),
            pos2(area.right() - 38.0, area.center().y + 2.5),
        );
        if let Some((at, done)) = self.slider(
            ui,
            "blur",
            bar,
            self.settings.visualizer_blur as f32 / MOST,
            "Visualizer blur",
        ) {
            self.settings.visualizer_blur = (at * MOST).round() as u8;
            if done {
                self.save_settings();
            }
        }
        let value = match self.settings.visualizer_blur {
            0 => "Off".to_owned(),
            blur => blur.to_string(),
        };
        text_line(
            ui,
            area.right_center(),
            Align2::RIGHT_CENTER,
            34.0,
            &value,
            medium(13.0),
            dim(),
        );
    }

    pub fn visualizer(&mut self, ui: &Ui, id: &str, rect: Rect, strength: f32) {
        if self.analyzer.shown.iter().all(|v| *v < 0.003) {
            return;
        }
        match self.settings.visualizer {
            Visualizer::Off => {}
            Visualizer::Bars => self.draw_bars(ui, id, rect, strength),
            Visualizer::Wave => self.draw_wave(ui, rect, strength),
            Visualizer::Glow => self.draw_glow(ui, rect, strength),
        }
    }

    fn draw_bars(&mut self, ui: &Ui, id: &str, rect: Rect, strength: f32) {
        let levels = self.analyzer.shown;
        let blur = self.visualizer_blur();
        let texture = self.cached_texture(ui.ctx(), "bars", || {
            egui::ColorImage::new(
                [1, 64],
                (0..64)
                    .map(|y| white(egui::lerp(0.48..=0.05, y as f32 / 63.0)))
                    .collect(),
            )
        });
        let count =
            ((rect.width() / if rect.width() > 500.0 { 9.0 } else { 6.5 }) as usize / 2 * 2).max(8);
        let slot = rect.width() / count as f32;
        let wide = slot * 0.5;
        let mut blurred = vec![];
        for (i, level) in mirrored_bars(&levels, count).into_iter().enumerate() {
            let height = (level * rect.height() * 0.88).max(wide * level.min(0.02) * 50.0);
            if height < 1.0 {
                continue;
            }
            let x = rect.left() + (i as f32 + 0.5) * slot;
            let bar = Rect::from_min_max(
                pos2(x - wide / 2.0, rect.bottom() - height),
                pos2(x + wide / 2.0, rect.bottom()),
            );
            if blur > 0 {
                blurred.push(bar);
                continue;
            }
            let radius = (wide / 2.0).min(height / 2.0).round() as u8;
            ui.painter().add(
                RectShape::filled(
                    bar,
                    CornerRadius {
                        nw: radius,
                        ne: radius,
                        sw: 0,
                        se: 0,
                    },
                    fg().gamma_multiply(strength / 1.6),
                )
                .with_round_to_pixels(false)
                .with_texture(texture, UV),
            );
        }
        if !blurred.is_empty() {
            let side_blur = soft::side_blur_texture(ui.ctx(), id, wide, blur);
            let light = |bar: &Rect, y: f32| {
                let down = ((y - bar.top()) / bar.height()).clamp(0.0, 1.0);
                strength / 1.6 * egui::lerp(0.48..=0.05, down)
            };
            ui.painter()
                .add(soft::bars_mesh(&blurred, blur, side_blur, light));
        }
    }

    fn draw_wave(&self, ui: &Ui, rect: Rect, strength: f32) {
        let blur = self.visualizer_blur();
        let points = wave_points(&self.analyzer.shown, rect);
        let crest = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        if blur > 0 {
            let down = |y: f32| ((y - crest) / (rect.bottom() - crest).max(1.0)).clamp(0.0, 1.0);
            ui.painter().add(soft::wave_mesh(
                &points,
                rect.bottom(),
                blur,
                1.6,
                |y| strength * egui::lerp(0.5..=0.0, down(y)),
                |y| strength * egui::lerp(0.18..=0.01, down(y)),
            ));
            return;
        }
        let mut mesh = Mesh::default();
        for point in &points {
            let at = (point.y - crest) / (rect.bottom() - crest).max(1.0);
            mesh.colored_vertex(*point, white(strength * egui::lerp(0.18..=0.01, at)));
            mesh.colored_vertex(pos2(point.x, rect.bottom()), white(0.01));
        }
        for i in 0..points.len() as u32 - 1 {
            mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
            mesh.add_triangle(i * 2 + 1, i * 2 + 2, i * 2 + 3);
        }
        ui.painter().add(mesh);
        let bottom = rect.bottom();
        ui.painter().line(
            points,
            PathStroke::new_uv(1.6, move |_, p| {
                white(
                    strength
                        * egui::lerp(
                            0.5..=0.0,
                            ((p.y - crest) / (bottom - crest).max(1.0)).clamp(0.0, 1.0),
                        ),
                )
            }),
        );
    }

    /// A wide light for the bass and a narrow one for the rest.
    fn draw_glow(&mut self, ui: &Ui, rect: Rect, strength: f32) {
        let levels = self.analyzer.shown;
        let glow = |fall: fn(f32) -> f32| {
            egui::ColorImage::new(
                [128, 64],
                (0..64 * 128)
                    .map(|i| {
                        let (x, y) = ((i % 128) as f32 / 63.5 - 1.0, 1.0 - (i / 128) as f32 / 63.0);
                        white(fall((x * x + y * y).sqrt().min(1.0)))
                    })
                    .collect(),
            )
        };
        let near = self.cached_texture(ui.ctx(), "glow", || {
            glow(|r| {
                let t = 1.0 - r;
                t * t * (3.0 - 2.0 * t)
            })
        });
        let far = self.cached_texture(ui.ctx(), "haze", || {
            glow(|r| ((-4.5 * r * r).exp() - 0.011).max(0.0) * (1.0 - r * r))
        });
        let melt = self.visualizer_blur() as f32 / MAX_BLUR as f32;
        let mean =
            |r: std::ops::Range<usize>| levels[r.clone()].iter().sum::<f32>() / r.len() as f32;
        let (bass, mids) = (mean(0..BANDS / 6), mean(BANDS / 4..BANDS));
        for (w, h, alpha) in [
            (0.46 + 0.24 * bass, 0.7 + 0.3 * bass, 0.10 + 0.42 * bass),
            (0.2 + 0.12 * mids, 0.45 + 0.2 * mids, 0.05 + 0.36 * mids),
        ] {
            for (texture, spread, part) in [
                (near, 1.0 + melt * 0.4, 1.0 - melt),
                (far, 1.1 + melt * 0.8, melt),
            ] {
                let size = vec2(
                    rect.width() * w * 2.0 * spread,
                    rect.height() * h * 1.3 * (1.0 + (spread - 1.0) * 0.6),
                );
                ui.painter()
                    .with_clip_rect(rect.expand2(vec2(0.0, 160.0)).intersect(ui.clip_rect()))
                    .image(
                        texture,
                        Rect::from_min_size(
                            pos2(rect.center().x - size.x / 2.0, rect.bottom() - size.y),
                            size,
                        ),
                        UV,
                        white(alpha * strength.min(1.0) * part),
                    );
            }
        }
    }

    pub fn visualizer_blur(&self) -> u8 {
        self.settings.visualizer_blur.min(MAX_BLUR)
    }

    #[cfg(debug_assertions)]
    pub fn demo_levels(&mut self) {
        self.analyzer.shown = std::array::from_fn(|i| {
            (0.85 - i as f32 * 0.0088)
                * (0.5 + 0.3 * (i as f32 * 0.9).sin().abs() + 0.2 * (i as f32 * 2.7).cos().abs())
        });
    }
}

/// Bass is in the middle.
fn mirrored_bars(levels: &[f32; BANDS], count: usize) -> Vec<f32> {
    let half = count / 2;
    let step = BANDS as f32 / half as f32;
    let one = |i: usize| {
        let (from, to) = (i as f32 * step, (i + 1) as f32 * step);
        if step > 1.0 {
            // Use the loudest of the bands in each bar.
            return levels[from as usize..(to.ceil() as usize).min(BANDS)]
                .iter()
                .copied()
                .fold(0.0, f32::max);
        }
        let at = ((from + to) / 2.0 - 0.5).clamp(0.0, (BANDS - 1) as f32);
        egui::lerp(
            levels[at as usize]..=levels[(at as usize + 1).min(BANDS - 1)],
            at.fract(),
        )
    };
    (0..half).rev().chain(0..half).map(one).collect()
}

fn wave_points(levels: &[f32; BANDS], rect: Rect) -> Vec<Pos2> {
    let slots = 48;
    let floor = rect.bottom() - 2.0;
    let calm = mirrored_bars(levels, slots);
    let level = |i: isize| calm[i.clamp(0, slots as isize - 1) as usize];
    let mut knots = vec![pos2(rect.left(), floor)];
    knots.extend((0..slots as isize).map(|k| {
        let soft = 0.25 * level(k - 1) + 0.5 * level(k) + 0.25 * level(k + 1);
        pos2(
            rect.left() + (k as f32 + 0.5) / slots as f32 * rect.width(),
            floor - soft * rect.height() * 0.78,
        )
    }));
    knots.push(pos2(rect.right(), floor));
    let mut points = Vec::with_capacity(knots.len() * 6);
    for i in 0..knots.len() - 1 {
        let [a, b, c, d] = [
            knots[i.saturating_sub(1)],
            knots[i],
            knots[i + 1],
            knots[(i + 2).min(knots.len() - 1)],
        ];
        for step in 0..6 {
            let t = step as f32 / 6.0;
            let y = 0.5
                * (2.0 * b.y
                    + (c.y - a.y) * t
                    + (2.0 * a.y - 5.0 * b.y + 4.0 * c.y - d.y) * t * t
                    + (3.0 * b.y - a.y - 3.0 * c.y + d.y) * t * t * t);
            points.push(pos2(egui::lerp(b.x..=c.x, t), y.min(floor)));
        }
    }
    points.push(knots[knots.len() - 1]);
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_number_of_bars_is_mirrored_with_the_bass_in_the_middle() {
        let levels = std::array::from_fn(|i| 1.0 - i as f32 / BANDS as f32);
        for count in [8, 50, 144, 420] {
            let bars = mirrored_bars(&levels, count);
            assert_eq!(bars.len(), count);
            assert!((0..count).all(|i| bars[i] == bars[count - 1 - i]));
            assert!(bars[count / 2] > 0.95 && bars[0] <= 0.25);
        }
    }
}
