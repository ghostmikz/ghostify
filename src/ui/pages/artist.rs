//! The numbers on an artist's page.
use super::*;

/// The room for a song's play count, which ends where the album would.
const PLAYS_WIDTH: f32 = 100.0;

impl App {
    /// Takes the room from the song's album.
    pub fn row_plays(&self, ui: &Ui, key: &str, track: &Track, columns: &mut SongColumns, y: f32) {
        if uri_kind(key) != "artist" || self.play_counts.is_empty() {
            return;
        }
        let end = columns.album_end;
        columns.album_end -= PLAYS_WIDTH;
        let plays = self.play_counts.iter().find(|(uri, _)| *uri == track.uri);
        if let Some((_, times)) = plays {
            text_line(
                ui,
                pos2(end, y),
                Align2::RIGHT_CENTER,
                PLAYS_WIDTH - 12.0,
                &format_count(*times),
                regular(12.5),
                fade(dim(), columns.album_shown),
            );
        }
    }
}

pub fn listeners_text(page: &Content) -> Option<String> {
    let listeners = page.stats.as_ref()?.monthly_listeners;
    (listeners > 0).then(|| format!("{} monthly listeners", format_count(listeners)))
}
