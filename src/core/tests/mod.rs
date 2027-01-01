//! What the tests share.
mod account;
mod add_songs;
mod artist;
mod devices;
mod gaps;
mod new_releases;
mod pages;
mod playback;
mod playlists;
mod sleep;
mod waking;

use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Reads one request and answers it, like a web server that knows nothing else.
async fn answer_request(
    stream: &mut tokio::net::TcpStream,
    answer: &(impl Fn(&str, &str, usize) -> (u16, Value) + Send + Sync),
    log: &Mutex<Vec<String>>,
) {
    let mut text = String::new();
    let mut buffer = [0; 65536];
    loop {
        let n = stream.read(&mut buffer).await.unwrap_or(0);
        text.push_str(&String::from_utf8_lossy(&buffer[..n]));
        let length = text
            .to_lowercase()
            .split("content-length: ")
            .nth(1)
            .and_then(|t| t.split("\r\n").next()?.parse::<usize>().ok())
            .unwrap_or(0);
        if n == 0
            || text
                .split_once("\r\n\r\n")
                .is_some_and(|(_, b)| b.len() >= length)
        {
            break;
        }
    }
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or_default();
    let line = head
        .lines()
        .next()
        .unwrap_or_default()
        .trim_end_matches(" HTTP/1.1")
        .to_owned();
    let times = {
        let mut log = lock(log);
        log.push(format!("{line} {body}"));
        log.iter()
            .filter(|l| l.starts_with(&format!("{line} ")))
            .count()
    };
    let (code, value) = answer(&line, body, times);
    let value = match value {
        Value::String(html) => html,
        json => json.to_string(),
    };
    let response = format!(
        "HTTP/1.1 {code} X\r\nRetry-After: 1\r\nConnection: close\r\n\
                     Content-Length: {}\r\n\r\n{value}",
        value.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

/// A fake Spotify server. `answer` gets the request line, the body and how often that path was
/// requested.
async fn pretend(
    answer: impl Fn(&str, &str, usize) -> (u16, Value) + Send + Sync + 'static,
) -> (
    Core,
    std_mpsc::Receiver<News>,
    Arc<Mutex<Vec<String>>>,
    mpsc::UnboundedReceiver<Cmd>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Spotify::with_address(&format!("http://{}", listener.local_addr().unwrap()));
    let seen: Arc<Mutex<Vec<String>>> = Default::default();
    let (answer, log) = (Arc::new(answer), seen.clone());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (answer, log) = (answer.clone(), log.clone());
            tokio::spawn(async move {
                answer_request(&mut stream, answer.as_ref(), &log).await;
            });
        }
    });
    api.resume("id", "refresh".into()).await;
    let root = std::env::temp_dir().join(format!("ghostify-core-{:016x}", rand::random::<u64>()));
    let dirs = Dirs {
        config: root.join("config"),
        state: root.join("state"),
        cache: root.join("cache"),
    };
    for dir in [&dirs.config, &dirs.state, &dirs.cache.join("pages")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (news, heard) = std_mpsc::channel();
    let (player, cmds) = mpsc::unbounded_channel();
    let core = Arc::new(Shared {
        api,
        dirs,
        news,
        wake: Box::new(|| {}),
        player,
        account: Mutex::new(Account {
            id: "me".into(),
            name: "me".into(),
            premium: true,
        }),
        device_id: Default::default(),
        state: Default::default(),
        last_played: Default::default(),
        known_songs: Default::default(),
        play_request: Default::default(),
        queue: Default::default(),
        handed_over_during: Default::default(),
        sleep: Default::default(),
        route: Default::default(),
        route_changed_at: Mutex::new(Instant::now()),
        state_updated_at: Mutex::new(Instant::now()),
        remote_changed_at: Default::default(),
        remote_expected: Default::default(),
        sleep_fade: Default::default(),
        keep_playing: AtomicBool::new(true),
        player_queue: Default::default(),
        autoplay: Default::default(),
        recent_uris: Default::default(),
        status: Mutex::new(Status::Ready),
        player_stopped_at: Default::default(),
        before_exit: Default::default(),
        new_song_waits: Default::default(),
        clock: Box::new(SystemTime::now),
        page_loads: Default::default(),
        release_check: Default::default(),
    });
    (core, heard, seen, cmds)
}

fn token() -> (u16, Value) {
    (200, json!({"access_token":"a","expires_in":3600}))
}

fn song(n: usize) -> Value {
    json!({
        "uri": format!("spotify:track:{n}"),
        "name": format!("Song {n}"),
        "duration_ms": 1000,
        "artists": [],
        "album": {"name": "A", "uri": "spotify:album:a", "images": []},
    })
}

fn done(core: &Core) {
    std::fs::remove_dir_all(core.dirs.config.parent().unwrap()).unwrap();
}

fn at(uri: &str, position_ms: u64) -> Playback {
    Playback {
        track: Some(Track {
            uri: uri.into(),
            duration_ms: 200_000,
            ..Default::default()
        }),
        playing: true,
        active: true,
        position_ms,
        volume: 40,
        ..Default::default()
    }
}

fn named(uri: &str) -> Track {
    Track {
        uri: uri.into(),
        ..Default::default()
    }
}

fn live(core: &Core) -> (mpsc::UnboundedSender<Ask>, mpsc::UnboundedSender<Event>) {
    let ((ask, asks), (tell, events)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
    let ((_, rx), (tx, _)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
    let idle = soloist::Player {
        root: core.dirs.state.join("soloist"),
        http: core.api.http.clone(),
        prefs: player_prefs(&Settings::default()),
        commands: rx,
        events: tx,
        program: None,
    };
    tokio::spawn(run(
        core.clone(),
        Settings::default(),
        asks,
        events,
        watch::channel(Playback::default()).0,
        Arc::new(AudioTap::default()),
        idle,
    ));
    (ask, tell)
}

/// Makes the pretend Spotify slow without holding up the test's other tasks.
fn think(ms: u64) {
    tokio::task::block_in_place(|| std::thread::sleep(Duration::from_millis(ms)));
}

async fn nap(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await
}

fn uris(tracks: &[Track]) -> Vec<&str> {
    tracks.iter().map(|t| t.uri.as_str()).collect()
}

fn kept(core: &Core, key: &str, names: &[&str]) {
    let card = Card {
        uri: key.into(),
        name: "Old name".into(),
        version: if key == "liked" { "" } else { "v1" }.into(),
        count: names.len() as u32,
        ..Default::default()
    };
    store::save_json(
        &core.page_path(key),
        &Content {
            card,
            tracks: names
                .iter()
                .map(|n| named(&format!("spotify:track:{n}")))
                .collect(),
            done: true,
            ..Default::default()
        },
    );
}

fn songs_of(names: &[&str]) -> (u16, Value) {
    let items: Vec<_> = names
        .iter()
        .map(|n| json!({"item":{"uri":format!("spotify:track:{n}")}}))
        .collect();
    (200, json!({"items":items,"total":names.len()}))
}

fn phone() -> Device {
    Device {
        id: "p".into(),
        name: "Phone".into(),
        kind: "Smartphone".into(),
        active: true,
    }
}

fn sent(cmds: &mut mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> {
    std::iter::from_fn(|| cmds.try_recv().ok()).collect()
}
