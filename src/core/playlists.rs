//! Changes to playlists and Liked Songs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

/// The most songs Spotify takes in one library request.
const LIBRARY_BATCH_SIZE: usize = 40;
/// The most songs Spotify takes in one playlist request.
const PLAYLIST_BATCH_SIZE: usize = 100;
/// Spotify keeps showing the old cover for a moment.
const NEW_COVER_TAKES: Duration = Duration::from_secs(4);

/// A song and its position in its list. In what the window asks for, only the songs it shows count.
/// In [`News::SongsRemoved`] and its undo, the ones Spotify no longer has count too.
pub type PlacedSong = (usize, Track);
pub type Move = (usize, usize, usize);

/// The songs a playlist has in one version of it.
pub struct KnownSongs {
    version: String,
    uris: HashSet<String>,
}

/// What to change about a playlist. The rest stays as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaylistEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    /// As a JPEG.
    pub cover: Option<Vec<u8>>,
}

impl Content {
    fn position_at_spotify(&self, row: usize) -> usize {
        self.gaps
            .iter()
            .fold(row, |at, gap| at + usize::from(*gap <= at))
    }

    /// Edits the list as Spotify has it, where `None` is a song that is gone.
    fn edit_slots(&mut self, edit: impl FnOnce(&mut Vec<Option<Track>>)) {
        let count = self.tracks.len() + self.gaps.len();
        let mut songs = std::mem::take(&mut self.tracks).into_iter();
        let mut slots: Vec<_> = (0..count)
            .map(|at| {
                if self.gaps.contains(&at) {
                    None
                } else {
                    songs.next()
                }
            })
            .collect();
        edit(&mut slots);
        let is_gap = |(at, song): (usize, &Option<Track>)| song.is_none().then_some(at);
        self.gaps = slots.iter().enumerate().filter_map(is_gap).collect();
        self.tracks = slots.into_iter().flatten().collect();
    }
}

/// Plans the moves that gather the songs at `picked` in front of position `to`. Each move is
/// `(first, count, insert_before)`.
pub fn plan_moves(picked: &[usize], to: usize) -> Vec<Move> {
    let mut runs: Vec<(usize, usize)> = vec![];
    for &at in picked {
        match runs.last_mut() {
            // A run spanning `to` is split: one part moves down, the other up.
            Some((first, many)) if *first + *many == at && at != to => *many += 1,
            _ => runs.push((at, 1)),
        }
    }
    let (above, below): (Vec<_>, Vec<_>) = runs.into_iter().partition(|(first, _)| *first < to);
    let mut all = vec![];
    // Working outwards from `to` keeps later positions valid.
    let mut before = to;
    for (first, many) in above.into_iter().rev() {
        if first + many != before {
            all.push((first, many, before));
        }
        before -= many;
    }
    let mut before = to;
    for (first, many) in below {
        if first != before {
            all.push((first, many, before));
        }
        before += many;
    }
    all
}

pub fn apply_moves<T>(list: &mut [T], moves: &[Move]) {
    for &(first, many, before) in moves {
        if first + many > list.len() || before > list.len() {
            return;
        }
        if before > first {
            list[first..before].rotate_left(many);
        } else {
            list[before..first + many].rotate_right(many);
        }
    }
}

pub async fn check_liked(core: Core, uri: String) {
    let path = format!("/me/library/contains?uris={uri}");
    if let Ok(answer) = core.api.get(&path).await {
        core.send_news(News::Liked(uri, answer[0] == true));
    }
}

/// One local file makes Spotify refuse the whole request.
fn leave_out_local_files(core: &Core, uris: &mut Vec<String>, action: &str) {
    let count = uris.len();
    uris.retain(|uri| !uri.starts_with("spotify:local:"));
    if uris.len() < count {
        let text = format!("Songs from your own files can only be {action} in Spotify's app");
        core.send_news(News::Toast(text));
    }
}

