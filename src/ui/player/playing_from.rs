//! What the playing song plays from, such as a playlist.
use super::*;

impl App {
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

    /// The page of what the playing song plays from. A radio has none.
    fn source_page(&self) -> Option<&str> {
        let context = self.playback.context.as_str();
        match uri_kind(context) {
            "collection" => Some("liked"),
            "playlist" | "album" | "artist" => Some(context),
            _ => None,
        }
    }

    /// A link to the song in that list.
    pub fn playing_from(&mut self, ui: &mut Ui, at: Pos2, width: f32) {
        let (font, color) = (medium(14.0), white(0.75));
        let Some(source) = self.playback_source() else {
            text_line(ui, at, Align2::LEFT_TOP, width, "Now playing", font, color);
            return;
        };
        let text = format!("Playing from {source}");
        let Some(page) = self.source_page().map(str::to_owned) else {
            text_line(ui, at, Align2::LEFT_TOP, width, &text, font, color);
            return;
        };
        let id = Id::unique("playing-from");
        if text_link(ui, id, at, width, &text, font, color).clicked() {
            self.open_page_at_playing_song(&page);
        }
    }
}
