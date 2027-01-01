//! The player bar at the bottom of the window.
use super::*;

const BAR_TOOL_STEP: f32 = 34.0;
/// Mute, the mini player and the devices.
const EXTRA_BAR_TOOLS: f32 = 3.0;

/// The parts of the player bar that depend on its width.
struct BarLayout {
    /// The middle of the play button.
    center: f32,
    /// The width of the part with the play button.
    middle: f32,
    /// How visible shuffle and repeat are.
    modes: f32,
    extra_tools: f32,
}

impl BarLayout {
    /// The full player has everything that a narrow bar leaves out.
    pub fn new(ctx: &egui::Context, bar: Rect) -> Self {
        let fits = |id: &str, width: f32| {
            ctx.animate_bool_with_time(Id::unique(id), bar.width() >= width, REFLOW_TIME)
        };
        let (modes, extra_tools) = (fits("bar-modes", 600.0), fits("bar-tools", 700.0));
        let tools = 76.0 + BAR_TOOL_STEP * EXTRA_BAR_TOOLS * extra_tools;
        // A narrow bar has the play button off the middle, to leave more for the song's name.
        let roomy = egui::remap_clamp(bar.width(), 760.0..=940.0, 0.0..=1.0);
        let middle = egui::lerp(
            egui::lerp(200.0..=270.0, modes)..=(bar.width() * 0.42).clamp(260.0, 600.0),
            roomy,
        );
        let beside_tools = bar.right() - tools - 14.0 - middle / 2.0;
        Self {
            center: egui::lerp(beside_tools..=bar.center().x, roomy),
            middle,
            modes,
            extra_tools,
        }
    }
}