/// Without `allow_copies`, every song ends up on the playlist only once.
pub async fn add_to_playlist(
    core: Core,
    playlist: Card,
    mut uris: Vec<String>,
    allow_copies: bool,
) {
    leave_out_local_files(&core, &mut uris, "added");
    if !allow_copies {
        let mut seen = HashSet::new();
        uris.retain(|uri| seen.insert(uri.clone()));
    }
    if uris.is_empty() {
        return;
    }
    let mut known = match load_known_songs(&core, &playlist.uri).await {
        Ok(known) => known,
        Err(error) => return core.report_error(error),
    };
    let (new, copies): (Vec<String>, Vec<String>) = uris
        .into_iter()
        .partition(|uri| known.uris.insert(uri.clone()) || allow_copies);
    if new.is_empty() {
        lock(&core.known_songs).insert(playlist.uri.clone(), known);
        return core.send_news(News::AlreadyInPlaylist(playlist, copies));
    }
    match edit_playlist(&core, Method::POST, &playlist.uri, &new).await {
        Ok(version) => known.version = version,
        Err(error) => return core.report_error(error),
    }
    lock(&core.known_songs).insert(playlist.uri.clone(), known);
    let text = describe_added(&playlist.name, new.len(), copies.len());
    core.send_news(News::Toast(text));
    core.send_news(News::PlaylistChanged(playlist.uri));
    // Later edits don't have to wait for this.
    tokio::spawn(load_playlists(core));
}

fn describe_added(playlist: &str, added: usize, left_out: usize) -> String {
    if left_out == 0 {
        return format!("Added to {playlist}");
    }
    let songs = if added == 1 { "song" } else { "songs" };
    let were = if left_out == 1 { "was" } else { "were" };
    format!("Added {added} {songs} to {playlist}, {left_out} {were} already there")
}

/// Only reads the whole playlist if it changed since it was last read. The songs also leave
/// `known_songs`, so that an edit that fails halfway can't leave wrong ones there.
async fn load_known_songs(core: &Core, playlist: &str) -> Result<KnownSongs, ApiError> {
    let card = load_list_card(core, playlist).await?;
    let known = lock(&core.known_songs).remove(playlist);
    if let Some(known) = known
        && !known.version.is_empty()
        && known.version == card.version
    {
        return Ok(known);
    }
    let saved: Content = store::load_json(&core.page_path(playlist));
    let songs = if is_current(&saved, &card) {
        saved.tracks
    } else {
        load_all_songs(core, playlist).await?
    };
    Ok(KnownSongs {
        version: card.version,
        uris: songs.into_iter().map(|song| song.uri).collect(),
    })
}

/// Spotify always removes every copy of a song, so the ones to keep are put back.
pub async fn remove_from_playlist(
    core: Core,
    playlist: String,
    mut songs: Vec<PlacedSong>,
    mut copies_left: Vec<PlacedSong>,
) {
    let saved: Content = store::load_json(&core.page_path(&playlist));
    for (place, _) in songs.iter_mut().chain(&mut copies_left) {
        *place = saved.position_at_spotify(*place);
    }
    let (uris, mut problem) = delete_songs(&core, &playlist, &songs).await;
    songs.retain(|(_, song)| uris.contains(&song.uri));
    copies_left.retain(|(_, song)| uris.contains(&song.uri));

    let mut put_back: Vec<PlacedSong> = copies_left
        .iter()
        .map(|(place, song)| {
            let removed_before = songs.iter().filter(|(removed, _)| removed < place).count();
            (place - removed_before, song.clone())
        })
        .collect();
    if let Err((error, count)) = add_songs_back(&core, &playlist, &put_back, usize::MAX).await {
        problem = Some(error);
        put_back.truncate(count);
    }
    // Undo also brings back the copies that couldn't be put back.
    songs.extend(copies_left.split_off(put_back.len()));
    songs.sort_by_key(|(place, _)| *place);

    remove_from_saved_page(&core, &playlist, &uris, put_back);
    if let Some(error) = problem {
        core.report_error(error);
    }
    if !songs.is_empty() {
        core.send_news(News::SongsRemoved(playlist.clone(), songs));
    }
    // Later edits don't have to wait for this.
    tokio::spawn(async move {
        load_page(core.clone(), playlist).await;
        load_playlists(core).await;
    });
}

