//! Everything that waits on the network or the player, away from the window.
//! The window sends an [`Ask`] and hears back through [`News`]; it never waits.
use crate::{lyrics::{self, Lyrics}, model::*, soloist::{self, Cmd, Event, Status}, spectrum::{self, Tap}, spotify::{ApiError, Spotify}, store::{self, Dirs, Settings}};
use futures_util::{StreamExt, stream};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, sync::{Arc, Mutex, atomic::Ordering, mpsc as std_mpsc}, time::{Duration, Instant}};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Debug)]
pub enum Ask {
    SignIn(String),
    SignOut,
    Player(Cmd),
    /// Plays a playlist, album, artist, Liked Songs or a lone song.
    Play { context: String, from: Option<String>, shuffle: bool, around: Vec<String> },
    Load(String),
    Like(String, bool),
    CheckLiked(String),
    AddToPlaylist { playlist: Card, track: Track },
    Lyrics(Track),
    Settings(Settings),
    Quit,
}
#[derive(Clone, Debug)]
pub enum News {
    Account(Account),
    SignedOut,
    SignInFailed(String),
    Player(Event),
    Playlists(Vec<Card>),
    Page(String, Content),
    More(String, Vec<Track>, bool),
    Liked(String, bool),
    Lyrics(String, Result<Option<Lyrics>, String>),
    Toast(String),
    /// A song that was asked for didn't start.
    DidntPlay,
    Raise,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub premium: bool,
}
/// One page of the app: a header, songs and shelves of covers, any of them empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Content {
    pub card: Card,
    pub tracks: Vec<Track>,
    pub shelves: Vec<(String, Vec<Card>)>,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Last {
    track: Option<Track>,
    context: String,
    position_ms: u64,
}

struct Shared {
    api: Spotify,
    dirs: Dirs,
    news: std_mpsc::Sender<News>,
    wake: Box<dyn Fn() + Send + Sync>,
    player: mpsc::UnboundedSender<Cmd>,
    account: Mutex<Account>,
    device: Mutex<Option<String>>,
    state: Mutex<Playback>,
    last: Mutex<Last>,
    /// Only the newest request to play may finish.
    turn: std::sync::atomic::AtomicU64,
}
type Core = Arc<Shared>;

pub struct Handle {
    pub ask: mpsc::UnboundedSender<Ask>,
    pub news: std_mpsc::Receiver<News>,
    pub tap: Arc<Tap>,
    runtime: Option<tokio::runtime::Runtime>,
    main: Option<tokio::task::JoinHandle<()>>,
}
impl Handle {
    pub fn start(dirs: Dirs, settings: Settings, wake: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build()?;
        let (ask, asks) = mpsc::unbounded_channel();
        let (news_tx, news) = std_mpsc::channel();
        let (player, player_rx) = mpsc::unbounded_channel();
        let (events_tx, events) = mpsc::unbounded_channel();
        let tap = Arc::new(Tap::default());
        let api = Spotify::new()?;
        let supervisor = soloist::Player {
            root: dirs.state.join("soloist"),
            http: api.http.clone(),
            prefs: player_prefs(&settings),
            rx: player_rx,
            tx: events_tx,
            program: None,
        };
        let core: Core = Arc::new(Shared {
            last: Mutex::new(store::load(&dirs.state.join("last.json"))),
            account: Mutex::new(store::load(&dirs.cache.join("account.json"))),
            api, dirs, news: news_tx, wake: Box::new(wake), player,
            device: Default::default(), state: Default::default(), turn: Default::default(),
        });
        let (now, now_rx) = watch::channel(Playback::default());
        crate::mpris::start(now_rx, ask.clone(), core.news.clone());
        runtime.spawn(spectrum::listen(tap.clone()));
        let main = runtime.spawn(main(core, settings, asks, events, now, tap.clone(), supervisor));
        Ok(Self { ask, news, tap, runtime: Some(runtime), main: Some(main) })
    }
    pub fn send(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }
    /// Lets the player close properly, but never holds up quitting for long.
    pub fn stop(&mut self) {
        self.send(Ask::Quit);
        if let (Some(runtime), Some(main)) = (self.runtime.take(), self.main.take()) {
            let _ = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), main).await });
            runtime.shutdown_timeout(Duration::from_millis(300));
        }
    }
}
fn player_prefs(s: &Settings) -> soloist::Prefs {
    soloist::Prefs { name: soloist::device_name(), volume: s.volume, quality: s.quality, normalize: s.normalize, key_saved: s.player_key_saved }
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn tell(&self, news: News) {
        let _ = self.news.send(news);
        (self.wake)();
    }
    fn failed(&self, error: ApiError) {
        self.tell(if error == ApiError::SignedOut { News::SignedOut } else { News::Toast(error.to_string()) });
    }
    fn page_file(&self, key: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let name: String = Sha256::digest(format!("{}/{key}", lock(&self.account).id)).iter().take(12).map(|b| format!("{b:02x}")).collect();
        self.dirs.cache.join("pages").join(name + ".json")
    }
    fn liked_uri(&self) -> String {
        format!("spotify:user:{}:collection", lock(&self.account).id)
    }
}

