//! Tests of adding songs to a playlist that may already have them.
use super::*;

const KEY: &str = "spotify:playlist:p";

/// Spotify's side: the songs of the playlist, and how often they changed.
#[derive(Default)]
struct Playlist {
    songs: Vec<String>,
    changes: usize,
}

type Shelf = Arc<Mutex<Playlist>>;

fn playlist_with(songs: &[String]) -> Shelf {
    Arc::new(Mutex::new(Playlist {
        songs: songs.to_vec(),
        changes: 1,
    }))
}

fn tracks(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("spotify:track:{n}")).collect()
}

fn answer(shelf: &Shelf, line: &str, body: &str) -> (u16, Value) {
    let mut list = lock(shelf);
    match line {
        "POST /token" => token(),
        "GET /playlists/p" => {
            let version = format!("v{}", list.changes);
            (200, json!({"uri": KEY, "snapshot_id": version}))
        }
        "POST /playlists/p/items" => {
            let body: Value = serde_json::from_str(body).unwrap();
            let uris = body["uris"].as_array().unwrap().iter();
            list.songs
                .extend(uris.map(|uri| uri.as_str().unwrap().to_owned()));
            list.changes += 1;
            (200, json!({"snapshot_id": format!("v{}", list.changes)}))
        }
        line if line.starts_with("GET /playlists/p/items") => {
            let offset: usize = line.rsplit('=').next().unwrap().parse().unwrap();
            let songs = list.songs.iter().skip(offset).take(50);
            let items: Vec<_> = songs.map(|uri| json!({"item": {"uri": uri}})).collect();
            (200, json!({"items": items, "total": list.songs.len()}))
        }
        // The sidebar's list. Without an answer, nothing is saved after the test is over.
        _ => (404, json!({})),
    }
}

/// Gives up after a few seconds.
async fn wait_until(is_done: impl Fn() -> bool) {
    for _ in 0..500 {
        if is_done() {
            return;
        }
        nap(10).await;
    }
}

fn mine() -> Card {
    Card {
        uri: KEY.into(),
        name: "Mine".into(),
        ..Default::default()
    }
}

async fn add(core: &Core, songs: &[&str], allow_copies: bool) {
    add_to_playlist(core.clone(), mine(), tracks(songs), allow_copies).await;
}

fn ask_to_add(song: &str) -> Ask {
    Ask::AddToPlaylist {
        playlist: mine(),
        uris: tracks(&[song]),
        allow_copies: false,
    }
}

/// What the window hears about adding, in words.
fn messages(heard: &std_mpsc::Receiver<News>) -> Vec<String> {
    let text = |news| match news {
        News::Toast(text) => Some(text),
        News::AlreadyInPlaylist(card, uris) => Some(format!("{} has {}", card.name, uris.len())),
        _ => None,
    };
    heard.try_iter().filter_map(text).collect()
}