/// Returns what was removed, and the error that stopped the rest.
async fn delete_songs(
    core: &Core,
    playlist: &str,
    songs: &[PlacedSong],
) -> (Vec<String>, Option<ApiError>) {
    let mut uris: Vec<String> = songs.iter().map(|(_, song)| song.uri.clone()).collect();
    uris.sort();
    uris.dedup();
    leave_out_local_files(core, &mut uris, "removed");
    let mut removed = 0;
    let mut problem = None;
    for batch in uris.chunks(PLAYLIST_BATCH_SIZE) {
        if let Err(error) = edit_playlist(core, Method::DELETE, playlist, batch).await {
            problem = Some(error);
            break;
        }
        removed += batch.len();
    }
    uris.truncate(removed);
    (uris, problem)
}

pub async fn restore_songs(core: Core, key: String, songs: Vec<PlacedSong>) {
    // A reload that is still running doesn't know about these songs.
    core.begin_load(&key);
    let file = core.page_path(&key);
    let mut page: Content = store::load_json(&file);
    let length = if page.done {
        page.tracks.len().max(page.card.count as usize)
    } else {
        usize::MAX
    };
    // Liked Songs are always sorted by date, so there they come back at the top.
    let songs: Vec<PlacedSong> = if key == "liked" {
        let songs = songs.into_iter().enumerate();
        songs.map(|(i, (_, song))| (i, song)).collect()
    } else {
        songs
    };
    if let Err((error, _)) = add_songs_back(&core, &key, &songs, length).await {
        core.report_error(error);
        return load_page(core, key).await;
    }
    if page.done {
        page.card.count += songs.len() as u32;
        page.edit_slots(|slots| {
            for (position, song) in songs {
                slots.insert(position.min(slots.len()), Some(song));
            }
        });
        store::save_json(&file, &page);
    }
    core.send_news(News::Toast("Put back".into()));
    load_page(core.clone(), key.clone()).await;
    if key != "liked" {
        load_playlists(core).await;
    }
}

/// An error comes with the number of songs that were already back.
async fn add_songs_back(
    core: &Core,
    key: &str,
    songs: &[PlacedSong],
    length: usize,
) -> Result<(), (ApiError, usize)> {
    let mut count = 0;
    for (position, uris) in group_neighbours(songs, length) {
        let (method, path, body) = if key == "liked" {
            let path = format!("/me/library?uris={}", uris.join(","));
            (Method::PUT, path, None)
        } else {
            let path = format!("/playlists/{}/items", uri_id(key));
            let body = json!({"uris": uris, "position": position});
            (Method::POST, path, Some(body))
        };
        if let Err(error) = core.api.call(method, &path, body).await {
            return Err((error, count));
        }
        count += uris.len();
    }
    Ok(())
}

/// Songs that were next to each other can go back in one request. `length` is how many songs the
/// list has now, because Spotify refuses positions past the end.
pub fn group_neighbours(songs: &[PlacedSong], length: usize) -> Vec<(usize, Vec<String>)> {
    let mut groups: Vec<(usize, Vec<String>)> = vec![];
    for (i, (position, song)) in songs.iter().enumerate() {
        let position = (*position).min(length.saturating_add(i));
        match groups.last_mut() {
            Some((start, uris))
                if *start + uris.len() == position && uris.len() < LIBRARY_BATCH_SIZE =>
            {
                uris.push(song.uri.clone());
            }
            _ => groups.push((position, vec![song.uri.clone()])),
        }
    }
    groups
}

