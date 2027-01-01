//! The full player, which covers the window.
use super::*;

/// Where things go in the full player.
struct PlayerLayout {
    body: Rect,
    /// The cover without the lyrics.
    alone: Rect,
    /// The cover next to the lyrics.
    paired: Rect,
    /// The cover right now.
    art: Rect,
    gap: f32,
    /// The width of the controls next to the cover.
    beside: f32,
    /// The width of the cover's side when the lyrics are open.
    column: f32,
    column_left: f32,
    centered: f32,
    space: f32,
}

impl PlayerLayout {
    /// `split` goes from 0 to 1 as the controls move below the cover, and `centered` as that column
    /// moves to the middle.
    pub fn new(view: Rect, look: Look, split: f32, centered: f32) -> Self {
        let body = Rect::from_min_max(
            view.min + vec2(64.0, TOP_BAR_HEIGHT + 16.0),
            view.max - vec2(64.0, 64.0),
        );
        let tall = body.height().min(body.width() * 0.46).clamp(150.0, 640.0);
        // A record needs extra room for its arm.
        let arm = if look == Look::Vinyl {
            record::ARM_OVERHANG / 2.0
        } else {
            0.0
        };
        let space = (body.width() * 0.06).clamp(36.0, 88.0);
        let gap = if arm > 0.0 {
            space.max(tall * arm + 30.0)
        } else {
            space
        };
        let beside = (body.width() - tall - gap).min(560.0);
        let alone = Rect::from_min_size(
            pos2(
                body.center().x - (tall + gap + beside) / 2.0,
                body.center().y - tall / 2.0,
            ),
            Vec2::splat(tall),
        );
        const UNDER: f32 = 196.0;
        let column = (body.width() * 0.36).clamp(240.0, 450.0);
        let column_left = body.left() + (body.width() - column) / 2.0 * centered;
        let slim = (column / (1.0 + arm * 2.0))
            .min(body.height() - UNDER)
            .max(110.0);
        let paired = Rect::from_min_size(
            pos2(
                column_left + (column - slim) / 2.0,
                body.center().y - (slim + UNDER) / 2.0,
            ),
            Vec2::splat(slim),
        );
        let art = lerp_rect(alone, paired, split);

        Self {
            body,
            alone,
            paired,
            art,
            gap,
            beside,
            column,
            column_left,
            centered,
            space,
        }
    }
}

impl App {
    /// `t` animates from 0, the shape of `from` (the player bar), to 1, the full window.
    pub fn now_playing(&mut self, ui: &mut Ui, view: Rect, from: Rect, t: f32) {
        let round = self.corner_radius(ui.ctx()) as f32;
        self.paint_sheet(ui, lerp_rect(from, view, t), round, t);
        let come = arrival(t);
        let opacity = come * ui.opacity();
        let slide = vec2(0.0, (1.0 - come) * 46.0);
        let words = self.is_showing_lyrics();
        let split = ui.ctx().animate_bool_with_time_and_easing(
            Id::unique("split"),
            words || !self.lyrics_fit,
            0.36,
            ease_in_out,
        );
        let centered = ui.ctx().animate_bool_with_time_and_easing(
            Id::unique("centered"),
            !self.lyrics_fit,
            0.36,
            ease_in_out,
        );
        let look = self.settings.look;
        let Some(track) = self.playback.track.clone() else {
            text_line(
                ui,
                view.center(),
                Align2::CENTER_CENTER,
                400.0,
                "Pick something to play.",
                medium(16.0),
                white(0.7 * come),
            );
            ui.scope(|ui| {
                ui.set_opacity(come);
                self.player_top(ui, view);
            });
            return;
        };
        let layout = PlayerLayout::new(view, look, split, centered);
        ui.scope(|ui| {
            ui.set_opacity(opacity);
            if look == Look::Poster {
                self.poster_view(
                    ui,
                    view,
                    &track,
                    egui::lerp(0.56..=0.46, split),
                    round as u8,
                    !words && self.lyrics_fit,
                );
            }
            if self.settings.visualizer != Visualizer::Off {
                let high = (view.height() * 0.2).clamp(80.0, 180.0);
                self.visualizer(
                    ui,
                    "big",
                    Rect::from_min_max(pos2(view.left(), view.bottom() - high), view.max)
                        .translate(slide),
                    1.3,
                );
            }
        });
        self.moving_cover(ui, view, from, layout.art, &track, t);
        self.player_panels(ui, &layout, &track, split, slide, opacity);
        ui.scope(|ui| {
            ui.set_opacity(opacity);
            self.player_top(ui, view);
        });
    }

