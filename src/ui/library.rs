//! Liked songs, and saved albums, artists and playlists.
use super::*;

impl App {
    pub fn is_own_playlist(&self, playlist: &Card) -> bool {
        self.account.as_ref().is_some_and(|account| {
            if playlist.owner.is_empty() {
                // Saved by an older version, which only kept the name.
                account.name == playlist.subtitle
            } else {
                account.id == playlist.owner
            }
        })
    }

    pub fn toggle_like(&mut self, uri: &str) {
        let on = !self.liked.get(uri).copied().unwrap_or(false);
        self.set_liked(vec![uri.to_owned()], on);
        self.like_burst = on.then(|| motion::LikeBurst {
            uri: uri.to_owned(),
            started_at: Instant::now(),
        });
    }

    pub fn set_liked(&mut self, uris: Vec<String>, on: bool) {
        self.liked.extend(uris.iter().map(|u| (u.clone(), on)));
        self.send(Ask::Like(uris, on));
        self.toast(if on {
            "Added to Liked Songs"
        } else {
            "Removed from Liked Songs"
        });
    }

    /// `None` for items that can't be saved, such as the user's own playlists.
    pub fn is_saved(&self, uri: &str) -> Option<bool> {
        let known = self.liked.get(uri).copied();
        match uri_kind(uri) {
            "album" | "artist" => Some(known.unwrap_or(false)),
            "playlist" => {
                let here = self.playlists.iter().find(|p| p.uri == uri);
                if here.is_some_and(|p| self.is_own_playlist(p)) {
                    None
                } else {
                    Some(known.unwrap_or(here.is_some()))
                }
            }
            _ => None,
        }
    }

    pub fn request_saved_state(&mut self, uri: &str) {
        if matches!(uri_kind(uri), "album" | "artist")
            && !self.liked.contains_key(uri)
            && self.account.is_some()
        {
            self.send(Ask::CheckLiked(uri.to_owned()));
        }
    }

    pub fn set_card_saved(&mut self, card: &Card, on: bool) {
        self.liked.insert(card.uri.clone(), on);
        self.send(Ask::Like(vec![card.uri.clone()], on));
        self.toast(match (uri_kind(&card.uri), on) {
            ("artist", true) => format!("Following {}", card.name),
            ("artist", false) => format!("Not following {} any more", card.name),
            (_, true) => "Added to your library".into(),
            (_, false) => "Removed from your library".into(),
        });
    }
}
