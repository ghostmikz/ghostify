//! The name and artists of the playing song, which fade into those of the next one.
use super::*;

const FADE_SECONDS: f32 = 0.3;

/// The song before the playing one, and when it ended.
pub struct SongFade {
    before: Track,
    started_at: Instant,
}

impl SongFade {
    pub fn new(before: Track) -> Self {
        Self {
            before,
            started_at: Instant::now(),
        }
    }

    /// How visible the new song is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        ease_in_out(self.started_at.elapsed().as_secs_f32() / FADE_SECONDS)
    }
}

impl App {
    /// Draws a line about the playing song with `draw`. Just after the song changed, `draw_old`
    /// draws what the line said before in the same place.
    pub fn song_line<T>(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        line: fn(&Track) -> String,
        draw_old: impl FnOnce(&Ui, &str),
        draw: impl FnOnce(&mut Self, &mut Ui) -> T,
    ) -> T {
        let fade = self.song_fade.as_ref().map(|f| (&f.before, f.progress()));
        let old = fade.filter(|(_, t)| *t < 1.0).map(|(b, t)| (line(b), t));
        // The songs of an album often share their artist, which then stays as it is.
        let Some((old, t)) = old.filter(|(old, _)| *old != line(track)) else {
            return draw(self, ui);
        };
        self.request_next_frame(ui.ctx(), FrameRate::Full);
        let opacity = ui.opacity();
        ui.set_opacity(opacity * (1.0 - t));
        draw_old(ui, &old);
        ui.set_opacity(opacity * t);
        let drawn = draw(self, ui);
        ui.set_opacity(opacity);
        drawn
    }

    /// The artists of the playing song, as links.
    pub fn song_artists(
        &mut self,
        ui: &mut Ui,
        id: Id,
        at: Pos2,
        width: f32,
        track: &Track,
        font: egui::FontId,
        color: Color32,
    ) {
        let old_font = font.clone();
        self.song_line(
            ui,
            track,
            Track::artist_names,
            |ui, old| {
                text_line(ui, at, Align2::LEFT_TOP, width, old, old_font, color);
            },
            |app, ui| app.artist_links(ui, id, at, width, &track.artists, font, color),
        );
    }

    /// A line of the mini player, where nothing is a link.
    pub fn plain_song_line(
        &mut self,
        ui: &mut Ui,
        at: Pos2,
        width: f32,
        track: &Track,
        line: fn(&Track) -> String,
        font: egui::FontId,
        color: Color32,
    ) {
        let write = |ui: &Ui, text: &str| {
            let font = font.clone();
            text_line(ui, at, Align2::LEFT_CENTER, width, text, font, color);
        };
        self.song_line(ui, track, line, write, |_, ui| write(ui, &line(track)));
    }
}
