//! The player bar, the big player, lyrics, queue, mini player and visualizer.
use super::*;
use eframe::egui::{Pos2, epaint::{Mesh, PathStroke, RectShape}};
use crate::spectrum::BANDS;

impl App {
    pub fn update_backdrop(&mut self, ctx: &egui::Context) {
        let Some(url) = self.now.track.as_ref().map(|t| t.art.large.clone()) else { return };
        let Some(cover) = self.covers.get(&url) else { return };
        if self.backdrop.as_ref().is_none_or(|b| !Arc::ptr_eq(b, &cover)) {
            self.backdrop_before = self.backdrop.replace(cover);
            self.backdrop_at = Instant::now();
        }
        if self.backdrop_before.is_some() {
            if self.backdrop_at.elapsed() > Duration::from_millis(700) { self.backdrop_before = None; }
            ctx.request_repaint();
        }
    }
    fn paint_backdrop(&mut self, ui: &Ui, rect: Rect, round: CornerRadius) {
        ui.painter().rect_filled(rect, round, Color32::from_rgb(20, 20, 20));
        let t = ease(self.backdrop_at.elapsed().as_secs_f32() / 0.7);
        for (cover, alpha) in [(&self.backdrop_before, 1.0), (&self.backdrop, if self.backdrop_before.is_some() { t } else { 1.0 })] {
            if let Some(cover) = cover { textured(ui, rect, round, cover.backdrop.id(), white(alpha)); }
        }
    }
    fn kept(&self, ctx: &egui::Context, name: &'static str, make: impl FnOnce() -> egui::ColorImage) -> egui::TextureId {
        let id = Id::unique(("kept", name));
        if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return texture.id(); }
        let texture = ctx.load_texture(name, make(), egui::TextureOptions::LINEAR);
        let result = texture.id();
        ctx.data_mut(|d| d.insert_temp(id, texture));
        result
    }

    fn seek_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) -> u64 {
        let length = self.now.track.as_ref().map_or(0, |t| t.duration_ms);
        let position = self.position();
        let value = if length == 0 { 0.0 } else { position as f32 / length as f32 };
        match self.slider(ui, id, rect, self.seeking.unwrap_or(value), "Position") {
            Some((at, true)) => {
                self.seeking = None;
                if length > 0 { self.seek((at as f64 * length as f64) as u64); }
            }
            Some((at, false)) => self.seeking = Some(at),
            None => self.seeking = None,
        }
        self.seeking.map_or(position, |at| (at as f64 * length as f64) as u64)
    }
    fn volume_bar(&mut self, ui: &mut Ui, id: &str, rect: Rect) {
        if let Some((at, done)) = self.slider(ui, id, rect, self.now.volume as f32 / 100.0, "Volume") { self.set_volume((at * 100.0).round() as u8, done); }
        else if ui.rect_contains_pointer(rect.expand(12.0)) {
            let turn = ui.input(|i| i.smooth_scroll_delta().y);
            if turn.abs() > 0.5 { self.set_volume((self.now.volume as f32 + turn.signum() * 2.0).clamp(0.0, 100.0) as u8, false); }
        }
    }
    fn transport(&mut self, ui: &mut Ui, id: &str, center: Pos2, size: f32, gap: f32) {
        let icon = if self.now.playing { Icon::Pause } else { Icon::Play };
        if self.icon_button(ui, (id, "prev"), Icon::Previous, center - vec2(gap, 0.0), size * 0.86, TEXT, "Previous").clicked() {
            // Early in a song this goes back a song; later, to its start.
            if self.position() > 4000 { self.seek(0); } else { self.cmd(Cmd::Previous); }
        }
        if self.icon_button(ui, (id, "play"), icon, center, size, TEXT, if self.now.playing { "Pause" } else { "Play" }).clicked() { self.play_pause(); }
        if self.icon_button(ui, (id, "next"), Icon::Next, center + vec2(gap, 0.0), size * 0.86, TEXT, "Next").clicked() { self.cmd(Cmd::Next); }
    }
    fn shuffle_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
        let on = self.now.shuffle;
        if self.icon_button(ui, (id, "shuffle"), Icon::Shuffle, at, size, if on { TEXT } else { off }, "Shuffle").clicked() { self.set_shuffle(); }
        if on { ui.painter().circle_filled(at + vec2(0.0, size * 0.78), 1.8, TEXT); }
    }
    fn repeat_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32, off: Color32) {
        let mode = self.now.repeat;
        let label = match mode { Repeat::Off => "Repeat", Repeat::Context => "Repeating all", Repeat::Track => "Repeating this song" };
        if self.icon_button(ui, (id, "repeat"), Icon::Repeat, at, size, if mode == Repeat::Off { off } else { TEXT }, label).clicked() { self.set_repeat(); }
        match mode {
            Repeat::Off => {}
            Repeat::Context => { ui.painter().circle_filled(at + vec2(0.0, size * 0.78), 1.8, TEXT); }
            Repeat::Track => { line(ui, at + vec2(0.0, size * 0.86), Align2::CENTER_CENTER, 20.0, "1", bold(10.0), TEXT); }
        }
    }

    pub fn player_bar(&mut self, ui: &mut Ui, bar: Rect) {
        let round = self.round(ui.ctx());
        ui.painter().rect_filled(bar, CornerRadius { sw: round, se: round, ..CornerRadius::ZERO }, SURFACE);
        ui.painter().hline(bar.x_range(), bar.top(), Stroke::new(1.0, LINE));
        let y = bar.center().y;
        let center = bar.center().x;
        let middle = (bar.width() * 0.42).clamp(250.0, 560.0);
        if let Some(track) = self.now.track.clone() {
            let art = Rect::from_center_size(pos2(bar.left() + 41.0, y), Vec2::splat(52.0));
            self.cover(ui, art, &track.art.small, 6.0);
            let label = if self.open { "Close the big player" } else { "Open the big player" };
            let cover = ui.interact(art, Id::unique("bar-cover"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label);
            cover.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if cover.hovered() {
                ui.painter().rect_filled(art, 6.0, Color32::from_black_alpha(130));
                self.icons.paint(ui.painter(), if self.open { Icon::Down } else { Icon::Max }, art.center(), 17.0, TEXT);
            }
            if cover.clicked() {
                self.open = !self.open;
                self.need_lyrics();
            }
            cover.context_menu(|ui| self.track_menu(ui, &track));
            let x = art.right() + 12.0;
            let names = center - middle / 2.0 - x - 40.0;
            let title = link(ui, Id::unique("bar-title"), pos2(x, y - 18.0), names, &track.name, medium(13.5), TEXT);
            if title.clicked() { self.go(&track.album.uri); }
            if let Some(artist) = track.artists.first() && link(ui, Id::unique("bar-artist"), pos2(x, y + 2.0), names, &track.artist_line(), regular(12.5), SECOND).clicked() { self.go(&artist.uri); }
            let liked = self.liked.get(&track.uri).copied().unwrap_or(false);
            let star = (title.rect.right() + 20.0).max(x + 90.0).min(x + names + 18.0);
            if names > 40.0 && self.icon_button(ui, "bar-star", if liked { Icon::StarFilled } else { Icon::Star }, pos2(star, y - 9.0), 15.0, if liked { ACCENT } else { SECOND }, "Like").clicked() { self.like(&track.uri); }
        } else {
            let text = match &self.status {
                Status::Ready => "Pick something to play.",
                Status::NeedsKey => "Set up the player to start.",
                Status::Pairing(_) => "Connect the player in Spotify.",
                Status::Failed(_) | Status::Restarting => "The player stopped. Restarting.",
                _ => "Starting the player.",
            };
            line(ui, pos2(bar.left() + 20.0, y), Align2::LEFT_CENTER, center - middle / 2.0 - bar.left() - 30.0, text, regular(13.0), SECOND);
        }

        self.transport(ui, "bar", pos2(center, y - 12.0), 21.0, 42.0);
        self.shuffle_button(ui, "bar", pos2(center - 82.0, y - 12.0), 15.0, SECOND);
        self.repeat_button(ui, "bar", pos2(center + 82.0, y - 12.0), 15.0, SECOND);
        let seek = Rect::from_center_size(pos2(center, y + 19.0), vec2(middle - 92.0, 4.0));
        let at = self.seek_bar(ui, "bar-seek", seek);
        let length = self.now.track.as_ref().map_or(0, |t| t.duration_ms);
        line(ui, pos2(seek.left() - 10.0, seek.center().y), Align2::RIGHT_CENTER, 50.0, &clock(at), regular(11.5), SECOND);
        line(ui, pos2(seek.right() + 10.0, seek.center().y), Align2::LEFT_CENTER, 50.0, &clock(length), regular(11.5), SECOND);

        let mut right = bar.right() - 26.0;
        let left = center + middle / 2.0 + 14.0;
        if right - left > 200.0 {
            let volume = Rect::from_min_max(pos2(right - 84.0, y - 2.0), pos2(right + 6.0, y + 2.0));
            self.volume_bar(ui, "bar-volume", volume);
            right = volume.left() - 20.0;
        }
        let silent = self.now.volume == 0;
        if self.icon_button(ui, "bar-mute", if self.now.volume < 40 { Icon::Quiet } else { Icon::Volume }, pos2(right, y), 16.0, if silent { FAINT } else { SECOND }, if silent { "Unmute" } else { "Mute" }).clicked() {
            if silent { let back = self.unmuted.take().unwrap_or(50); self.set_volume(back, true); }
            else { self.unmuted = Some(self.now.volume); self.set_volume(0, true); }
        }
        let on = |yes: bool| if yes { TEXT } else { SECOND };
        right -= 32.0;
        if self.icon_button(ui, "bar-mini", Icon::Mini, pos2(right, y), 16.0, on(self.mini), "Mini player (Ctrl+M)").clicked() { self.set_mini(ui.ctx(), !self.mini); }
        right -= 32.0;
        if self.icon_button(ui, "bar-queue", Icon::Queue, pos2(right, y), 16.0, on(self.queue_open), "Queue (Ctrl+U)").clicked() { self.queue_open ^= true; }
        right -= 32.0;
        if self.icon_button(ui, "bar-lyrics", Icon::Lyrics, pos2(right, y), 16.0, on(self.open && self.side == Side::Lyrics), "Lyrics (Ctrl+L)").clicked() { self.show_lyrics(); }
    }

    /// The big player fills the window above the bar. The bar keeps the
    /// buttons, so this is only the cover, the words and the visualizer.
    pub fn now_playing(&mut self, ui: &mut Ui, view: Rect) {
        let round = self.round(ui.ctx());
        self.paint_backdrop(ui, view, CornerRadius { nw: round, ne: if self.queue_open { 0 } else { round }, ..CornerRadius::ZERO });
        let on = self.settings.visualizer != Visualizer::Off;
        let tall = if on { (view.height() * 0.24).clamp(90.0, 190.0) } else { 24.0 };
        if on { self.visualizer(ui, Rect::from_min_max(pos2(view.left(), view.bottom() - tall), view.max), 1.6); }
        if self.icon_button(ui, "down", Icon::Down, view.min + vec2(28.0, 26.0), 18.0, white(0.8), "Close (Esc)").clicked() { self.open = false; }
        let label = format!("Visualizer: {}", self.settings.visualizer.name());
        if self.icon_button(ui, "style", Icon::Wave, view.min + vec2(62.0, 26.0), 17.0, white(if on { 0.8 } else { 0.4 }), &label).clicked() {
            let at = Visualizer::ALL.iter().position(|v| *v == self.settings.visualizer).unwrap_or(0);
            self.settings.visualizer = Visualizer::ALL[(at + 1) % Visualizer::ALL.len()];
            self.save();
        }
        let Some(track) = self.now.track.clone() else {
            line(ui, view.center(), Align2::CENTER_CENTER, 400.0, "Pick something to play.", medium(15.0), white(0.7));
            return;
        };
        let source = self.playlists.iter().find(|p| p.uri == self.now.context).map(|p| p.name.clone()).or_else(|| match kind(&self.now.context) {
            "collection" => Some("Liked Songs".into()),
            "album" => Some(track.album.name.clone()),
            _ => None,
        });
        if let Some(source) = source { line(ui, pos2(view.center().x, view.top() + 26.0), Align2::CENTER_CENTER, view.width() * 0.4, &format!("Playing from {source}"), regular(12.5), white(0.7)); }

        let body = Rect::from_min_max(view.min + vec2(48.0, TOP + 8.0), view.max - vec2(48.0, tall + 8.0));
        let words = self.side == Side::Lyrics;
        let split = ui.ctx().animate_bool_with_time_and_easing(Id::unique("split"), words, 0.25, ease);
        // With lyrics: cover on the left, its names below. Without: cover and names side by side.
        let size = egui::lerp(body.height().min(body.width() * 0.42)..=(body.height() - 76.0).min(body.width() * 0.36), split).clamp(120.0, 560.0);
        let beside = (body.width() - size - 40.0).min(460.0);
        let x = egui::lerp(body.center().x - (size + 40.0 + beside) / 2.0..=body.left(), split);
        let top = body.center().y - egui::lerp(size..=size + 76.0, split) / 2.0;
        let art = Rect::from_min_size(pos2(x, top), Vec2::splat(size));
        ui.painter().add(egui::Shadow { offset: [0, 12], blur: 50, spread: 0, color: Color32::from_black_alpha(120) }.as_shape(art, 8));
        self.cover(ui, art, &track.art.large, 8.0);

        let liked = self.liked.get(&track.uri).copied().unwrap_or(false);
        let (at, width, big, small) = if words { (pos2(x, art.bottom() + 16.0), size - 70.0, 20.0, 15.0) } else { (pos2(art.right() + 40.0, art.center().y - 62.0), beside, 34.0, 18.0) };
        ui.scope(|ui| {
            ui.set_opacity(if words { ((split - 0.6) / 0.4).clamp(0.0, 1.0) } else { 1.0 - (split / 0.4).clamp(0.0, 1.0) });
            if link(ui, Id::unique("np-title"), at, width, &track.name, bold(big), TEXT).clicked() { self.go(&track.album.uri); }
            if let Some(artist) = track.artists.first() && link(ui, Id::unique("np-artist"), at + vec2(0.0, big * 1.35), width, &track.artist_line(), regular(small), white(0.7)).clicked() { self.go(&artist.uri); }
            let buttons = if words { pos2(art.right() - 46.0, at.y + 13.0) } else {
                line(ui, at + vec2(0.0, 76.0), Align2::LEFT_TOP, width, &track.album.name, regular(14.0), white(0.5));
                at + vec2(9.0, 122.0)
            };
            if self.icon_button(ui, "np-star", if liked { Icon::StarFilled } else { Icon::Star }, buttons, 18.0, if liked { TEXT } else { white(0.7) }, "Like").clicked() { self.like(&track.uri); }
            let more = self.icon_button(ui, "np-more", Icon::More, buttons + vec2(34.0, 0.0), 18.0, white(0.7), "More");
            egui::Popup::menu(&more).show(|ui| self.track_menu(ui, &track));
        });
        if split > 0.4 {
            let side = Rect::from_min_max(pos2(body.left() + body.width() * 0.36 + 56.0, body.top()), body.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(side).id_salt("side"), |ui| {
                ui.set_opacity(((split - 0.4) / 0.6).clamp(0.0, 1.0));
                self.lyrics_view(ui, side, 25.0);
            });
        }
    }

    fn lyrics_view(&mut self, ui: &mut Ui, area: Rect, size: f32) {
        let note = |ui: &Ui, text: &str| { line(ui, area.center(), Align2::CENTER_CENTER, area.width(), text, medium(16.0), white(0.6)); };
        let Some((uri, state)) = self.lyrics.take() else { return note(ui, "Loading") };
        match &state {
            None => note(ui, "Loading"),
            Some(Err(why)) => {
                note(ui, why);
                if self.pill(ui, "lyrics-again", Rect::from_center_size(area.center() + vec2(0.0, 44.0), vec2(120.0, 38.0)), None, "Try again", false).clicked() {
                    return self.need_lyrics();
                }
            }
            Some(Ok(None)) => note(ui, "No lyrics for this song."),
            Some(Ok(Some(l))) if l.instrumental => note(ui, "This one's instrumental."),
            Some(Ok(Some(l))) => self.lyric_lines(ui, area, l, size),
        }
        self.lyrics = Some((uri, state));
    }
    fn sung(&self, lyrics: &Lyrics) -> Option<usize> {
        // A touch early, since the eye wants the line before the voice.
        lyrics.at(self.position().saturating_add_signed(120 - self.settings.lyrics_offset_ms))
    }
    fn lyric_lines(&mut self, ui: &mut Ui, area: Rect, lyrics: &Lyrics, size: f32) {
        let now = self.sung(lyrics);
        let font = bold(if lyrics.synced { size } else { size * 0.68 });
        let gap = if lyrics.synced { size * 0.72 } else { 6.0 };
        let song = Id::unique(("lyrics", self.now.track.as_ref().map(|t| t.uri.clone())));
        let galleys: Vec<_> = lyrics.lines.iter().map(|(_, words)| ui.painter().layout(if words.is_empty() { "· · ·".into() } else { words.clone() }, font.clone(), Color32::PLACEHOLDER, area.width() - 20.0)).collect();
        let mut tops = Vec::with_capacity(galleys.len());
        let mut y = 0.0;
        for galley in &galleys { tops.push(y); y += galley.size().y + gap; }
        let end = (y - area.height() * 0.35).max(0.0);
        let mut scroll = ui.data(|d| d.get_temp::<f32>(song)).unwrap_or(0.0);
        let response = ui.interact(area, song.with("area"), Sense::click());
        let turn = if ui.rect_contains_pointer(area) { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
        if turn != 0.0 {
            scroll = (scroll - turn).clamp(-area.height() * 0.3, end);
            self.lyrics_touched = Some(Instant::now());
        }
        // Follows the song again a few seconds after the listener lets go.
        let following = lyrics.synced && self.lyrics_touched.is_none_or(|at| at.elapsed() > Duration::from_secs(4));
        if following {
            let target = now.map_or(0.0, |i| tops[i]) - area.height() * 0.3;
            let dt = ui.input(|i| i.stable_dt).min(0.05);
            let left = target - scroll;
            if left.abs() > 0.3 {
                scroll += left * (1.0 - (-dt * 7.0).exp());
                ui.ctx().request_repaint();
            } else { scroll = target; }
        } else if !lyrics.synced { scroll = scroll.max(0.0); }
        ui.data_mut(|d| d.insert_temp(song, scroll));
        let clip = area.expand2(vec2(10.0, 0.0));
        let painter = ui.painter().with_clip_rect(clip);
        let pointer = response.hover_pos();
        for (i, galley) in galleys.into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(area.left() + 4.0, area.top() + tops[i] - scroll), galley.size());
            let lit = ui.ctx().animate_bool_with_time(song.with(i), now == Some(i), 0.28);
            if !rect.intersects(clip) { continue; }
            // Lines melt away towards the top and bottom.
            let edge = ((rect.center().y - area.top()) / 70.0).min((area.bottom() - rect.center().y) / 110.0).clamp(0.0, 1.0);
            let over = lyrics.synced && pointer.is_some_and(|p| rect.expand2(vec2(8.0, gap / 2.0)).contains(p));
            let alpha = if !lyrics.synced { 0.88 } else { egui::lerp(if over { 0.62 } else { 0.34 }..=1.0, lit) };
            painter.galley_with_override_text_color(rect.min, galley, white(alpha * edge));
            if over {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if response.clicked() {
                    self.lyrics_touched = None;
                    self.seek(lyrics.lines[i].0.saturating_add_signed(self.settings.lyrics_offset_ms));
                }
            }
        }
    }
    /// What plays next, down the right side of the window.
    pub fn queue_panel(&mut self, ui: &mut Ui, area: Rect) {
        ui.painter().rect_filled(area, CornerRadius { ne: self.round(ui.ctx()), ..CornerRadius::ZERO }, SURFACE);
        ui.painter().vline(area.left(), area.y_range(), Stroke::new(1.0, LINE));
        let x = area.left() + 18.0;
        line(ui, pos2(x, area.top() + TOP + 14.0), Align2::LEFT_CENTER, 200.0, "Queue", bold(16.0), TEXT);
        let list = Rect::from_min_max(pos2(area.left() + 8.0, area.top() + TOP + 34.0), area.max - vec2(2.0, 0.0));
        if self.queue.is_empty() {
            line(ui, pos2(x, list.top() + 14.0), Align2::LEFT_CENTER, PANEL - 40.0, "Nothing queued.", regular(13.0), SECOND);
            return;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt("queue"), |ui| {
            ui.set_clip_rect(list.intersect(area));
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let r = pages::space(ui, self.queue.len() as f32 * 46.0 + 8.0);
                for (i, track) in self.queue.clone().iter().enumerate() {
                    let rect = Rect::from_min_size(r.min + vec2(0.0, i as f32 * 46.0), vec2(PANEL - 18.0, 44.0));
                    if !ui.is_rect_visible(rect) { continue; }
                    let response = ui.interact(rect, Id::unique(("queue", i)), Sense::click());
                    if response.hovered() { ui.painter().rect_filled(rect, 6.0, white(0.06)); }
                    let art = Rect::from_center_size(rect.left_center() + vec2(26.0, 0.0), Vec2::splat(34.0));
                    self.cover(ui, art, &track.art.small, 4.0);
                    let width = rect.width() - 104.0;
                    line(ui, pos2(art.right() + 10.0, rect.center().y - 8.0), Align2::LEFT_CENTER, width, &track.name, regular(13.0), TEXT);
                    line(ui, pos2(art.right() + 10.0, rect.center().y + 9.0), Align2::LEFT_CENTER, width, &track.artist_line(), regular(12.0), SECOND);
                    line(ui, rect.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, 50.0, &clock(track.duration_ms), regular(12.0), SECOND);
                    response.context_menu(|ui| self.track_menu(ui, track));
                }
            });
        });
    }

    pub fn mini_player(&mut self, ui: &mut Ui, window: Rect) {
        self.paint_backdrop(ui, window, CornerRadius::same(12));
        ui.painter().rect_stroke(window, 12, Stroke::new(1.0, white(0.12)), StrokeKind::Inside);
        self.visualizer(ui, Rect::from_min_max(pos2(window.left() + 2.0, window.bottom() - 84.0), window.max - vec2(2.0, 1.0)), 1.0);
        if self.icon_button(ui, "mini-close", Icon::Close, pos2(window.right() - 24.0, window.top() + 22.0), 14.0, white(0.75), "Close the mini player").clicked() { self.set_mini(ui.ctx(), false); }
        let Some(track) = self.now.track.clone() else {
            line(ui, window.center(), Align2::CENTER_CENTER, window.width() - 40.0, "Pick something to play.", medium(14.0), white(0.7));
            return;
        };
        let size = (window.width() - 72.0).min(window.height() - 226.0).max(80.0);
        let art = Rect::from_center_size(pos2(window.center().x, window.top() + 42.0 + size / 2.0), Vec2::splat(size));
        ui.painter().add(egui::Shadow { offset: [0, 10], blur: 36, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(art, 8));
        self.cover(ui, art, &track.art.large, 8.0);
        let (left, right) = (window.left() + 26.0, window.right() - 26.0);
        let mut y = art.bottom() + 26.0;
        line(ui, pos2(left, y), Align2::LEFT_CENTER, right - left - 40.0, &track.name, bold(15.0), TEXT);
        line(ui, pos2(left, y + 20.0), Align2::LEFT_CENTER, right - left - 40.0, &track.artist_line(), regular(13.0), white(0.62));
        let liked = self.liked.get(&track.uri).copied().unwrap_or(false);
        if self.icon_button(ui, "mini-star", if liked { Icon::StarFilled } else { Icon::Star }, pos2(right - 8.0, y + 10.0), 17.0, if liked { TEXT } else { white(0.7) }, "Like").clicked() { self.like(&track.uri); }
        y += 46.0;
        self.seek_bar(ui, "mini-seek", Rect::from_min_max(pos2(left, y - 2.0), pos2(right, y + 2.0)));
        y += 34.0;
        self.transport(ui, "mini", pos2(window.center().x, y), 26.0, 56.0);
        self.shuffle_button(ui, "mini", pos2(left + 8.0, y), 16.0, white(0.6));
        self.repeat_button(ui, "mini", pos2(right - 8.0, y), 16.0, white(0.6));
        let words = self.lyrics.as_ref().and_then(|(_, l)| l.as_ref()?.as_ref().ok()?.as_ref()).and_then(|l| Some(l.lines[self.sung(l)?].1.clone())).unwrap_or_default();
        line(ui, pos2(window.center().x, (y + 44.0).min(window.bottom() - 18.0)), Align2::CENTER_CENTER, window.width() - 36.0, &words, semibold(13.0), white(0.9));
    }

    // ---- the visualizer: Ghostly's three styles ----
    fn visualizer(&mut self, ui: &Ui, rect: Rect, strength: f32) {
        let levels = self.analyzer.shown;
        if levels.iter().all(|v| *v < 0.003) { return; }
        match self.settings.visualizer {
            Visualizer::Off => {}
            Visualizer::Bars => {
                let texture = self.kept(ui.ctx(), "bars", || egui::ColorImage::new([1, 64], (0..64).map(|y| white(egui::lerp(0.48..=0.05, y as f32 / 63.0))).collect()));
                let slot = rect.width() / (BANDS * 2) as f32;
                let wide = (slot * 0.56).min(14.0);
                for i in 0..BANDS * 2 {
                    let height = mirrored(&levels, i) * rect.height() * 0.82;
                    if height < 1.0 { continue; }
                    let x = rect.left() + (i as f32 + 0.5) * slot;
                    let bar = Rect::from_min_max(pos2(x - wide / 2.0, rect.bottom() - height), pos2(x + wide / 2.0, rect.bottom()));
                    let radius = (wide / 2.0).min(height / 2.0) as u8;
                    ui.painter().add(RectShape::filled(bar, CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, TEXT.gamma_multiply(strength / 1.6)).with_round_to_pixels(false).with_texture(texture, UV));
                }
            }
            Visualizer::Wave => {
                let points = wave(&levels, rect);
                let crest = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
                let mut mesh = Mesh::default();
                for p in &points {
                    let at = (p.y - crest) / (rect.bottom() - crest).max(1.0);
                    mesh.colored_vertex(*p, white(strength * egui::lerp(0.18..=0.01, at)));
                    mesh.colored_vertex(pos2(p.x, rect.bottom()), white(0.01));
                }
                for i in 0..points.len() as u32 - 1 { mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2); mesh.add_triangle(i * 2 + 1, i * 2 + 2, i * 2 + 3); }
                ui.painter().add(mesh);
                let bottom = rect.bottom();
                ui.painter().line(points, PathStroke::new_uv(1.6, move |_, p| white(strength * egui::lerp(0.5..=0.0, ((p.y - crest) / (bottom - crest).max(1.0)).clamp(0.0, 1.0)))));
            }
            Visualizer::Glow => {
                let texture = self.kept(ui.ctx(), "glow", || egui::ColorImage::new([128, 64], (0..64 * 128).map(|i| {
                    let (x, y) = ((i % 128) as f32 / 63.5 - 1.0, 1.0 - (i / 128) as f32 / 63.0);
                    let t = (1.0 - (x * x + y * y).sqrt()).clamp(0.0, 1.0);
                    white(t * t * (3.0 - 2.0 * t))
                }).collect()));
                let mean = |r: std::ops::Range<usize>| levels[r.clone()].iter().sum::<f32>() / r.len() as f32;
                let (bass, mids) = (mean(0..4), mean(6..BANDS));
                for (w, h, alpha) in [(0.46 + 0.24 * bass, 0.7 + 0.3 * bass, 0.10 + 0.42 * bass), (0.2 + 0.12 * mids, 0.45 + 0.2 * mids, 0.05 + 0.36 * mids)] {
                    let size = vec2(rect.width() * w * 2.0, rect.height() * h * 1.3);
                    ui.painter().with_clip_rect(rect.expand2(vec2(0.0, 80.0))).image(texture, Rect::from_min_size(pos2(rect.center().x - size.x / 2.0, rect.bottom() - size.y), size), UV, white(alpha * strength.min(1.0)));
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    pub fn pretend_levels(&mut self) {
        self.analyzer.shown = std::array::from_fn(|i| (0.85 - i as f32 * 0.026) * (0.62 + 0.38 * (i as f32 * 1.9).sin().abs()));
    }
}
/// The picture is mirrored, with the bass in the middle.
fn mirrored(levels: &[f32; BANDS], i: usize) -> f32 {
    if i < BANDS { levels[BANDS - 1 - i] } else { levels[(i - BANDS).min(BANDS - 1)] }
}
fn wave(levels: &[f32; BANDS], rect: Rect) -> Vec<Pos2> {
    let slots = BANDS * 2;
    let floor = rect.bottom() - 2.0;
    let level = |i: isize| mirrored(levels, i.clamp(0, slots as isize - 1) as usize);
    let mut knots = vec![pos2(rect.left(), floor)];
    knots.extend((0..slots as isize).map(|k| {
        let soft = 0.25 * level(k - 1) + 0.5 * level(k) + 0.25 * level(k + 1);
        pos2(rect.left() + (k as f32 + 0.5) / slots as f32 * rect.width(), floor - soft * rect.height() * 0.78)
    }));
    knots.push(pos2(rect.right(), floor));
    let mut points = Vec::with_capacity(knots.len() * 6);
    for i in 0..knots.len() - 1 {
        let [a, b, c, d] = [knots[i.saturating_sub(1)], knots[i], knots[i + 1], knots[(i + 2).min(knots.len() - 1)]];
        for step in 0..6 {
            let t = step as f32 / 6.0;
            let y = 0.5 * (2.0 * b.y + (c.y - a.y) * t + (2.0 * a.y - 5.0 * b.y + 4.0 * c.y - d.y) * t * t + (3.0 * b.y - a.y - 3.0 * c.y + d.y) * t * t * t);
            points.push(pos2(egui::lerp(b.x..=c.x, t), y.min(floor)));
        }
    }
    points.push(knots[knots.len() - 1]);
    points
}