async fn main(core: Core, mut settings: Settings, mut asks: mpsc::UnboundedReceiver<Ask>, mut events: mpsc::UnboundedReceiver<Event>, now: watch::Sender<Playback>, tap: Arc<Tap>, supervisor: soloist::Player) {
    let _ = std::fs::create_dir_all(core.dirs.cache.join("pages"));
    let player = tokio::spawn(supervisor.run());
    if settings.client_id.is_empty() {
        core.tell(News::SignedOut);
    } else {
        let core = core.clone();
        let id = settings.client_id.clone();
        tokio::spawn(async move {
            match store::read_token().await {
                Ok(Some(token)) => {
                    core.api.resume(&id, token).await;
                    signed_in(core).await;
                }
                Ok(None) => core.tell(News::SignedOut),
                Err(error) => {
                    log::warn!("Keyring: {error:#}");
                    core.tell(News::SignInFailed("Couldn't read your sign-in from the keyring. Unlock it, then sign in.".into()));
                    core.tell(News::SignedOut);
                }
            }
        });
    }
    let mut signing: Option<tokio::task::JoinHandle<()>> = None;
    let mut resume = false;
    let mut saved = Instant::now();
    loop {
        tokio::select! {
            event = events.recv() => {
                let Some(event) = event else { break };
                match &event {
                    Event::Pid(pid) => {
                        tap.pid.store(pid.unwrap_or(0), Ordering::Relaxed);
                        if pid.is_none() {
                            *lock(&core.device) = None;
                            let was = std::mem::take(&mut *lock(&core.state));
                            resume |= was.playing;
                            let _ = now.send(Playback::default());
                        }
                    }
                    Event::Status(Status::Ready) => if std::mem::take(&mut resume) {
                        log::info!("Picking up where the music stopped");
                        tokio::spawn(carry_on(core.clone()));
                    },
                    Event::State(state) => {
                        let changed = lock(&core.state).track.as_ref().map(|t| &t.uri) != state.track.as_ref().map(|t| &t.uri);
                        *lock(&core.state) = state.clone();
                        let _ = now.send(state.clone());
                        if state.track.is_some() {
                            let mut last = lock(&core.last);
                            *last = Last { track: state.track.clone(), context: state.context.clone(), position_ms: state.position_ms };
                            if changed || !state.playing || saved.elapsed() > Duration::from_secs(30) {
                                saved = Instant::now();
                                store::save(&core.dirs.state.join("last.json"), &*last);
                            }
                        }
                    }
                    _ => {}
                }
                core.tell(News::Player(event));
            }
            ask = asks.recv() => {
                let Some(ask) = ask else { break };
                let core = core.clone();
                match ask {
                    Ask::Quit => break,
                    Ask::SignIn(id) => {
                        if let Some(old) = signing.take() { old.abort(); let _ = old.await; }
                        signing = Some(tokio::spawn(async move {
                            match core.api.sign_in(&id).await {
                                Ok(()) => signed_in(core).await,
                                Err(error) => core.tell(News::SignInFailed(format!("{error:#}"))),
                            }
                        }));
                    }
                    Ask::SignOut => {
                        let _ = core.player.send(Cmd::Pause);
                        core.api.sign_out().await;
                        *lock(&core.account) = Account::default();
                        let _ = std::fs::remove_file(core.dirs.cache.join("account.json"));
                        core.tell(News::SignedOut);
                    }
                    Ask::Player(Cmd::Play) if lock(&core.state).track.is_none() => { tokio::spawn(carry_on(core)); }
                    Ask::Player(cmd) => { let _ = core.player.send(cmd); }
                    Ask::Play { context, from, shuffle, around } => { tokio::spawn(play(core, context, from, shuffle, around, 0)); }
                    Ask::Load(key) => { tokio::spawn(load(core, key)); }
                    Ask::Like(uri, on) => { tokio::spawn(async move {
                        let method = if on { Method::PUT } else { Method::DELETE };
                        if let Err(error) = core.api.call(method, &format!("/me/library?uris={uri}"), None).await {
                            core.tell(News::Liked(uri, !on));
                            core.failed(error);
                        }
                    }); }
                    Ask::CheckLiked(uri) => { tokio::spawn(async move {
                        if let Ok(answer) = core.api.get(&format!("/me/library/contains?uris={uri}")).await {
                            core.tell(News::Liked(uri, answer[0] == true));
                        }
                    }); }
                    Ask::AddToPlaylist { playlist, track } => { tokio::spawn(async move {
                        let path = format!("/playlists/{}/items", id(&playlist.uri));
                        match core.api.call(Method::POST, &path, Some(json!({"uris":[track.uri]}))).await {
                            Ok(_) => {
                                core.tell(News::Toast(format!("Added to {}", playlist.name)));
                                playlists(core).await;
                            }
                            Err(error) => core.failed(error),
                        }
                    }); }
                    Ask::Lyrics(track) => { tokio::spawn(async move {
                        let result = lyrics::fetch(&core.api.http, &core.dirs.cache.join("lyrics"), &track).await;
                        core.tell(News::Lyrics(track.uri, result.map_err(|_| "Couldn't reach the lyrics library.".to_owned())));
                    }); }
                    Ask::Settings(new) => {
                        if player_prefs(&new) != player_prefs(&settings) { let _ = core.player.send(Cmd::Configure(player_prefs(&new))); }
                        store::save(&core.dirs.config.join("settings.json"), &new);
                        settings = new;
                    }
                }
            }
        }
    }
    store::save(&core.dirs.state.join("last.json"), &*lock(&core.last));
    let _ = core.player.send(Cmd::Quit);
    let _ = player.await;
}