    /// The background, growing from the player bar.
    fn paint_sheet(&mut self, ui: &mut Ui, sheet: Rect, round: f32, t: f32) {
        let right = if self.queue_open { 0.0 } else { round };
        let corner = |end: f32| egui::lerp(22.0..=end, t) as u8;
        ui.set_clip_rect(sheet);
        ui.set_opacity((t * 14.0).min(1.0));
        self.paint_backdrop(
            ui,
            sheet,
            CornerRadius {
                nw: corner(round),
                sw: corner(round),
                ne: corner(right),
                se: corner(right),
            },
        );
        if t < 1.0 {
            ui.painter().rect_filled(
                sheet,
                corner(round),
                Color32::from_black_alpha((70.0 * (1.0 - t)) as u8),
            );
        }
    }

    /// The bar's cover on its way to its place in the full player.
    fn moving_cover(
        &mut self,
        ui: &mut Ui,
        view: Rect,
        from: Rect,
        art: Rect,
        track: &Track,
        t: f32,
    ) {
        let (come, still) = (arrival(t), ui.opacity());
        let was = bar_cover_rect(from);
        let rest = ui.ctx().animate_bool_with_time_and_easing(
            Id::unique("rest"),
            !self.playback.playing,
            0.35,
            ease_in_out,
        );
        match self.settings.look {
            Look::Cover => {
                let place = lerp_rect(was, art.scale_from_center(1.0 - 0.07 * rest), t);
                self.song_cover(ui, place, egui::lerp(13.0..=16.0, t), t);
            }
            Look::Vinyl => {
                let end = record::RecordLayout::new(art).label();
                // The bar's cover becomes the record's label.
                let rect = lerp_rect(was, end, t);
                if t < 1.0 {
                    ui.scope(|ui| {
                        ui.set_opacity((1.0 - come) * still);
                        self.song_cover(ui, rect, egui::lerp(13.0..=rect.width() / 2.0, t), 0.0);
                    });
                }
                let place = record::RecordLayout::area_for_label(rect);
                ui.scope(|ui| {
                    ui.set_opacity(come * still);
                    self.record(ui, "big", place, track);
                });
            }
            Look::Poster => {
                if t < 1.0 {
                    let rect = lerp_rect(
                        was,
                        Rect::from_center_size(
                            pos2(view.left() + view.width() * 0.25, view.center().y),
                            Vec2::splat(view.height()),
                        ),
                        t,
                    );
                    ui.scope(|ui| {
                        ui.set_opacity((1.0 - come) * still);
                        self.song_cover(ui, rect, 13.0, 0.0);
                    });
                }
            }
        }
    }

