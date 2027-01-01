//! Loads what the pages show, and the lyrics.
use super::*;

const SEARCH_BATCH_SIZE: usize = 10;
/// Spotify refuses to search past this.
const MAX_SEARCH_RESULTS: usize = 1000;

pub async fn fetch_lyrics(core: Core, track: Track) {
    let show_early = |lyrics| core.send_news(News::Lyrics(track.uri.clone(), Ok(Some(lyrics))));
    let folder = core.dirs.cache.join("lyrics");
    let result = lyrics::fetch(&core.api.http, lyrics::LRCLIB, &folder, &track, show_early)
        .await
        .map_err(|error| {
            log::warn!("Couldn't load the lyrics: {error}");
            "Couldn't reach the lyrics library.".to_owned()
        });
    core.send_news(News::Lyrics(track.uri, result));
}

/// Version 0.1.0 kept a list of the songs played on this computer.
pub fn delete_play_count(core: &Shared) {
    for file in [
        core.dirs.state.join("history.jsonl"),
        core.page_path("replay:here"),
    ] {
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                log::warn!("Couldn't delete the old list of songs: {error}");
            }
            _ => {}
        }
    }
}

/// Shows the saved copy at once, then updates it.
pub async fn load_page(core: Core, key: String) {
    let load_id = core.begin_load(&key);
    let file = core.page_path(&key);
    let saved: Content = if key.starts_with("search:") {
        Content::default()
    } else {
        store::load_json(&file)
    };
    let has_saved = saved.done;
    if has_saved {
        core.send_news(News::Page(key.clone(), saved.clone()));
    }
    let result = match uri_kind(&key) {
        _ if key == "home" => load_home(&core, &saved).await,
        _ if key == "forgotten" => load_forgotten(&core).await,
        _ if key == "library" => load_library(&core).await,
        _ if key == NEW_RELEASES => load_new_releases(&core).await,
        "short_term" | "medium_term" | "long_term" => load_replay(&core, uri_kind(&key)).await,
        _ if key.starts_with("search:") => load_search(&core, &key[7..]).await,
        "playlist" => load_track_list(&core, &key, &saved, load_id).await,
        "album" => load_album(&core, &key).await,
        "artist" => load_artist(&core, &key).await,
        _ if key == "liked" => load_track_list(&core, &key, &saved, load_id).await,
        _ => Ok(None),
    };
    if !core.is_latest_load(&key, load_id) {
        return;
    }
    match result {
        Ok(Some(content)) => {
            if content != saved && core.save_latest_page(&key, load_id, &file, &content) {
                core.send_news(News::Page(key, content));
            }
        }
        Ok(None) => {}
        Err(ApiError::SignedOut) => core.send_news(News::SignedOut),
        Err(error) if has_saved => log::warn!("Kept the saved copy of a page: {error}"),
        Err(error) => {
            let message = match &error {
                ApiError::Refused(403 | 404, _) if uri_kind(&key) == "playlist" => {
                    "Spotify only lets apps like this read playlists you own. \
                     You can still play it."
                        .into()
                }
                other => other.to_string(),
            };
            core.send_news(News::Page(
                key,
                Content {
                    error: Some(message),
                    done: true,
                    ..Default::default()
                },
            ));
        }
    }
}

fn parse_cards(list: &Value) -> Vec<Card> {
    let mut seen = HashSet::new();
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Card::from_api)
        .filter(|c| !c.name.is_empty() && seen.insert(c.uri.clone()))
        .collect()
}

pub fn parse_tracks(list: &Value) -> Vec<Track> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Track::from_api(t, None))
        .collect()
}

pub fn non_empty_shelves(list: Vec<(&str, Vec<Card>)>) -> Vec<(String, Vec<Card>)> {
    list.into_iter()
        .filter(|(_, c)| !c.is_empty())
        .map(|(n, c)| (n.to_owned(), c))
        .collect()
}

