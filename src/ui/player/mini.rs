//! What the mini player shows.
use super::*;

impl App {
    fn mini_art(&self, window: Rect, shape: MiniShape) -> Rect {
        let vinyl = self.settings.look == Look::Vinyl;
        match shape {
            MiniShape::Strip => {
                let size = window.height() - 26.0;
                Rect::from_min_size(window.min + vec2(9.0, 8.0), Vec2::splat(size))
            }
            MiniShape::Cover if vinyl => Rect::from_center_size(
                window.center(),
                Vec2::splat(
                    (window.height() - 20.0)
                        .min((window.width() - 12.0) / (1.0 + record::ARM_OVERHANG)),
                ),
            ),
            MiniShape::Cover => window,
            MiniShape::Full => {
                let size = (window.width() - 72.0)
                    .min(window.height() - 226.0)
                    .max(80.0);
                let art = Rect::from_center_size(
                    pos2(window.center().x, window.top() + 46.0 + size / 2.0),
                    Vec2::splat(size),
                );
                if !vinyl {
                    return art;
                }
                Rect::from_center_size(
                    art.center(),
                    Vec2::splat(size.min((window.width() - 12.0) / (1.0 + record::ARM_OVERHANG))),
                )
            }
        }
    }

    fn mini_tools(&mut self, ui: &mut Ui, at: Pos2, step: f32, shape: MiniShape) {
        let label = match shape {
            MiniShape::Full => "Just the cover",
            MiniShape::Cover => "A thin strip",
            MiniShape::Strip => "Full size",
        };
        if self
            .icon_button(ui, "mini-size", Icon::Mini, at, 14.0, white(0.85), label)
            .clicked()
        {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::InnerSize(shape.next_size()));
        }
        if self
            .icon_button(
                ui,
                "mini-big",
                Icon::Max,
                at + vec2(step, 0.0),
                13.0,
                white(0.85),
                "Open the big player",
            )
            .clicked()
        {
            self.expand_from_mini(ui.ctx());
        }
        if self
            .icon_button(
                ui,
                "mini-close",
                Icon::Close,
                at + vec2(step * 2.0, 0.0),
                13.0,
                white(0.85),
                "Close the mini player",
            )
            .clicked()
        {
            self.set_mini(ui.ctx(), false);
        }
    }

    fn mini_cover(&mut self, ui: &mut Ui, window: Rect, track: &Track) {
        let art = self.mini_art(window, MiniShape::Cover);
        if self.settings.look == Look::Vinyl {
            self.record(ui, "mini", art, track);
        } else if let Some(cover) = self.covers.get(&track.art.large) {
            ui.painter().add(
                RectShape::filled(window, 12.0, white(1.0))
                    .with_texture(cover.texture.id(), filling_part(window.size())),
            );
        }
        let is_seeking_here = self.seeking.is_some() && self.seeking_in == ui.ctx().viewport_id();
        let over = ui.rect_contains_pointer(window) || is_seeking_here || self.demo_hover;
        let t = ui
            .ctx()
            .animate_bool_with_time(Id::unique("mini-over"), over, 0.15);
        if t == 0.0 {
            return;
        }
        ui.scope(|ui| {
            ui.set_opacity(ui.opacity() * t);
            ui.painter().rect_filled(
                window,
                self.corner_radius(ui.ctx()),
                Color32::from_black_alpha(150),
            );
            self.look_button(ui, "mini-look", window.min + vec2(20.0, 20.0), 15.0);
            self.mini_tools(
                ui,
                pos2(window.right() - 76.0, window.top() + 20.0),
                28.0,
                MiniShape::Cover,
            );
            let size = (window.width() * 0.14).clamp(20.0, 34.0);
            self.transport(
                ui,
                "mini",
                window.center(),
                size,
                (window.width() * 0.27).min(size * 2.4),
            );
            let (left, right, y) = (
                window.left() + 16.0,
                window.right() - 16.0,
                window.bottom() - 17.0,
            );
            if window.height() >= 170.0 {
                text_line(
                    ui,
                    pos2(left, y - 34.0),
                    Align2::LEFT_CENTER,
                    right - left,
                    &track.name,
                    semibold(13.0),
                    fg(),
                );
                text_line(
                    ui,
                    pos2(left, y - 17.0),
                    Align2::LEFT_CENTER,
                    right - left,
                    &track.artist_names(),
                    regular(11.5),
                    white(0.72),
                );
            }
            self.seek_bar(
                ui,
                "mini-seek",
                Rect::from_min_max(pos2(left, y - 2.0), pos2(right, y + 2.0)),
            );
        });
    }

    fn mini_strip(&mut self, ui: &mut Ui, window: Rect, track: &Track) {
        self.visualizer(
            ui,
            "mini",
            Rect::from_min_max(
                pos2(window.left() + 6.0, window.top() + 14.0),
                window.max - vec2(6.0, 1.0),
            ),
            0.6,
        );
        let art = self.mini_art(window, MiniShape::Strip);
        if self.settings.look == Look::Vinyl {
            self.record(ui, "mini", art, track);
        } else {
            self.song_cover(ui, art, 9.0, 0.0);
        }
        let y = art.center().y;
        let size = (art.height() * 0.4).clamp(18.0, 28.0);
        let gap = size * 1.7;
        let middle = window.right() - 16.0 - gap - size / 2.0;
        self.transport(ui, "mini", pos2(middle, y), size, gap);
        let left = art.right()
            + 12.0
            + if self.settings.look == Look::Vinyl {
                art.width() / 2.0 * record::ARM_OVERHANG
            } else {
                0.0
            };
        let width = middle - gap - size / 2.0 - 12.0 - left;
        text_line(
            ui,
            pos2(left, y - 9.0),
            Align2::LEFT_CENTER,
            width,
            &track.name,
            semibold(13.5),
            fg(),
        );
        let over = ui.rect_contains_pointer(window) || self.demo_hover;
        let t = ui
            .ctx()
            .animate_bool_with_time(Id::unique("mini-over"), over, 0.15);
        if t < 1.0 {
            text_line(
                ui,
                pos2(left, y + 10.0),
                Align2::LEFT_CENTER,
                width,
                &track.artist_names(),
                regular(12.0),
                white(0.7 * (1.0 - t)),
            );
        }
        if t > 0.0 {
            ui.scope(|ui| {
                ui.set_opacity(ui.opacity() * t);
                self.mini_tools(ui, pos2(left + 7.0, y + 11.0), 28.0, MiniShape::Strip);
                if width > 100.0 {
                    self.look_button(ui, "mini-look", pos2(left + 91.0, y + 11.0), 14.0);
                }
            });
        }
        self.seek_bar(
            ui,
            "mini-seek",
            Rect::from_min_max(
                pos2(window.left() + 12.0, window.bottom() - 11.0),
                pos2(window.right() - 12.0, window.bottom() - 7.0),
            ),
        );
    }

    pub fn mini_player(&mut self, ui: &mut Ui, window: Rect, shape: MiniShape) {
        self.paint_backdrop(ui, window, CornerRadius::same(12));
        let track = self.playback.track.clone();
        let look = self.settings.look;
        if shape != MiniShape::Full
            && let Some(track) = &track
        {
            if shape == MiniShape::Cover {
                self.mini_cover(ui, window, track);
            } else {
                self.mini_strip(ui, window, track);
            }
            ui.painter().rect_stroke(
                window,
                12,
                Stroke::new(1.0, white(0.12)),
                StrokeKind::Inside,
            );
            return;
        }
        if look == Look::Poster
            && let Some(cover) = track.as_ref().and_then(|t| self.covers.get(&t.art.large))
        {
            let area = Rect::from_min_size(window.min, vec2(window.width(), window.height() * 0.8));
            ui.painter()
                .add(faded_cover_mesh(area, cover.texture.id(), 12.0, |_, y| {
                    1.0 - ease_out((y - 0.5) / 0.5)
                }));
        }
        ui.painter().rect_stroke(
            window,
            12,
            Stroke::new(1.0, white(0.12)),
            StrokeKind::Inside,
        );
        self.visualizer(
            ui,
            "mini",
            Rect::from_min_max(
                pos2(window.left() + 6.0, window.bottom() - 84.0),
                window.max - vec2(6.0, 1.0),
            ),
            1.0,
        );
        let top = window.top() + 22.0;
        self.mini_tools(ui, pos2(window.right() - 82.0, top), 29.0, MiniShape::Full);
        self.look_button(ui, "mini-look", pos2(window.left() + 24.0, top), 16.0);
        let Some(track) = track else {
            text_line(
                ui,
                window.center(),
                Align2::CENTER_CENTER,
                window.width() - 40.0,
                "Pick something to play.",
                medium(14.0),
                white(0.7),
            );
            return;
        };
        let art = self.mini_art(window, MiniShape::Full);
        match look {
            Look::Cover => self.song_cover(ui, art, 16.0, 1.0),
            Look::Vinyl => self.record(ui, "mini", art, &track),
            Look::Poster => {}
        }
        self.mini_controls(ui, window, art.bottom() + 24.0, &track);
    }

    fn mini_controls(&mut self, ui: &mut Ui, window: Rect, top: f32, track: &Track) {
        let (left, right) = (window.left() + 26.0, window.right() - 26.0);
        let mut y = top;
        text_line(
            ui,
            pos2(left, y),
            Align2::LEFT_CENTER,
            right - left - 40.0,
            &track.name,
            bold(15.5),
            fg(),
        );
        text_line(
            ui,
            pos2(left, y + 20.0),
            Align2::LEFT_CENTER,
            right - left - 40.0,
            &track.artist_names(),
            regular(13.0),
            white(0.66),
        );
        self.like_button(
            ui,
            "mini-star",
            pos2(right - 8.0, y + 10.0),
            17.0,
            &track.uri,
        );
        y += 46.0;
        self.seek_bar(
            ui,
            "mini-seek",
            Rect::from_min_max(pos2(left, y - 2.0), pos2(right, y + 2.0)),
        );
        y += 34.0;
        self.transport(ui, "mini", pos2(window.center().x, y), 26.0, 56.0);
        self.shuffle_button(ui, "mini", pos2(left + 8.0, y), 16.0, white(0.6));
        self.repeat_button(ui, "mini", pos2(right - 8.0, y), 16.0, white(0.6));
        let words = self.current_line_text();
        text_line(
            ui,
            pos2(window.center().x, (y + 44.0).min(window.bottom() - 18.0)),
            Align2::CENTER_CENTER,
            window.width() - 36.0,
            &words,
            semibold(13.0),
            white(0.9),
        );
    }
}