async fn signed_in(core: Core) {
    let known = lock(&core.account).clone();
    if !known.id.is_empty() {
        core.tell(News::Account(known));
    }
    let mut wait = crate::spotify::Backoff::new(Duration::from_secs(3), Duration::from_secs(60));
    loop {
        match core.api.get("/me").await {
            Ok(me) => {
                let id = me["id"].as_str().unwrap_or_default().to_owned();
                let account = Account {
                    name: me["display_name"].as_str().unwrap_or(&id).to_owned(),
                    premium: me["product"].as_str().is_none_or(|p| p == "premium"),
                    id,
                };
                store::save(&core.dirs.cache.join("account.json"), &account);
                *lock(&core.account) = account.clone();
                core.tell(News::Account(account));
                break;
            }
            Err(ApiError::SignedOut) => return core.tell(News::SignedOut),
            Err(ApiError::Refused(code, why)) => {
                core.tell(News::SignInFailed(format!("Spotify said no: {why} ({code})")));
                return core.tell(News::SignedOut);
            }
            Err(_) => tokio::time::sleep(wait.fail()).await,
        }
    }
    playlists(core).await;
}

async fn playlists(core: Core) {
    let file = core.page_file("playlists");
    let known: Vec<Card> = store::load(&file);
    if !known.is_empty() {
        core.tell(News::Playlists(known));
    }
    let mut all = Vec::new();
    loop {
        match core.api.get(&format!("/me/playlists?limit=50&offset={}", all.len())).await {
            Ok(page) => {
                let items = page["items"].as_array().cloned().unwrap_or_default();
                let more = page["next"].is_string() && !items.is_empty();
                // Blank entries still count towards the offset.
                all.extend(items.iter().map(|i| Card::from_api(i).unwrap_or_default()));
                if !more { break; }
            }
            Err(error) => {
                log::warn!("Playlists: {error}");
                return;
            }
        }
    }
    all.retain(|c| !c.name.is_empty());
    store::save(&file, &all);
    core.tell(News::Playlists(all));
}

