//! Tests of playlists with songs that are gone, couldn't be loaded, or are the user's own files.
use super::*;

const KEY: &str = "spotify:playlist:p";

/// A playlist at a pretend Spotify, by the songs' names. An empty name is a song that is gone.
type Names = Arc<Mutex<Vec<String>>>;

fn answer(list: &Names, line: &str, body: &str) -> (u16, Value) {
    let mut list = lock(list);
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    match line {
        "POST /token" => token(),
        "GET /playlists/p" => (
            200,
            json!({"uri": KEY, "name": "Mine", "snapshot_id": list.join("-")}),
        ),
        "DELETE /playlists/p/items" => {
            let gone = body["items"].as_array().unwrap();
            let uri = |name: &String| format!("spotify:track:{name}");
            list.retain(|name| gone.iter().all(|item| item["uri"] != uri(name)));
            (200, json!({}))
        }
        "POST /playlists/p/items" => {
            let place = body["position"].as_u64().unwrap() as usize;
            let uris = body["uris"].as_array().unwrap();
            let names = uris.iter().map(|uri| uri_id(uri.as_str().unwrap()));
            list.splice(place..place, names.map(str::to_owned));
            (200, json!({}))
        }
        line if line.starts_with("GET /playlists/p/items") => {
            let offset: usize = line.rsplit('=').next().unwrap().parse().unwrap();
            let item = |name: &String| match name.as_str() {
                "" => json!({"item": null}),
                name => json!({"item": {"uri": format!("spotify:track:{name}")}}),
            };
            let items: Vec<_> = list.iter().skip(offset).take(50).map(item).collect();
            (200, json!({"items": items, "total": list.len()}))
        }
        _ => (200, json!({"items": []})),
    }
}

fn names(names: &[&str]) -> Names {
    Arc::new(Mutex::new(names.iter().map(|n| n.to_string()).collect()))
}

