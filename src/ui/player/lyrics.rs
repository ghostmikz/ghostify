//! The lyrics in the full player.
use super::*;

impl App {
    pub fn request_lyrics(&mut self) {
        if !(self.mini || self.player_open && self.side_panel == Side::Lyrics) {
            return;
        }
        let Some(track) = self.playback.track.clone() else {
            return;
        };
        if self
            .lyrics
            .as_ref()
            .is_none_or(|(uri, _)| *uri != track.uri)
        {
            self.lyrics = Some((track.uri.clone(), None));
            self.lyrics_scrolled_at = None;
            self.send(Ask::Lyrics(track));
        }
    }

    pub fn toggle_lyrics(&mut self) {
        if self.player_open && self.is_showing_lyrics() {
            self.side_panel = Side::None;
        } else {
            self.side_panel = Side::Lyrics;
            self.queue_open &= self.lyrics_fit;
        }
        self.player_open = true;
        self.request_lyrics();
    }

    pub fn is_showing_lyrics(&self) -> bool {
        self.side_panel == Side::Lyrics && self.lyrics_fit
    }

    pub fn current_line_text(&self) -> String {
        self.lyrics
            .as_ref()
            .and_then(|(_, l)| l.as_ref()?.as_ref().ok()?.as_ref())
            .filter(|l| l.synced)
            .and_then(|l| Some(l.lines[self.current_line(l)?].1.clone()))
            .unwrap_or_default()
    }

    pub fn lyrics_view(&mut self, ui: &mut Ui, area: Rect, size: f32) {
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
}