pub async fn create_playlist(core: Core, name: String, mut uris: Vec<String>) {
    leave_out_local_files(&core, &mut uris, "added");
    let body = json!({"name": name, "public": false});
    let created = core
        .api
        .call(Method::POST, "/me/playlists", Some(body))
        .await;
    let result = match created {
        Ok(playlist) if !uris.is_empty() => {
            let uri = playlist["uri"].as_str().unwrap_or_default();
            let added = edit_playlist(&core, Method::POST, uri, &uris).await;
            added.map(|_| ())
        }
        other => other.map(|_| ()),
    };
    match result {
        Ok(()) => core.send_news(News::Toast(format!("Created {name}"))),
        Err(error) => core.report_error(error),
    }
    load_playlists(core).await;
}

pub async fn edit_details(core: Core, uri: String, edit: PlaylistEdit) {
    let path = format!("/playlists/{}", uri_id(&uri));
    let mut details = serde_json::Map::new();
    details.extend(edit.name.map(|name| ("name".into(), name.into())));
    details.extend(edit.description.map(|d| ("description".into(), d.into())));
    if !details.is_empty() {
        let details = Some(Value::Object(details));
        if let Err(error) = core.api.call(Method::PUT, &path, details).await {
            core.report_error(error);
        }
    }
    let is_cover_changed = match edit.cover {
        Some(cover) => upload_cover(&core, &path, &cover).await,
        None => false,
    };
    reload_playlist(&core, &uri).await;
    if is_cover_changed {
        tokio::time::sleep(NEW_COVER_TAKES).await;
        reload_playlist(&core, &uri).await;
    }
}

async fn upload_cover(core: &Core, playlist: &str, jpeg: &[u8]) -> bool {
    let picture = STANDARD.encode(jpeg);
    let path = format!("{playlist}/images");
    let error = match core.api.upload_picture(&path, picture).await {
        Ok(_) => return true,
        Err(error) => error,
    };
    if matches!(error, ApiError::Refused(401 | 403, _)) {
        core.send_news(News::Toast(
            "To change covers, sign out in Settings and sign in again. \
             Spotify has to be asked once."
                .into(),
        ));
    } else {
        core.report_error(error);
    }
    false
}

async fn reload_playlist(core: &Core, uri: &str) {
    load_playlists(core.clone()).await;
    load_page(core.clone(), uri.to_owned()).await;
}

pub async fn unfollow_playlist(core: Core, uri: String) {
    let path = format!("/me/library?uris={uri}");
    if let Err(error) = core.api.call(Method::DELETE, &path, None).await {
        core.report_error(error);
    }
    load_playlists(core).await;
}

pub async fn set_liked(core: Core, uris: Vec<String>, on: bool) {
    let includes_tracks = uris
        .iter()
        .any(|u| matches!(uri_kind(u), "track" | "episode"));
    for (i, batch) in uris.chunks(LIBRARY_BATCH_SIZE).enumerate() {
        let method = if on { Method::PUT } else { Method::DELETE };
        if let Err(error) = core
            .api
            .call(
                method,
                &format!("/me/library?uris={}", batch.join(",")),
                None,
            )
            .await
        {
            for uri in &uris[i * LIBRARY_BATCH_SIZE..] {
                core.send_news(News::Liked(uri.clone(), !on));
            }
            if includes_tracks && !on {
                load_page(core.clone(), "liked".into()).await;
            }
            if matches!(error, ApiError::Refused(403, _))
                && batch.iter().any(|u| uri_kind(u) == "artist")
            {
                return core.send_news(News::Toast(
                    "To follow artists, sign out in Settings and sign in again. \
                     Spotify has to be asked once."
                        .into(),
                ));
            }
            return core.report_error(error);
        }
        if includes_tracks && !on {
            remove_from_saved_page(&core, "liked", batch, vec![]);
        }
    }
    tokio::spawn(async move {
        if uris
            .iter()
            .any(|u| matches!(uri_kind(u), "album" | "artist"))
        {
            load_page(core.clone(), "library".into()).await;
        }
        if uris.iter().any(|u| uri_kind(u) == "playlist") {
            load_playlists(core).await;
        }
    });
}