async fn carry_on(core: Core) {
    let last = lock(&core.last).clone();
    let Some(track) = last.track else { return core.tell(News::DidntPlay) };
    let context = if last.context.is_empty() { track.uri.clone() } else { last.context };
    play(core, context, Some(track.uri), false, vec![], last.position_ms).await;
}

async fn play(core: Core, context: String, from: Option<String>, shuffle: bool, around: Vec<String>, position: u64) {
    let turn = core.turn.fetch_add(1, Ordering::SeqCst) + 1;
    let context = if context == "liked" { core.liked_uri() } else { context };
    let single = matches!(kind(&context), "track" | "episode");
    if shuffle {
        let _ = core.player.send(Cmd::Shuffle(true));
    }
    // Straight to the player whenever it can do it alone: quicker, and works
    // even while the Web API is having a bad day.
    if position == 0 && (single || from.is_none()) {
        let _ = core.player.send(Cmd::PlayUri(context));
        return;
    }
    let mut body = if single { json!({"uris":[context]}) } else { json!({"context_uri":context}) };
    if let (false, Some(from)) = (single, &from) {
        body["offset"] = json!({"uri":from});
    }
    if position > 0 {
        body["position_ms"] = json!(position);
    }
    let mut result = start(&core, turn, &body).await;
    if matches!(result, Err(ApiError::Refused(400 | 403, _))) && let Some(from) = &from {
        // This list can't be opened from the middle; hand over the songs instead.
        let at = around.iter().position(|u| u == from).unwrap_or(0);
        let uris: Vec<_> = if around.is_empty() { vec![from.clone()] } else { around[at..].iter().take(500).cloned().collect() };
        result = start(&core, turn, &json!({"uris":uris,"position_ms":position})).await;
    }
    if let Err(error) = result && core.turn.load(Ordering::SeqCst) == turn {
        core.tell(News::DidntPlay);
        core.failed(error);
    }
}
async fn start(core: &Core, turn: u64, body: &Value) -> Result<(), ApiError> {
    for attempt in 0..2 {
        let device = device(core).await?;
        if core.turn.load(Ordering::SeqCst) != turn {
            return Ok(());
        }
        match core.api.call(Method::PUT, &format!("/me/player/play?device_id={device}"), Some(body.clone())).await {
            Err(ApiError::Refused(404, _)) if attempt == 0 => *lock(&core.device) = None,
            other => return other.map(|_| ()),
        }
    }
    Ok(())
}
/// Spotify's name for our own player, waking it if Spotify has lost sight of it.
async fn device(core: &Core) -> Result<String, ApiError> {
    if let Some(id) = lock(&core.device).clone() {
        return Ok(id);
    }
    let name = soloist::device_name();
    for attempt in 0..6 {
        let answer = core.api.get("/me/player/devices").await?;
        let found = answer["devices"].as_array().into_iter().flatten().find(|d| d["name"] == name.as_str()).and_then(|d| d["id"].as_str());
        if let Some(found) = found {
            *lock(&core.device) = Some(found.to_owned());
            return Ok(found.to_owned());
        }
        if attempt == 0 {
            let _ = core.player.send(Cmd::Activate);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(ApiError::Refused(404, "the player isn't connected yet".into()))
}

/// Shows what was on the page last time at once, then brings it up to date.
async fn load(core: Core, key: String) {
    let file = core.page_file(&key);
    let known: Content = if key.starts_with("search:") { Content::default() } else { store::load(&file) };
    let had = known.done;
    if had {
        core.tell(News::Page(key.clone(), known.clone()));
    }
    let result = match kind(&key) {
        _ if key == "home" => home(&core).await,
        _ if key == "library" => library(&core).await,
        _ if key.starts_with("search:") => search(&core, &key[7..]).await,
        "playlist" => songs(&core, &key, &known).await,
        "album" => album(&core, &key).await,
        "artist" => artist(&core, &key).await,
        _ if key == "liked" => songs(&core, &key, &known).await,
        _ => Ok(None),
    };
    match result {
        Ok(Some(content)) => {
            if content != known {
                store::save(&file, &content);
                core.tell(News::Page(key, content));
            }
        }
        Ok(None) => {}
        Err(ApiError::SignedOut) => core.tell(News::SignedOut),
        Err(error) if had => log::warn!("Kept the saved copy of a page: {error}"),
        Err(error) => {
            let why = match &error {
                ApiError::Refused(403 | 404, _) if kind(&key) == "playlist" => "Spotify only lets apps like this read playlists you own. You can still play it.".into(),
                other => other.to_string(),
            };
            core.tell(News::Page(key, Content { error: Some(why), done: true, ..Default::default() }));
        }
    }
}

fn cards(list: &Value) -> Vec<Card> {
    let mut seen = HashSet::new();
    list.as_array().into_iter().flatten().filter_map(Card::from_api).filter(|c| !c.name.is_empty() && seen.insert(c.uri.clone())).collect()
}
fn tracks(list: &Value) -> Vec<Track> {
    list.as_array().into_iter().flatten().filter_map(|t| Track::from_api(t, None)).collect()
}
fn shelves(list: Vec<(&str, Vec<Card>)>) -> Vec<(String, Vec<Card>)> {
    list.into_iter().filter(|(_, c)| !c.is_empty()).map(|(n, c)| (n.to_owned(), c)).collect()
}

async fn home(core: &Core) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let (recent, top, artists, albums) = tokio::join!(
        api.get("/me/player/recently-played?limit=50"),
        api.get("/me/top/tracks?time_range=short_term&limit=30"),
        api.get("/me/top/artists?time_range=medium_term&limit=20"),
        api.get("/me/albums?limit=30"),
    );
    // One missing shelf is fine. All of them missing is a failure.
    if let (Err(error), Err(_), Err(_), Err(_)) = (&recent, &top, &artists, &albums) {
        return Err(error.clone());
    }
    let (recent, top, artists, albums) = (recent.unwrap_or_default(), top.unwrap_or_default(), artists.unwrap_or_default(), albums.unwrap_or_default());
    let pick = |list: &Value, of: fn(&Value) -> Value| Value::Array(list["items"].as_array().into_iter().flatten().map(of).collect());
    Ok(Some(Content {
        tracks: tracks(&top["items"]),
        shelves: shelves(vec![
            ("Recently Played", cards(&pick(&recent, |i| i["track"]["album"].clone()))),
            ("Your Artists", cards(&artists["items"])),
            ("Saved Albums", cards(&pick(&albums, |i| i["album"].clone()))),
        ]),
        done: true,
        ..Default::default()
    }))
}
async fn library(core: &Core) -> Result<Option<Content>, ApiError> {
    let mut albums = Vec::new();
    let mut offset = 0;
    while offset < 1000 {
        let page = core.api.get(&format!("/me/albums?limit=50&offset={offset}")).await?;
        albums.extend(page["items"].as_array().into_iter().flatten().map(|i| i["album"].clone()));
        offset += 50;
        if !page["next"].is_string() { break; }
    }
    let artists = core.api.get("/me/following?type=artist&limit=50").await.unwrap_or_default();
    Ok(Some(Content {
        shelves: shelves(vec![("Albums", cards(&Value::Array(albums))), ("Artists", cards(&artists["artists"]["items"]))]),
        done: true,
        ..Default::default()
    }))
}
async fn search(core: &Core, words: &str) -> Result<Option<Content>, ApiError> {
    let path = |offset| format!("/search?q={}&type=track,album,artist,playlist&limit=10&offset={offset}", urlencoding::encode(words));
    let (first, second) = (path(0), path(10));
    let (first, second) = tokio::join!(core.api.get(&first), core.api.get(&second));
    let (first, second) = (first?, second.unwrap_or_default());
    let both = |what: &str| Value::Array([&first, &second].into_iter().flat_map(|r| r[what]["items"].as_array().cloned().unwrap_or_default()).collect());
    Ok(Some(Content {
        tracks: tracks(&both("tracks")),
        shelves: shelves(vec![("Artists", cards(&both("artists"))), ("Albums", cards(&both("albums"))), ("Playlists", cards(&both("playlists")))]),
        done: true,
        ..Default::default()
    }))
}
async fn album(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
    let value = core.api.get(&format!("/albums/{}", id(uri))).await?;
    let card = Card::from_api(&value).unwrap_or_default();
    let mut list: Vec<Value> = value["tracks"]["items"].as_array().cloned().unwrap_or_default();
    let mut more = value["tracks"]["next"].is_string();
    while more {
        let page = core.api.get(&format!("/albums/{}/tracks?limit=50&offset={}", id(uri), list.len())).await?;
        let items = page["items"].as_array().cloned().unwrap_or_default();
        more = page["next"].is_string() && !items.is_empty();
        list.extend(items);
    }
    let tracks = list.iter().filter_map(|t| Track::from_api(t, Some(&card))).collect();
    Ok(Some(Content { card, tracks, done: true, ..Default::default() }))
}
async fn artist(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let value = api.get(&format!("/artists/{}", id(uri))).await?;
    let card = Card::from_api(&value).unwrap_or_default();
    let popular = format!("/artists/{}/top-tracks", id(uri));
    let records = format!("/artists/{}/albums?include_groups=album,single&limit=10", id(uri));
    let (popular, records) = tokio::join!(api.get(&popular), api.get(&records));
    let mut songs = popular.map(|p| tracks(&p["tracks"])).unwrap_or_default();
    if songs.is_empty() {
        // Newer Spotify apps may not ask for top songs, but may search for them.
        let query = format!("artist:\"{}\"", card.name);
        let found = api.get(&format!("/search?q={}&type=track&limit=10", urlencoding::encode(&query))).await.unwrap_or_default();
        songs = tracks(&found["tracks"]["items"]);
        songs.retain(|t| t.artists.iter().any(|a| a.uri == uri));
    }
    let mut records = records.unwrap_or_default();
    let mut all = records["items"].as_array().cloned().unwrap_or_default();
    while records["next"].is_string() && all.len() < 60 {
        records = api.get(&format!("/artists/{}/albums?include_groups=album,single&limit=10&offset={}", id(uri), all.len())).await.unwrap_or_default();
        all.extend(records["items"].as_array().cloned().unwrap_or_default());
    }
    let (singles, albums): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| a["album_type"] == "single");
    Ok(Some(Content {
        card,
        tracks: songs,
        shelves: shelves(vec![("Albums", cards(&Value::Array(albums))), ("Singles and EPs", cards(&Value::Array(singles)))]),
        done: true,
        ..Default::default()
    }))
}