fn times_read(seen: &Mutex<Vec<String>>) -> usize {
    let log = lock(seen);
    let reads = |line: &&String| line.starts_with("GET /playlists/p/items");
    log.iter().filter(reads).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_songs_the_playlist_doesnt_have_are_added() {
    let shelf = playlist_with(&tracks(&["a", "b"]));
    let copy = shelf.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    add(&core, &["b", "c", "a", "d"], false).await;
    assert_eq!(lock(&shelf).songs, tracks(&["a", "b", "c", "d"]));
    let text = "Added 2 songs to Mine, 2 were already there";
    assert_eq!(messages(&heard), [text]);
    add(&core, &["d", "e"], false).await;
    let text = "Added 1 song to Mine, 1 was already there";
    assert_eq!(messages(&heard), [text]);
    add(&core, &["f"], false).await;
    assert_eq!(messages(&heard), ["Added to Mine"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_that_are_all_there_are_only_added_when_asked_again() {
    let shelf = playlist_with(&tracks(&["a", "b"]));
    let copy = shelf.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    add(&core, &["a", "b"], false).await;
    assert_eq!(lock(&shelf).songs, tracks(&["a", "b"]));
    assert_eq!(messages(&heard), ["Mine has 2"]);
    add(&core, &["a", "b"], true).await;
    assert_eq!(lock(&shelf).songs, tracks(&["a", "b", "a", "b"]));
    assert_eq!(messages(&heard), ["Added to Mine"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_playlist_is_read_to_its_end_but_only_once() {
    let songs: Vec<String> = (0..120).map(|n| format!("spotify:track:{n}")).collect();
    let shelf = playlist_with(&songs);
    let copy = shelf.clone();
    let (core, heard, seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    add(&core, &["119"], false).await;
    assert_eq!(messages(&heard), ["Mine has 1"]);
    assert_eq!(times_read(&seen), 3);
    for (song, text) in [("x", "Added to Mine"), ("x", "Mine has 1")] {
        add(&core, &[song], false).await;
        assert_eq!(messages(&heard), [text]);
    }
    assert_eq!(times_read(&seen), 3);
    // Somebody takes the song off again on their phone.
    {
        let mut list = lock(&shelf);
        list.songs.retain(|uri| uri != "spotify:track:x");
        list.changes += 1;
    }
    add(&core, &["x"], false).await;
    assert_eq!(messages(&heard), ["Added to Mine"]);
    assert_eq!(times_read(&seen), 6);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_saved_playlist_is_enough_while_it_is_current() {
    let shelf = playlist_with(&tracks(&["a", "b"]));
    let copy = shelf.clone();
    let (core, heard, seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    kept(&core, KEY, &["a", "b"]);
    add(&core, &["b"], false).await;
    assert_eq!(messages(&heard), ["Mine has 1"]);
    assert_eq!(times_read(&seen), 0);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_added_when_the_playlist_cant_be_read() {
    let shelf = playlist_with(&tracks(&["a"]));
    let copy = shelf.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| {
        if line.starts_with("GET /playlists/p/items") {
            return (404, json!({}));
        }
        answer(&copy, line, body)
    })
    .await;
    add(&core, &["a", "b"], false).await;
    assert_eq!(lock(&shelf).songs, tracks(&["a"]));
    let messages = messages(&heard);
    assert_eq!(messages.len(), 1);
    assert!(!messages[0].starts_with("Added"), "{messages:?}");
    done(&core);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adding_a_song_twice_quickly_adds_it_once() {
    let shelf = playlist_with(&tracks(&["a"]));
    let copy = shelf.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| {
        if line == "POST /playlists/p/items" {
            std::thread::sleep(Duration::from_millis(80));
        }
        answer(&copy, line, body)
    })
    .await;
    let (ask, _tell) = live(&core);
    for _ in 0..2 {
        ask.send(ask_to_add("b")).unwrap();
    }
    let told = Mutex::new(vec![]);
    wait_until(|| {
        lock(&told).extend(messages(&heard));
        lock(&told).len() == 2
    })
    .await;
    assert_eq!(*lock(&told), ["Added to Mine", "Mine has 1"]);
    assert_eq!(lock(&shelf).songs, tracks(&["a", "b"]));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_chosen_twice_counts_once() {
    let shelf = playlist_with(&tracks(&["a"]));
    let copy = shelf.clone();
    let (core, heard, _seen, _cmds) = pretend(move |line, body, _| answer(&copy, line, body)).await;
    add(&core, &["b", "b"], false).await;
    assert_eq!(lock(&shelf).songs, tracks(&["a", "b"]));
    assert_eq!(messages(&heard), ["Added to Mine"]);
    add(&core, &["b", "b"], false).await;
    assert_eq!(messages(&heard), ["Mine has 1"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_song_doesnt_wait_for_the_sidebar() {
    let shelf = playlist_with(&tracks(&["a"]));
    let copy = shelf.clone();
    let is_over = Arc::new(AtomicBool::new(false));
    let may_answer = is_over.clone();
    let (core, _heard, _seen, _cmds) = pretend(move |line, body, _| {
        if line.starts_with("GET /me/playlists") {
            let asked_at = Instant::now();
            while !may_answer.load(Ordering::Relaxed) && asked_at.elapsed().as_secs() < 8 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        answer(&copy, line, body)
    })
    .await;
    let (ask, _tell) = live(&core);
    for song in ["b", "c"] {
        ask.send(ask_to_add(song)).unwrap();
    }
    wait_until(|| lock(&shelf).songs.len() == 3).await;
    let songs = lock(&shelf).songs.clone();
    is_over.store(true, Ordering::Relaxed);
    assert_eq!(songs, tracks(&["a", "b", "c"]));
    done(&core);
}
