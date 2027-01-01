//! An artist's page, with the numbers that only Spotify's website has.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const LONGEST_WAIT: Duration = Duration::from_secs(8);

/// The Web API has none of this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtistStats {
    /// The day Ghostify asked.
    pub checked_on: String,
    pub monthly_listeners: u64,
    /// The address of each of the most popular songs, and how often it was played.
    pub plays: Vec<(String, u64)>,
}

/// The website may be slow, so the page comes without its numbers first if they aren't there yet.
pub async fn load_artist(
    core: &Core,
    uri: &str,
    saved: &Content,
    load_id: u64,
) -> Result<Option<Content>, ApiError> {
    let stats = tokio::spawn(load_stats(
        core.clone(),
        uri.to_owned(),
        saved.stats.clone(),
    ));
    let mut page = load_music(core, uri).await?;
    if !stats.is_finished() {
        add_stats(&mut page, saved.stats.clone());
        if page != *saved && core.is_latest_load(uri, load_id) {
            core.send_news(News::Page(uri.to_owned(), page.clone()));
        }
    }
    add_stats(&mut page, stats.await.unwrap_or_default());
    Ok(Some(page))
}

async fn load_music(core: &Core, uri: &str) -> Result<Content, ApiError> {
    let api = &core.api;
    let value = api.get(&format!("/artists/{}", uri_id(uri))).await?;
    let card = Card::from_api(&value).unwrap_or_default();
    let records = format!(
        "/artists/{}/albums?include_groups=album,single&limit=10",
        uri_id(uri)
    );
    let (songs, records) =
        tokio::join!(artist_top_tracks(core, uri, &card.name), api.get(&records));
    let mut records = records.unwrap_or_default();
    let mut all = records["items"].as_array().cloned().unwrap_or_default();
    while records["next"].is_string() && all.len() < 60 {
        records = api
            .get(&format!(
                "/artists/{}/albums?include_groups=album,single&limit=10&offset={}",
                uri_id(uri),
                all.len()
            ))
            .await
            .unwrap_or_default();
        all.extend(records["items"].as_array().cloned().unwrap_or_default());
    }
    let (singles, albums): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|a| a["album_type"] == "single");
    Ok(Content {
        card,
        tracks: songs,
        shelves: non_empty_shelves(vec![
            ("Albums", parse_cards(&Value::Array(albums))),
            ("Singles and EPs", parse_cards(&Value::Array(singles))),
        ]),
        done: true,
        ..Default::default()
    })
}

pub async fn artist_top_tracks(core: &Core, uri: &str, name: &str) -> Vec<Track> {
    let mut songs = core
        .api
        .get(&format!("/artists/{}/top-tracks", uri_id(uri)))
        .await
        .map(|p| parse_tracks(&p["tracks"]))
        .unwrap_or_default();
    if songs.is_empty() {
        // Newer client IDs can't request top songs, but they can search.
        let query = format!("artist:\"{name}\"");
        let found = core
            .api
            .get(&format!(
                "/search?q={}&type=track&limit=10",
                urlencoding::encode(&query)
            ))
            .await
            .unwrap_or_default();
        songs = parse_tracks(&found["tracks"]["items"]);
        songs.retain(|t| t.artists.iter().any(|a| a.uri == uri));
    }
    songs
}

/// Asks the website once a day for each artist.
async fn load_stats(core: Core, uri: String, saved: Option<ArtistStats>) -> Option<ArtistStats> {
    let today = core.now().date().to_string();
    if saved.as_ref().is_some_and(|s| s.checked_on == today) {
        return saved;
    }
    match load_website(&core, &uri).await {
        Ok(html) => {
            let stats = parse_stats(&html, &uri);
            if stats.is_none() {
                log::warn!("Spotify's website doesn't show an artist's numbers as it used to.");
            }
            stats.map(|stats| ArtistStats {
                checked_on: today,
                ..stats
            })
        }
        Err(error) => {
            log::warn!("Couldn't load an artist's numbers: {error}");
            saved
        }
    }
}

pub async fn load_website(core: &Core, uri: &str) -> reqwest::Result<String> {
    let address = format!("{}/artist/{}", core.api.website, uri_id(uri));
    let request = core.api.http.get(address).timeout(LONGEST_WAIT);
    request.send().await?.error_for_status()?.text().await
}

/// The website keeps what it shows in a script, as JSON in Base64.
pub fn parse_stats(html: &str, uri: &str) -> Option<ArtistStats> {
    let (_, script) = html.split_once("id=\"initialState\"")?;
    let (_, script) = script.split_once('>')?;
    let (data, _) = script.split_once("</script>")?;
    let data: Value = serde_json::from_slice(&STANDARD.decode(data.trim()).ok()?).ok()?;
    let artist = &data["entities"]["items"][uri];
    let songs = artist["discography"]["topTracks"]["items"].as_array();
    let plays = songs.into_iter().flatten().filter_map(|song| {
        let song = &song["track"];
        let times = song["playcount"].as_str()?.parse().ok()?;
        Some((song["uri"].as_str()?.to_owned(), times))
    });
    Some(ArtistStats {
        monthly_listeners: artist["stats"]["monthlyListeners"].as_u64()?,
        plays: plays.collect(),
        ..Default::default()
    })
}

/// Songs found by searching come in any order, so the most popular ones go first.
fn add_stats(page: &mut Content, stats: Option<ArtistStats>) {
    if let Some(stats) = &stats {
        page.tracks.sort_by_key(|song| {
            let place = stats.plays.iter().position(|(uri, _)| *uri == song.uri);
            place.unwrap_or(usize::MAX)
        });
    }
    page.stats = stats;
}