impl App {
    pub fn player_bar(&mut self, ui: &mut Ui, area: Rect) {
        let _cover = on_cover(true);
        let bar = bar_rect(area);
        self.paint_bar_backdrop(ui, bar);
        self.visualizer(
            ui,
            "bar",
            Rect::from_min_max(bar.min + vec2(20.0, 8.0), bar.max - vec2(20.0, 1.0)),
            1.1,
        );
        let soft = bar_ink();
        let y = bar.center().y;
        let BarLayout {
            center,
            middle,
            modes,
            extra_tools,
        } = BarLayout::new(ui.ctx(), bar);
        // Where the song's name has to end.
        let names_end = center - middle / 2.0;
        if let Some(track) = self.playback.track.clone() {
            self.bar_song(ui, bar, names_end - 40.0, &track);
        } else {
            self.bar_status(ui, bar, names_end - 30.0);
        }

        self.transport(ui, "bar", pos2(center, y - 12.0), 27.0, 52.0);
        if modes > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(modes);
                self.shuffle_button(ui, "bar", pos2(center - 98.0, y - 12.0), 17.0, soft);
                self.repeat_button(ui, "bar", pos2(center + 98.0, y - 12.0), 17.0, soft);
            });
        }
        let seek = Rect::from_center_size(pos2(center, y + 23.0), vec2(middle - 96.0, 5.0));
        self.bar_seek(ui, seek);
        self.bar_tools(ui, bar, center + middle / 2.0 + 14.0, extra_tools);
    }

    fn paint_bar_backdrop(&self, ui: &Ui, bar: Rect) {
        ui.painter().rect_filled(bar, 22.0, card_fill());
        let t = if self.backdrop_before.is_some() {
            ease_out(self.backdrop_changed_at.elapsed().as_secs_f32() / 0.7)
        } else {
            1.0
        };
        for (cover, alpha) in [(&self.backdrop_before, 1.0), (&self.backdrop, t)] {
            if let Some(cover) = cover {
                ui.painter()
                    .add(RectShape::filled(bar, 22.0, white(alpha)).with_texture(
                        cover.backdrop.id(),
                        Rect::from_min_max(pos2(0.0, 0.42), pos2(1.0, 0.58)),
                    ));
            }
        }
        ui.painter().rect(
            bar,
            22.0,
            Color32::from_black_alpha(70),
            Stroke::new(1.0, white(0.10)),
            StrokeKind::Inside,
        );
    }

    fn bar_song(&mut self, ui: &mut Ui, bar: Rect, end: f32, track: &Track) {
        let y = bar.center().y;
        let art = bar_cover_rect(bar);
        self.cover(ui, art, &track.art.small, 13.0);
        self.bar_cover(ui, art, track);
        let x = art.right() + 14.0;
        let names = end - x;
        let (id, at, font) = (Id::unique("bar-title"), pos2(x, y - 20.0), semibold(14.5));
        let (old_font, mut old_end) = (font.clone(), None);
        let title = self.song_line(
            ui,
            track,
            |t| t.name.clone(),
            |ui, old| {
                let old = text_line(ui, at, Align2::LEFT_TOP, names, old, old_font, fg());
                old_end = Some(old.right());
            },
            |_, ui| text_link(ui, id, at, names, &track.name, font, fg()),
        );
        if title.clicked() {
            self.open_page(&track.album.uri);
        }
        let (id, at) = (Id::unique("bar-song"), pos2(x, y + 2.0));
        self.song_artists(ui, id, at, names, track, regular(13.0), bar_ink());
        // The star slides to the end of the new name.
        let title_end = match (&self.song_fade, old_end) {
            (Some(fade), Some(old)) => egui::lerp(old..=title.rect.right(), fade.progress()),
            _ => title.rect.right(),
        };
        let star = (title_end + 20.0).max(x + 90.0).min(x + names + 18.0);
        if names > 40.0 {
            self.like_button(ui, "bar-star", pos2(star, y - 10.0), 16.0, &track.uri);
        }
    }

    fn bar_cover(&mut self, ui: &mut Ui, art: Rect, track: &Track) {
        let cover = ui
            .interact(art, Id::unique("bar-cover"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Open the big player");
        cover.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Open the big player")
        });
        if cover.hovered() || self.demo_hover {
            ui.painter()
                .rect_filled(art, 13.0, Color32::from_black_alpha(130));
            self.icons
                .paint(ui.painter(), Icon::Up, art.center(), 24.0, fg());
        }
        if cover.clicked() {
            self.player_open = true;
            self.request_lyrics();
        }
        cover.context_menu(|ui| {
            self.track_menu(ui, "", std::slice::from_ref(track));
        });
    }

    fn bar_status(&self, ui: &Ui, bar: Rect, end: f32) {
        let text = match &self.status {
            _ if self.route.is_some() => "Pick something to play.",
            Status::Ready => "Pick something to play.",
            Status::NeedsKey => "Set up the player to start.",
            Status::Pairing(_) => "Connect the player in Spotify.",
            Status::Failed(_) => "The player stopped.",
            Status::Restarting => "The player stopped. Restarting.",
            _ => "Starting the player.",
        };
        text_line(
            ui,
            pos2(bar.left() + 24.0, bar.center().y),
            Align2::LEFT_CENTER,
            end - bar.left(),
            text,
            medium(14.0),
            bar_ink(),
        );
    }

    fn bar_seek(&mut self, ui: &mut Ui, seek: Rect) {
        let at = self.seek_bar(ui, "bar-seek", seek);
        let length = self.playback.track.as_ref().map_or(0, |t| t.duration_ms);
        text_line(
            ui,
            pos2(seek.left() - 10.0, seek.center().y),
            Align2::RIGHT_CENTER,
            50.0,
            &format_time(at),
            medium(11.5),
            bar_ink(),
        );
        text_line(
            ui,
            pos2(seek.right() + 10.0, seek.center().y),
            Align2::LEFT_CENTER,
            50.0,
            &format_time(length),
            medium(11.5),
            bar_ink(),
        );
    }

    /// The buttons on the right, from the edge inwards. `left` is where they have to end, and `extra`
    /// how visible the ones are that only a wide window has.
    fn bar_tools(&mut self, ui: &mut Ui, bar: Rect, left: f32, extra: f32) {
        let y = bar.center().y;
        let mut right = bar.right() - 28.0;
        let on = |yes: bool| if yes { fg() } else { bar_ink() };
        let volume_shown = ui.ctx().animate_bool_with_time(
            Id::unique("bar-volume-fits"),
            right - left > 232.0,
            REFLOW_TIME,
        );
        ui.scope(|ui| {
            ui.multiply_opacity(volume_shown);
            if volume_shown > 0.0 {
                let end = right + 4.0;
                let volume = Rect::from_min_max(
                    pos2(end - 84.0 * volume_shown, y - 2.5),
                    pos2(end, y + 2.5),
                );
                self.volume_bar(ui, "bar-volume", volume);
                right -= 100.0 * volume_shown;
            }
        });
        if extra > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(extra);
                self.mute_button(ui, "bar-mute", pos2(right, y), 17.0);
                let mini = pos2(right - BAR_TOOL_STEP * extra, y);
                let label = format!("Mini player ({COMMAND_KEY}+M)");
                if self
                    .icon_button(
                        ui,
                        "bar-mini",
                        Icon::Mini,
                        mini,
                        17.0,
                        on(self.mini),
                        &label,
                    )
                    .clicked()
                {
                    self.set_mini(ui.ctx(), !self.mini || self.mini_closing_at.is_some());
                }
                let devices = pos2(right - BAR_TOOL_STEP * 2.0 * extra, y);
                self.device_button(ui, "bar-devices", devices, 17.0);
            });
        }
        right -= BAR_TOOL_STEP * EXTRA_BAR_TOOLS * extra;
        if self
            .icon_button(
                ui,
                "bar-queue",
                Icon::Queue,
                pos2(right, y),
                17.0,
                on(self.queue_open),
                &format!("Queue ({COMMAND_KEY}+U)"),
            )
            .clicked()
        {
            self.queue_open ^= true;
        }
        right -= BAR_TOOL_STEP;
        if self
            .icon_button(
                ui,
                "bar-lyrics",
                Icon::Lyrics,
                pos2(right, y),
                17.0,
                bar_ink(),
                &format!("Lyrics ({COMMAND_KEY}+L)"),
            )
            .clicked()
        {
            self.toggle_lyrics();
        }
        if self.sleep.is_some() && right - left > 40.0 {
            self.sleep_button(ui, "bar-sleep", pos2(right - BAR_TOOL_STEP, y), 17.0);
        }
    }
}

fn bar_ink() -> Color32 {
    white(0.66)
}

pub fn bar_rect(area: Rect) -> Rect {
    Rect::from_min_max(area.min + vec2(10.0, 6.0), area.max - vec2(10.0, 10.0))
}

pub fn bar_cover_rect(bar: Rect) -> Rect {
    Rect::from_center_size(pos2(bar.left() + 41.0, bar.center().y), Vec2::splat(58.0))
}
