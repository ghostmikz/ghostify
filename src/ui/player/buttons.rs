//! The buttons and sliders that the player bar, the full player and the mini player share.
use super::*;

impl App {
    pub fn seek_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) -> u64 {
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

    /// The length of the song, or how much of it is left. A click switches between them.
    pub fn song_length(
        &mut self,
        ui: &mut Ui,
        id: &str,
        at: Pos2,
        align: Align2,
        position_ms: u64,
        font: egui::FontId,
        color: Color32,
    ) {
        let length_ms = self.playback.track.as_ref().map_or(0, |t| t.duration_ms);
        let shows_left = self.settings.shows_time_left;
        let text = if shows_left {
            // In whole seconds, so that it changes together with the position.
            let left = (length_ms / 1000).saturating_sub(position_ms / 1000);
            format!("-{}", format_time(left * 1000))
        } else {
            format_time(length_ms)
        };
        let place = align.anchor_size(at, vec2(40.0, 18.0));
        let label = if shows_left {
            "Show the length"
        } else {
            "Show the time left"
        };
        let response = ui
            .interact(place, Id::unique((id, "length")), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let color = if response.hovered() { fg() } else { color };
        text_line(ui, at, align, 60.0, &text, font, color);
        if response.clicked() {
            self.settings.shows_time_left ^= true;
            self.save_settings();
        }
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

    pub fn volume_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) {
        let set = self.slider(ui, id, rect, self.playback.volume as f32 / 100.0, "Volume");
        let is_over = ui.rect_contains_pointer(rect.expand(12.0));
        if let Some((at, done)) = set {
            self.set_volume((at * 100.0).round() as u8, done);
        } else if is_over {
            let turn = ui.input(|i| i.smooth_scroll_delta().y);
            if turn.abs() > 0.5 {
                self.set_volume(
                    (self.playback.volume as f32 + turn.signum() * 2.0).clamp(0.0, 100.0) as u8,
                    false,
                );
            }
        }
        let is_used = is_over || set.is_some() || self.demo_hover;
        self.volume_number(ui, id, rect, is_used);
    }

    /// Also shows for a moment after the keyboard changed the volume.
    fn volume_number(&self, ui: &Ui, id: &str, bar: Rect, is_over: bool) {
        const STAYS_FOR: Duration = Duration::from_secs(1);
        let left = self
            .volume_set_at
            .and_then(|at| STAYS_FOR.checked_sub(at.elapsed()));
        if let Some(left) = left {
            ui.ctx().request_repaint_after(left);
        }
        let id = Id::unique((id, "number"));
        let shown = ui
            .ctx()
            .animate_bool_with_time(id, is_over || left.is_some(), 0.15);
        if shown > 0.0 {
            text_line(
                ui,
                bar.center_top() - vec2(0.0, 13.0),
                Align2::CENTER_CENTER,
                bar.width(),
                &format!("{}%", self.playback.volume),
                medium(12.0),
                fade(fg(), shown),
            );
        }
    }

    pub fn transport(&mut self, ui: &mut Ui, id: &str, center: Pos2, size: f32, gap: f32) {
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

    pub fn shuffle_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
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

    pub fn repeat_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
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

    pub fn like_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, uri: &str) {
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

    pub fn mute_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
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

    pub fn device_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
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

    pub fn sleep_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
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
}
