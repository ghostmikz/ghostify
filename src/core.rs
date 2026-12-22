//! Everything that waits on the network or the player, away from the window.
//! The window sends an [`Ask`] and hears back through [`News`]; it never waits.
use crate::{history::History, lyrics::{self, Lyrics}, model::*, soloist::{self, Cmd, Event, Status}, spectrum::{self, Tap}, spotify::{ApiError, Spotify}, store::{self, Dirs, Settings}, tray};
use futures_util::{StreamExt, stream};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet, VecDeque}, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc as std_mpsc}, time::{Duration, Instant}};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Debug)]
pub enum Ask {
    SignIn(String),
    SignOut,
    Player(Cmd),
    /// Puts songs in Ghostly's own queue: first in line, or last.
    Queue { tracks: Vec<Track>, first: bool },
    /// The queue as rearranged by hand.
    SetQueue(Vec<Track>),
    Sleep(Option<Sleep>),
    Devices,
    /// Opens Spotify's own app and plays through it.
    Backup,
    /// Plays on another device. None comes back to this computer.
    UseDevice(Option<Device>),
    /// Plays a playlist, album, artist, Liked Songs or a lone song.
    Play { context: String, from: Option<String>, shuffle: bool, around: Vec<String> },
    Load(String),
    Like(Vec<String>, bool),
    CheckLiked(String),
    AddToPlaylist { playlist: Card, uris: Vec<String> },
    RemoveFromPlaylist { playlist: String, uris: Vec<String> },
    NewPlaylist { name: String, uris: Vec<String> },
    RenamePlaylist { uri: String, name: String },
    /// Moves songs within a playlist: runs of (first, how many, put before), done in order.
    /// `version` is the playlist the places were counted in.
    MoveInPlaylist { playlist: String, version: String, moves: Vec<Move> },
    /// Spotify has no real delete: this takes the playlist out of the library.
    DropPlaylist(String),
    Lyrics(Track),
    Settings(Settings),
    Quit,
}
pub type Move = (usize, usize, usize);
/// The moves that bring the songs at `picked` together in front of place `to`.
pub fn moves(picked: &[usize], to: usize) -> Vec<Move> {
    let mut runs: Vec<(usize, usize)> = vec![];
    for &at in picked {
        match runs.last_mut() {
            // A run that reaches across `to` is two: one goes down, one goes up.
            Some((first, many)) if *first + *many == at && at != to => *many += 1,
            _ => runs.push((at, 1)),
        }
    }
    let (above, below): (Vec<_>, Vec<_>) = runs.into_iter().partition(|(first, _)| *first < to);
    let mut all = vec![];
    // Outwards from `to`, so no move shifts the songs of a later one.
    let mut before = to;
    for (first, many) in above.into_iter().rev() {
        if first + many != before { all.push((first, many, before)); }
        before -= many;
    }
    let mut before = to;
    for (first, many) in below {
        if first != before { all.push((first, many, before)); }
        before += many;
    }
    all
}
pub fn apply<T>(list: &mut [T], moves: &[Move]) {
    for &(first, many, before) in moves {
        if first + many > list.len() || before > list.len() { return; }
        if before > first { list[first..before].rotate_left(many); } else { list[before..first + many].rotate_right(many); }
    }
}

/// What plays once the list runs out.
#[derive(Default)]
struct After {
    /// The song this was decided for.
    song: String,
    next: Option<String>,
    /// The listener stepped in, so nothing starts by itself.
    off: bool,
}

