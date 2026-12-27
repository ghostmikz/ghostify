//! Forgotten Songs: favourites of the past year that weren't played lately.
use super::*;
use rand::seq::SliceRandom;

pub const YEAR: &str = "/me/top/tracks?time_range=long_term&limit=50";
pub const MONTH: &str = "/me/top/tracks?time_range=short_term&limit=50";
pub const RECENT: &str = "/me/player/recently-played?limit=50";

/// The card for Home. There is none when so few songs are left that the list is over at once.
pub fn forgotten_card(page: &Content) -> Option<Card> {
    const FEWEST_SONGS: usize = 10;
    (page.tracks.len() >= FEWEST_SONGS).then(|| page.card.clone())
}

pub async fn load_forgotten(core: &Core) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let (year, month, recent) = tokio::join!(api.get(YEAR), api.get(MONTH), api.get(RECENT));
    Ok(Some(forgotten_page(&year?, &month?, &recent?)))
}

pub fn forgotten_page(year: &Value, month: &Value, recent: &Value) -> Content {
    let month = parse_tracks(&month["items"]);
    let recent = parse_song_page(recent);
    let lately: HashSet<&str> = month
        .iter()
        .chain(&recent)
        .map(|t| t.uri.as_str())
        .collect();
    let mut tracks = parse_tracks(&year["items"]);
    tracks.retain(|t| !lately.contains(t.uri.as_str()));
    // Home already shows the covers of this month's albums on its other cards.
    let is_new_cover = |t: &&Track| month.iter().all(|m| m.album.uri != t.album.uri);
    let art = tracks.iter().find(is_new_cover).or(tracks.first());
    Content {
        card: Card {
            uri: "forgotten".into(),
            name: "Forgotten Songs".into(),
            subtitle: "Favourites of the past year that you haven't played lately".into(),
            art: art.map(|t| t.art.clone()).unwrap_or_default(),
            count: tracks.len() as u32,
            ..Default::default()
        },
        tracks,
        done: true,
        ..Default::default()
    }
}

/// Spotify doesn't know this list, so it needs the songs themselves.
pub fn forgotten_uris(core: &Core, shuffle: bool) -> Vec<String> {
    let page: Content = store::load_json(&core.page_path("forgotten"));
    let mut uris: Vec<String> = page.tracks.into_iter().map(|t| t.uri).collect();
    // The player shuffles only what comes after the first song.
    if shuffle {
        uris.shuffle(&mut rand::rng());
    }
    uris
}
