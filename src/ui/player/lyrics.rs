//! The lyrics in the full player.
use super::*;

/// How long the lyrics stay where the user scrolled them.
const FOLLOWS_AGAIN_AFTER: Duration = Duration::from_secs(4);

impl App {
    pub fn request_lyrics(&mut self) {
        let is_sharing = matches!(&self.dialog, Some(Dialog::Share(_)));
        if !(self.mini || is_sharing || self.player_open && self.side_panel == Side::Lyrics) {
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

    fn synced_lyrics(&self) -> Option<&Lyrics> {
        let (_, lyrics) = self.lyrics.as_ref()?;
        let lyrics = lyrics.as_ref()?.as_ref().ok()?.as_ref();
        lyrics.filter(|l| l.synced)
    }

    pub fn current_line_text(&self) -> String {
        self.synced_lyrics()
            .and_then(|l| Some(l.lines[self.current_line(l)?].1.clone()))
            .unwrap_or_default()
    }

    /// The current line in big letters, ending at `bottom`.
    pub fn poster_line(&mut self, ui: &Ui, bottom: Pos2, width: f32) {
        let now = self.lyrics_time();
        let Some(lyrics) = self.synced_lyrics() else {
            return;
        };
        let Some(i) = lyrics.line_at(now) else {
            return;
        };
        let (words, line) = (lyrics.words_of(i), &lyrics.lines[i].1);
        let mut galley = ui.painter().layout(line.clone(), heavy(32.0), fg(), width);
        let is_moving = !sung::is_line_over(words, now);
        if is_moving {
            let sung = sung::sung_letters(line, words, now);
            galley = sung::color_sung(&galley, sung, |lit| white(egui::lerp(0.45..=1.0, lit)));
        }
        let at = bottom - vec2(0.0, galley.size().y);
        ui.painter().galley(at, galley, fg());
        if is_moving && self.playback.playing {
            self.request_next_frame(ui.ctx(), FrameRate::Full);
        }
    }

    pub fn lyrics_view(&mut self, ui: &mut Ui, area: Rect) {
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
            Some(Ok(Some(l))) => {
                self.lyric_lines(ui, area, l);
                if l.synced {
                    self.song_lyrics_timing(ui, area);
                }
            }
        }
        self.lyrics = Some((uri, state));
    }

    fn lyrics_time(&self) -> u64 {
        // Show lines slightly early; it reads as in sync.
        self.position()
            .saturating_add_signed(120 - self.total_lyrics_offset_ms())
    }

    fn current_line(&self, lyrics: &Lyrics) -> Option<usize> {
        lyrics.line_at(self.lyrics_time())
    }

    fn lyric_lines(&mut self, ui: &mut Ui, area: Rect, lyrics: &Lyrics) {
        // Whole sizes only, as every size of a letter takes up memory.
        let size = (area.width() * 0.05).round().clamp(24.0, 38.0);
        let time = self.lyrics_time();
        let now = lyrics.line_at(time);
        let font = bold(if lyrics.synced {
            size
        } else {
            (size * 0.68).round()
        });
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
        let response = ui.interact(area, song.with("area"), Sense::click());
        let current_top = lyrics.synced.then(|| now.map_or(0.0, |i| tops[i]));
        let scroll = self.scroll_lyrics(ui, song, area, current_top, end);
        if self.playback.playing
            && now.is_some_and(|i| !sung::is_line_over(lyrics.words_of(i), time))
        {
            self.request_next_frame(ui.ctx(), FrameRate::Full);
        }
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
            let (line, words) = (&lyrics.lines[i].1, lyrics.words_of(i));
            if words.is_empty() || lit == 0.0 {
                painter.galley_with_override_text_color(rect.min, galley, white(alpha * edge));
            } else {
                let sung = sung::sung_letters(line, words, time);
                let waiting = egui::lerp(0.34..=0.45, lit);
                let galley = sung::color_sung(&galley, sung, |sung| {
                    white(egui::lerp(waiting..=alpha.max(waiting), sung) * edge)
                });
                painter.galley(rect.min, galley, white(edge));
            }
            if over {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if response.clicked() {
                    self.lyrics_scrolled_at = None;
                    self.seek(
                        lyrics.lines[i]
                            .0
                            .saturating_add_signed(self.total_lyrics_offset_ms()),
                    );
                }
            }
        }
    }

    /// Returns how far down the lyrics are. Ones with times follow the song, and `current_top` is
    /// where the current line starts.
    fn scroll_lyrics(
        &mut self,
        ui: &Ui,
        song: Id,
        area: Rect,
        current_top: Option<f32>,
        end: f32,
    ) -> f32 {
        let mut scroll = ui.data(|d| d.get_temp::<f32>(song)).unwrap_or(0.0);
        let turn = if ui.rect_contains_pointer(area) {
            ui.input(|i| i.smooth_scroll_delta().y)
        } else {
            0.0
        };
        if turn != 0.0 {
            scroll = (scroll - turn).clamp(-area.height() * 0.3, end);
            self.lyrics_scrolled_at = Some(Instant::now());
        }
        let is_left_alone = self
            .lyrics_scrolled_at
            .is_none_or(|at| at.elapsed() > FOLLOWS_AGAIN_AFTER);
        match current_top {
            Some(top) if is_left_alone => {
                let target = top - area.height() * 0.3;
                let dt = ui.input(|i| i.stable_dt).min(0.05);
                let left = target - scroll;
                if left.abs() > 0.3 {
                    scroll += left * (1.0 - (-dt * 7.0).exp());
                    ui.ctx().request_repaint();
                } else {
                    scroll = target;
                }
            }
            Some(_) => {}
            None => scroll = scroll.max(0.0),
        }
        ui.data_mut(|d| d.insert_temp(song, scroll));
        scroll
    }
}