#[derive(Clone, Debug)]
pub enum News {
    Account(Account),
    SignedOut,
    SignInFailed(String),
    Player(Event),
    Playlists(Vec<Card>),
    /// Songs were added to this playlist, so what's known of it is old.
    Added(String),
    Queue(Vec<Track>),
    /// The sleep timer finished, or was called off.
    Slept,
    Devices(Vec<Device>),
    Quit,
    /// The tray icon can't be seen any more.
    TrayLost,
    /// Where the music plays now. None is this computer.
    Route(Option<Device>),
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
    /// On the Replay page: how many songs were played here in all.
    pub plays: usize,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Last {
    track: Option<Track>,
    context: String,
    position_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    At(Instant),
    EndOfSong,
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
    /// Songs picked by hand. Soloist can only add to the end of its queue, so
    /// Ghostly keeps its own and hands over one song at a time.
    queue: Mutex<Vec<Track>>,
    /// The song during which one was last handed over.
    fed: Mutex<String>,
    sleep: Mutex<Option<Sleep>>,
    route: Mutex<Option<Device>>,
    routed: Mutex<Instant>,
    /// When `state` was true.
    seen: Mutex<Instant>,
    history: Mutex<History>,
    /// Go on with similar songs when the list runs out.
    keep: AtomicBool,
    /// What the player here still has lined up, once it has said so.
    ahead: Mutex<Option<Vec<Track>>>,
    after: Mutex<After>,
    /// The songs heard lately, so that keeping on doesn't mean repeating.
    heard: Mutex<VecDeque<String>>,
    /// How the player here is doing.
    status: Mutex<Status>,
    /// The newest reading of each page. Older ones that are still going keep quiet.
    loads: Mutex<HashMap<String, u64>>,
}
type Core = Arc<Shared>;

pub struct Handle {
    pub ask: mpsc::UnboundedSender<Ask>,
    pub news: std_mpsc::Receiver<News>,
    pub tap: Arc<Tap>,
    pub tray: Arc<tray::Flags>,
    runtime: Option<tokio::runtime::Runtime>,
    main: Option<tokio::task::JoinHandle<()>>,
}
impl Handle {
    pub fn start(dirs: Dirs, settings: Settings, wake: impl Fn() + Send + Sync + Clone + 'static) -> anyhow::Result<Self> {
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
        let played = History::load(&dirs.state.join("history.jsonl"));
        let core: Core = Arc::new(Shared {
            last: Mutex::new(store::load(&dirs.state.join("last.json"))),
            account: Mutex::new(store::load(&dirs.cache.join("account.json"))),
            api, dirs, news: news_tx, wake: Box::new(wake.clone()), player,
            device: Default::default(), state: Default::default(), turn: Default::default(), queue: Default::default(), fed: Default::default(), sleep: Default::default(), route: Default::default(), routed: Mutex::new(Instant::now()), seen: Mutex::new(Instant::now()), history: Mutex::new(played), keep: AtomicBool::new(settings.keep_playing), ahead: Default::default(), after: Default::default(), heard: Default::default(), status: Mutex::new(Status::Starting), loads: Default::default(),
        });
        let (now, now_rx) = watch::channel(Playback::default());
        let flags = Arc::new(tray::Flags::default());
        flags.wanted.store(settings.tray, Ordering::Relaxed);
        runtime.spawn(tray::run(flags.clone(), now_rx.clone(), ask.clone(), core.news.clone(), wake.clone()));
        let light_wake = wake.clone();
        crate::mpris::start(now_rx, ask.clone(), core.news.clone(), wake);
        runtime.spawn(spectrum::listen(tap.clone()));
        runtime.spawn(crate::scheme::follow(light_wake));
        let main = runtime.spawn(main(core, settings, asks, events, now, tap.clone(), supervisor));
        Ok(Self { ask, news, tap, tray: flags, runtime: Some(runtime), main: Some(main) })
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
    /// Starts a new reading of a page, which makes any older one stop.
    fn begin(&self, key: &str) -> u64 {
        let mut loads = lock(&self.loads);
        let turn = loads.entry(key.to_owned()).or_default();
        *turn += 1;
        *turn
    }
    fn newest(&self, key: &str, turn: u64) -> bool {
        lock(&self.loads).get(key) == Some(&turn)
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
    let mut clock = tokio::time::interval(Duration::from_millis(500));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let (far, mut far_states) = mpsc::unbounded_channel::<Playback>();
    let mut looked = Instant::now();
    let (relayed, to_relay) = mpsc::unbounded_channel();
    tokio::spawn(relay(core.clone(), to_relay, far.clone()));
    let mut likes: Option<tokio::task::JoinHandle<()>> = None;
    loop {
        tokio::select! {
            _ = clock.tick() => {
                watch_the_clock(&core);
                if lock(&core.route).is_some() && looked.elapsed() > Duration::from_secs(4) {
                    looked = Instant::now();
                    tokio::spawn(look(core.clone(), far.clone()));
                }
            }
            state = far_states.recv() => if let Some(state) = state && lock(&core.route).is_some() {
                notice(&core, &state, &now, &mut saved);
                core.tell(News::Player(Event::State(state)));
            },
            event = events.recv() => {
                let Some(event) = event else { break };
                match &event {
                    Event::Pid(pid) => {
                        tap.pid.store(pid.unwrap_or(0), Ordering::Relaxed);
                        if pid.is_none() {
                            *lock(&core.device) = None;
                            *lock(&core.ahead) = None;
                            let mut status = lock(&core.status);
                            if *status == Status::Ready { *status = Status::Restarting; }
                            drop(status);
                            // Music on another device doesn't mind.
                            if lock(&core.route).is_none() {
                                mark_place(&core);
                                *lock(&core.after) = After::default();
                                let was = std::mem::take(&mut *lock(&core.state));
                                resume |= was.playing;
                                let _ = now.send(Playback::default());
                            }
                        }
                    }
                    Event::Status(status) => {
                        *lock(&core.status) = status.clone();
                        if *status == Status::Ready && std::mem::take(&mut resume) && lock(&core.route).is_none() {
                            log::info!("Picking up where the music stopped");
                            tokio::spawn(carry_on(core.clone()));
                        }
                    }
                    Event::State(state) => {
                        if lock(&core.route).is_some() {
                            // Another device has the music, unless it was just called back here.
                            // Its last words from before the move don't count.
                            if !(state.active && state.playing) || lock(&core.routed).elapsed() < Duration::from_secs(4) { continue; }
                            back_here(&core);
                        }
                        notice(&core, state, &now, &mut saved);
                    }
                    Event::Queue(list) => {
                        *lock(&core.ahead) = Some(list.clone());
                        if lock(&core.route).is_some() { continue; }
                    }
                    _ => {}
                }
                core.tell(News::Player(event));
            }
            ask = asks.recv() => {
                let Some(ask) = ask else { break };
                let core = core.clone();
                match &ask {
                    Ask::Player(Cmd::Play) => *lock(&core.after) = After::default(),
                    Ask::Player(Cmd::Pause | Cmd::Next | Cmd::Previous) | Ask::Play { .. } | Ask::UseDevice(_) | Ask::SignOut => hands_off(&core),
                    _ => {}
                }
                // Whatever the listener wants now goes before picking up the old song.
                if matches!(ask, Ask::Player(Cmd::Play | Cmd::Pause) | Ask::Play { .. } | Ask::UseDevice(_) | Ask::SignOut) { resume = false; }
                let far_away = lock(&core.route).is_some();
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
                    // Nothing is loaded yet, so this only says where to start.
                    Ask::Player(Cmd::Seek(ms)) if !far_away && lock(&core.state).track.is_none() => lock(&core.last).position_ms = ms,
                    // A song handed over now would be lost.
                    Ask::Player(Cmd::Next) if !far_away && *lock(&core.status) != Status::Ready => { let _ = core.player.send(Cmd::Retry); }
                    Ask::Player(Cmd::Next) => { let relayed = relayed.clone(); tokio::spawn(async move {
                        // Our own queue goes first, so the next song is handed over before the skip.
                        if feed(&core).await { tokio::time::sleep(Duration::from_millis(250)).await; }
                        else if let Some(track) = last_song(&core) {
                            let turn = core.turn.fetch_add(1, Ordering::SeqCst) + 1;
                            let found = tokio::time::timeout(Duration::from_secs(8), more_like(&core, &track)).await;
                            // Something else was picked in the meantime.
                            if core.turn.load(Ordering::SeqCst) != turn { return; }
                            if let Ok(Some(next)) = found { return command(&core, Cmd::PlayUri(next)).await; }
                        }
                        if far_away { let _ = relayed.send(Cmd::Next); } else { command(&core, Cmd::Next).await; }
                    }); }
                    Ask::Player(cmd) => {
                        // In order, straight away, unless another device has to be told over the internet.
                        let ours = !far_away || matches!(cmd, Cmd::SetKey(_) | Cmd::Configure(_) | Cmd::Retry | Cmd::Quit);
                        let _ = if ours { &core.player } else { &relayed }.send(cmd);
                    }
                    Ask::Play { context, from, shuffle, around } => { tokio::spawn(play(core, context, from, shuffle, around, 0)); }
                    Ask::Load(key) => { tokio::spawn(load(core, key)); }
                    Ask::Like(uris, on) => {
                        // One after the other, so the last press is the one that stays.
                        let before = likes.take();
                        likes = Some(tokio::spawn(async move {
                            if let Some(before) = before { let _ = before.await; }
                            like(core, uris, on).await;
                        }));
                    }
                    Ask::CheckLiked(uri) => { tokio::spawn(async move {
                        if let Ok(answer) = core.api.get(&format!("/me/library/contains?uris={uri}")).await {
                            core.tell(News::Liked(uri, answer[0] == true));
                        }
                    }); }
                    Ask::AddToPlaylist { playlist, uris } => { tokio::spawn(async move {
                        match edit(&core, Method::POST, &playlist.uri, &uris).await {
                            Ok(()) => {
                                core.tell(News::Toast(format!("Added to {}", playlist.name)));
                                core.tell(News::Added(playlist.uri));
                                playlists(core).await;
                            }
                            Err(error) => core.failed(error),
                        }
                    }); }
                    Ask::RemoveFromPlaylist { playlist, uris } => { tokio::spawn(async move {
                        let result = edit(&core, Method::DELETE, &playlist, &uris).await;
                        let worked = result.is_ok();
                        if worked { forget(&core, &playlist, &uris); }
                        if let Err(error) = result { core.failed(error); }
                        else { core.tell(News::Toast(if uris.len() == 1 { "Song removed".into() } else { format!("{} songs removed", uris.len()) })); }
                        // Either way the page should show what Spotify has now.
                        load(core.clone(), playlist).await;
                        if worked { playlists(core).await; }
                    }); }
                    Ask::MoveInPlaylist { playlist, version, moves } => { tokio::spawn(shift(core, playlist, version, moves)); }
                    Ask::NewPlaylist { name, uris } => { tokio::spawn(async move {
                        let made = core.api.call(Method::POST, "/me/playlists", Some(json!({"name":name,"public":false}))).await;
                        let result = match made {
                            Ok(made) if !uris.is_empty() => edit(&core, Method::POST, made["uri"].as_str().unwrap_or_default(), &uris).await,
                            other => other.map(|_| ()),
                        };
                        match result {
                            Ok(()) => core.tell(News::Toast(format!("Created {name}"))),
                            Err(error) => core.failed(error),
                        }
                        playlists(core).await;
                    }); }
                    Ask::RenamePlaylist { uri, name } => { tokio::spawn(async move {
                        if let Err(error) = core.api.call(Method::PUT, &format!("/playlists/{}", id(&uri)), Some(json!({"name":name}))).await { core.failed(error); }
                        playlists(core.clone()).await;
                        load(core, uri).await;
                    }); }
                    Ask::DropPlaylist(uri) => { tokio::spawn(async move {
                        if let Err(error) = core.api.call(Method::DELETE, &format!("/me/library?uris={uri}"), None).await { core.failed(error); }
                        playlists(core).await;
                    }); }
                    Ask::Queue { tracks, first } => {
                        let mut queue = lock(&core.queue);
                        if first { for track in tracks.into_iter().rev() { queue.insert(0, track); } } else { queue.extend(tracks); }
                        core.tell(News::Queue(queue.clone()));
                    }
                    Ask::SetQueue(tracks) => {
                        *lock(&core.queue) = tracks.clone();
                        core.tell(News::Queue(tracks));
                    }
                    Ask::Sleep(sleep) => *lock(&core.sleep) = sleep,
                    Ask::Devices => { tokio::spawn(async move {
                        match core.api.get("/me/player/devices").await {
                            Ok(answer) => {
                                let ours = soloist::device_name();
                                core.tell(News::Devices(answer["devices"].as_array().into_iter().flatten().filter_map(Device::from_api).filter(|d| d.name != ours).collect()));
                            }
                            Err(error) => core.failed(error),
                        }
                    }); }
                    Ask::Backup => { tokio::spawn(backup(core)); }
                    Ask::UseDevice(to) => { tokio::spawn(move_to(core, to)); }
                    Ask::Lyrics(track) => { tokio::spawn(async move {
                        let result = lyrics::fetch(&core.api.http, &core.dirs.cache.join("lyrics"), &track).await;
                        core.tell(News::Lyrics(track.uri, result.map_err(|_| "Couldn't reach the lyrics library.".to_owned())));
                    }); }
                    Ask::Settings(new) => {
                        core.keep.store(new.keep_playing, Ordering::Relaxed);
                        if player_prefs(&new) != player_prefs(&settings) { let _ = core.player.send(Cmd::Configure(player_prefs(&new))); }
                        store::save(&core.dirs.config.join("settings.json"), &new);
                        settings = new;
                    }
                }
            }
        }
    }
    mark_place(&core);
    store::save(&core.dirs.state.join("last.json"), &*lock(&core.last));
    let _ = core.player.send(Cmd::Quit);
    let _ = player.await;
}

/// Where the song is by now. Reports come up to 20 seconds apart.
fn by_now(core: &Core, state: &Playback) -> u64 {
    state.position_ms + if state.playing { lock(&core.seen).elapsed().as_millis() as u64 } else { 0 }
}
/// Notes how far the song got, to pick it up from there.
fn mark_place(core: &Core) {
    let state = lock(&core.state).clone();
    let Some(track) = &state.track else { return };
    let mut last = lock(&core.last);
    if last.track.as_ref().is_some_and(|t| t.uri == track.uri) {
        let at = by_now(core, &state);
        last.position_ms = if track.duration_ms > 0 { at.min(track.duration_ms) } else { at };
    }
}
/// The music is on this computer again.
fn back_here(core: &Core) {
    *lock(&core.route) = None;
    core.tell(News::Route(None));
    let ahead = lock(&core.ahead).clone().unwrap_or_default();
    core.tell(News::Player(Event::Queue(ahead)));
}

/// Takes in what's playing: for the media keys, for next time, for the queue.
fn notice(core: &Core, state: &Playback, now: &watch::Sender<Playback>, saved: &mut Instant) {
    let before = std::mem::replace(&mut *lock(&core.state), state.clone());
    let ran_out = before.track.as_ref().is_some_and(|t| t.duration_ms > 0 && by_now(core, &before) + 1_500 >= t.duration_ms);
    *lock(&core.seen) = Instant::now();
    let _ = now.send(state.clone());
    let Some(track) = &state.track else { return };
    let changed = before.track.as_ref().map(|t| &t.uri) != Some(&track.uri);
    let mut last = lock(&core.last);
    let new = Last { track: Some(track.clone()), context: state.context.clone(), position_ms: state.position_ms };
    let moved = *last != new;
    *last = new;
    if moved && (changed || !state.playing || saved.elapsed() > Duration::from_secs(30)) {
        *saved = Instant::now();
        store::save(&core.dirs.state.join("last.json"), &*last);
    }
    drop(last);
    // The same song can come twice in a row.
    if changed || ran_out && state.position_ms < 5_000 { lock(&core.fed).clear(); }
    if changed {
        let mut heard = lock(&core.heard);
        heard.push_back(track.uri.clone());
        if heard.len() > 100 { heard.pop_front(); }
        drop(heard);
        // Skipping or picking a song isn't the end of one.
        let by_hand = { let after = lock(&core.after); after.off && before.track.as_ref().is_some_and(|t| t.uri == after.song) };
        if before.track.is_some() && !by_hand && *lock(&core.sleep) == Some(Sleep::EndOfSong) {
            good_night(core.clone());
        }
    }
    lock(&core.history).see(state, &core.dirs.state.join("history.jsonl"));
}
/// Twice a second: hands over the next queued song near the end of this one, and minds the sleep timer.
fn watch_the_clock(core: &Core) {
    let state = lock(&core.state).clone();
    keep_going(core, &state);
    let Some(track) = &state.track else { return };
    let at = by_now(core, &state);
    let left = track.duration_ms.saturating_sub(at);
    if state.playing && state.repeat != Repeat::Track && left < 12_000 && *lock(&core.fed) != track.uri && !lock(&core.queue).is_empty() {
        *lock(&core.fed) = track.uri.clone();
        let core = core.clone();
        tokio::spawn(async move { feed(&core).await });
    }
    let sleep = *lock(&core.sleep);
    if matches!(sleep, Some(Sleep::At(at)) if Instant::now() >= at) || sleep == Some(Sleep::EndOfSong) && state.playing && track.duration_ms > 0 && left < 700 {
        good_night(core.clone());
    }
}
/// The song playing, when nothing comes after it and the music should go on anyway.
fn last_song(core: &Core) -> Option<Track> {
    let state = lock(&core.state);
    let last = core.keep.load(Ordering::Relaxed) && state.repeat == Repeat::Off && lock(&core.ahead).as_ref().is_some_and(Vec::is_empty)
        && lock(&core.route).is_none() && lock(&core.queue).is_empty() && *lock(&core.sleep) != Some(Sleep::EndOfSong);
    state.track.clone().filter(|t| last && kind(&t.uri) == "track")
}
/// The listener pressed something, so the end of this song isn't ours to fill.
fn hands_off(core: &Core) {
    let song = lock(&core.state).track.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
    *lock(&core.after) = After { song, next: None, off: true };
}
/// Finds a song while the last one is ending, and starts it once that is over.
/// Played on its own like this, Spotify follows it with similar songs.
fn keep_going(core: &Core, state: &Playback) {
    let at = by_now(core, state);
    let last = last_song(core);
    let mut after = lock(&core.after);
    if let Some(next) = after.next.clone() {
        let over = match &state.track {
            None => true,
            // Some lists go back to their first song and wait there.
            Some(t) if t.uri != after.song => !state.playing,
            Some(t) if state.playing => at >= t.duration_ms + 700,
            Some(t) => at + 2_500 >= t.duration_ms || at < 1_000,
        };
        let moved_on = state.playing && state.track.as_ref().is_some_and(|t| t.uri != after.song);
        let unwanted = state.track.as_ref().is_some_and(|t| t.uri == after.song) && last.is_none();
        if moved_on || unwanted {
            *after = After::default();
        } else if over {
            *after = After { song: std::mem::take(&mut after.song), next: None, off: true };
            let core = core.clone();
            tokio::spawn(async move { command(&core, Cmd::PlayUri(next)).await });
        }
        return;
    }
    let Some(track) = last.filter(|_| state.playing) else { return };
    let left = track.duration_ms.saturating_sub(at);
    if after.song == track.uri {
        // Started over, or wound back.
        if after.off && left > 20_000 { *after = After::default(); }
        return;
    }
    if left < 12_000 {
        *after = After { song: track.uri.clone(), next: None, off: false };
        let core = core.clone();
        tokio::spawn(async move {
            let Ok(Some(next)) = tokio::time::timeout(Duration::from_secs(20), more_like(&core, &track)).await else { return };
            let mut after = lock(&core.after);
            if after.song == track.uri && !after.off { after.next = Some(next); }
        });
    }
}
/// A song to go on with: one of the artist's best known, or else one of the listener's favourites.
async fn more_like(core: &Core, track: &Track) -> Option<String> {
    use rand::seq::IndexedRandom;
    let fresh = |songs: Vec<Track>| {
        let heard = lock(&core.heard);
        let left: Vec<String> = songs.into_iter().filter(|t| t.uri != track.uri && t.name != track.name && !heard.contains(&t.uri)).map(|t| t.uri).take(12).collect();
        left.choose(&mut rand::rng()).cloned()
    };
    if let Some(artist) = track.artists.first() && let Some(song) = fresh(popular(core, &artist.uri, &artist.name).await) {
        return Some(song);
    }
    let mine = core.api.get("/me/top/tracks?limit=50").await.ok()?;
    fresh(tracks(&mine["items"]))
}
/// Gives the player the first song of our queue. False when there is none.
async fn feed(core: &Core) -> bool {
    let Some(track) = ({
        let mut queue = lock(&core.queue);
        (!queue.is_empty()).then(|| queue.remove(0))
    }) else { return false };
    command(core, Cmd::Enqueue(track.uri)).await;
    core.tell(News::Queue(lock(&core.queue).clone()));
    true
}
/// Fades the music out, pauses, and puts the volume back for the morning.
fn good_night(core: Core) {
    hands_off(&core);
    let sleep = lock(&core.sleep).take();
    core.tell(News::Slept);
    tokio::spawn(async move {
        let state = lock(&core.state).clone();
        if !state.playing { return; }
        let fade = matches!(sleep, Some(Sleep::At(_))) && lock(&core.route).is_none();
        if fade {
            for step in (0..10).rev() {
                command(&core, Cmd::Volume((state.volume as u32 * step / 10) as u8)).await;
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }
        command(&core, Cmd::Pause).await;
        if fade {
            tokio::time::sleep(Duration::from_millis(500)).await;
            command(&core, Cmd::Volume(state.volume)).await;
        }
    });
}
/// Sends a command to whichever device has the music.
async fn command(core: &Core, cmd: Cmd) {
    let Some(device) = lock(&core.route).clone() else {
        let _ = core.player.send(cmd);
        return;
    };
    let to = |path: &str, more: String| format!("/me/player/{path}?device_id={}{more}", device.id);
    let (method, path, body) = match cmd {
        Cmd::Play => (Method::PUT, to("play", String::new()), None),
        Cmd::Pause => (Method::PUT, to("pause", String::new()), None),
        Cmd::Next => (Method::POST, to("next", String::new()), None),
        Cmd::Previous => (Method::POST, to("previous", String::new()), None),
        Cmd::Seek(ms) => (Method::PUT, to("seek", format!("&position_ms={ms}")), None),
        Cmd::Volume(v) => (Method::PUT, to("volume", format!("&volume_percent={v}")), None),
        Cmd::Shuffle(on) => (Method::PUT, to("shuffle", format!("&state={on}")), None),
        Cmd::Repeat(mode) => (Method::PUT, to("repeat", format!("&state={}", match mode { Repeat::Off => "off", Repeat::Context => "context", Repeat::Track => "track" })), None),
        Cmd::Enqueue(uri) => (Method::POST, to("queue", format!("&uri={uri}")), None),
        Cmd::PlayUri(uri) => (Method::PUT, to("play", String::new()), Some(if matches!(kind(&uri), "track" | "episode") { json!({"uris":[uri]}) } else { json!({"context_uri":uri}) })),
        other => {
            let _ = core.player.send(other);
            return;
        }
    };
    if let Err(error) = core.api.call(method, &path, body).await {
        core.failed(error);
    }
}
/// Passes what was pressed on to the other device, in order. Of a dragged volume
/// or position only the latest is sent, since Spotify counts requests.
async fn relay(core: Core, mut cmds: mpsc::UnboundedReceiver<Cmd>, states: mpsc::UnboundedSender<Playback>) {
    let mut waiting = VecDeque::new();
    let mut told = false;
    loop {
        if waiting.is_empty() {
            let next = tokio::time::timeout(if told { Duration::from_millis(500) } else { Duration::MAX }, cmds.recv()).await;
            match next {
                Ok(Some(cmd)) => waiting.push_back(cmd),
                Ok(None) => return,
                Err(_) => {
                    // Shows what came of it without waiting for the next regular look.
                    told = false;
                    tokio::spawn(look(core.clone(), states.clone()));
                    continue;
                }
            }
        }
        while let Ok(cmd) = cmds.try_recv() {
            if matches!((waiting.back(), &cmd), (Some(Cmd::Volume(_)), Cmd::Volume(_)) | (Some(Cmd::Seek(_)), Cmd::Seek(_))) { waiting.pop_back(); }
            waiting.push_back(cmd);
        }
        if let Some(cmd) = waiting.pop_front() { command(&core, cmd).await; }
        told = true;
    }
}
/// Asks Spotify what the other device is doing.
async fn look(core: Core, states: mpsc::UnboundedSender<Playback>) {
    let Ok(answer) = core.api.get("/me/player").await else { return };
    let Some(device) = Device::from_api(&answer["device"]) else { return };
    let Some(known) = lock(&core.route).clone() else { return };
    // Right after a move Spotify still names the device from before.
    if known.id != device.id && lock(&core.routed).elapsed() < Duration::from_secs(4) { return; }
    if device.name == soloist::device_name() { return back_here(&core); }
    if known.id != device.id {
        *lock(&core.route) = Some(device.clone());
        core.tell(News::Route(Some(device)));
    }
    let _ = states.send(Playback::from_api(&answer));
}
async fn backup(core: Core) {
    let list = async || core.api.get("/me/player/devices").await.map(|a| a["devices"].as_array().into_iter().flatten().filter_map(Device::from_api).collect::<Vec<_>>());
    let before = list().await.unwrap_or_default();
    let here = crate::backup::this_computer();
    let there = |found: &[Device], new: bool| found.iter().find(|d| d.name == here).or_else(|| found.iter().find(|d| new && d.kind == "Computer" && d.name != soloist::device_name() && !before.contains(d))).cloned();
    let mut device = there(&before, false);
    if device.is_none() {
        if let Err(error) = crate::backup::open() { return core.tell(News::Toast(error.to_string())); }
        core.tell(News::Toast("Opening Spotify's app".into()));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            device = list().await.ok().and_then(|found| there(&found, true));
            if device.is_some() { break; }
        }
    }
    match device {
        Some(device) => move_to(core, Some(device)).await,
        None => core.tell(News::Toast("Spotify's app didn't show up. Is it signed in to the same account?".into())),
    }
}
async fn move_to(core: Core, to: Option<Device>) {
    let playing = lock(&core.state).playing;
    *lock(&core.routed) = Instant::now();
    let result = async {
        let id = match &to {
            Some(there) => there.id.clone(),
            None => {
                let _ = core.player.send(Cmd::Activate);
                ours(&core).await?
            }
        };
        core.api.call(Method::PUT, "/me/player", Some(json!({"device_ids":[id],"play":playing}))).await.map(|_| ())
    }.await;
    match result {
        Ok(()) => {
            *lock(&core.routed) = Instant::now();
            if to.is_none() { return back_here(&core); }
            *lock(&core.route) = to.clone();
            core.tell(News::Route(to));
        }
        Err(error) => core.failed(error),
    }
}
/// Saves songs, albums or artists, or lets them go.
async fn like(core: Core, uris: Vec<String>, on: bool) {
    const SOME: usize = 40;
    let songs = uris.iter().any(|u| matches!(kind(u), "track" | "episode"));
    for (i, some) in uris.chunks(SOME).enumerate() {
        let method = if on { Method::PUT } else { Method::DELETE };
        if let Err(error) = core.api.call(method, &format!("/me/library?uris={}", some.join(",")), None).await {
            // None of the rest will be sent either.
            for uri in &uris[i * SOME..] { core.tell(News::Liked(uri.clone(), !on)); }
            if songs && !on { load(core.clone(), "liked".into()).await; }
            if matches!(error, ApiError::Refused(403, _)) && some.iter().any(|u| kind(u) == "artist") {
                return core.tell(News::Toast("To follow artists, sign out in Settings and sign in again. Spotify has to be asked once.".into()));
            }
            return core.failed(error);
        }
        if songs && !on { forget(&core, "liked", some); }
    }
    // What was saved shows up in the library and the list of playlists too.
    tokio::spawn(async move {
        if uris.iter().any(|u| matches!(kind(u), "album" | "artist")) { load(core.clone(), "library".into()).await; }
        if uris.iter().any(|u| kind(u) == "playlist") { playlists(core).await; }
    });
}
/// Takes songs off the saved copy of a list, so they don't show again while the list is read anew.
fn forget(core: &Core, key: &str, uris: &[String]) {
    let file = core.page_file(key);
    let mut page: Content = store::load(&file);
    let before = page.tracks.len();
    page.tracks.retain(|t| !uris.contains(&t.uri));
    page.card.count = page.card.count.saturating_sub((before - page.tracks.len()) as u32);
    if page.done && page.tracks.len() != before { store::save(&file, &page); }
}
/// Adds or removes songs, a hundred at a time as Spotify wants it.
async fn edit(core: &Core, method: Method, playlist: &str, uris: &[String]) -> Result<(), ApiError> {
    for some in uris.chunks(100) {
        let body = if method == Method::DELETE { json!({"items":some.iter().map(|u| json!({"uri":u})).collect::<Vec<_>>()}) } else { json!({"uris":some}) };
        core.api.call(method.clone(), &format!("/playlists/{}/items", id(playlist)), Some(body)).await?;
    }
    Ok(())
}

/// Moves songs within a playlist, then shows the page as it is now.
async fn shift(core: Core, playlist: String, version: String, moves: Vec<Move>) {
    let mut now = version.clone();
    for (first, many, before) in &moves {
        let mut body = json!({"range_start":first,"range_length":many,"insert_before":before});
        if !now.is_empty() { body["snapshot_id"] = json!(now); }
        match core.api.call(Method::PUT, &format!("/playlists/{}/items", id(&playlist)), Some(body)).await {
            Ok(answer) => now = answer["snapshot_id"].as_str().unwrap_or_default().to_owned(),
            Err(error) => {
                core.failed(error);
                return load(core, playlist).await;
            }
        }
    }
    // The saved copy takes the same moves, so there's no need to read it all again.
    let file = core.page_file(&playlist);
    let mut page: Content = store::load(&file);
    if !page.done || page.card.version != version || now.is_empty() {
        let _ = std::fs::remove_file(&file);
        return load(core, playlist).await;
    }
    apply(&mut page.tracks, &moves);
    page.card.version = now;
    core.begin(&playlist);
    store::save(&file, &page);
    core.tell(News::Page(playlist, page));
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
    let known: Vec<Card> = store::load(&core.page_file("playlists"));
    if !known.is_empty() {
        core.tell(News::Playlists(known));
    }
    playlists(core).await;
}

async fn playlists(core: Core) {
    let turn = core.begin("playlists");
    let file = core.page_file("playlists");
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
    if !core.newest("playlists", turn) { return; }
    all.retain(|c| !c.name.is_empty());
    store::save(&file, &all);
    core.tell(News::Playlists(all));
}

async fn carry_on(core: Core) {
    let last = lock(&core.last).clone();
    let Some(track) = last.track else { return core.tell(News::DidntPlay) };
    let context = if last.context.is_empty() { track.uri.clone() } else { last.context };
    // What comes after it, for when the list itself can't be opened there.
    let page: Content = store::load(&core.page_file(if kind(&context) == "collection" { "liked" } else { &context }));
    let around = page.tracks.iter().skip_while(|t| t.uri != track.uri).take(500).map(|t| t.uri.clone()).collect();
    play(core, context, Some(track.uri), false, around, last.position_ms).await;
}

async fn play(core: Core, context: String, from: Option<String>, shuffle: bool, around: Vec<String>, position: u64) {
    let turn = core.turn.fetch_add(1, Ordering::SeqCst) + 1;
    let context = if context == "liked" { core.liked_uri() } else { context };
    let single = matches!(kind(&context), "track" | "episode");
    // A press while the player is starting waits for it, instead of getting lost.
    let coming = || lock(&core.route).is_none() && matches!(*lock(&core.status), Status::Starting | Status::Restarting | Status::Downloading(_));
    if coming() { let _ = core.player.send(Cmd::Retry); }
    for _ in 0..300 {
        if !coming() { break; }
        tokio::time::sleep(Duration::from_millis(100)).await;
        if core.turn.load(Ordering::SeqCst) != turn { return; }
    }
    if shuffle {
        command(&core, Cmd::Shuffle(true)).await;
    }
    // Straight to the player whenever it can do it alone: quicker, and works
    // even while the Web API is having a bad day.
    // Spotify follows a song played that way with more, so not when it should stop.
    let stop = kind(&context) == "track" && !core.keep.load(Ordering::Relaxed) && lock(&core.route).is_none();
    if position == 0 && !context.is_empty() && (single || from.is_none()) && !stop {
        return command(&core, Cmd::PlayUri(context)).await;
    }
    // A list in an order of the listener's own is sent song by song.
    let own = context.is_empty();
    let mut body = if own { json!({"uris":around}) } else if single { json!({"uris":[context]}) } else { json!({"context_uri":context}) };
    if let (false, false, Some(from)) = (single, own, &from) {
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
        // What was on before is still on.
        let mut state = lock(&core.state).clone();
        if state.track.is_some() {
            state.position_ms = by_now(&core, &state);
            core.tell(News::Player(Event::State(state)));
        }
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
    if let Some(there) = lock(&core.route).clone() {
        return Ok(there.id);
    }
    ours(core).await
}
async fn ours(core: &Core) -> Result<String, ApiError> {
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
    let turn = core.begin(&key);
    let file = core.page_file(&key);
    let known: Content = if key.starts_with("search:") { Content::default() } else { store::load(&file) };
    let had = known.done;
    if had {
        core.tell(News::Page(key.clone(), known.clone()));
    }
    let result = match kind(&key) {
        _ if key == "home" => home(&core).await,
        _ if key == "library" => library(&core).await,
        "short_term" | "medium_term" | "long_term" => top(&core, kind(&key)).await,
        "here" => { let (tracks, count) = lock(&core.history).top(); Ok(Some(Content { tracks, plays: count, done: true, ..Default::default() })) }
        _ if key.starts_with("search:") => search(&core, &key[7..]).await,
        "playlist" => songs(&core, &key, &known, turn).await,
        "album" => album(&core, &key).await,
        "artist" => artist(&core, &key).await,
        _ if key == "liked" => songs(&core, &key, &known, turn).await,
        _ => Ok(None),
    };
    if !core.newest(&key, turn) { return; }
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
/// Replay, from Spotify's own count of what you play.
async fn top(core: &Core, range: &str) -> Result<Option<Content>, ApiError> {
    let (songs, artists) = (format!("/me/top/tracks?time_range={range}&limit=50"), format!("/me/top/artists?time_range={range}&limit=20"));
    let (songs, artists) = tokio::join!(core.api.get(&songs), core.api.get(&artists));
    let songs = tracks(&songs?["items"]);
    // Spotify has no top albums, so they're counted from the top songs, best first.
    let mut albums: Vec<(usize, Card)> = Vec::new();
    for (i, track) in songs.iter().enumerate() {
        let points = 50 - i.min(49);
        match albums.iter_mut().find(|(_, c)| c.uri == track.album.uri) {
            Some(album) => album.0 += points,
            None => albums.push((points, album_of(track))),
        }
    }
    albums.sort_by_key(|(points, _)| std::cmp::Reverse(*points));
    Ok(Some(Content {
        shelves: shelves(vec![("Top Artists", cards(&artists.unwrap_or_default()["items"])), ("Top Albums", albums.into_iter().map(|(_, c)| c).take(20).collect())]),
        tracks: songs,
        done: true,
        ..Default::default()
    }))
}
pub fn album_of(track: &Track) -> Card {
    Card { uri: track.album.uri.clone(), name: track.album.name.clone(), subtitle: track.artist_line(), art: track.art.clone(), ..Default::default() }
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
/// An artist's best known songs.
async fn popular(core: &Core, uri: &str, name: &str) -> Vec<Track> {
    let mut songs = core.api.get(&format!("/artists/{}/top-tracks", id(uri))).await.map(|p| tracks(&p["tracks"])).unwrap_or_default();
    if songs.is_empty() {
        // Newer Spotify apps may not ask for top songs, but may search for them.
        let query = format!("artist:\"{name}\"");
        let found = core.api.get(&format!("/search?q={}&type=track&limit=10", urlencoding::encode(&query))).await.unwrap_or_default();
        songs = tracks(&found["tracks"]["items"]);
        songs.retain(|t| t.artists.iter().any(|a| a.uri == uri));
    }
    songs
}
async fn artist(core: &Core, uri: &str) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let value = api.get(&format!("/artists/{}", id(uri))).await?;
    let card = Card::from_api(&value).unwrap_or_default();
    let records = format!("/artists/{}/albums?include_groups=album,single&limit=10", id(uri));
    let (songs, records) = tokio::join!(popular(core, uri, &card.name), api.get(&records));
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
async fn songs(core: &Core, key: &str, known: &Content, turn: u64) -> Result<Option<Content>, ApiError> {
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
        // The same songs, but the name or picture may be new.
        card.count = known.card.count;
        return Ok((card != known.card).then(|| Content { card, ..known.clone() }));
    }
    let first = core.api.get(&format!("{base}?limit={PAGE}&offset=0")).await?;
    let total = first["total"].as_u64().unwrap_or(0) as usize;
    let mut all = read(&first);
    card.count = total as u32;
    if liked && known.done && known.card.count == card.count && known.tracks.iter().take(all.len()).eq(all.iter()) {
        return Ok(None);
    }
    let live = !known.done;
    if !core.newest(key, turn) { return Ok(None); }
    let done = total <= PAGE;
    if live {
        core.tell(News::Page(key.to_owned(), Content { card: card.clone(), tracks: all.clone(), done, ..Default::default() }));
    }
    let base = &base;
    let mut pages = stream::iter((PAGE..total).step_by(PAGE)).map(|offset| async move { core.api.get(&format!("{base}?limit={PAGE}&offset={offset}")).await }).buffered(3);
    while let Some(page) = pages.next().await {
        // Opened again meanwhile: that reading takes over.
        if !core.newest(key, turn) { return Ok(None); }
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
            device: Default::default(), state: Default::default(), last: Default::default(), turn: Default::default(), queue: Default::default(), fed: Default::default(), sleep: Default::default(), route: Default::default(), routed: Mutex::new(Instant::now()), seen: Mutex::new(Instant::now()), history: Default::default(), keep: AtomicBool::new(true), ahead: Default::default(), after: Default::default(), heard: Default::default(), status: Mutex::new(Status::Ready), loads: Default::default(),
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
    fn at(uri: &str, position_ms: u64) -> Playback {
        Playback { track: Some(Track { uri: uri.into(), duration_ms: 200_000, ..Default::default() }), playing: true, active: true, position_ms, volume: 40, ..Default::default() }
    }
    fn named(uri: &str) -> Track {
        Track { uri: uri.into(), ..Default::default() }
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn our_queue_is_handed_over_one_song_at_a_time_near_the_end() {
        let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        *lock(&core.queue) = vec![named("x"), named("y")];
        notice(&core, &at("a", 100_000), &now, &mut saved);
        watch_the_clock(&core);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(cmds.try_recv().is_err(), "too early");
        notice(&core, &at("a", 192_000), &now, &mut saved);
        for _ in 0..4 { watch_the_clock(&core); }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::Enqueue("x".into())));
        assert!(cmds.try_recv().is_err(), "only one per song");
        assert!(heard.try_iter().any(|n| matches!(n, News::Queue(q) if q.len() == 1)));
        notice(&core, &at("x", 195_000), &now, &mut saved);
        watch_the_clock(&core);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::Enqueue("y".into())));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_sleep_timer_waits_for_the_end_of_the_song_or_fades_and_restores_the_volume() {
        let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        *lock(&core.sleep) = Some(Sleep::EndOfSong);
        notice(&core, &at("a", 100_000), &now, &mut saved);
        watch_the_clock(&core);
        assert!(lock(&core.sleep).is_some());
        notice(&core, &at("a", 199_600), &now, &mut saved);
        watch_the_clock(&core);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::Pause));
        assert!(heard.try_iter().any(|n| matches!(n, News::Slept)));
        *lock(&core.sleep) = Some(Sleep::At(Instant::now()));
        watch_the_clock(&core);
        tokio::time::sleep(Duration::from_millis(5200)).await;
        let sent: Vec<_> = std::iter::from_fn(|| cmds.try_recv().ok()).collect();
        assert_eq!(sent.first(), Some(&Cmd::Volume(36)));
        assert_eq!(sent[sent.len() - 2..], [Cmd::Pause, Cmd::Volume(40)]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn commands_follow_the_music_to_another_device() {
        let (core, heard, seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player" => (200, json!({"device":{"id":"p","name":"Phone","type":"Smartphone","volume_percent":30},"is_playing":true,"progress_ms":5000,"item":song(1)})),
            _ => (204, Value::Null),
        }).await;
        let phone = Device { id: "p".into(), name: "Phone".into(), kind: "Smartphone".into(), active: false };
        *lock(&core.state) = at("a", 0);
        move_to(core.clone(), Some(phone)).await;
        assert!(heard.try_iter().any(|n| matches!(n, News::Route(Some(d)) if d.name == "Phone")));
        command(&core, Cmd::Seek(9000)).await;
        play(core.clone(), "spotify:album:z".into(), None, false, vec![], 0).await;
        assert!(cmds.try_recv().is_err(), "nothing goes to the player here");
        let log = lock(&seen).clone();
        assert!(log.iter().any(|l| l.starts_with("PUT /me/player ") && l.contains(r#""play":true"#)), "{log:?}");
        assert!(log.iter().any(|l| l.starts_with("PUT /me/player/seek?device_id=p&position_ms=9000")), "{log:?}");
        assert!(log.last().unwrap().contains(r#""context_uri":"spotify:album:z""#), "{log:?}");
        let (far, mut states) = mpsc::unbounded_channel();
        look(core.clone(), far).await;
        let state = states.try_recv().unwrap();
        assert_eq!((state.volume, state.position_ms, state.track.unwrap().name.as_str()), (30, 5000, "Song 1"));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn big_playlist_edits_go_a_hundred_at_a_time() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| if line == "POST /token" { token() } else { (200, json!({"snapshot_id":"s"})) }).await;
        let uris: Vec<String> = (0..230).map(|n| format!("spotify:track:{n}")).collect();
        edit(&core, Method::DELETE, "spotify:playlist:p", &uris).await.unwrap();
        let log = lock(&seen).clone();
        let edits: Vec<_> = log.iter().filter(|l| l.starts_with("DELETE /playlists/p/items ")).collect();
        assert_eq!(edits.iter().map(|l| l.matches("spotify:track:").count()).collect::<Vec<_>>(), [100, 100, 30]);
        assert!(edits[0].contains(r#""items":[{"uri":"spotify:track:0"}"#));
        done(&core);
    }
    /// The whole core, with the player's side played by the test.
    fn live(core: &Core) -> (mpsc::UnboundedSender<Ask>, mpsc::UnboundedSender<Event>) {
        let ((ask, asks), (tell, events)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        let ((_, rx), (tx, _)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
        let idle = soloist::Player { root: core.dirs.state.join("soloist"), http: core.api.http.clone(), prefs: player_prefs(&Settings::default()), rx, tx, program: None };
        tokio::spawn(main(core.clone(), Settings::default(), asks, events, watch::channel(Playback::default()).0, Arc::new(Tap::default()), idle));
        (ask, tell)
    }
    async fn nap(ms: u64) { tokio::time::sleep(Duration::from_millis(ms)).await }
    fn uris(tracks: &[Track]) -> Vec<&str> { tracks.iter().map(|t| t.uri.as_str()).collect() }
    fn kept(core: &Core, key: &str, names: &[&str]) {
        let card = Card { uri: key.into(), name: "Old name".into(), version: if key == "liked" { "" } else { "v1" }.into(), count: names.len() as u32, ..Default::default() };
        store::save(&core.page_file(key), &Content { card, tracks: names.iter().map(|n| named(&format!("spotify:track:{n}"))).collect(), done: true, ..Default::default() });
    }
    fn songs_of(names: &[&str]) -> (u16, Value) {
        let items: Vec<_> = names.iter().map(|n| json!({"item":{"uri":format!("spotify:track:{n}")}})).collect();
        (200, json!({"items":items,"total":names.len()}))
    }
    fn phone() -> Device { Device { id: "p".into(), name: "Phone".into(), kind: "Smartphone".into(), active: true } }
    fn sent(cmds: &mut mpsc::UnboundedReceiver<Cmd>) -> Vec<Cmd> { std::iter::from_fn(|| cmds.try_recv().ok()).collect() }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_opened_twice_while_it_loads_has_each_song_once() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (200, json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v1"})),
            l => {
                std::thread::sleep(Duration::from_millis(40));
                let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
                (200, json!({"items":(offset..(offset + 50).min(330)).map(|n| json!({"item":song(n)})).collect::<Vec<_>>(),"total":330}))
            }
        }).await;
        let (ask, _tell) = live(&core);
        for _ in 0..2 { ask.send(Ask::Load("spotify:playlist:p".into())).unwrap(); nap(70).await; }
        nap(1200).await;
        let mut shown = vec![];
        for news in heard.try_iter() {
            match news { News::Page(_, page) => shown = page.tracks, News::More(_, more, _) => shown.extend(more), _ => {} }
        }
        assert_eq!(shown.len(), 330);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_taken_off_a_list_doesnt_flash_back() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "DELETE /playlists/p/items" => (200, json!({"snapshot_id":"v2"})),
            "GET /playlists/p" => (200, json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v2"})),
            l if l.starts_with("GET /playlists/p/items") => songs_of(&["a", "c"]),
            l if l.starts_with("GET /me/tracks") => songs_of(&["a", "c"]),
            _ => (200, json!({})),
        }).await;
        for key in ["spotify:playlist:p", "liked"] { kept(&core, key, &["a", "b", "c"]); }
        let (ask, _tell) = live(&core);
        ask.send(Ask::RemoveFromPlaylist { playlist: "spotify:playlist:p".into(), uris: vec!["spotify:track:b".into()] }).unwrap();
        ask.send(Ask::Like(vec!["spotify:track:b".into()], false)).unwrap();
        nap(300).await;
        ask.send(Ask::Load("liked".into())).unwrap();
        nap(300).await;
        let pages: Vec<_> = heard.try_iter().filter_map(|n| if let News::Page(key, page) = n { Some((key, page)) } else { None }).collect();
        for key in ["spotify:playlist:p", "liked"] {
            let pages: Vec<_> = pages.iter().filter(|(k, _)| k == key).map(|(_, p)| (uris(&p.tracks), p.card.count)).collect();
            assert!(!pages.is_empty() && pages.iter().all(|p| *p == (vec!["spotify:track:a", "spotify:track:c"], 2)), "{key}: {pages:?}");
        }
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_playlist_doesnt_flash_back_and_a_new_name_shows() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (200, json!({"uri":"spotify:playlist:p","name":"New name","snapshot_id":"v1"})),
            l if l.starts_with("GET /me/playlists") => (200, json!({"items":[{"uri":"spotify:playlist:p","name":"New name"}]})),
            _ => (200, json!({})),
        }).await;
        let card = |n: &str| Card { uri: format!("spotify:playlist:{n}"), name: "Old name".into(), ..Default::default() };
        store::save(&core.page_file("playlists"), &vec![card("p"), card("q")]);
        kept(&core, "spotify:playlist:p", &["a"]);
        let (ask, _tell) = live(&core);
        ask.send(Ask::DropPlaylist("spotify:playlist:q".into())).unwrap();
        nap(300).await;
        let lists: Vec<_> = heard.try_iter().filter_map(|n| if let News::Playlists(l) = n { Some(l.len()) } else { None }).collect();
        assert_eq!(lists, [1]);
        ask.send(Ask::RenamePlaylist { uri: "spotify:playlist:p".into(), name: "New name".into() }).unwrap();
        nap(300).await;
        let Some(News::Page(_, page)) = heard.try_iter().filter(|n| matches!(n, News::Page(..))).last() else { panic!() };
        assert_eq!((page.card.name.as_str(), page.tracks.len()), ("New name", 1));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dragged_volume_doesnt_flood_spotify_and_ends_where_it_was_left() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" { return token(); }
            std::thread::sleep(Duration::from_millis(30));
            (204, Value::Null)
        }).await;
        let (ask, _tell) = live(&core);
        nap(50).await;
        *lock(&core.route) = Some(phone());
        for v in 20..80 { ask.send(Ask::Player(Cmd::Volume(v))).unwrap(); nap(8).await; }
        ask.send(Ask::Player(Cmd::Pause)).unwrap();
        nap(600).await;
        let log: Vec<_> = lock(&seen).iter().filter(|l| l.starts_with("PUT")).cloned().collect();
        assert!(log.len() < 25, "{} requests", log.len());
        assert!(log[log.len() - 2].contains("volume_percent=79") && log[log.len() - 1].contains("/pause"), "{log:?}");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn likes_reach_spotify_one_after_the_other_and_a_failure_takes_back_all_the_rest() {
        let busy = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (b, m) = (busy.clone(), most.clone());
        let (core, heard, _seen, _cmds) = pretend(move |line, _, _| {
            if line == "POST /token" { return token(); }
            m.fetch_max(b.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(60));
            b.fetch_sub(1, Ordering::SeqCst);
            if line.contains("spotify:track:45") { (500, json!({})) } else { (200, json!({})) }
        }).await;
        let (ask, _tell) = live(&core);
        for on in [true, false, true] { ask.send(Ask::Like(vec!["spotify:track:x".into()], on)).unwrap(); }
        nap(400).await;
        assert_eq!(most.load(Ordering::SeqCst), 1, "at the same time");
        ask.send(Ask::Like((0..130).map(|n| format!("spotify:track:{n}")).collect(), true)).unwrap();
        nap(400).await;
        assert_eq!(heard.try_iter().filter(|n| matches!(n, News::Liked(_, false))).count(), 90);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_phone_keeps_the_music_while_spotify_still_names_this_computer() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player" => (200, json!({"device":{"id":"us","name":soloist::device_name(),"type":"Computer"},"is_playing":true,"item":song(1)})),
            _ => (204, Value::Null),
        }).await;
        move_to(core.clone(), Some(phone())).await;
        look(core.clone(), mpsc::unbounded_channel().0).await;
        assert_eq!(lock(&core.route).as_ref().map(|d| d.id.as_str()), Some("p"));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_restarted_player_goes_on_where_the_music_was() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (200, json!({"devices":[{"id":"d","name":soloist::device_name()}]})),
            _ => (204, Value::Null),
        }).await;
        let (_ask, tell) = live(&core);
        tell.send(Event::State(Playback { context: "spotify:album:z".into(), ..at("spotify:track:a", 60_000) })).unwrap();
        nap(1500).await;
        tell.send(Event::Pid(None)).unwrap();
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        let log = lock(&seen).last().unwrap().clone();
        let body: Value = serde_json::from_str(log.split_once(" {").map(|(_, b)| format!("{{{b}")).unwrap().as_str()).unwrap();
        assert!(body["position_ms"].as_u64().unwrap() >= 61_400, "{body}");
        // But it doesn't grab the music back from a phone.
        *lock(&core.state) = at("spotify:track:a", 0);
        tell.send(Event::Pid(None)).unwrap();
        nap(50).await;
        *lock(&core.route) = Some(phone());
        let before = lock(&seen).len();
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        assert_eq!(lock(&seen)[before..].iter().filter(|l| l.contains("/play?")).count(), 0);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn moving_through_the_last_song_before_pressing_play_counts() {
        let (core, _heard, seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (200, json!({"devices":[{"id":"d","name":soloist::device_name()}]})),
            _ => (204, Value::Null),
        }).await;
        *lock(&core.last) = Last { track: Some(named("spotify:track:a")), context: "spotify:album:z".into(), position_ms: 5_000 };
        let (ask, _tell) = live(&core);
        ask.send(Ask::Player(Cmd::Seek(90_000))).unwrap();
        ask.send(Ask::Player(Cmd::Play)).unwrap();
        nap(300).await;
        assert!(sent(&mut cmds).is_empty());
        assert!(lock(&seen).last().unwrap().contains(r#""position_ms":90000"#), "{:?}", lock(&seen).last());
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_after_this_song_doesnt_stop_a_song_picked_by_hand() {
        let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        tell.send(Event::State(at("spotify:track:a", 60_000))).unwrap();
        nap(50).await;
        ask.send(Ask::Sleep(Some(Sleep::EndOfSong))).unwrap();
        ask.send(Ask::Play { context: "spotify:album:z".into(), from: None, shuffle: false, around: vec![] }).unwrap();
        nap(50).await;
        tell.send(Event::State(at("spotify:track:b", 0))).unwrap();
        nap(200).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:z".into())]);
        // That one ending by itself is the end.
        tell.send(Event::State(at("spotify:track:c", 0))).unwrap();
        nap(200).await;
        assert_eq!(sent(&mut cmds), [Cmd::Pause]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_queued_twice_doesnt_hold_up_the_ones_after_it() {
        let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        *lock(&core.queue) = ["x", "x", "y"].map(named).to_vec();
        for (uri, from) in [("a", 0), ("x", 0), ("x", 0)] {
            for position in [from, 195_000] {
                notice(&core, &at(uri, position), &now, &mut saved);
                watch_the_clock(&core);
                nap(30).await;
            }
            // The song runs out.
            notice(&core, &at(uri, 199_900), &now, &mut saved);
        }
        assert_eq!(sent(&mut cmds), ["x", "x", "y"].map(|u| Cmd::Enqueue(u.into())));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_similar_song_found_late_doesnt_replace_what_was_picked_since() {
        let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            l if l.contains("top-tracks") => { std::thread::sleep(Duration::from_millis(300)); (200, json!({"tracks":[song(7)]})) }
            _ => (500, json!({})),
        }).await;
        let (ask, tell) = live(&core);
        let mut last = at("spotify:track:a", 60_000);
        last.track.as_mut().unwrap().artists = vec![Named { name: "Z".into(), uri: "spotify:artist:z".into() }];
        tell.send(Event::State(last)).unwrap();
        tell.send(Event::Queue(vec![])).unwrap();
        nap(50).await;
        ask.send(Ask::Player(Cmd::Next)).unwrap();
        nap(100).await;
        ask.send(Ask::Play { context: "spotify:album:mine".into(), from: None, shuffle: false, around: vec![] }).unwrap();
        nap(700).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:mine".into())]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_picked_up_again_goes_on_after_its_first_song() {
        let (core, _heard, seen, _cmds) = pretend(|line, body, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (200, json!({"devices":[{"id":"d","name":soloist::device_name()}]})),
            _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
            _ => (204, Value::Null),
        }).await;
        kept(&core, "liked", &["a", "b", "c"]);
        *lock(&core.last) = Last { track: Some(named("spotify:track:b")), context: "spotify:user:me:collection".into(), position_ms: 5_000 };
        carry_on(core.clone()).await;
        assert!(lock(&seen).last().unwrap().contains(r#""uris":["spotify:track:b","spotify:track:c"]"#), "{:?}", lock(&seen).last());
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn when_a_song_doesnt_start_the_one_still_playing_shows() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| if line == "POST /token" { token() } else { (200, json!({"devices":[]})) }).await;
        *lock(&core.state) = at("spotify:track:a", 60_000);
        *lock(&core.seen) = Instant::now();
        play(core.clone(), "spotify:album:b".into(), Some("spotify:track:b".into()), false, vec![], 0).await;
        let shown = heard.try_iter().skip_while(|n| !matches!(n, News::DidntPlay)).any(|n| matches!(n, News::Player(Event::State(s)) if s.playing && s.position_ms > 60_000 && s.track.as_ref().unwrap().uri == "spotify:track:a"));
        assert!(shown);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn what_comes_next_is_known_again_after_a_visit_to_the_phone() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| if line == "POST /token" { token() } else { (204, Value::Null) }).await;
        let (_ask, tell) = live(&core);
        tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
        tell.send(Event::Queue(vec![])).unwrap();
        nap(50).await;
        *lock(&core.route) = Some(phone());
        *lock(&core.routed) = Instant::now() - Duration::from_secs(9);
        tell.send(Event::Queue(vec![named("spotify:track:b")])).unwrap();
        tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
        nap(100).await;
        assert!(lock(&core.route).is_none() && last_song(&core).is_none(), "one more is coming");
        assert!(heard.try_iter().skip_while(|n| !matches!(n, News::Route(None))).any(|n| matches!(n, News::Player(Event::Queue(q)) if q.len() == 1)));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_isnt_lost_from_the_queue_while_the_player_is_down() {
        let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        tell.send(Event::Status(Status::Ready)).unwrap();
        tell.send(Event::Pid(None)).unwrap();
        nap(50).await;
        ask.send(Ask::Queue { tracks: vec![named("x")], first: false }).unwrap();
        ask.send(Ask::Player(Cmd::Next)).unwrap();
        nap(100).await;
        assert_eq!(lock(&core.queue).len(), 1);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_picked_while_the_player_starts_plays_once_it_can() {
        let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        tell.send(Event::Status(Status::Starting)).unwrap();
        nap(50).await;
        for n in ["a", "b"] { ask.send(Ask::Play { context: format!("spotify:album:{n}"), from: None, shuffle: false, around: vec![] }).unwrap(); nap(50).await; }
        assert!(!sent(&mut cmds).iter().any(|c| matches!(c, Cmd::PlayUri(_))));
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:b".into())]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paused_song_isnt_written_down_over_and_over() {
        use std::os::unix::fs::MetadataExt;
        let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        let paused = Playback { playing: false, ..at("a", 5_000) };
        let file = core.dirs.state.join("last.json");
        notice(&core, &paused, &now, &mut saved);
        let written = std::fs::metadata(&file).unwrap();
        nap(20).await;
        for _ in 0..3 { notice(&core, &paused, &now, &mut saved); }
        let again = std::fs::metadata(&file).unwrap();
        assert_eq!((written.ino(), written.mtime_nsec()), (again.ino(), again.mtime_nsec()));
        done(&core);
    }
    #[test]
    fn moving_songs_brings_them_together_in_order() {
        for (picked, to) in [(vec![0], 3), (vec![5], 0), (vec![1, 2, 5, 7], 4), (vec![2, 3, 4], 3), (vec![0, 9], 10), (vec![0, 4, 9], 0), (vec![3], 3), (vec![3], 4)] {
            let mut list: Vec<usize> = (0..10).collect();
            let all = moves(&picked, to);
            apply(&mut list, &all);
            let rest = |range: std::ops::Range<usize>| range.filter(|n| !picked.contains(n)).collect::<Vec<_>>();
            assert_eq!(list, [rest(0..to), picked.clone(), rest(to..10)].concat(), "{picked:?} to {to}");
        }
        assert!(moves(&[3], 3).is_empty() && moves(&[3], 4).is_empty() && moves(&[2, 3], 3).is_empty());
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn moved_songs_stay_moved_without_reading_the_playlist_again() {
        let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "PUT /playlists/p/items" => (200, json!({"snapshot_id":format!("v{}", times + 1)})),
            _ => (500, json!({})),
        }).await;
        let page = Content { card: Card { uri: "spotify:playlist:p".into(), version: "v1".into(), count: 5, ..Default::default() }, tracks: ["a", "b", "c", "d", "e"].map(named).to_vec(), done: true, ..Default::default() };
        store::save(&core.page_file("spotify:playlist:p"), &page);
        shift(core.clone(), "spotify:playlist:p".into(), "v1".into(), moves(&[0, 4], 2)).await;
        let sent: Vec<Value> = lock(&seen).iter().filter_map(|l| serde_json::from_str(l.strip_prefix("PUT /playlists/p/items ")?).ok()).collect();
        assert_eq!(sent, [json!({"range_start":0,"range_length":1,"insert_before":2,"snapshot_id":"v1"}), json!({"range_start":4,"range_length":1,"insert_before":2,"snapshot_id":"v2"})]);
        let Some(News::Page(_, page)) = heard.try_iter().last() else { panic!() };
        assert_eq!(page.tracks.iter().map(|t| t.uri.as_str()).collect::<Vec<_>>(), ["b", "a", "e", "c", "d"]);
        assert_eq!(page.card.version, "v3");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_music_goes_on_when_the_list_runs_out_unless_the_listener_stopped_it() {
        let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /artists/z/top-tracks" => (200, json!({"tracks":[song(1), song(2)]})),
            _ => (500, json!({})),
        }).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        let playing = |n: usize, position| {
            let mut state = at(&format!("spotify:track:{n}"), position);
            state.track.as_mut().unwrap().artists = vec![crate::model::Named { name: "Z".into(), uri: "spotify:artist:z".into() }];
            state
        };
        let wait = || tokio::time::sleep(Duration::from_millis(300));
        // More to come: nothing to do.
        *lock(&core.ahead) = Some(["x", "y", "z"].map(named).to_vec());
        notice(&core, &playing(1, 195_000), &now, &mut saved);
        watch_the_clock(&core);
        assert!(lock(&core.after).song.is_empty());
        // The last one: looks for a song, but waits for the end.
        *lock(&core.ahead) = Some(vec![]);
        watch_the_clock(&core);
        wait().await;
        watch_the_clock(&core);
        assert!(lock(&core.after).next.is_some() && cmds.try_recv().is_err());
        let ended = Playback { playing: false, ..playing(1, 199_900) };
        notice(&core, &ended, &now, &mut saved);
        for _ in 0..3 { watch_the_clock(&core); }
        wait().await;
        // Song 1 was just heard, so it's song 2, and only once.
        assert_eq!(cmds.try_recv(), Ok(Cmd::PlayUri("spotify:track:2".into())));
        assert!(cmds.try_recv().is_err());
        // Paused by hand near the end: stays quiet.
        lock(&core.heard).clear();
        notice(&core, &playing(3, 195_000), &now, &mut saved);
        watch_the_clock(&core);
        wait().await;
        assert!(lock(&core.after).next.is_some());
        hands_off(&core);
        notice(&core, &Playback { playing: false, ..playing(3, 199_000) }, &now, &mut saved);
        watch_the_clock(&core);
        wait().await;
        assert!(cmds.try_recv().is_err());
        // Switched off: doesn't even look.
        core.keep.store(false, Ordering::Relaxed);
        notice(&core, &playing(4, 195_000), &now, &mut saved);
        watch_the_clock(&core);
        assert!(lock(&core.after).song != "spotify:track:4");
        done(&core);
    }
}