pub async fn load_home(core: &Core, saved: &Content) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let (recent, top, year, artists, albums) = tokio::join!(
        api.get(RECENT),
        api.get(MONTH),
        api.get(YEAR),
        api.get("/me/top/artists?time_range=medium_term&limit=20"),
        api.get("/me/albums?limit=30"),
    );
    // Missing shelves are fine unless all of them are missing.
    if let (Err(error), Err(_), Err(_), Err(_)) = (&recent, &top, &artists, &albums) {
        return Err(error.clone());
    }
    // Without one of these, songs played lately would look forgotten.
    let forgotten = if let (Ok(year), Ok(month), Ok(recent)) = (&year, &top, &recent) {
        let page = forgotten_page(year, month, recent);
        store::save_json(&core.page_path("forgotten"), &page);
        forgotten_card(&page)
    } else {
        saved.forgotten.clone()
    };
    let (recent, top, artists, albums) = (
        recent.unwrap_or_default(),
        top.unwrap_or_default(),
        artists.unwrap_or_default(),
        albums.unwrap_or_default(),
    );
    let pick = |list: &Value, of: fn(&Value) -> Value| {
        Value::Array(
            list["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(of)
                .collect(),
        )
    };
    Ok(Some(Content {
        tracks: parse_tracks(&top["items"]),
        shelves: non_empty_shelves(vec![
            (
                "Recently Played",
                parse_cards(&pick(&recent, |i| i["track"]["album"].clone())),
            ),
            ("Your Artists", parse_cards(&artists["items"])),
            (
                "Saved Albums",
                parse_cards(&pick(&albums, |i| i["album"].clone())),
            ),
        ]),
        forgotten,
        done: true,
        ..Default::default()
    }))
}

async fn load_replay(core: &Core, range: &str) -> Result<Option<Content>, ApiError> {
    let (songs, artists) = (
        format!("/me/top/tracks?time_range={range}&limit=50"),
        format!("/me/top/artists?time_range={range}&limit=20"),
    );
    let (songs, artists) = tokio::join!(core.api.get(&songs), core.api.get(&artists));
    let songs = parse_tracks(&songs?["items"]);
    // Spotify has no top albums, so rank them by their songs' positions.
    let mut albums: Vec<(usize, Card)> = Vec::new();
    for (i, track) in songs.iter().enumerate() {
        let points = 50 - i.min(49);
        match albums.iter_mut().find(|(_, c)| c.uri == track.album.uri) {
            Some(album) => album.0 += points,
            None => albums.push((points, album_card(track))),
        }
    }
    albums.sort_by_key(|(points, _)| std::cmp::Reverse(*points));
    Ok(Some(Content {
        shelves: non_empty_shelves(vec![
            (
                "Top Artists",
                parse_cards(&artists.unwrap_or_default()["items"]),
            ),
            (
                "Top Albums",
                albums.into_iter().map(|(_, c)| c).take(20).collect(),
            ),
        ]),
        tracks: songs,
        done: true,
        ..Default::default()
    }))
}

pub fn album_card(track: &Track) -> Card {
    Card {
        uri: track.album.uri.clone(),
        name: track.album.name.clone(),
        subtitle: track.artist_names(),
        art: track.art.clone(),
        ..Default::default()
    }
}

/// Empty when Spotify refuses, because older sign-ins don't include permission to read this.
pub async fn load_followed_artists(core: &Core) -> Result<Vec<Value>, ApiError> {
    let mut artists = Vec::new();
    let mut path = "/me/following?type=artist&limit=50".to_owned();
    while artists.len() < 1000 {
        let mut answer = match core.api.get(&path).await {
            Err(ApiError::Refused(403, _)) => break,
            answer => answer?,
        };
        let page = answer["artists"].take();
        let items = page["items"].as_array().cloned().unwrap_or_default();
        let is_empty = items.is_empty();
        artists.extend(items);
        match page["cursors"]["after"].as_str() {
            Some(after) if !is_empty && page["next"].is_string() => {
                path = format!("/me/following?type=artist&limit=50&after={after}");
            }
            _ => break,
        }
    }
    Ok(artists)
}

