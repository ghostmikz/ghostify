//! Moving the lyrics of one song, for when their times don't fit its recording.
use super::*;

const STEP_MS: i64 = 100;
const LARGEST_OFFSET_MS: i64 = 15_000;
/// A button that is held down repeats after this many seconds.
const REPEATS_AFTER: f64 = 0.4;
const SECONDS_PER_REPEAT: f64 = 0.08;

impl App {
    /// How much later the words come than their times say.
    pub fn total_lyrics_offset_ms(&self) -> i64 {
        self.settings.lyrics_offset_ms + self.song_lyrics_offset_ms()
    }

    fn song_lyrics_offset_ms(&self) -> i64 {
        let track = self.playback.track.as_ref();
        track
            .and_then(|t| self.settings.song_lyrics_offsets_ms.get(&t.uri))
            .map_or(0, |ms| *ms)
    }

    fn set_song_lyrics_offset(&mut self, offset_ms: i64) {
        let Some(track) = &self.playback.track else {
            return;
        };
        let offset_ms = offset_ms.clamp(-LARGEST_OFFSET_MS, LARGEST_OFFSET_MS);
        if offset_ms == self.song_lyrics_offset_ms() {
            return;
        }
        let offsets = &mut self.settings.song_lyrics_offsets_ms;
        match offset_ms {
            0 => offsets.remove(&track.uri),
            _ => offsets.insert(track.uri.clone(), offset_ms),
        };
        self.save_settings();
    }

    /// Below the lyrics, while the pointer is on them.
    pub fn song_lyrics_timing(&mut self, ui: &mut Ui, lyrics: Rect) {
        let zone = lyrics.with_max_y(lyrics.bottom() + 50.0);
        let is_over = ui.rect_contains_pointer(zone);
        let id = Id::unique("song-lyrics-timing");
        let shown = ui.ctx().animate_bool_with_time(id, is_over, 0.15);
        if shown == 0.0 {
            return;
        }
        let y = lyrics.bottom() + 30.0;
        let (font, color) = (medium(12.5), white(0.6));
        ui.scope(|ui| {
            ui.multiply_opacity(shown);
            let at = pos2(lyrics.left() + 4.0, y);
            let text = "Lyrics timing for this song";
            let align = Align2::LEFT_CENTER;
            let label = text_line(ui, at, align, 200.0, text, font.clone(), color);
            let offset_ms = self.song_lyrics_offset_ms();
            let x = label.right() + 22.0;
            let mut steps = 0;
            for (id, icon, at, name, step) in [
                ("words-earlier", Icon::Min, x, "Earlier", -1),
                ("words-later", Icon::Plus, x + 88.0, "Later", 1),
            ] {
                let button = self.icon_button(ui, id, icon, pos2(at, y), 13.0, white(0.72), name);
                steps += step * presses(ui, &button);
            }
            let value = format!("{:+.1} s", offset_ms as f32 / 1000.0);
            let middle = pos2(x + 44.0, y);
            let place = Rect::from_center_size(middle, vec2(52.0, 24.0));
            let is_reset = offset_ms != 0
                && ui
                    .interact(place, Id::unique("words-reset"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Reset")
                    .clicked();
            let align = Align2::CENTER_CENTER;
            text_line(ui, middle, align, 60.0, &value, font, white(0.9));
            if is_reset {
                self.set_song_lyrics_offset(0);
            } else if steps != 0 {
                self.set_song_lyrics_offset(offset_ms + steps * STEP_MS);
            }
        });
    }
}

/// How often the button was pressed since the last frame.
fn presses(ui: &Ui, button: &egui::Response) -> i64 {
    let clicks = i64::from(button.clicked());
    // egui itself lets go of a button that is held for too long to be a click.
    let held = ui.input(|i| {
        let started_here = i
            .pointer
            .press_origin()
            .is_some_and(|at| button.rect.contains(at));
        let is_held = started_here && i.pointer.primary_down() && button.contains_pointer();
        let pressed_at = i.pointer.press_start_time().filter(|_| is_held)?;
        Some((i.time - pressed_at, f64::from(i.unstable_dt)))
    });
    let Some((held, frame)) = held else {
        return clicks;
    };
    ui.ctx().request_repaint();
    let repeats = |held: f64| {
        ((held - REPEATS_AFTER) / SECONDS_PER_REPEAT)
            .ceil()
            .max(0.0) as i64
    };
    clicks + repeats(held) - repeats(held - frame)
}
