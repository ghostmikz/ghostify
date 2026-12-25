//! The player bar, full player, mini player, lyrics, queue and visualizer.
use super::*;
use crate::{platform::COMMAND_KEY, spectrum::BANDS};
use eframe::egui::{
    Pos2,
    epaint::{Mesh, PathStroke, RectShape},
};

/// The height a window needs before the menu of records fits in it.
const RECORD_MENU_SPACE: f32 = 340.0;
const MAX_BLUR: u8 = 24;
const QUEUE_STEP: f32 = 54.0;

/// How far the full player's contents have appeared. They follow the background.
fn arrival(t: f32) -> f32 {
    ((t - 0.4) / 0.6).clamp(0.0, 1.0)
}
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
    fn new(view: Rect, look: Look, split: f32, centered: f32) -> Self {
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
    fn new(ctx: &egui::Context, bar: Rect) -> Self {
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
fn queue_heading(ui: &mut Ui, x: f32, text: &str) -> Rect {
    let row_rect = pages::allocate_space(ui, 44.0);
    text_line(
        ui,
        pos2(x, row_rect.center().y + 3.0),
        Align2::LEFT_CENTER,
        QUEUE_PANEL_WIDTH - 36.0,
        text,
        bold(17.0),
        fg(),
    );
    row_rect
}
fn bar_ink() -> Color32 {
    white(0.66)
}

impl App {
    pub fn update_backdrop(&mut self, ctx: &egui::Context) {
        let Some(url) = self.playback.track.as_ref().map(|t| t.art.large.clone()) else {
            return;
        };
        let Some(cover) = self.covers.get(&url) else {
            return;
        };
        if self
            .backdrop
            .as_ref()
            .is_none_or(|b| !Arc::ptr_eq(b, &cover))
        {
            self.backdrop_before = self.backdrop.replace(cover);
            self.backdrop_changed_at = Instant::now();
        }
        if self.backdrop_before.is_some() {
            if self.backdrop_changed_at.elapsed() > Duration::from_millis(700) {
                self.backdrop_before = None;
            }
            ctx.request_repaint();
        }
    }
    fn paint_backdrop(&mut self, ui: &Ui, rect: Rect, round: CornerRadius) {
        ui.painter()
            .rect_filled(rect, round, Color32::from_rgb(20, 20, 20));
        let t = ease_out(self.backdrop_changed_at.elapsed().as_secs_f32() / 0.7);
        for (cover, alpha) in [
            (&self.backdrop_before, 1.0),
            (
                &self.backdrop,
                if self.backdrop_before.is_some() {
                    t
                } else {
                    1.0
                },
            ),
        ] {
            if let Some(cover) = cover {
                paint_texture(ui, rect, round, cover.backdrop.id(), white(alpha));
            }
        }
    }
    pub fn cached_texture(
        &self,
        ctx: &egui::Context,
        name: impl std::hash::Hash + std::fmt::Debug,
        make: impl FnOnce() -> egui::ColorImage,
    ) -> egui::TextureId {
        let id = Id::unique(("kept", &name));
        if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            return texture.id();
        }
        let options = egui::TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR
        };
        let texture = ctx.load_texture(format!("{name:?}"), make(), options);
        let result = texture.id();
        ctx.data_mut(|d| d.insert_temp(id, texture));
        result
    }

    fn seek_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) -> u64 {
        let length = self.playback.track.as_ref().map_or(0, |t| t.duration_ms);
        let position = self.position();
        let value = if length == 0 {
            0.0
        } else {
            position as f32 / length as f32
        };
        match self.slider(ui, id, rect, self.seeking.unwrap_or(value), "Position") {
            Some((at, true)) => {
                self.seeking = None;
                if length > 0 {
                    self.seek((at as f64 * length as f64) as u64);
                }
            }
            Some((at, false)) => self.start_seeking(ui, at),
            None => {
                if !self.needle_held && !self.is_seeking_elsewhere(ui) {
                    self.seeking = None
                }
            }
        }
        self.seeking
            .map_or(position, |at| (at as f64 * length as f64) as u64)
    }
    pub fn start_seeking(&mut self, ui: &Ui, at: f32) {
        self.seeking = Some(at);
        self.seeking_in = ui.ctx().viewport_id();
    }
    /// Both windows show the position, but only the one being dragged in may end the drag. A window
    /// that closes during a drag never ends it, so check the button too.
    fn is_seeking_elsewhere(&self, ui: &Ui) -> bool {
        self.seeking_in != ui.ctx().viewport_id()
            && ui
                .ctx()
                .input_for(self.seeking_in, |i| i.pointer.primary_down())
    }
    fn volume_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) {
        if let Some((at, done)) =
            self.slider(ui, id, rect, self.playback.volume as f32 / 100.0, "Volume")
        {
            self.set_volume((at * 100.0).round() as u8, done);
        } else if ui.rect_contains_pointer(rect.expand(12.0)) {
            let turn = ui.input(|i| i.smooth_scroll_delta().y);
            if turn.abs() > 0.5 {
                self.set_volume(
                    (self.playback.volume as f32 + turn.signum() * 2.0).clamp(0.0, 100.0) as u8,
                    false,
                );
            }
        }
    }
    fn transport(&mut self, ui: &mut Ui, id: &str, center: Pos2, size: f32, gap: f32) {
        let icon = if self.playback.playing {
            Icon::Pause
        } else {
            Icon::Play
        };
        if self
            .icon_button(
                ui,
                (id, "prev"),
                Icon::Previous,
                center - vec2(gap, 0.0),
                size * 0.86,
                fg(),
                "Previous",
            )
            .clicked()
        {
            if self.position() > 4000 {
                self.seek(0);
            } else {
                self.send_command(Cmd::Previous);
            }
        }
        if self
            .icon_button(
                ui,
                (id, "play"),
                icon,
                center,
                size,
                fg(),
                if self.playback.playing {
                    "Pause"
                } else {
                    "Play"
                },
            )
            .clicked()
        {
            self.play_pause();
        }
        if self
            .icon_button(
                ui,
                (id, "next"),
                Icon::Next,
                center + vec2(gap, 0.0),
                size * 0.86,
                fg(),
                "Next",
            )
            .clicked()
        {
            self.send_command(Cmd::Next);
        }
    }
    fn shuffle_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
        let on = self.playback.shuffle;
        if self
            .icon_button(
                ui,
                (id, "shuffle"),
                Icon::Shuffle,
                at,
                size,
                if on { fg() } else { off },
                "Shuffle",
            )
            .clicked()
        {
            self.toggle_shuffle();
        }
        if on {
            ui.painter()
                .circle_filled(at + vec2(0.0, size * 0.78), 1.8, fg());
        }
    }
    fn repeat_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
        let mode = self.playback.repeat;
        let label = match mode {
            Repeat::Off => "Repeat",
            Repeat::Context => "Repeating all",
            Repeat::Track => "Repeating this song",
        };
        if self
            .icon_button(
                ui,
                (id, "repeat"),
                Icon::Repeat,
                at,
                size,
                if mode == Repeat::Off { off } else { fg() },
                label,
            )
            .clicked()
        {
            self.cycle_repeat();
        }
        match mode {
            Repeat::Off => {}
            Repeat::Context => {
                ui.painter()
                    .circle_filled(at + vec2(0.0, size * 0.78), 1.8, fg());
            }
            Repeat::Track => {
                text_line(
                    ui,
                    at + vec2(0.0, size * 0.86),
                    Align2::CENTER_CENTER,
                    20.0,
                    "1",
                    bold(10.0),
                    fg(),
                );
            }
        }
    }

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
        let title = text_link(
            ui,
            Id::unique("bar-title"),
            pos2(x, y - 20.0),
            names,
            &track.name,
            semibold(14.5),
            fg(),
        );
        if title.clicked() {
            self.open_page(&track.album.uri);
        }
        if let Some(artist) = track.artists.first()
            && text_link(
                ui,
                Id::unique("bar-artist"),
                pos2(x, y + 2.0),
                names,
                &track.artist_names(),
                regular(13.0),
                bar_ink(),
            )
            .clicked()
        {
            self.open_page(&artist.uri);
        }
        let star = (title.rect.right() + 20.0)
            .max(x + 90.0)
            .min(x + names + 18.0);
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
    fn like_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, uri: &str) {
        let liked = self.liked.get(uri).copied().unwrap_or(false);
        let burst = self.like_burst.as_ref().and_then(|b| b.progress(uri));
        if let Some(t) = burst {
            motion::paint_sparks(ui.painter(), at, size, t);
            ui.ctx().request_repaint();
        }
        if self
            .icon_button(
                ui,
                id,
                if liked { Icon::StarFilled } else { Icon::Star },
                at,
                size * burst.map_or(1.0, motion::star_scale),
                white(if liked { 1.0 } else { 0.66 }),
                if liked {
                    "Remove from Liked Songs"
                } else {
                    "Like"
                },
            )
            .clicked()
        {
            self.toggle_like(uri);
        }
    }
    fn mute_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
        let silent = self.playback.volume == 0;
        if self
            .icon_button(
                ui,
                id,
                if self.playback.volume < 40 {
                    Icon::Quiet
                } else {
                    Icon::Volume
                },
                at,
                size,
                white(if silent { 0.35 } else { 0.66 }),
                if silent { "Unmute" } else { "Mute" },
            )
            .clicked()
        {
            if silent {
                let back = self.volume_before_mute.take().unwrap_or(50);
                self.set_volume(back, true);
            } else {
                self.volume_before_mute = Some(self.playback.volume);
                self.set_volume(0, true);
            }
        }
    }
    fn device_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
        let away = self.route.is_some();
        let label = self
            .route
            .as_ref()
            .map_or("Play on another device".to_owned(), |d| {
                format!("Playing on {}", d.name)
            });
        let button = self.icon_button(
            ui,
            id,
            Icon::Devices,
            at,
            size,
            if away { ACCENT } else { white(0.66) },
            &label,
        );
        if button.clicked() {
            self.send(Ask::Devices);
        }
        egui::Popup::menu(&button).show(|ui| {
            let _menu = on_cover(false);
            ui.set_min_width(220.0);
            ui.label(
                egui::RichText::new("Play on")
                    .font(semibold(12.0))
                    .color(dim()),
            );
            ui.add_space(4.0);
            if ui.selectable_label(!away, "This computer").clicked() && away {
                self.send(Ask::UseDevice(None));
                ui.close();
            }
            match self.devices.clone() {
                None => {
                    ui.label(egui::RichText::new("Looking for devices").color(dim()));
                }
                Some(devices) => {
                    for device in &devices {
                        let here = self.route.as_ref().is_some_and(|d| d.id == device.id);
                        if ui
                            .selectable_label(
                                here,
                                format!("{}  ({})", device.name, device.kind.to_lowercase()),
                            )
                            .clicked()
                            && !here
                        {
                            self.send(Ask::UseDevice(Some(device.clone())));
                            ui.close();
                        }
                    }
                    if devices.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                "Open Spotify on a phone or speaker\nand it shows up here.",
                            )
                            .font(regular(12.5))
                            .color(dim()),
                        );
                    }
                }
            }
            if crate::platform::spotify_app::is_installed() {
                ui.separator();
                if ui
                    .button("Use Spotify's own app")
                    .on_hover_text("For when the built-in player won't play")
                    .clicked()
                {
                    self.send(Ask::OpenBackupPlayer);
                    ui.close();
                }
            }
        });
    }
    fn sleep_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
        let on = self.sleep.is_some();
        let label = if on {
            format!("Sleep timer: {}", self.sleep_left())
        } else {
            "Sleep timer".into()
        };
        let button = self.icon_button(
            ui,
            id,
            Icon::Clock,
            at,
            size,
            white(if on { 1.0 } else { 0.66 }),
            &label,
        );
        egui::Popup::menu(&button).show(|ui| self.sleep_menu(ui));
    }
    pub fn sleep_menu(&mut self, ui: &mut Ui) {
        let _menu = on_cover(false);
        ui.set_min_width(170.0);
        if self.sleep.is_some() {
            ui.label(egui::RichText::new(self.sleep_left()).color(dim()));
            if ui.button("Turn off").clicked() {
                self.set_sleep(None);
                ui.close();
            }
            ui.separator();
        }
        if ui.button("After this song").clicked() {
            self.set_sleep(Some(Sleep::EndOfSong));
            ui.close();
        }
        for minutes in [5u64, 15, 30, 45, 60, 90] {
            if ui.button(format!("{minutes} minutes")).clicked() {
                self.set_sleep(Some(Sleep::At(
                    Instant::now() + Duration::from_secs(minutes * 60),
                )));
                ui.close();
            }
        }
    }
    pub fn playback_source(&self) -> Option<String> {
        let track = self.playback.track.as_ref()?;
        if is_radio(&self.playback.context) {
            // The player only reports the radio's address, so one started elsewhere has no name.
            let started = self.radio.as_ref();
            let known = started.filter(|(uri, _)| *uri == self.playback.context);
            return Some(known.map_or("a radio".into(), |(_, seed)| format!("{seed} Radio")));
        }
        self.playlists
            .iter()
            .find(|p| p.uri == self.playback.context)
            .map(|p| p.name.clone())
            .or_else(|| match uri_kind(&self.playback.context) {
                "collection" => Some("Liked Songs".into()),
                "album" => Some(track.album.name.clone()),
                "artist" => Some(track.artists.first()?.name.clone()),
                _ => None,
            })
    }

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
                    self.lyrics_view(ui, side, (side.width() * 0.05).clamp(24.0, 38.0));
                },
            );
        }
    }
    /// Cross-fades when the song changes.
    fn song_cover(&mut self, ui: &mut Ui, rect: Rect, radius: f32, shadow: f32) {
        if shadow > 0.0 {
            ui.painter().add(
                egui::Shadow {
                    offset: [0, 16],
                    blur: 60,
                    spread: 0,
                    color: Color32::from_black_alpha((120.0 * shadow) as u8),
                }
                .as_shape(rect, radius as u8),
            );
        }
        ui.painter().rect_filled(rect, radius, card_fill());
        let t = if self.backdrop_before.is_some() {
            ease_out(self.backdrop_changed_at.elapsed().as_secs_f32() / 0.7)
        } else {
            1.0
        };
        for (cover, alpha) in [(&self.backdrop_before, 1.0), (&self.backdrop, t)] {
            if let Some(cover) = cover {
                paint_texture(ui, rect, radius, cover.texture.id(), white(alpha));
            }
        }
        if self.backdrop.is_none() {
            self.icons.paint(
                ui.painter(),
                Icon::Note,
                rect.center(),
                rect.width().min(180.0) * 0.36,
                faint(),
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
    fn visualizer_menu(&mut self, ui: &mut Ui) {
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
    fn look_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
        let window = ui.ctx().content_rect().size();
        let has_menu = self.settings.look == Look::Vinyl && window.y > RECORD_MENU_SPACE;
        let label = if has_menu {
            "Look: Vinyl. Right-click for more records.".to_owned()
        } else {
            format!("Look: {}", self.settings.look.name())
        };
        let button = self.icon_button(ui, id, Icon::Disc, at, size, white(0.72), &label);
        if has_menu {
            // The mini player only has room for four in a row.
            let width = if window.x > 480.0 { 432.0 } else { 216.0 };
            egui::Popup::context_menu(&button)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.record_menu(ui, width));
        }
        if button.clicked() {
            let at = Look::ALL
                .iter()
                .position(|v| *v == self.settings.look)
                .unwrap_or(0);
            self.settings.look = Look::ALL[(at + 1) % Look::ALL.len()];
            self.arm_position = record::ARM_AT_REST;
            self.save_settings();
        }
    }
    fn record_menu(&mut self, ui: &mut Ui, width: f32) {
        let _menu = on_cover(false);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        self.wax_color_choice(ui, rect);
        ui.add_space(6.0);
        let size = vec2(width, record::swatches_height(width));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        self.finish_swatches(ui, rect);
    }
    pub fn wax_color_choice(&mut self, ui: &mut Ui, area: Rect) {
        let at = WaxColor::ALL
            .iter()
            .position(|v| *v == self.settings.wax_color)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "wax-color",
            area,
            &WaxColor::ALL.map(WaxColor::name),
            at,
        ) {
            self.settings.wax_color = WaxColor::ALL[i];
            self.save_settings();
        }
    }
    /// `full` uses larger sizes.
    fn controls(&mut self, ui: &mut Ui, id: &str, area: Rect, track: &Track, full: bool) {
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
        let smallest = if full { 24.0 } else { 17.0 };
        let title_size = fitting_size(ui, &track.name, bold, (smallest, big), names);
        if text_link(
            ui,
            Id::unique((id, "title")),
            // A smaller title stands on the same line.
            pos2(x, y + (big - title_size) * 0.9),
            names,
            &track.name,
            bold(title_size),
            fg(),
        )
        .clicked()
        {
            self.open_page(&track.album.uri);
        }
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
        if let Some(artist) = track.artists.first()
            && text_link(
                ui,
                Id::unique((id, "artist")),
                pos2(x, y),
                width,
                &track.artist_names(),
                regular(small),
                white(0.72),
            )
            .clicked()
        {
            self.open_page(&artist.uri);
        }
        y += small * 1.35;
        if full {
            y += 8.0;
            if !track.album.name.is_empty()
                && text_link(
                    ui,
                    Id::unique((id, "album")),
                    pos2(x, y),
                    width,
                    &track.album.name,
                    regular(15.0),
                    white(0.5),
                )
                .clicked()
            {
                self.open_page(&track.album.uri);
            }
            y += 50.0;
        } else {
            y += 22.0;
        }
        self.seek_and_transport(ui, id, pos2(x, y), width, track.duration_ms, full);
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
        let words = self.current_line_text();
        if words.is_empty() {
            return;
        }
        let galley = ui
            .painter()
            .layout(words, heavy(32.0), fg(), area.width() * 0.72);
        ui.painter().galley(
            pos2(view.left() + 56.0, view.bottom() - 60.0 - galley.size().y),
            galley,
            fg(),
        );
    }
    fn current_line_text(&self) -> String {
        self.lyrics
            .as_ref()
            .and_then(|(_, l)| l.as_ref()?.as_ref().ok()?.as_ref())
            .filter(|l| l.synced)
            .and_then(|l| Some(l.lines[self.current_line(l)?].1.clone()))
            .unwrap_or_default()
    }

    fn lyrics_view(&mut self, ui: &mut Ui, area: Rect, size: f32) {
        let note = |ui: &Ui, text: &str| {
            text_line(
                ui,
                area.center(),
                Align2::CENTER_CENTER,
                area.width(),
                text,
                medium(16.0),
                white(0.6),
            );
        };
        let Some((uri, state)) = self.lyrics.take() else {
            return note(ui, "Loading");
        };
        match &state {
            None => note(ui, "Loading"),
            Some(Err(why)) => {
                note(ui, why);
                if self
                    .pill(
                        ui,
                        "lyrics-again",
                        Rect::from_center_size(area.center() + vec2(0.0, 44.0), vec2(120.0, 38.0)),
                        None,
                        "Try again",
                        false,
                    )
                    .clicked()
                {
                    return self.request_lyrics();
                }
            }
            Some(Ok(None)) => note(ui, "No lyrics for this song."),
            Some(Ok(Some(l))) if l.instrumental => note(ui, "This one's instrumental."),
            Some(Ok(Some(l))) => self.lyric_lines(ui, area, l, size),
        }
        self.lyrics = Some((uri, state));
    }
    fn current_line(&self, lyrics: &Lyrics) -> Option<usize> {
        // Show lines slightly early; it reads as in sync.
        lyrics.line_at(
            self.position()
                .saturating_add_signed(120 - self.settings.lyrics_offset_ms),
        )
    }
    fn lyric_lines(&mut self, ui: &mut Ui, area: Rect, lyrics: &Lyrics, size: f32) {
        let now = self.current_line(lyrics);
        let font = bold(if lyrics.synced { size } else { size * 0.68 });
        let gap = if lyrics.synced { size * 0.72 } else { 6.0 };
        let song = Id::unique((
            "lyrics",
            self.playback.track.as_ref().map(|t| t.uri.clone()),
        ));
        let galleys: Vec<_> = lyrics
            .lines
            .iter()
            .map(|(_, words)| {
                ui.painter().layout(
                    if words.is_empty() {
                        "· · ·".into()
                    } else {
                        words.clone()
                    },
                    font.clone(),
                    Color32::PLACEHOLDER,
                    area.width() - 20.0,
                )
            })
            .collect();
        let mut tops = Vec::with_capacity(galleys.len());
        let mut y = 0.0;
        for galley in &galleys {
            tops.push(y);
            y += galley.size().y + gap;
        }
        let end = (y - area.height() * 0.35).max(0.0);
        let mut scroll = ui.data(|d| d.get_temp::<f32>(song)).unwrap_or(0.0);
        let response = ui.interact(area, song.with("area"), Sense::click());
        let turn = if ui.rect_contains_pointer(area) {
            ui.input(|i| i.smooth_scroll_delta().y)
        } else {
            0.0
        };
        if turn != 0.0 {
            scroll = (scroll - turn).clamp(-area.height() * 0.3, end);
            self.lyrics_scrolled_at = Some(Instant::now());
        }
        // Resume following a few seconds after manual scrolling.
        let following = lyrics.synced
            && self
                .lyrics_scrolled_at
                .is_none_or(|at| at.elapsed() > Duration::from_secs(4));
        if following {
            let target = now.map_or(0.0, |i| tops[i]) - area.height() * 0.3;
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            let left = target - scroll;
            if left.abs() > 0.3 {
                scroll += left * (1.0 - (-dt * 7.0).exp());
                ui.ctx().request_repaint();
            } else {
                scroll = target;
            }
        } else if !lyrics.synced {
            scroll = scroll.max(0.0);
        }
        ui.data_mut(|d| d.insert_temp(song, scroll));
        let clip = area.expand2(vec2(10.0, 0.0));
        let painter = ui.painter().with_clip_rect(clip);
        let pointer = response.hover_pos();
        for (i, galley) in galleys.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                pos2(area.left() + 4.0, area.top() + tops[i] - scroll),
                galley.size(),
            );
            let lit = ui
                .ctx()
                .animate_bool_with_time(song.with(i), now == Some(i), 0.28);
            if !rect.intersects(clip) {
                continue;
            }
            let edge = ((rect.center().y - area.top()) / 70.0)
                .min((area.bottom() - rect.center().y) / 110.0)
                .clamp(0.0, 1.0);
            let over = lyrics.synced
                && pointer.is_some_and(|p| rect.expand2(vec2(8.0, gap / 2.0)).contains(p));
            let alpha = if !lyrics.synced {
                0.88
            } else {
                egui::lerp(if over { 0.62 } else { 0.34 }..=1.0, lit)
            };
            painter.galley_with_override_text_color(rect.min, galley, white(alpha * edge));
            if over {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if response.clicked() {
                    self.lyrics_scrolled_at = None;
                    self.seek(
                        lyrics.lines[i]
                            .0
                            .saturating_add_signed(self.settings.lyrics_offset_ms),
                    );
                }
            }
        }
    }
    pub fn queue_panel(&mut self, ui: &mut Ui, area: Rect) {
        let round = self.corner_radius(ui.ctx());
        ui.painter().rect_filled(
            area,
            CornerRadius {
                ne: round,
                se: if self.player_open { round } else { 0 },
                ..CornerRadius::ZERO
            },
            surface(),
        );
        let x = area.left() + 18.0;
        let list = Rect::from_min_max(
            pos2(area.left() + 8.0, area.top() + TOP_BAR_HEIGHT),
            area.max - vec2(2.0, 0.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(list).id_salt("queue"),
            |ui| {
                ui.set_clip_rect(list.intersect(area));
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let own = self.hand_queued.clone();
                        if !own.is_empty() {
                            self.own_queue(ui, area, &own);
                        }
                        self.upcoming_songs(ui, x);
                    });
            },
        );
    }
    /// The songs the user queued. They can be dragged into another order.
    fn own_queue(&mut self, ui: &mut Ui, area: Rect, own: &[Track]) {
        let row_rect = queue_heading(ui, area.left() + 18.0, "Your queue");
        if self
            .pill(
                ui,
                "clear-queue",
                Rect::from_center_size(
                    pos2(area.right() - 48.0, row_rect.center().y + 3.0),
                    vec2(62.0, 28.0),
                ),
                None,
                "Clear",
                false,
            )
            .clicked()
        {
            self.send(Ask::SetQueue(vec![]));
        }
        let row_rect = pages::allocate_space(ui, own.len() as f32 * QUEUE_STEP + 8.0);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        // Other rows make room for the dragged one.
        let target = self
            .dragged_queue_row
            .and(pointer)
            .map(|p| (((p.y - row_rect.top()) / QUEUE_STEP).max(0.0) as usize).min(own.len() - 1));
        let mut dropped = None;
        for (i, track) in own.iter().enumerate() {
            let slot = match (self.dragged_queue_row, target) {
                (Some(from), Some(to)) if i > from && i <= to => i - 1,
                (Some(from), Some(to)) if i < from && i >= to => i + 1,
                _ => i,
            };
            let slot = ui.ctx().animate_value_with_time(
                Id::unique(("own-slot", &track.uri, i)),
                slot as f32,
                if self.dragged_queue_row.is_some() {
                    0.12
                } else {
                    0.0
                },
            );
            let held = self.dragged_queue_row == Some(i);
            let y = if held {
                pointer.map_or(0.0, |p| p.y - row_rect.top() - QUEUE_STEP / 2.0)
            } else {
                slot * QUEUE_STEP
            };
            let rect = Rect::from_min_size(
                row_rect.min + vec2(0.0, y),
                vec2(QUEUE_PANEL_WIDTH - 18.0, QUEUE_STEP - 4.0),
            );
            if self.own_queue_row(ui, rect, own, i) {
                dropped = Some((i, target.unwrap_or(i)));
            }
        }
        if let Some((from, to)) = dropped {
            let mut moved = own.to_vec();
            let track = moved.remove(from);
            moved.insert(to, track);
            self.dragged_queue_row = None;
            self.hand_queued = moved.clone();
            self.send(Ask::SetQueue(moved));
        }
    }
    /// Returns whether the row was dropped.
    fn own_queue_row(&mut self, ui: &mut Ui, rect: Rect, own: &[Track], i: usize) -> bool {
        let track = &own[i];
        let held = self.dragged_queue_row == Some(i);
        let response = ui
            .interact(rect, Id::unique(("own", i)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Grab);
        if response.drag_started() {
            self.dragged_queue_row = Some(i);
        }
        if held {
            ui.painter().rect_filled(rect, 11.0, card_high());
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        let over = response.contains_pointer() && self.dragged_queue_row.is_none();
        self.queue_row(ui, rect, track, over);
        if over
            && self
                .icon_button(
                    ui,
                    ("unqueue", i),
                    Icon::Close,
                    rect.right_center() - vec2(20.0, 0.0),
                    12.0,
                    dim(),
                    "Remove",
                )
                .clicked()
        {
            let mut left = own.to_vec();
            left.remove(i);
            self.send(Ask::SetQueue(left));
        }
        response.context_menu(|ui| {
            self.track_menu(ui, "", std::slice::from_ref(track));
        });
        held && response.drag_stopped()
    }
    fn upcoming_songs(&mut self, ui: &mut Ui, x: f32) {
        let source = self.playback_source();
        queue_heading(
            ui,
            x,
            &source.map_or("Next up".to_owned(), |s| format!("Next from {s}")),
        );
        if self.queue.is_empty() {
            let row_rect = pages::allocate_space(ui, 40.0);
            text_line(
                ui,
                pos2(x, row_rect.top() + 12.0),
                Align2::LEFT_CENTER,
                QUEUE_PANEL_WIDTH - 40.0,
                if self.route.is_some() {
                    "Only shown when playing on this computer."
                } else {
                    "Nothing after this."
                },
                regular(13.0),
                dim(),
            );
            return;
        }
        let row_rect = pages::allocate_space(ui, self.queue.len() as f32 * QUEUE_STEP + 8.0);
        for (i, track) in self.queue.clone().iter().enumerate() {
            let rect = Rect::from_min_size(
                row_rect.min + vec2(0.0, i as f32 * QUEUE_STEP),
                vec2(QUEUE_PANEL_WIDTH - 18.0, QUEUE_STEP - 4.0),
            );
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let response = ui.interact(rect, Id::unique(("queue", i)), Sense::click());
            self.queue_row(ui, rect, track, false);
            if response.hovered() {
                ui.painter().rect_filled(rect, 11.0, overlay(0.05));
            }
            response.context_menu(|ui| {
                self.track_menu(ui, "", std::slice::from_ref(track));
            });
        }
    }
    fn queue_row(&mut self, ui: &mut Ui, rect: Rect, track: &Track, over: bool) {
        if over {
            ui.painter().rect_filled(rect, 11.0, overlay(0.07));
        }
        let art = Rect::from_center_size(rect.left_center() + vec2(30.0, 0.0), Vec2::splat(40.0));
        self.cover(ui, art, &track.art.small, 8.0);
        let width = rect.width() - 112.0;
        text_line(
            ui,
            pos2(art.right() + 11.0, rect.center().y - 9.0),
            Align2::LEFT_CENTER,
            width,
            &track.name,
            medium(13.5),
            fg(),
        );
        text_line(
            ui,
            pos2(art.right() + 11.0, rect.center().y + 9.5),
            Align2::LEFT_CENTER,
            width,
            &track.artist_names(),
            regular(12.5),
            dim(),
        );
        if !over {
            text_line(
                ui,
                rect.right_center() - vec2(10.0, 0.0),
                Align2::RIGHT_CENTER,
                50.0,
                &format_time(track.duration_ms),
                regular(12.0),
                dim(),
            );
        }
    }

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
            let ratio = window.width() / window.height();
            let (u, v) = if ratio < 1.0 {
                (ratio / 2.0, 0.5)
            } else {
                (0.5, 0.5 / ratio)
            };
            ui.painter()
                .add(RectShape::filled(window, 12.0, white(1.0)).with_texture(
                    cover.texture.id(),
                    Rect::from_min_max(pos2(0.5 - u, 0.5 - v), pos2(0.5 + u, 0.5 + v)),
                ));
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

    fn visualizer(&mut self, ui: &Ui, id: &str, rect: Rect, strength: f32) {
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
    fn visualizer_blur(&self) -> u8 {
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
pub fn bar_rect(area: Rect) -> Rect {
    Rect::from_min_max(area.min + vec2(10.0, 6.0), area.max - vec2(10.0, 10.0))
}
fn bar_cover_rect(bar: Rect) -> Rect {
    Rect::from_center_size(pos2(bar.left() + 41.0, bar.center().y), Vec2::splat(58.0))
}
/// Fills `area` without stretching; `alpha` gives the opacity at each point.
fn faded_cover_mesh(
    area: Rect,
    texture: egui::TextureId,
    round: f32,
    alpha: impl Fn(f32, f32) -> f32,
) -> Mesh {
    const N: u32 = 24;
    let ratio = area.width() / area.height();
    let (u, v) = if ratio < 1.0 {
        (ratio, 1.0)
    } else {
        (1.0, 1.0 / ratio)
    };
    let mut mesh = Mesh::with_texture(texture);
    for row in 0..=N {
        for column in 0..=N {
            let (x, y) = (column as f32 / N as f32, row as f32 / N as f32);
            // Follow the window's rounded corners.
            let tuck = |edge: u32| {
                if (row == 0 || row == N) && column == edge {
                    round * 0.3
                } else {
                    0.0
                }
            };
            let pos = area.lerp_inside(vec2(x, y))
                + vec2(
                    tuck(0) - tuck(N),
                    (tuck(0) + tuck(N)) * if row == 0 { 1.0 } else { -1.0 },
                );
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: pos2(0.5 + (x - 0.5) * u, 0.5 + (y - 0.5) * v),
                color: white(alpha(x, y)),
            });
            if row < N && column < N {
                let i = row * (N + 1) + column;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 1, i + N + 2);
            }
        }
    }
    mesh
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