pub async fn load_library(core: &Core) -> Result<Option<Content>, ApiError> {
    let mut albums = Vec::new();
    let mut offset = 0;
    while offset < 1000 {
        let page = core
            .api
            .get(&format!("/me/albums?limit=50&offset={offset}"))
            .await?;
        albums.extend(
            page["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| i["album"].clone()),
        );
        offset += 50;
        if !page["next"].is_string() {
            break;
        }
    }
    let artists = load_followed_artists(core).await?;
    Ok(Some(Content {
        shelves: non_empty_shelves(vec![
            ("Albums", parse_cards(&Value::Array(albums))),
            ("Artists", parse_cards(&Value::Array(artists))),
        ]),
        done: true,
        ..Default::default()
    }))
}

/// A pasted song link shows that song and its album.
async fn load_song(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
    let song = core.api.get(&format!("/tracks/{}", uri_id(uri))).await?;
    let album = Card::from_api(&song["album"]);
    Ok(Some(Content {
        tracks: Track::from_api(&song, None).into_iter().collect(),
        shelves: non_empty_shelves(vec![("Album", album.into_iter().collect())]),
        done: true,
        ..Default::default()
    }))
}

pub async fn load_search(core: &Core, words: &str) -> Result<Option<Content>, ApiError> {
    if let Some(uri) = parse_link(words).filter(|uri| uri_kind(uri) == "track") {
        return load_song(core, &uri).await;
    }
    find_results(core, words, 0).await.map(Some)
}

pub async fn load_more_results(core: Core, key: String, from: usize) {
    let words = key.strip_prefix("search:").unwrap_or(&key);
    let results = find_results(&core, words, from)
        .await
        .inspect_err(|error| log::warn!("Couldn't load more results: {error}"))
        .ok();
    core.send_news(News::MoreResults(key, from, results));
}

/// Spotify gives at most ten results of each kind at a time, so this asks twice.
async fn find_results(core: &Core, words: &str, from: usize) -> Result<Content, ApiError> {
    let path = |offset| {
        format!(
            "/search?q={}&type=track,album,artist,playlist&limit={SEARCH_BATCH_SIZE}&offset={offset}",
            urlencoding::encode(words)
        )
    };
    let (first, second) = (path(from), path(from + SEARCH_BATCH_SIZE));
    let (first, second) = tokio::join!(core.api.get(&first), core.api.get(&second));
    let first = first?;
    let next = from + SEARCH_BATCH_SIZE * if second.is_ok() { 2 } else { 1 };
    let songs_found = first["tracks"]["total"].as_u64().unwrap_or(0) as usize;
    let second = second.unwrap_or_default();
    let both = |what: &str| {
        Value::Array(
            [&first, &second]
                .into_iter()
                .flat_map(|r| r[what]["items"].as_array().cloned().unwrap_or_default())
                .collect(),
        )
    };
    let tracks = parse_tracks(&both("tracks"));
    let has_more = !tracks.is_empty() && next < songs_found.min(MAX_SEARCH_RESULTS);
    Ok(Content {
        tracks,
        shelves: non_empty_shelves(vec![
            ("Artists", parse_cards(&both("artists"))),
            ("Albums", parse_cards(&both("albums"))),
            ("Playlists", parse_cards(&both("playlists"))),
        ]),
        done: true,
        more_from: has_more.then_some(next),
        ..Default::default()
    })
}

async fn load_album(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
    let value = core.api.get(&format!("/albums/{}", uri_id(uri))).await?;
    let card = Card::from_api(&value).unwrap_or_default();
    let mut list: Vec<Value> = value["tracks"]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut more = value["tracks"]["next"].is_string();
    while more {
        let page = core
            .api
            .get(&format!(
                "/albums/{}/tracks?limit=50&offset={}",
                uri_id(uri),
                list.len()
            ))
            .await?;
        let items = page["items"].as_array().cloned().unwrap_or_default();
        more = page["next"].is_string() && !items.is_empty();
        list.extend(items);
    }
    let tracks = list
        .iter()
        .filter_map(|t| Track::from_api(t, Some(&card)))
        .collect();
    Ok(Some(Content {
        card,
        tracks,
        done: true,
        ..Default::default()
    }))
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

async fn load_artist(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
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
    Ok(Some(Content {
        card,
        tracks: songs,
        shelves: non_empty_shelves(vec![
            ("Albums", parse_cards(&Value::Array(albums))),
            ("Singles and EPs", parse_cards(&Value::Array(singles))),
        ]),
        done: true,
        ..Default::default()
    }))
}

pub fn parse_song_page(page: &Value) -> Vec<Track> {
    parse_slots(page).flatten().collect()
}

/// `None` stands for a song that Spotify no longer has.
fn parse_slots(page: &Value) -> impl Iterator<Item = Option<Track>> {
    page["items"].as_array().into_iter().flatten().map(|i| {
        Track::from_api(
            if i["item"].is_object() {
                &i["item"]
            } else {
                &i["track"]
            },
            None,
        )
    })
}

/// `offset` is the position of the first song on this page.
fn find_gaps(page: &Value, offset: usize) -> impl Iterator<Item = usize> {
    parse_slots(page)
        .enumerate()
        .filter(|(_, song)| song.is_none())
        .map(move |(i, _)| offset + i)
}

async fn load_list_card(core: &Core, key: &str) -> Result<Card, ApiError> {
    if key == "liked" {
        return Ok(Card {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            ..Default::default()
        });
    }
    let playlist = core.api.get(&format!("/playlists/{}", uri_id(key))).await?;
    Ok(Card::from_api(&playlist).unwrap_or_default())
}

/// Shows the first page of songs at once and streams the rest.
async fn load_track_list(
    core: &Core,
    key: &str,
    saved: &Content,
    load_id: u64,
) -> Result<Option<Content>, ApiError> {
    const PAGE: usize = 50;
    let liked = key == "liked";
    let base = if liked {
        "/me/tracks".to_owned()
    } else {
        format!("/playlists/{}/items", uri_id(key))
    };
    let mut card = load_list_card(core, key).await?;
    if !liked
        && saved.done
        && saved.error.is_none()
        && !card.version.is_empty()
        && saved.card.version == card.version
        // Lists saved by older versions don't say where their gaps are.
        && saved.tracks.len() + saved.gaps.len() == saved.card.count as usize
    {
        card.count = saved.card.count;
        return Ok((card != saved.card).then(|| Content {
            card,
            ..saved.clone()
        }));
    }
    let first = core
        .api
        .get(&format!("{base}?limit={PAGE}&offset=0"))
        .await?;
    let total = first["total"].as_u64().unwrap_or(0) as usize;
    let mut tracks = parse_song_page(&first);
    let mut gaps: Vec<usize> = find_gaps(&first, 0).collect();
    card.count = total as u32;
    if liked
        && saved.done
        && saved.card.count == card.count
        && saved.tracks.iter().take(tracks.len()).eq(tracks.iter())
    {
        return Ok(None);
    }
    let is_first_load = !saved.done;
    if !core.is_latest_load(key, load_id) {
        return Ok(None);
    }
    let done = total <= PAGE;
    if is_first_load {
        core.send_news(News::Page(
            key.to_owned(),
            Content {
                card: card.clone(),
                tracks: tracks.clone(),
                done,
                ..Default::default()
            },
        ));
    }
    let base = &base;
    let mut pages = stream::iter((PAGE..total).step_by(PAGE))
        .map(|offset| async move {
            let path = format!("{base}?limit={PAGE}&offset={offset}");
            (offset, core.api.get(&path).await)
        })
        .buffered(3);
    while let Some((offset, page)) = pages.next().await {
        if !core.is_latest_load(key, load_id) {
            return Ok(None);
        }
        let more = match page {
            Ok(page) => {
                gaps.extend(find_gaps(&page, offset));
                parse_song_page(&page)
            }
            Err(error) if is_first_load => {
                core.report_error(error);
                core.send_news(News::MoreTracksFailed(key.to_owned()));
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if is_first_load {
            core.send_news(News::MoreTracks(key.to_owned(), more.clone(), false));
        }
        tracks.extend(more);
    }
    let content = Content {
        card,
        tracks,
        gaps,
        done: true,
        ..Default::default()
    };
    if is_first_load && !done {
        // Removing songs needs the saved list, and the window allows it once this arrives.
        if core.save_latest_page(key, load_id, &core.page_path(key), &content) {
            core.send_news(News::MoreTracks(key.to_owned(), vec![], true));
        }
        return Ok(None);
    }
    Ok(Some(content))
}