/// A playlist or Liked Songs: the first songs right away, the rest as they come.
async fn songs(core: &Core, key: &str, known: &Content) -> Result<Option<Content>, ApiError> {
    const PAGE: usize = 50;
    let liked = key == "liked";
    let base = if liked { "/me/tracks".to_owned() } else { format!("/playlists/{}/items", id(key)) };
    let read = |page: &Value| -> Vec<Track> {
        page["items"].as_array().into_iter().flatten()
            .filter_map(|i| Track::from_api(if i["item"].is_object() { &i["item"] } else { &i["track"] }, None)).collect()
    };
    let mut card = if liked {
        Card { uri: "liked".into(), name: "Liked Songs".into(), ..Default::default() }
    } else {
        Card::from_api(&core.api.get(&format!("/playlists/{}", id(key))).await?).unwrap_or_default()
    };
    if !liked && known.done && known.error.is_none() && !card.version.is_empty() && known.card.version == card.version {
        return Ok(None);
    }
    let first = core.api.get(&format!("{base}?limit={PAGE}&offset=0")).await?;
    let total = first["total"].as_u64().unwrap_or(0) as usize;
    let mut all = read(&first);
    card.count = total as u32;
    if liked && known.done && known.card.count == card.count && known.tracks.iter().take(all.len()).eq(all.iter()) {
        return Ok(None);
    }
    let live = !known.done;
    let done = total <= PAGE;
    if live {
        core.tell(News::Page(key.to_owned(), Content { card: card.clone(), tracks: all.clone(), done, ..Default::default() }));
    }
    let base = &base;
    let mut pages = stream::iter((PAGE..total).step_by(PAGE)).map(|offset| async move { core.api.get(&format!("{base}?limit={PAGE}&offset={offset}")).await }).buffered(3);
    while let Some(page) = pages.next().await {
        let more = match page {
            Ok(page) => read(&page),
            // Keep the songs that did arrive.
            Err(error) if live => {
                core.failed(error);
                core.tell(News::More(key.to_owned(), vec![], true));
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if live {
            core.tell(News::More(key.to_owned(), more.clone(), false));
        }
        all.extend(more);
    }
    let content = Content { card, tracks: all, done: true, ..Default::default() };
    if live && !done {
        core.tell(News::More(key.to_owned(), vec![], true));
        store::save(&core.page_file(key), &content);
        return Ok(None);
    }
    Ok(Some(content))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A pretend Spotify. `answer` gets the request line, the body and how often that path was asked for.
    async fn pretend(answer: impl Fn(&str, &str, usize) -> (u16, Value) + Send + Sync + 'static) -> (Core, std_mpsc::Receiver<News>, Arc<Mutex<Vec<String>>>, mpsc::UnboundedReceiver<Cmd>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = Spotify::at(&format!("http://{}", listener.local_addr().unwrap()));
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let (answer, log) = (Arc::new(answer), seen.clone());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (answer, log) = (answer.clone(), log.clone());
                tokio::spawn(async move {
                    let mut text = String::new();
                    let mut buffer = [0; 65536];
                    loop {
                        let n = stream.read(&mut buffer).await.unwrap_or(0);
                        text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                        let length = text.to_lowercase().split("content-length: ").nth(1).and_then(|t| t.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                        if n == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, b)| b.len() >= length) { break; }
                    }
                    let (head, body) = text.split_once("\r\n\r\n").unwrap_or_default();
                    let line = head.lines().next().unwrap_or_default().trim_end_matches(" HTTP/1.1").to_owned();
                    let times = { let mut log = lock(&log); log.push(format!("{line} {body}")); log.iter().filter(|l| l.starts_with(&format!("{line} "))).count() };
                    let (code, value) = answer(&line, body, times);
                    let value = value.to_string();
                    let _ = stream.write_all(format!("HTTP/1.1 {code} X\r\nRetry-After: 1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{value}", value.len()).as_bytes()).await;
                });
            }
        });
        api.resume("id", "refresh".into()).await;
        let root = std::env::temp_dir().join(format!("ghostly-core-{:016x}", rand::random::<u64>()));
        let dirs = Dirs { config: root.join("config"), state: root.join("state"), cache: root.join("cache") };
        for dir in [&dirs.config, &dirs.state, &dirs.cache.join("pages")] { std::fs::create_dir_all(dir).unwrap(); }
        let (news, heard) = std_mpsc::channel();
        let (player, cmds) = mpsc::unbounded_channel();
        let core = Arc::new(Shared {
            api, dirs, news, wake: Box::new(|| {}), player, account: Mutex::new(Account { id: "me".into(), name: "me".into(), premium: true }),
            device: Default::default(), state: Default::default(), last: Default::default(), turn: Default::default(),
        });
        (core, heard, seen, cmds)
    }
    fn token() -> (u16, Value) {
        (200, json!({"access_token":"a","expires_in":3600}))
    }
    fn song(n: usize) -> Value {
        json!({"uri":format!("spotify:track:{n}"),"name":format!("Song {n}"),"duration_ms":1000,"artists":[],"album":{"name":"A","uri":"spotify:album:a","images":[]}})
    }
    fn done(core: &Core) {
        std::fs::remove_dir_all(core.dirs.config.parent().unwrap()).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn long_playlists_arrive_whole_and_in_order_even_when_spotify_stumbles() {
        let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (200, json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v1","images":[]})),
            l if l.contains("offset=50") && times == 1 => (429, json!({})),
            l if l.contains("offset=100") && times == 1 => (502, json!({})),
            l if l.contains("offset=0") && times == 1 => (401, json!({})),
            l => {
                let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
                let items: Vec<_> = (offset..(offset + 50).min(130)).map(|n| json!({"item":song(n)})).collect();
                (200, json!({"items":items,"total":130}))
            }
        }).await;
        load(core.clone(), "spotify:playlist:p".into()).await;
        let mut names = vec![];
        let mut finished = false;
        for news in heard.try_iter() {
            match news {
                News::Page(_, page) => names = page.tracks,
                News::More(_, more, end) => { names.extend(more); finished |= end; }
                _ => {}
            }
        }
        assert!(finished);
        assert_eq!(names.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), (0..130).map(|n| format!("Song {n}")).collect::<Vec<_>>());
        // Unchanged, so the second visit shows the saved copy and reads no songs.
        let before = lock(&seen).len();
        load(core.clone(), "spotify:playlist:p".into()).await;
        assert_eq!(lock(&seen).len(), before + 1);
        assert!(matches!(heard.try_iter().next(), Some(News::Page(_, page)) if page.tracks.len() == 130));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_that_wont_open_in_the_middle_is_played_song_by_song() {
        let (core, heard, seen, _cmds) = pretend(|line, body, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (200, json!({"devices":[{"id":"d","name":soloist::device_name()}]})),
            _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
            _ => (204, Value::Null),
        }).await;
        let around = ["a", "b", "c"].map(|n| format!("spotify:track:{n}")).to_vec();
        play(core.clone(), "liked".into(), Some("spotify:track:b".into()), false, around, 0).await;
        let last = lock(&seen).last().unwrap().clone();
        assert!(last.starts_with("PUT /me/player/play?device_id=d ") && last.contains(r#""uris":["spotify:track:b","spotify:track:c"]"#), "{last}");
        assert!(heard.try_iter().next().is_none());
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_player_is_reported_and_an_outage_isnt_hammered() {
        let (core, heard, seen, mut cmds) = pretend(|line, _, _| if line == "POST /token" { token() } else { (200, json!({"devices":[]})) }).await;
        play(core.clone(), "spotify:album:a".into(), Some("spotify:track:b".into()), false, vec![], 0).await;
        assert!(matches!(cmds.try_recv(), Ok(Cmd::Activate)));
        assert!(matches!(heard.try_iter().next(), Some(News::DidntPlay)));
        assert!(lock(&seen).len() < 10);
        done(&core);

        let (core, _heard, seen, _cmds) = pretend(|_, _, _| (503, json!({}))).await;
        for _ in 0..200 { assert_eq!(core.api.get("/me").await, Err(ApiError::Offline)); }
        assert_eq!(lock(&seen).len(), 1);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_account_goes_back_to_the_sign_in_page_with_the_reason() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| if line == "POST /token" { token() } else { (403, json!({"error":{"message":"not registered"}})) }).await;
        *lock(&core.account) = Account::default();
        signed_in(core.clone()).await;
        let news: Vec<_> = heard.try_iter().collect();
        assert!(matches!(&news[..], [News::SignInFailed(why), News::SignedOut] if why.contains("not registered")));
        done(&core);
    }
}