    /// The controls, beside the cover or below it with the lyrics on the right.
    fn player_panels(
        &mut self,
        ui: &mut Ui,
        layout: &PlayerLayout,
        track: &Track,
        split: f32,
        slide: Vec2,
        opacity: f32,
    ) {
        if split < 0.6 {
            ui.scope(|ui| {
                ui.set_opacity((1.0 - split / 0.6) * opacity);
                const TALL: f32 = 284.0;
                let panel = Rect::from_min_size(
                    pos2(
                        layout.alone.right() + layout.gap,
                        layout.alone.center().y - TALL / 2.0,
                    ),
                    vec2(layout.beside, TALL),
                )
                .translate(slide);
                self.controls(ui, "np", panel, track, true);
            });
        }
        if split > 0.4 {
            let show = (split - 0.4) / 0.6 * opacity;
            ui.scope(|ui| {
                ui.set_opacity(show);
                let panel = Rect::from_min_size(
                    pos2(layout.column_left, layout.paired.bottom() + 22.0),
                    vec2(layout.column, 174.0),
                )
                .translate(slide);
                self.controls(ui, "npw", panel, track, false);
            });
            let show = show * (1.0 - layout.centered);
            if show <= 0.0 {
                return;
            }
            let side = Rect::from_min_max(
                pos2(
                    layout.body.left() + layout.column + layout.space,
                    layout.body.top(),
                ),
                layout.body.max,
            )
            .translate(slide);
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(side).id_salt("side"),
                |ui| {
                    ui.set_opacity(show);
                    self.lyrics_view(ui, side);
                },
            );
        }
    }

    fn player_top(&mut self, ui: &mut Ui, view: Rect) {
        let y = view.top() + 28.0;
        let soft = white(0.72);
        let mut x = view.left() + 30.0;
        if self
            .icon_button(
                ui,
                "down",
                Icon::Down,
                pos2(x, y),
                19.0,
                white(0.9),
                "Close (Esc)",
            )
            .clicked()
        {
            self.player_open = false;
        }
        x += 44.0;
        // Leave room for the window buttons, unless the queue is there.
        let queue = ui.ctx().content_rect().right() - view.right();
        let end = view.right() - (146.0 - queue).max(24.0);
        let fits = |id: &str, space: f32| {
            ui.ctx()
                .animate_bool_with_time(Id::unique(id), end - view.left() >= space, REFLOW_TIME)
        };
        let (volume_shown, looks_shown) =
            (fits("np-volume-fits", 440.0), fits("np-looks-fit", 320.0));
        if looks_shown > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(looks_shown);
                self.player_look_buttons(ui, pos2(x, y), soft);
            });
        }

        let mut x = end;
        if volume_shown > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(volume_shown);
                let left = end - 104.0 * volume_shown;
                let volume = Rect::from_min_max(pos2(left, y - 2.5), pos2(end, y + 2.5));
                self.volume_bar(ui, "np-volume", volume);
            });
            x -= 124.0 * volume_shown;
        }
        self.mute_button(ui, "np-mute", pos2(x, y), 17.0);
        x -= 36.0;
        if self
            .icon_button(
                ui,
                "np-mini",
                Icon::Mini,
                pos2(x, y),
                17.0,
                if self.mini { white(1.0) } else { soft },
                &format!("Mini player ({COMMAND_KEY}+M)"),
            )
            .clicked()
        {
            self.set_mini(ui.ctx(), !self.mini || self.mini_closing_at.is_some());
        }
        x -= 34.0;
        self.device_button(ui, "np-devices", pos2(x, y), 17.0);
        x -= 34.0;
        self.panel_button(
            ui,
            "np-queue",
            Icon::Queue,
            pos2(x, y),
            self.queue_open,
            &format!("Queue ({COMMAND_KEY}+U)"),
            |a| a.queue_open ^= true,
        );
        x -= 34.0;
        self.panel_button(
            ui,
            "np-lyrics",
            Icon::Lyrics,
            pos2(x, y),
            self.is_showing_lyrics(),
            &format!("Lyrics ({COMMAND_KEY}+L)"),
            Self::toggle_lyrics,
        );
    }

    fn player_look_buttons(&mut self, ui: &mut Ui, at: Pos2, color: Color32) {
        let step = vec2(34.0, 0.0);
        self.look_button(ui, "look", at, 17.0);
        let off = self.settings.visualizer == Visualizer::Off;
        let label = format!("Visualizer: {}", self.settings.visualizer.name());
        let button = self.icon_button(
            ui,
            "style",
            Icon::Wave,
            at + step,
            17.0,
            if off { white(0.4) } else { color },
            &label,
        );
        egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.visualizer_menu(ui));
        self.sleep_button(ui, "np-sleep", at + step * 2.0, 17.0);
    }

    fn panel_button(
        &mut self,
        ui: &mut Ui,
        id: &str,
        icon: Icon,
        at: Pos2,
        on: bool,
        label: &str,
        act: fn(&mut Self),
    ) {
        let t = ui
            .ctx()
            .animate_bool_with_time(ui.scope_id().with((id, "lit")), on, 0.15);
        if t > 0.0 {
            ui.painter().rect_filled(
                Rect::from_center_size(at, Vec2::splat(29.0)),
                8.0,
                white(0.2 * t),
            );
        }
        if self
            .icon_button(
                ui,
                id,
                icon,
                at,
                17.0,
                white(egui::lerp(0.72..=1.0, t)),
                label,
            )
            .clicked()
        {
            act(self);
        }
    }

    /// `full` uses larger sizes.
    pub fn controls(&mut self, ui: &mut Ui, id: &str, area: Rect, track: &Track, full: bool) {
        let (x, width) = (area.left(), area.width());
        let mut y = area.top();
        let (big, small) = if full { (36.0, 21.0) } else { (21.0, 15.5) };
        if full {
            let from = self
                .playback_source()
                .map_or("Now playing".to_owned(), |s| format!("Playing from {s}"));
            text_line(
                ui,
                pos2(x, y),
                Align2::LEFT_TOP,
                width,
                &from,
                medium(14.0),
                white(0.75),
            );
            y += 28.0;
        }
        let names = width - 78.0;
        let sizes = (if full { 24.0 } else { 17.0 }, big);
        self.song_title(
            ui,
            Id::unique((id, "title")),
            pos2(x, y),
            names,
            sizes,
            track,
        );
        let mid = y + big * 0.62;
        self.like_button(
            ui,
            &format!("{id}-star"),
            pos2(x + width - 48.0, mid),
            if full { 21.0 } else { 18.0 },
            &track.uri,
        );
        let more = self.icon_button(
            ui,
            (id, "more"),
            Icon::More,
            pos2(x + width - 12.0, mid),
            if full { 21.0 } else { 18.0 },
            white(0.72),
            "More",
        );
        egui::Popup::menu(&more).show(|ui| self.track_menu(ui, "", std::slice::from_ref(track)));
        y += big * 1.3;
        let (names_id, at) = (Id::unique((id, "song")), pos2(x, y));
        self.song_artists(ui, names_id, at, width, track, regular(small), white(0.72));
        y += small * 1.35;
        if full {
            y += 8.0;
            if !track.album.name.is_empty() {
                self.song_album(ui, Id::unique((id, "album")), pos2(x, y), width, track);
            }
            y += 50.0;
        } else {
            y += 22.0;
        }
        self.seek_and_transport(ui, id, pos2(x, y), width, track.duration_ms, full);
    }

    /// `sizes` are the smallest and the largest size of its letters.
    fn song_title(
        &mut self,
        ui: &mut Ui,
        id: Id,
        at: Pos2,
        width: f32,
        sizes: (f32, f32),
        track: &Track,
    ) {
        let fit = |ui: &Ui, name: &str| {
            let size = fitting_size(ui, name, bold, sizes, width);
            // A smaller title stands on the same line.
            (at + vec2(0.0, (sizes.1 - size) * 0.9), bold(size))
        };
        let title = self.song_line(
            ui,
            track,
            |t| t.name.clone(),
            |ui, old| {
                let (at, font) = fit(ui, old);
                text_line(ui, at, Align2::LEFT_TOP, width, old, font, fg());
            },
            |_, ui| {
                let (at, font) = fit(ui, &track.name);
                text_link(ui, id, at, width, &track.name, font, fg())
            },
        );
        if title.clicked() {
            self.open_page(&track.album.uri);
        }
    }

    fn song_album(&mut self, ui: &mut Ui, id: Id, at: Pos2, width: f32, track: &Track) {
        let (font, color) = (regular(15.0), white(0.5));
        let old_font = font.clone();
        let album = self.song_line(
            ui,
            track,
            |t| t.album.name.clone(),
            |ui, old| {
                text_line(ui, at, Align2::LEFT_TOP, width, old, old_font, color);
            },
            |_, ui| text_link(ui, id, at, width, &track.album.name, font, color),
        );
        if album.clicked() {
            self.open_page(&track.album.uri);
        }
    }

    fn seek_and_transport(
        &mut self,
        ui: &mut Ui,
        id: &str,
        at: Pos2,
        width: f32,
        length_ms: u64,
        full: bool,
    ) {
        let Pos2 { x, mut y } = at;
        let position = self.seek_bar(
            ui,
            &format!("{id}-seek"),
            Rect::from_min_size(pos2(x, y), vec2(width, 5.0)),
        );
        text_line(
            ui,
            pos2(x, y + 14.0),
            Align2::LEFT_TOP,
            80.0,
            &format_time(position),
            medium(12.5),
            white(0.6),
        );
        text_line(
            ui,
            pos2(x + width, y + 14.0),
            Align2::RIGHT_TOP,
            80.0,
            &format_time(length_ms),
            medium(12.5),
            white(0.6),
        );
        y += if full { 62.0 } else { 50.0 };
        let size = if full { 38.0 } else { 32.0 };
        let gap = (width * 0.2).min(size * 2.1);
        let middle = pos2(x + width / 2.0, y);
        self.transport(ui, id, middle, size, gap);
        let out = gap + (width * 0.17).min(size * 1.8);
        self.shuffle_button(ui, id, middle - vec2(out, 0.0), size * 0.54, white(0.6));
        self.repeat_button(ui, id, middle + vec2(out, 0.0), size * 0.54, white(0.6));
    }

    /// The cover fills the window, with the current lyric at the bottom.
    fn poster_view(
        &mut self,
        ui: &mut Ui,
        view: Rect,
        track: &Track,
        part: f32,
        round: u8,
        sung: bool,
    ) {
        let area = Rect::from_min_size(view.min, vec2(view.width() * part, view.height()));
        let Some(cover) = self.covers.get(&track.art.large) else {
            return;
        };
        let mesh = faded_cover_mesh(area, cover.texture.id(), round as f32, |x, y| {
            let side = 1.0 - ((x - 0.55) / 0.45).clamp(0.0, 1.0);
            let foot = 1.0
                - ((y - if sung { 0.6 } else { 0.42 }) / 0.3).clamp(0.0, 1.0)
                    * if sung { 0.75 } else { 0.9 };
            side * side * (3.0 - 2.0 * side) * foot
        });
        ui.painter().add(mesh);
        if round > 0 {
            ui.painter().rect_stroke(
                view,
                round,
                Stroke::new(1.0, white(0.09)),
                StrokeKind::Inside,
            );
        }
        if !sung {
            return;
        }
        let bottom = pos2(view.left() + 56.0, view.bottom() - 60.0);
        self.poster_line(ui, bottom, area.width() * 0.72);
    }
}

/// How far the full player's contents have appeared. They follow the background.
fn arrival(t: f32) -> f32 {
    ((t - 0.4) / 0.6).clamp(0.0, 1.0)
}