/// Keeps removed songs from reappearing while the page reloads.
fn remove_from_saved_page(core: &Core, key: &str, uris: &[String], copies_left: Vec<PlacedSong>) {
    let file = core.page_path(key);
    let mut page: Content = store::load_json(&file);
    let before = page.tracks.len();
    page.edit_slots(|slots| {
        slots.retain(|slot| slot.as_ref().is_none_or(|t| !uris.contains(&t.uri)));
        for (place, song) in copies_left {
            slots.insert(place.min(slots.len()), Some(song));
        }
    });
    page.card.count = page
        .card
        .count
        .saturating_sub(before.saturating_sub(page.tracks.len()) as u32);
    if page.done && page.tracks.len() != before {
        store::save_json(&file, &page);
    }
}

/// Returns the playlist's new version, or nothing if Spotify didn't say.
pub async fn edit_playlist(
    core: &Core,
    method: Method,
    playlist: &str,
    uris: &[String],
) -> Result<String, ApiError> {
    let mut version = String::new();
    for batch in uris.chunks(PLAYLIST_BATCH_SIZE) {
        let body = if method == Method::DELETE {
            json!({"items":batch.iter().map(|u| json!({"uri":u})).collect::<Vec<_>>()})
        } else {
            json!({"uris":batch})
        };
        let path = format!("/playlists/{}/items", uri_id(playlist));
        let answer = core.api.call(method.clone(), &path, Some(body)).await?;
        version = answer["snapshot_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
    }
    Ok(version)
}

pub async fn move_in_playlist(core: Core, playlist: String, version: String, moves: Vec<Move>) {
    let mut snapshot_id = version.clone();
    for (first, many, before) in &moves {
        let mut body = json!({"range_start":first,"range_length":many,"insert_before":before});
        if !snapshot_id.is_empty() {
            body["snapshot_id"] = json!(snapshot_id);
        }
        match core
            .api
            .call(
                Method::PUT,
                &format!("/playlists/{}/items", uri_id(&playlist)),
                Some(body),
            )
            .await
        {
            Ok(answer) => {
                snapshot_id = answer["snapshot_id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            }
            Err(error) => {
                core.report_error(error);
                return load_page(core, playlist).await;
            }
        }
    }
    // Apply the same moves to the saved page instead of loading it again.
    let file = core.page_path(&playlist);
    let mut page: Content = store::load_json(&file);
    if !page.done || page.card.version != version || snapshot_id.is_empty() {
        let _ = std::fs::remove_file(&file);
        return load_page(core, playlist).await;
    }
    apply_moves(&mut page.tracks, &moves);
    page.card.version = snapshot_id;
    core.begin_load(&playlist);
    store::save_json(&file, &page);
    core.send_news(News::Page(playlist, page));
}

pub async fn load_playlists(core: Core) {
    let load_id = core.begin_load("playlists");
    let file = core.page_path("playlists");
    let mut playlists = Vec::new();
    loop {
        match core
            .api
            .get(&format!(
                "/me/playlists?limit=50&offset={}",
                playlists.len()
            ))
            .await
        {
            Ok(page) => {
                let items = page["items"].as_array().cloned().unwrap_or_default();
                let has_more = page["next"].is_string() && !items.is_empty();
                // Unreadable entries still count towards the offset.
                playlists.extend(items.iter().map(|i| Card::from_api(i).unwrap_or_default()));
                if !has_more {
                    break;
                }
            }
            Err(error) => {
                log::warn!("Playlists: {error}");
                return;
            }
        }
    }
    if !core.is_latest_load("playlists", load_id) {
        return;
    }
    playlists.retain(|c| !c.name.is_empty());
    store::save_json(&file, &playlists);
    core.send_news(News::Playlists(playlists));
}
