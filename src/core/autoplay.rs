//! Goes on with similar songs when the music runs out.
use super::*;

/// The similar song that plays once the queue runs out.
#[derive(Default)]
pub struct Autoplay {
    pub after_uri: String,
    pub next_uri: Option<String>,
    /// The user skipped or paused, so nothing starts by itself.
    pub cancelled: bool,
}

pub fn cancel_autoplay(core: &Core) {
    let song = lock(&core.state)
        .track
        .as_ref()
        .map(|t| t.uri.clone())
        .unwrap_or_default();
    *lock(&core.autoplay) = Autoplay {
        after_uri: song,
        next_uri: None,
        cancelled: true,
    };
}

/// Looks up a similar song shortly before the last one ends, then starts it. Spotify follows a song
/// played on its own with more like it.
pub fn prepare_autoplay(core: &Core, state: &Playback) {
    let position = current_position(core, state);
    let last_track = final_track(core);
    let mut autoplay = lock(&core.autoplay);
    if let Some(next) = autoplay.next_uri.clone() {
        let is_over = match &state.track {
            None => true,
            // Some contexts jump back to their first song and pause there.
            Some(t) if t.uri != autoplay.after_uri => !state.playing,
            Some(t) if state.playing => position >= t.duration_ms + 700,
            Some(t) => position + 2_500 >= t.duration_ms || position < 1_000,
        };
        let moved_on = state.playing
            && state
                .track
                .as_ref()
                .is_some_and(|t| t.uri != autoplay.after_uri);
        let unwanted = state
            .track
            .as_ref()
            .is_some_and(|t| t.uri == autoplay.after_uri)
            && last_track.is_none();
        if moved_on || unwanted {
            *autoplay = Autoplay::default();
        } else if is_over {
            *autoplay = Autoplay {
                after_uri: std::mem::take(&mut autoplay.after_uri),
                next_uri: None,
                cancelled: true,
            };
            let core = core.clone();
            tokio::spawn(async move { send_command(&core, Cmd::PlayUri(next)).await });
        }
        return;
    }
    let Some(track) = last_track.filter(|_| state.playing) else {
        return;
    };
    let remaining = track.duration_ms.saturating_sub(position);
    if autoplay.after_uri == track.uri {
        if autoplay.cancelled && remaining > 20_000 {
            *autoplay = Autoplay::default();
        }
        return;
    }
    if remaining < 12_000 {
        *autoplay = Autoplay {
            after_uri: track.uri.clone(),
            next_uri: None,
            cancelled: false,
        };
        let core = core.clone();
        tokio::spawn(async move {
            let Ok(Some(next)) =
                tokio::time::timeout(Duration::from_secs(20), find_similar_track(&core, &track))
                    .await
            else {
                return;
            };
            let mut after = lock(&core.autoplay);
            if after.after_uri == track.uri && !after.cancelled {
                after.next_uri = Some(next);
            }
        });
    }
}

/// Prefers the artist's top songs, then the user's own.
pub async fn find_similar_track(core: &Core, track: &Track) -> Option<String> {
    use rand::seq::IndexedRandom;
    let pick_unheard = |songs: Vec<Track>| {
        let heard = lock(&core.recent_uris);
        let candidates: Vec<String> = songs
            .into_iter()
            .filter(|t| t.uri != track.uri && t.name != track.name && !heard.contains(&t.uri))
            .map(|t| t.uri)
            .take(12)
            .collect();
        candidates.choose(&mut rand::rng()).cloned()
    };
    if let Some(artist) = track.artists.first()
        && let Some(song) = pick_unheard(artist_top_tracks(core, &artist.uri, &artist.name).await)
    {
        return Some(song);
    }
    let favourites = core.api.get("/me/top/tracks?limit=50").await.ok()?;
    pick_unheard(parse_tracks(&favourites["items"]))
}