/// Takes off the songs in these rows like the window does, then puts them back.
async fn remove_and_undo(list: &Names, rows: &[usize]) -> (Vec<String>, Vec<String>) {
    let copy = list.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    load_page(core.clone(), KEY.into()).await;
    let page: Content = store::load_json(&core.page_path(KEY));
    let (songs, rest): (Vec<PlacedSong>, Vec<PlacedSong>) = page
        .tracks
        .into_iter()
        .enumerate()
        .partition(|(row, _)| rows.contains(row));
    let is_copy = |(_, song): &PlacedSong| songs.iter().any(|(_, s)| s.uri == song.uri);
    let copies_left = rest.into_iter().filter(is_copy).collect();
    remove_from_playlist(core.clone(), KEY.into(), songs, copies_left).await;
    let after_removal = lock(list).clone();
    let removed = heard.try_iter().find_map(|news| match news {
        News::SongsRemoved(_, songs) => Some(songs),
        _ => None,
    });
    restore_songs(core.clone(), KEY.into(), removed.unwrap()).await;
    nap(200).await;
    // What is saved has to match what Spotify has now.
    let page: Content = store::load_json(&core.page_path(KEY));
    let list = lock(list).clone();
    let gaps = (0..list.len()).filter(|at| list[*at].is_empty());
    assert_eq!(page.gaps, gaps.collect::<Vec<_>>());
    assert_eq!(page.card.count as usize, list.len());
    done(&core);
    (after_removal, list)
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_finds_the_old_places_in_a_playlist_with_songs_that_are_gone() {
    for (before, rows, removed) in [
        (
            vec!["a", "", "b", "c", "d"],
            vec![2],
            vec!["a", "", "b", "d"],
        ),
        (vec!["a", "", "b"], vec![0], vec!["", "b"]),
        (vec!["", "a", "", "", "b"], vec![0, 1], vec!["", "", ""]),
        // The other copy of `b` has to stay in its place as well.
        (
            vec!["a", "", "b", "c", "b"],
            vec![3],
            vec!["a", "", "b", "c"],
        ),
    ] {
        let list = names(&before);
        assert_eq!(
            remove_and_undo(&list, &rows).await,
            (
                removed.iter().map(|n| n.to_string()).collect(),
                before.iter().map(|n| n.to_string()).collect(),
            )
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_saved_without_its_gaps_is_read_again() {
    let list = names(&["a", "", "b"]);
    let copy = list.clone();
    let (core, _heard, _seen, _cmds) =
        pretend(move |line, body, _| answer(&copy, line, body)).await;
    kept(&core, KEY, &["a", "b"]);
    let mut page: Content = store::load_json(&core.page_path(KEY));
    page.card.version = "a--b".into();
    page.card.count = 3;
    store::save_json(&core.page_path(KEY), &page);
    load_page(core.clone(), KEY.into()).await;
    let page: Content = store::load_json(&core.page_path(KEY));
    assert_eq!(page.gaps, [1]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playlist_whose_end_didnt_load_isnt_called_whole_until_it_is() {
    let all: Vec<String> = (0..60).map(|n| n.to_string()).collect();
    let list: Names = Arc::new(Mutex::new(all));
    let (core, heard, _seen, _cmds) = pretend(move |line, body, times| {
        if line.contains("offset=50") && times == 1 {
            return (403, json!({}));
        }
        answer(&list, line, body)
    })
    .await;
    load_page(core.clone(), KEY.into()).await;
    let news: Vec<News> = heard.try_iter().collect();
    assert!(
        matches!(&news[..], [
        News::Page(_, page), News::Toast(_), News::MoreTracksFailed(key)
    ] if !page.done && page.tracks.len() == 50 && key == KEY),
        "{news:?}"
    );
    load_page(core.clone(), KEY.into()).await;
    let is_whole = |news: News| matches!(news, News::MoreTracks(_, _, true));
    assert!(heard.try_iter().any(is_whole));
    let saved: Content = store::load_json(&core.page_path(KEY));
    assert_eq!(saved.tracks.len(), 60);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_file_doesnt_stop_the_other_songs_from_being_added() {
    let list = names(&["a"]);
    let copy = list.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| match line {
        _ if body.contains("spotify:local:") => (400, json!({})),
        "POST /me/playlists" => (200, json!({"uri": KEY})),
        // Without an answer, nothing is saved after the test is over.
        line if line.starts_with("GET /me/playlists") => (404, json!({})),
        "POST /playlists/p/items" => {
            let body: Value = serde_json::from_str(body).unwrap();
            let uris = body["uris"].as_array().unwrap();
            let names = uris.iter().map(|uri| uri_id(uri.as_str().unwrap()));
            lock(&copy).extend(names.map(str::to_owned));
            (200, json!({}))
        }
        line => answer(&copy, line, body),
    })
    .await;
    let mine = "spotify:local:::Mine:100";
    let song = |name: &str| format!("spotify:track:{name}");
    let playlist = Card {
        uri: KEY.into(),
        name: "Mine".into(),
        ..Default::default()
    };
    let toasts = || -> Vec<String> {
        let text = |news| match news {
            News::Toast(text) => Some(text),
            _ => None,
        };
        heard.try_iter().filter_map(text).collect()
    };
    let explanation = "Songs from your own files can only be added in Spotify's app";
    let uris = vec![song("b"), mine.into(), song("c")];
    add_to_playlist(core.clone(), playlist.clone(), uris, false).await;
    assert_eq!(*lock(&list), ["a", "b", "c"]);
    assert_eq!(toasts(), [explanation, "Added to Mine"]);
    add_to_playlist(core.clone(), playlist, vec![mine.into()], false).await;
    assert_eq!(toasts(), [explanation]);
    create_playlist(core.clone(), "New".into(), vec![mine.into(), song("d")]).await;
    assert_eq!(*lock(&list), ["a", "b", "c", "d"]);
    assert_eq!(toasts(), [explanation, "Created New"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reload_from_before_the_undo_doesnt_take_the_song_away_again() {
    let list = names(&["a", "b", "c"]);
    let copy = list.clone();
    let reloading = Arc::new(AtomicBool::new(false));
    let undoing = Arc::new(AtomicBool::new(false));
    let (is_reloading, is_undoing) = (reloading.clone(), undoing.clone());
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| {
        let is_short = lock(&copy).len() < 3;
        let reply = answer(&copy, line, body);
        if is_short && line.starts_with("GET /playlists/p/items") {
            is_reloading.store(true, Ordering::Relaxed);
            wait_for(&is_undoing);
        } else if line.starts_with("POST /playlists/p/items") {
            is_undoing.store(true, Ordering::Relaxed);
            // The reload gets its answer while the undo is still waiting.
            std::thread::sleep(Duration::from_millis(300));
        }
        reply
    })
    .await;
    load_page(core.clone(), KEY.into()).await;
    let page: Content = store::load_json(&core.page_path(KEY));
    let song = page.tracks[1].clone();
    remove_from_playlist(core.clone(), KEY.into(), vec![(1, song.clone())], vec![]).await;
    wait_for(&reloading);
    heard.try_iter().for_each(drop);

    restore_songs(core.clone(), KEY.into(), vec![(1, song)]).await;
    for news in heard.try_iter() {
        if let News::Page(_, page) = news {
            assert_eq!(page.tracks.len(), 3);
        }
    }
    let page: Content = store::load_json(&core.page_path(KEY));
    assert_eq!(page.tracks.len(), 3);
    done(&core);
}

fn wait_for(flag: &AtomicBool) {
    let started_at = Instant::now();
    while !flag.load(Ordering::Relaxed) && started_at.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(5));
    }
}
