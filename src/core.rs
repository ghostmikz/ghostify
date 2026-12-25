//! Runs everything that waits on the network or the player, off the UI thread. The window sends an
//! [`Ask`] and hears back through [`News`].
use crate::{
    lyrics::{self, Lyrics},
    model::*,
    platform::{self, Remote, TrayFlags},
    soloist::{self, Cmd, Event, Status},
    spectrum::{self, AudioTap},
    spotify::{ApiError, Spotify},
    store::{self, Dirs, Settings},
};
use futures_util::{StreamExt, stream};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc as std_mpsc,
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};

#[derive(Clone, Debug)]
pub enum Ask {
    SignIn(String),
    SignOut,
    Player(Cmd),
    Queue {
        tracks: Vec<Track>,
        first: bool,
    },
    SetQueue(Vec<Track>),
    Sleep(Option<Sleep>),
    Devices,
    OpenBackupPlayer,
    /// `None` moves playback back to this computer.
    UseDevice(Option<Device>),
    Play {
        context: String,
        from: Option<String>,
        shuffle: bool,
        around: Vec<String>,
    },
    Load(String),
    /// The search page, and where the next results start.
    LoadMoreResults(String, usize),
    Like(Vec<String>, bool),
    CheckLiked(String),
    AddToPlaylist {
        playlist: Card,
        uris: Vec<String>,
    },
    /// `copies_left` are the other places of the same songs, which stay on the playlist.
    RemoveFromPlaylist {
        playlist: String,
        songs: Vec<PlacedSong>,
        copies_left: Vec<PlacedSong>,
    },
    /// Undoes a removal. `key` is a playlist or "liked".
    RestoreSongs {
        key: String,
        songs: Vec<PlacedSong>,
    },
    NewPlaylist {
        name: String,
        uris: Vec<String>,
    },
    RenamePlaylist {
        uri: String,
        name: String,
    },
    /// `moves` are applied in order. `version` is the snapshot their positions refer to.
    MoveInPlaylist {
        playlist: String,
        version: String,
        moves: Vec<Move>,
    },
    /// Spotify has no delete, so this removes the playlist from the library.
    UnfollowPlaylist(String),
    Lyrics(Track),
    Settings(Settings),
    Quit,
}
/// `Ok(None)` means the song has no lyrics.
pub type LyricsResult = Result<Option<Lyrics>, String>;

/// A song and its position in its list.
pub type PlacedSong = (usize, Track);

pub type Move = (usize, usize, usize);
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

/// The similar song that plays once the queue runs out.
#[derive(Default)]
struct Autoplay {
    after_uri: String,
    next_uri: Option<String>,
    /// The user skipped or paused, so nothing starts by itself.
    cancelled: bool,
}

#[derive(Clone, Debug)]
pub enum News {
    Account(Account),
    SignedOut,
    SignInFailed(String),
    /// Why signing in takes long. It goes on by itself.
    SignInDelayed(String),
    Player(Event),
    Playlists(Vec<Card>),
    PlaylistChanged(String),
    SongsRemoved(String, Vec<PlacedSong>),
    Queue(Vec<Track>),
    /// The sleep timer finished or was cancelled.
    SleepEnded,
    Devices(Vec<Device>),
    Quit,
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "Windows and macOS always have a tray")
    )]
    TrayLost,
    /// `None` means this computer.
    Route(Option<Device>),
    Page(String, Content),
    MoreTracks(String, Vec<Track>, bool),
    /// The search page, where these results start, and `None` if they couldn't be loaded.
    MoreResults(String, usize, Option<Content>),
    Liked(String, bool),
    Lyrics(String, LyricsResult),
    Toast(String),
    PlayFailed,
    Raise,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub premium: bool,
}
/// One page of the app. Any part may be empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Content {
    pub card: Card,
    pub tracks: Vec<Track>,
    pub shelves: Vec<(String, Vec<Card>)>,
    pub done: bool,
    pub error: Option<String>,
    /// Where the next search results start, if there are more.
    pub more_from: Option<usize>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct LastPlayed {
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
    device_id: Mutex<Option<String>>,
    state: Mutex<Playback>,
    last_played: Mutex<LastPlayed>,
    /// Incremented on each play request; only the newest one may finish.
    play_request: std::sync::atomic::AtomicU64,
    /// Songs queued by hand. Soloist can only append to its own queue, so Ghostify keeps this one
    /// and hands over one song at a time.
    queue: Mutex<Vec<Track>>,
    /// The song that was playing when the last hand-over happened.
    handed_over_during: Mutex<String>,
    sleep: Mutex<Option<Sleep>>,
    route: Mutex<Option<Device>>,
    route_changed_at: Mutex<Instant>,
    state_updated_at: Mutex<Instant>,
    /// When Ghostify last asked for a change that another device has to carry out.
    remote_changed_at: Mutex<Option<Instant>>,
    /// Whether another device should be playing by now, and since when.
    remote_expected: Mutex<Option<(bool, Instant)>>,
    /// The volume to go back to while the sleep timer fades the music out.
    sleep_fade: Mutex<Option<u8>>,
    keep_playing: AtomicBool,
    /// Upcoming songs in the local player. `None` until it has reported them.
    player_queue: Mutex<Option<Vec<Track>>>,
    autoplay: Mutex<Autoplay>,
    /// Recently played songs, so autoplay doesn't repeat them.
    recent_uris: Mutex<VecDeque<String>>,
    status: Mutex<Status>,
    /// Newest load ID per page; older loads stop when they see a higher one.
    page_loads: Mutex<HashMap<String, u64>>,
}
type Core = Arc<Shared>;

pub struct Handle {
    pub ask: mpsc::UnboundedSender<Ask>,
    pub news: std_mpsc::Receiver<News>,
    pub audio_tap: Arc<AudioTap>,
    pub tray: Arc<TrayFlags>,
    runtime: Option<tokio::runtime::Runtime>,
    main_task: Option<JoinHandle<()>>,
}
impl Handle {
    pub fn start(
        dirs: Dirs,
        settings: Settings,
        wake: impl Fn() + Send + Sync + Clone + 'static,
    ) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()?;
        let (ask, asks) = mpsc::unbounded_channel();
        let (news_tx, news) = std_mpsc::channel();
        let (player, player_rx) = mpsc::unbounded_channel();
        let (events_tx, events) = mpsc::unbounded_channel();
        let tap = Arc::new(AudioTap::default());
        let api = Spotify::new()?;
        let supervisor = soloist::Player {
            root: dirs.state.join("soloist"),
            http: api.http.clone(),
            prefs: player_prefs(&settings),
            commands: player_rx,
            events: events_tx,
            program: None,
        };
        let core: Core = Arc::new(Shared {
            last_played: Mutex::new(store::load_json(&dirs.state.join("last.json"))),
            account: Mutex::new(store::load_json(&dirs.cache.join("account.json"))),
            api,
            dirs,
            news: news_tx,
            wake: Box::new(wake.clone()),
            player,
            device_id: Default::default(),
            state: Default::default(),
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
            keep_playing: AtomicBool::new(settings.keep_playing),
            player_queue: Default::default(),
            autoplay: Default::default(),
            recent_uris: Default::default(),
            status: Mutex::new(Status::Starting),
            page_loads: Default::default(),
        });
        let (now, now_rx) = watch::channel(Playback::default());
        delete_play_count(&core);
        let flags = Arc::new(TrayFlags::default());
        flags.wanted.store(settings.tray, Ordering::Relaxed);
        let remote = Remote {
            ask: ask.clone(),
            news: core.news.clone(),
            wake: Arc::new(wake.clone()),
        };
        runtime.spawn(platform::tray::run(
            flags.clone(),
            now_rx.clone(),
            remote.clone(),
        ));
        platform::media_keys::start(now_rx, remote);
        runtime.spawn(spectrum::record_while_watched(tap.clone()));
        runtime.spawn(platform::color_scheme::watch(wake));
        let main = runtime.spawn(run(
            core,
            settings,
            asks,
            events,
            now,
            tap.clone(),
            supervisor,
        ));
        Ok(Self {
            ask,
            news,
            audio_tap: tap,
            tray: flags,
            runtime: Some(runtime),
            main_task: Some(main),
        })
    }
    pub fn send(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }
    /// Waits for a clean shutdown, but at most five seconds.
    pub fn stop(&mut self) {
        self.send(Ask::Quit);
        if let (Some(runtime), Some(main)) = (self.runtime.take(), self.main_task.take()) {
            let _ = runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(5), main).await });
            runtime.shutdown_timeout(Duration::from_millis(300));
        }
    }
}
fn player_prefs(s: &Settings) -> soloist::Prefs {
    soloist::Prefs {
        name: soloist::device_name(),
        volume: s.volume,
        quality: s.quality,
        normalize: s.normalize,
        key_saved: s.player_key_saved,
    }
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn send_news(&self, news: News) {
        let _ = self.news.send(news);
        (self.wake)();
    }
    fn report_error(&self, error: ApiError) {
        self.send_news(if error == ApiError::SignedOut {
            News::SignedOut
        } else {
            News::Toast(error.to_string())
        });
    }
    fn page_path(&self, key: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let name: String = Sha256::digest(format!("{}/{key}", lock(&self.account).id))
            .iter()
            .take(12)
            .map(|b| format!("{b:02x}"))
            .collect();
        self.dirs.cache.join("pages").join(name + ".json")
    }
    fn begin_load(&self, key: &str) -> u64 {
        let mut loads = lock(&self.page_loads);
        let request = loads.entry(key.to_owned()).or_default();
        *request += 1;
        *request
    }
    fn is_latest_load(&self, key: &str, load_id: u64) -> bool {
        lock(&self.page_loads).get(key) == Some(&load_id)
    }
    fn is_playing_elsewhere(&self) -> bool {
        lock(&self.route).is_some()
    }
    fn liked_songs_uri(&self) -> String {
        format!("spotify:user:{}:collection", lock(&self.account).id)
    }
}

/// How long Spotify may keep reporting the old device after a transfer.
const TRANSFER_GRACE: Duration = Duration::from_secs(4);

struct Worker {
    core: Core,
    settings: Settings,
    playback_tx: watch::Sender<Playback>,
    audio_tap: Arc<AudioTap>,
    remote_commands: mpsc::UnboundedSender<Cmd>,
    /// The player went down mid-song, so playback resumes once it's back.
    resume_when_ready: bool,
    last_played_saved_at: Instant,
    sign_in_task: Option<JoinHandle<()>>,
    library_task: Option<JoinHandle<()>>,
}

async fn run(
    core: Core,
    settings: Settings,
    mut asks: mpsc::UnboundedReceiver<Ask>,
    mut events: mpsc::UnboundedReceiver<Event>,
    playback_tx: watch::Sender<Playback>,
    audio_tap: Arc<AudioTap>,
    supervisor: soloist::Player,
) {
    let _ = std::fs::create_dir_all(core.dirs.cache.join("pages"));
    let player = tokio::spawn(supervisor.run());
    if settings.client_id.is_empty() {
        core.send_news(News::SignedOut);
    } else {
        tokio::spawn(restore_sign_in(core.clone(), settings.client_id.clone()));
    }
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let (remote_tx, mut remote_states) = mpsc::unbounded_channel::<Playback>();
    let mut last_polled_at = Instant::now();
    let (remote_commands, commands_to_relay) = mpsc::unbounded_channel();
    tokio::spawn(relay_commands(
        core.clone(),
        commands_to_relay,
        remote_tx.clone(),
    ));
    let mut worker = Worker {
        core: core.clone(),
        settings,
        playback_tx,
        audio_tap,
        remote_commands,
        resume_when_ready: false,
        last_played_saved_at: Instant::now(),
        sign_in_task: None,
        library_task: None,
    };
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                on_tick(&core);
                let is_due = last_polled_at.elapsed() > remote_poll_gap(&core);
                if core.is_playing_elsewhere() && is_due {
                    last_polled_at = Instant::now();
                    tokio::spawn(poll_remote_playback(core.clone(), remote_tx.clone()));
                }
            }
            state = remote_states.recv() => {
                if let Some(state) = state {
                    worker.handle_remote_state(state);
                }
            }
            event = events.recv() => match event {
                Some(event) => worker.handle_event(event),
                None => break,
            },
            ask = asks.recv() => match ask {
                Some(Ask::Quit) | None => break,
                Some(ask) => worker.handle_ask(ask).await,
            },
        }
    }
    record_position(&core);
    store::save_json(
        &core.dirs.state.join("last.json"),
        &*lock(&core.last_played),
    );
    let _ = core.player.send(Cmd::Quit);
    let _ = player.await;
}

impl Worker {
    fn handle_remote_state(&mut self, state: Playback) {
        if !self.core.is_playing_elsewhere() {
            return;
        }
        self.on_playback_change(&state);
        self.core.send_news(News::Player(Event::State(state)));
    }

    fn on_playback_change(&mut self, state: &Playback) {
        on_playback_change(
            &self.core,
            state,
            &self.playback_tx,
            &mut self.last_played_saved_at,
        );
    }

    fn handle_event(&mut self, mut event: Event) {
        let core = self.core.clone();
        // The window shows and saves the volume it had before the fade.
        if let Event::State(state) = &mut event
            && let Some(volume) = *lock(&core.sleep_fade)
        {
            state.volume = volume;
        }
        match &event {
            Event::Pid(pid) => {
                self.audio_tap
                    .pid
                    .store(pid.unwrap_or(0), Ordering::Relaxed);
                if pid.is_none() {
                    self.on_player_exit();
                }
            }
            Event::Status(status) => {
                *lock(&core.status) = status.clone();
                if *status == Status::Ready
                    && std::mem::take(&mut self.resume_when_ready)
                    && !core.is_playing_elsewhere()
                {
                    log::info!("Picking up where the music stopped");
                    tokio::spawn(resume_last_played(core.clone()));
                }
            }
            Event::State(state) => {
                if core.is_playing_elsewhere() {
                    // Reports from just before a transfer still arrive after it.
                    let is_stale = lock(&core.route_changed_at).elapsed() < TRANSFER_GRACE;
                    if !state.active || !state.playing || is_stale {
                        return;
                    }
                    return_to_this_computer(&core);
                }
                self.on_playback_change(state);
            }
            Event::Queue(tracks) => {
                *lock(&core.player_queue) = Some(tracks.clone());
                if core.is_playing_elsewhere() {
                    return;
                }
            }
            _ => {}
        }
        core.send_news(News::Player(event));
    }

    fn on_player_exit(&mut self) {
        let core = &self.core;
        *lock(&core.device_id) = None;
        *lock(&core.player_queue) = None;
        {
            let mut status = lock(&core.status);
            if *status == Status::Ready {
                *status = Status::Restarting;
            }
        }
        if core.is_playing_elsewhere() {
            return;
        }
        record_position(core);
        *lock(&core.autoplay) = Autoplay::default();
        let previous = std::mem::take(&mut *lock(&core.state));
        self.resume_when_ready |= previous.playing;
        let _ = self.playback_tx.send(Playback::default());
    }

    async fn handle_ask(&mut self, ask: Ask) {
        let core = self.core.clone();
        stop_fade(&core, &ask);
        match &ask {
            Ask::Player(Cmd::Play) => *lock(&core.autoplay) = Autoplay::default(),
            Ask::Player(Cmd::Pause | Cmd::Next | Cmd::Previous)
            | Ask::Play { .. }
            | Ask::UseDevice(_)
            | Ask::SignOut => cancel_autoplay(&core),
            _ => {}
        }
        if matches!(
            ask,
            Ask::Player(Cmd::Play | Cmd::Pause)
                | Ask::Play { .. }
                | Ask::UseDevice(_)
                | Ask::SignOut
        ) {
            self.resume_when_ready = false;
        }
        match ask {
            Ask::Quit => {}
            Ask::SignIn(client_id) => {
                if let Some(previous) = self.sign_in_task.take() {
                    previous.abort();
                    let _ = previous.await;
                }
                self.sign_in_task = Some(tokio::spawn(sign_in(core, client_id)));
            }
            Ask::SignOut => {
                let _ = core.player.send(Cmd::Pause);
                core.api.sign_out().await;
                *lock(&core.account) = Account::default();
                let _ = std::fs::remove_file(core.dirs.cache.join("account.json"));
                core.send_news(News::SignedOut);
            }
            Ask::Player(cmd) => self.handle_player_command(cmd),
            Ask::Play {
                context,
                from,
                shuffle,
                around,
            } => {
                tokio::spawn(play(core, context, from, shuffle, around, 0));
            }
            Ask::Load(key) => {
                tokio::spawn(load_page(core, key));
            }
            Ask::LoadMoreResults(key, from) => {
                tokio::spawn(load_more_results(core, key, from));
            }
            Ask::CheckLiked(uri) => {
                tokio::spawn(check_liked(core, uri));
            }
            Ask::Queue { tracks, first } => {
                let mut queue = lock(&core.queue);
                let start_index = if first { 0 } else { queue.len() };
                queue.splice(start_index..start_index, tracks);
                core.send_news(News::Queue(queue.clone()));
            }
            Ask::SetQueue(tracks) => {
                *lock(&core.queue) = tracks.clone();
                core.send_news(News::Queue(tracks));
            }
            Ask::Sleep(sleep) => *lock(&core.sleep) = sleep,
            Ask::Devices => {
                tokio::spawn(list_devices(core));
            }
            Ask::OpenBackupPlayer => {
                tokio::spawn(start_backup_player(core));
            }
            Ask::UseDevice(target) => {
                tokio::spawn(transfer_playback(core, target));
            }
            Ask::Lyrics(track) => {
                tokio::spawn(fetch_lyrics(core, track));
            }
            Ask::Settings(settings) => self.apply_settings(settings),
            Ask::Like(..)
            | Ask::AddToPlaylist { .. }
            | Ask::RemoveFromPlaylist { .. }
            | Ask::RestoreSongs { .. }
            | Ask::MoveInPlaylist { .. }
            | Ask::NewPlaylist { .. }
            | Ask::RenamePlaylist { .. }
            | Ask::UnfollowPlaylist(_) => self.edit_library(ask),
        }
    }
    fn edit_library(&mut self, edit: Ask) {
        let core = self.core.clone();
        match edit {
            Ask::Like(uris, on) => {
                // One request after the other, so the last press wins.
                let previous = self.library_task.take();
                self.library_task = Some(tokio::spawn(async move {
                    if let Some(previous) = previous {
                        let _ = previous.await;
                    }
                    set_liked(core, uris, on).await;
                }));
            }
            Ask::AddToPlaylist { playlist, uris } => {
                tokio::spawn(add_to_playlist(core, playlist, uris));
            }
            Ask::RemoveFromPlaylist {
                playlist,
                songs,
                copies_left,
            } => {
                let previous = self.library_task.take();
                self.library_task = Some(tokio::spawn(async move {
                    if let Some(previous) = previous {
                        let _ = previous.await;
                    }
                    remove_from_playlist(core, playlist, songs, copies_left).await;
                }));
            }
            Ask::RestoreSongs { key, songs } => {
                let previous = self.library_task.take();
                self.library_task = Some(tokio::spawn(async move {
                    if let Some(previous) = previous {
                        let _ = previous.await;
                    }
                    restore_songs(core, key, songs).await;
                }));
            }
            Ask::MoveInPlaylist {
                playlist,
                version,
                moves,
            } => {
                tokio::spawn(move_in_playlist(core, playlist, version, moves));
            }
            Ask::NewPlaylist { name, uris } => {
                tokio::spawn(create_playlist(core, name, uris));
            }
            Ask::RenamePlaylist { uri, name } => {
                tokio::spawn(rename_playlist(core, uri, name));
            }
            Ask::UnfollowPlaylist(uri) => {
                tokio::spawn(unfollow_playlist(core, uri));
            }
            _ => {}
        }
    }

    fn handle_player_command(&self, cmd: Cmd) {
        let core = self.core.clone();
        let is_remote = core.is_playing_elsewhere();
        let nothing_loaded = lock(&core.state).track.is_none();
        match cmd {
            Cmd::Play if nothing_loaded => {
                tokio::spawn(resume_last_played(core));
            }
            Cmd::Seek(ms) if !is_remote && nothing_loaded => {
                lock(&core.last_played).position_ms = ms;
            }
            // A song handed over while the player is down would be lost.
            Cmd::Next if !is_remote && *lock(&core.status) != Status::Ready => {
                let _ = core.player.send(Cmd::Retry);
            }
            Cmd::Next => {
                tokio::spawn(skip_to_next(core, self.remote_commands.clone(), is_remote));
            }
            Cmd::SetKey(_) | Cmd::Configure(_) | Cmd::Retry | Cmd::Quit => {
                let _ = core.player.send(cmd);
            }
            _ if is_remote => {
                expect_on_remote(&core, &cmd);
                let _ = self.remote_commands.send(cmd);
            }
            _ => {
                let _ = core.player.send(cmd);
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        let core = &self.core;
        core.keep_playing
            .store(settings.keep_playing, Ordering::Relaxed);
        let prefs = player_prefs(&settings);
        if prefs != player_prefs(&self.settings) {
            let _ = core.player.send(Cmd::Configure(prefs));
        }
        store::save_json(&core.dirs.config.join("settings.json"), &settings);
        self.settings = settings;
    }
}

async fn restore_sign_in(core: Core, client_id: String) {
    match platform::sign_in::read_token().await {
        Ok(Some(token)) => {
            core.api.resume(&client_id, token).await;
            on_signed_in(core).await;
        }
        Ok(None) => core.send_news(News::SignedOut),
        Err(error) => {
            log::warn!("Keyring: {error:#}");
            core.send_news(News::SignInFailed(
                "Couldn't read your sign-in from the keyring. Unlock it, then sign in.".into(),
            ));
            core.send_news(News::SignedOut);
        }
    }
}

async fn sign_in(core: Core, client_id: String) {
    match core.api.sign_in(&client_id).await {
        Ok(()) => on_signed_in(core).await,
        Err(error) => core.send_news(News::SignInFailed(format!("{error:#}"))),
    }
}

async fn skip_to_next(core: Core, remote_commands: mpsc::UnboundedSender<Cmd>, is_remote: bool) {
    if hand_over_next(&core).await {
        tokio::time::sleep(Duration::from_millis(250)).await;
    } else if let Some(track) = final_track(&core) {
        let request = core.play_request.fetch_add(1, Ordering::SeqCst) + 1;
        let similar =
            tokio::time::timeout(Duration::from_secs(8), find_similar_track(&core, &track)).await;
        if core.play_request.load(Ordering::SeqCst) != request {
            return;
        }
        if let Ok(Some(uri)) = similar {
            return send_command(&core, Cmd::PlayUri(uri)).await;
        }
    }
    if is_remote {
        let _ = remote_commands.send(Cmd::Next);
    } else {
        send_command(&core, Cmd::Next).await;
    }
}

async fn check_liked(core: Core, uri: String) {
    let path = format!("/me/library/contains?uris={uri}");
    if let Ok(answer) = core.api.get(&path).await {
        core.send_news(News::Liked(uri, answer[0] == true));
    }
}

async fn add_to_playlist(core: Core, playlist: Card, uris: Vec<String>) {
    if let Err(error) = edit_playlist(&core, Method::POST, &playlist.uri, &uris).await {
        return core.report_error(error);
    }
    core.send_news(News::Toast(format!("Added to {}", playlist.name)));
    core.send_news(News::PlaylistChanged(playlist.uri));
    load_playlists(core).await;
}

/// Spotify always removes every copy of a song, so the ones to keep are put back.
async fn remove_from_playlist(
    core: Core,
    playlist: String,
    mut songs: Vec<PlacedSong>,
    mut copies_left: Vec<PlacedSong>,
) {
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
    // One local file makes Spotify refuse the whole request.
    let count = uris.len();
    uris.retain(|uri| !uri.starts_with("spotify:local:"));
    if uris.len() < count {
        let text = "Songs from your own files can only be removed in Spotify's app";
        core.send_news(News::Toast(text.into()));
    }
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

async fn restore_songs(core: Core, key: String, songs: Vec<PlacedSong>) {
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
        for (position, song) in songs {
            page.tracks.insert(position.min(page.tracks.len()), song);
        }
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
fn group_neighbours(songs: &[PlacedSong], length: usize) -> Vec<(usize, Vec<String>)> {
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

async fn create_playlist(core: Core, name: String, uris: Vec<String>) {
    let body = json!({"name": name, "public": false});
    let created = core
        .api
        .call(Method::POST, "/me/playlists", Some(body))
        .await;
    let result = match created {
        Ok(playlist) if !uris.is_empty() => {
            let uri = playlist["uri"].as_str().unwrap_or_default();
            edit_playlist(&core, Method::POST, uri, &uris).await
        }
        other => other.map(|_| ()),
    };
    match result {
        Ok(()) => core.send_news(News::Toast(format!("Created {name}"))),
        Err(error) => core.report_error(error),
    }
    load_playlists(core).await;
}

async fn rename_playlist(core: Core, uri: String, name: String) {
    let path = format!("/playlists/{}", uri_id(&uri));
    let body = json!({"name": name});
    if let Err(error) = core.api.call(Method::PUT, &path, Some(body)).await {
        core.report_error(error);
    }
    load_playlists(core.clone()).await;
    load_page(core, uri).await;
}

async fn unfollow_playlist(core: Core, uri: String) {
    let path = format!("/me/library?uris={uri}");
    if let Err(error) = core.api.call(Method::DELETE, &path, None).await {
        core.report_error(error);
    }
    load_playlists(core).await;
}

fn parse_devices(answer: &Value) -> Vec<Device> {
    answer["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Device::from_api)
        .collect()
}

async fn list_devices(core: Core) {
    match core.api.get("/me/player/devices").await {
        Ok(answer) => {
            let own_name = soloist::device_name();
            let mut devices = parse_devices(&answer);
            devices.retain(|d| d.name != own_name);
            core.send_news(News::Devices(devices));
        }
        Err(error) => core.report_error(error),
    }
}

async fn fetch_lyrics(core: Core, track: Track) {
    let result = lyrics::fetch(&core.api.http, &core.dirs.cache.join("lyrics"), &track)
        .await
        .map_err(|_| "Couldn't reach the lyrics library.".to_owned());
    core.send_news(News::Lyrics(track.uri, result));
}

/// Extrapolates from the last report, since reports come up to 20 seconds apart.
fn current_position(core: &Core, state: &Playback) -> u64 {
    state.position_ms
        + if state.playing {
            lock(&core.state_updated_at).elapsed().as_millis() as u64
        } else {
            0
        }
}
fn record_position(core: &Core) {
    let state = lock(&core.state).clone();
    let Some(track) = &state.track else { return };
    let mut last = lock(&core.last_played);
    if last.track.as_ref().is_some_and(|t| t.uri == track.uri) {
        let at = current_position(core, &state);
        last.position_ms = if track.duration_ms > 0 {
            at.min(track.duration_ms)
        } else {
            at
        };
    }
}
fn return_to_this_computer(core: &Core) {
    *lock(&core.route) = None;
    core.send_news(News::Route(None));
    let ahead = lock(&core.player_queue).clone().unwrap_or_default();
    core.send_news(News::Player(Event::Queue(ahead)));
}

fn on_playback_change(
    core: &Core,
    state: &Playback,
    playback_tx: &watch::Sender<Playback>,
    last_saved_at: &mut Instant,
) {
    let previous = std::mem::replace(&mut *lock(&core.state), state.clone());
    let track_ended = previous.track.as_ref().is_some_and(|t| {
        t.duration_ms > 0 && current_position(core, &previous) + 1_500 >= t.duration_ms
    });
    *lock(&core.state_updated_at) = Instant::now();
    let _ = playback_tx.send(state.clone());
    let Some(track) = &state.track else { return };
    let track_changed = previous.track.as_ref().map(|t| &t.uri) != Some(&track.uri);
    let mut last = lock(&core.last_played);
    let new = LastPlayed {
        track: Some(track.clone()),
        context: state.context.clone(),
        position_ms: state.position_ms,
    };
    let has_changed = *last != new;
    *last = new;
    if has_changed
        && (track_changed || !state.playing || last_saved_at.elapsed() > Duration::from_secs(30))
    {
        *last_saved_at = Instant::now();
        store::save_json(&core.dirs.state.join("last.json"), &*last);
    }
    drop(last);
    // The same song can be queued twice in a row.
    if track_changed || track_ended && state.position_ms < 5_000 {
        lock(&core.handed_over_during).clear();
    }
    if track_changed {
        let mut recent = lock(&core.recent_uris);
        recent.push_back(track.uri.clone());
        if recent.len() > 100 {
            recent.pop_front();
        }
        drop(recent);
        let picked_by_user = {
            let autoplay = lock(&core.autoplay);
            autoplay.cancelled
                && previous
                    .track
                    .as_ref()
                    .is_some_and(|t| t.uri == autoplay.after_uri)
        };
        if previous.track.is_some()
            && !picked_by_user
            && *lock(&core.sleep) == Some(Sleep::EndOfSong)
        {
            fade_out_and_pause(core.clone());
        }
    }
}
fn on_tick(core: &Core) {
    let state = lock(&core.state).clone();
    prepare_autoplay(core, &state);
    let Some(track) = &state.track else { return };
    let position = current_position(core, &state);
    let remaining = track.duration_ms.saturating_sub(position);
    if state.playing
        && state.repeat != Repeat::Track
        && remaining < 12_000
        && *lock(&core.handed_over_during) != track.uri
        && !lock(&core.queue).is_empty()
    {
        *lock(&core.handed_over_during) = track.uri.clone();
        let core = core.clone();
        tokio::spawn(async move { hand_over_next(&core).await });
    }
    let sleep = *lock(&core.sleep);
    if matches!(sleep, Some(Sleep::At(at)) if Instant::now() >= at)
        || sleep == Some(Sleep::EndOfSong)
            && state.playing
            && track.duration_ms > 0
            && remaining < 700
    {
        fade_out_and_pause(core.clone());
    }
}
/// The current song, if it is the last one and autoplay should follow it.
fn final_track(core: &Core) -> Option<Track> {
    let state = lock(&core.state);
    let is_last = core.keep_playing.load(Ordering::Relaxed)
        && state.repeat == Repeat::Off
        && lock(&core.player_queue).as_ref().is_some_and(Vec::is_empty)
        && !core.is_playing_elsewhere()
        && lock(&core.queue).is_empty()
        && *lock(&core.sleep) != Some(Sleep::EndOfSong);
    state
        .track
        .clone()
        .filter(|t| is_last && uri_kind(&t.uri) == "track")
}
fn cancel_autoplay(core: &Core) {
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
fn prepare_autoplay(core: &Core, state: &Playback) {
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
async fn find_similar_track(core: &Core, track: &Track) -> Option<String> {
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
/// Returns false when the queue is empty.
async fn hand_over_next(core: &Core) -> bool {
    let Some(track) = ({
        let mut queue = lock(&core.queue);
        (!queue.is_empty()).then(|| queue.remove(0))
    }) else {
        return false;
    };
    send_command(core, Cmd::Enqueue(track.uri)).await;
    core.send_news(News::Queue(lock(&core.queue).clone()));
    true
}
/// Restores the volume after pausing.
fn fade_out_and_pause(core: Core) {
    const STEPS: u32 = 10;
    cancel_autoplay(&core);
    let sleep = lock(&core.sleep).take();
    core.send_news(News::SleepEnded);
    tokio::spawn(async move {
        let state = lock(&core.state).clone();
        if !state.playing {
            return;
        }
        if !matches!(sleep, Some(Sleep::At(_))) || core.is_playing_elsewhere() {
            return send_command(&core, Cmd::Pause).await;
        }
        *lock(&core.sleep_fade) = Some(state.volume);
        let volumes = (0..STEPS).rev().map(|step| {
            let volume = state.volume as u32 * step / STEPS;
            (Cmd::Volume(volume as u8), Duration::from_millis(400))
        });
        // The last wait is for the player to report the old volume again.
        let ending = [Cmd::Pause, Cmd::Volume(state.volume)];
        let ending = ending.map(|cmd| (cmd, Duration::from_millis(500)));
        for (cmd, wait) in volumes.chain(ending) {
            if !send_while_fading(&core, cmd) {
                return;
            }
            tokio::time::sleep(wait).await;
        }
        *lock(&core.sleep_fade) = None;
    });
}
/// Returns false once the fade was stopped. Holds the lock, so nothing is sent after that.
fn send_while_fading(core: &Core, cmd: Cmd) -> bool {
    let fade = lock(&core.sleep_fade);
    if fade.is_some() {
        let _ = core.player.send(cmd);
    }
    fade.is_some()
}
/// Someone who uses the player while it fades out is still awake.
fn stop_fade(core: &Core, ask: &Ask) {
    let keeps_volume = match ask {
        Ask::Player(Cmd::Volume(_)) => false,
        Ask::Player(Cmd::Play | Cmd::Next | Cmd::Previous | Cmd::Seek(_))
        | Ask::Play { .. }
        | Ask::UseDevice(_) => true,
        _ => return,
    };
    let Some(volume) = lock(&core.sleep_fade).take() else {
        return;
    };
    if keeps_volume {
        let _ = core.player.send(Cmd::Volume(volume));
    }
    *lock(&core.autoplay) = Autoplay::default();
    if lock(&core.state).playing {
        core.send_news(News::Toast("Sleep timer cancelled".into()));
    }
}
/// Sends to the remote device when there is one, else to the local player.
async fn send_command(core: &Core, cmd: Cmd) {
    let Some(device) = lock(&core.route).clone() else {
        let _ = core.player.send(cmd);
        return;
    };
    expect_on_remote(core, &cmd);
    let to = |path: &str, more: String| format!("/me/player/{path}?device_id={}{more}", device.id);
    let (method, path, body) = match cmd {
        Cmd::Play => (Method::PUT, to("play", String::new()), None),
        Cmd::Pause => (Method::PUT, to("pause", String::new()), None),
        Cmd::Next => (Method::POST, to("next", String::new()), None),
        Cmd::Previous => (Method::POST, to("previous", String::new()), None),
        Cmd::Seek(ms) => (Method::PUT, to("seek", format!("&position_ms={ms}")), None),
        Cmd::Volume(v) => (
            Method::PUT,
            to("volume", format!("&volume_percent={v}")),
            None,
        ),
        Cmd::Shuffle(on) => (Method::PUT, to("shuffle", format!("&state={on}")), None),
        Cmd::Repeat(mode) => (
            Method::PUT,
            to(
                "repeat",
                format!(
                    "&state={}",
                    match mode {
                        Repeat::Off => "off",
                        Repeat::Context => "context",
                        Repeat::Track => "track",
                    }
                ),
            ),
            None,
        ),
        Cmd::Enqueue(uri) => (Method::POST, to("queue", format!("&uri={uri}")), None),
        Cmd::PlayUri(uri) => (
            Method::PUT,
            to("play", String::new()),
            Some(if matches!(uri_kind(&uri), "track" | "episode") {
                json!({"uris":[uri]})
            } else {
                json!({"context_uri":uri})
            }),
        ),
        other => {
            let _ = core.player.send(other);
            return;
        }
    };
    let result = core.api.call(method, &path, body).await;
    *lock(&core.remote_changed_at) = Some(Instant::now());
    if let Err(error) = result {
        *lock(&core.remote_expected) = None;
        core.report_error(error);
    }
}
fn expect_on_remote(core: &Core, cmd: &Cmd) {
    let now = Instant::now();
    *lock(&core.remote_changed_at) = Some(now);
    let mut expected = lock(&core.remote_expected);
    *expected = match cmd {
        Cmd::Play => Some((true, now)),
        Cmd::Pause => Some((false, now)),
        Cmd::Volume(_) | Cmd::Seek(_) | Cmd::Shuffle(_) | Cmd::Repeat(_) => *expected,
        _ => None,
    };
}
/// Whether an answer asked for at `asked_at` still describes the time before a button was pressed.
fn is_old_answer(core: &Core, asked_at: Instant, playing: bool) -> bool {
    /// Spotify may repeat the old state for a moment after it took a command.
    const SPOTIFY_CATCHES_UP_IN: Duration = Duration::from_secs(3);
    let was_changed_since = lock(&core.remote_changed_at).is_some_and(|at| at > asked_at);
    was_changed_since
        || lock(&core.remote_expected).is_some_and(|(expected, at)| {
            expected != playing && at.elapsed() < SPOTIFY_CATCHES_UP_IN
        })
}
/// Sends commands to the remote device in order. Repeated volume and seek commands are collapsed
/// into the latest, because Spotify limits requests.
async fn relay_commands(
    core: Core,
    mut commands: mpsc::UnboundedReceiver<Cmd>,
    states: mpsc::UnboundedSender<Playback>,
) {
    let mut pending = VecDeque::new();
    let mut needs_poll = false;
    loop {
        if pending.is_empty() {
            let next = tokio::time::timeout(
                if needs_poll {
                    Duration::from_millis(500)
                } else {
                    Duration::MAX
                },
                commands.recv(),
            )
            .await;
            match next {
                Ok(Some(cmd)) => pending.push_back(cmd),
                Ok(None) => return,
                Err(_) => {
                    needs_poll = false;
                    tokio::spawn(poll_remote_playback(core.clone(), states.clone()));
                    continue;
                }
            }
        }
        while let Ok(cmd) = commands.try_recv() {
            if matches!(
                (pending.back(), &cmd),
                (Some(Cmd::Volume(_)), Cmd::Volume(_)) | (Some(Cmd::Seek(_)), Cmd::Seek(_))
            ) {
                pending.pop_back();
            }
            pending.push_back(cmd);
        }
        if let Some(cmd) = pending.pop_front() {
            send_command(&core, cmd).await;
        }
        needs_poll = true;
    }
}
/// Every poll counts towards Spotify's limit, so they are only frequent when something is about to
/// change: after a command, and around the end of a song.
fn remote_poll_gap(core: &Core) -> Duration {
    const USUAL: Duration = Duration::from_secs(15);
    const WHEN_CHANGING: Duration = Duration::from_secs(4);
    const COMMAND_SETTLES_IN: Duration = Duration::from_secs(10);
    let was_told =
        lock(&core.remote_changed_at).is_some_and(|at| at.elapsed() < COMMAND_SETTLES_IN);
    let state = lock(&core.state).clone();
    let is_ending = state.playing
        && state.track.as_ref().is_some_and(|t| {
            t.duration_ms > 0
                && current_position(core, &state) + WHEN_CHANGING.as_millis() as u64 > t.duration_ms
        });
    if was_told || is_ending {
        WHEN_CHANGING
    } else {
        USUAL
    }
}
async fn poll_remote_playback(core: Core, states: mpsc::UnboundedSender<Playback>) {
    let asked_at = Instant::now();
    let Ok(answer) = core.api.get("/me/player").await else {
        return;
    };
    if is_old_answer(&core, asked_at, answer["is_playing"] == true) {
        return;
    }
    let Some(device) = Device::from_api(&answer["device"]) else {
        return;
    };
    let Some(known) = lock(&core.route).clone() else {
        return;
    };
    if known.id != device.id && lock(&core.route_changed_at).elapsed() < TRANSFER_GRACE {
        return;
    }
    if device.name == soloist::device_name() {
        return return_to_this_computer(&core);
    }
    if known.id != device.id {
        *lock(&core.route) = Some(device.clone());
        core.send_news(News::Route(Some(device)));
    }
    let _ = states.send(Playback::from_api(&answer));
}
async fn start_backup_player(core: Core) {
    let fetch_devices = async || {
        core.api
            .get("/me/player/devices")
            .await
            .map(|answer| parse_devices(&answer))
    };
    let before = fetch_devices().await.unwrap_or_default();
    let computer_name = platform::computer_name();
    let find_spotify = |found: &[Device], new: bool| {
        found
            .iter()
            .find(|d| d.name == computer_name)
            .or_else(|| {
                found.iter().find(|d| {
                    new && d.kind == "Computer"
                        && d.name != soloist::device_name()
                        && !before.contains(d)
                })
            })
            .cloned()
    };
    let mut device = find_spotify(&before, false);
    if device.is_none() {
        if let Err(error) = platform::spotify_app::open() {
            return core.send_news(News::Toast(error.to_string()));
        }
        core.send_news(News::Toast("Opening Spotify's app".into()));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            device = fetch_devices()
                .await
                .ok()
                .and_then(|found| find_spotify(&found, true));
            if device.is_some() {
                break;
            }
        }
    }
    match device {
        Some(device) => transfer_playback(core, Some(device)).await,
        None => core.send_news(News::Toast(
            "Spotify's app didn't show up. Is it signed in to the same account?".into(),
        )),
    }
}
async fn transfer_playback(core: Core, target: Option<Device>) {
    let playing = lock(&core.state).playing;
    *lock(&core.route_changed_at) = Instant::now();
    *lock(&core.remote_changed_at) = Some(Instant::now());
    *lock(&core.remote_expected) = None;
    let result = async {
        let id = match &target {
            Some(there) => there.id.clone(),
            None => {
                let _ = core.player.send(Cmd::Activate);
                local_device_id(&core).await?
            }
        };
        core.api
            .call(
                Method::PUT,
                "/me/player",
                Some(json!({"device_ids":[id],"play":playing})),
            )
            .await
            .map(|_| ())
    }
    .await;
    match result {
        Ok(()) => {
            *lock(&core.route_changed_at) = Instant::now();
            if target.is_none() {
                return return_to_this_computer(&core);
            }
            *lock(&core.route) = target.clone();
            core.send_news(News::Route(target));
        }
        Err(error) => core.report_error(error),
    }
}
/// The most songs Spotify takes in one library request.
const LIBRARY_BATCH_SIZE: usize = 40;
const SEARCH_BATCH_SIZE: usize = 10;
/// Spotify refuses to search past this.
const MAX_SEARCH_RESULTS: usize = 1000;

async fn set_liked(core: Core, uris: Vec<String>, on: bool) {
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
    page.tracks.retain(|t| !uris.contains(&t.uri));
    for (place, song) in copies_left {
        page.tracks.insert(place.min(page.tracks.len()), song);
    }
    page.card.count = page
        .card
        .count
        .saturating_sub(before.saturating_sub(page.tracks.len()) as u32);
    if page.done && page.tracks.len() != before {
        store::save_json(&file, &page);
    }
}
/// The most songs Spotify takes in one playlist request.
const PLAYLIST_BATCH_SIZE: usize = 100;
async fn edit_playlist(
    core: &Core,
    method: Method,
    playlist: &str,
    uris: &[String],
) -> Result<(), ApiError> {
    for batch in uris.chunks(PLAYLIST_BATCH_SIZE) {
        let body = if method == Method::DELETE {
            json!({"items":batch.iter().map(|u| json!({"uri":u})).collect::<Vec<_>>()})
        } else {
            json!({"uris":batch})
        };
        core.api
            .call(
                method.clone(),
                &format!("/playlists/{}/items", uri_id(playlist)),
                Some(body),
            )
            .await?;
    }
    Ok(())
}

async fn move_in_playlist(core: Core, playlist: String, version: String, moves: Vec<Move>) {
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

async fn on_signed_in(core: Core) {
    let known = lock(&core.account).clone();
    if !known.id.is_empty() {
        core.send_news(News::Account(known));
    }
    let mut backoff = crate::spotify::Backoff::new(Duration::from_secs(3), Duration::from_secs(60));
    loop {
        match core.api.get("/me").await {
            Ok(me) => {
                let id = me["id"].as_str().unwrap_or_default().to_owned();
                let account = Account {
                    name: me["display_name"].as_str().unwrap_or(&id).to_owned(),
                    premium: me["product"].as_str().is_none_or(|p| p == "premium"),
                    id,
                };
                store::save_json(&core.dirs.cache.join("account.json"), &account);
                *lock(&core.account) = account.clone();
                core.send_news(News::Account(account));
                break;
            }
            Err(ApiError::SignedOut) => return core.send_news(News::SignedOut),
            Err(ApiError::Refused(code, why)) => {
                core.send_news(News::SignInFailed(format!(
                    "Spotify said no: {why} ({code})"
                )));
                return core.send_news(News::SignedOut);
            }
            Err(error) => {
                core.send_news(News::SignInDelayed(error.to_string()));
                tokio::time::sleep(backoff.next_delay()).await;
            }
        }
    }
    let known: Vec<Card> = store::load_json(&core.page_path("playlists"));
    if !known.is_empty() {
        core.send_news(News::Playlists(known));
    }
    load_playlists(core).await;
}

async fn load_playlists(core: Core) {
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

async fn resume_last_played(core: Core) {
    let last = lock(&core.last_played).clone();
    let Some(track) = last.track else {
        return core.send_news(News::PlayFailed);
    };
    // A radio is mixed anew each time, so it can't be opened at the song that was playing.
    let context = if last.context.is_empty() || is_radio(&last.context) {
        track.uri.clone()
    } else {
        last.context
    };
    // Fallback for contexts that can't be opened at a given song.
    let page: Content = store::load_json(&core.page_path(if uri_kind(&context) == "collection" {
        "liked"
    } else {
        &context
    }));
    let around = page
        .tracks
        .iter()
        .skip_while(|t| t.uri != track.uri)
        .take(500)
        .map(|t| t.uri.clone())
        .collect();
    play(
        core,
        context,
        Some(track.uri),
        false,
        around,
        last.position_ms,
    )
    .await;
}

async fn play(
    core: Core,
    context: String,
    from: Option<String>,
    shuffle: bool,
    around: Vec<String>,
    position: u64,
) {
    let load_id = core.play_request.fetch_add(1, Ordering::SeqCst) + 1;
    let context = if context == "liked" {
        core.liked_songs_uri()
    } else {
        context
    };
    let single = matches!(uri_kind(&context), "track" | "episode");
    let is_player_starting = || {
        !core.is_playing_elsewhere()
            && matches!(
                *lock(&core.status),
                Status::Starting | Status::Restarting | Status::Downloading(_)
            )
    };
    if is_player_starting() {
        let _ = core.player.send(Cmd::Retry);
    }
    for _ in 0..300 {
        if !is_player_starting() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        if core.play_request.load(Ordering::SeqCst) != load_id {
            return;
        }
    }
    if shuffle {
        send_command(&core, Cmd::Shuffle(true)).await;
    }
    // The local player is faster and works when the Web API is down. It continues with similar
    // songs afterwards, so skip it when playback should stop.
    let must_stop_after = uri_kind(&context) == "track"
        && !core.keep_playing.load(Ordering::Relaxed)
        && !core.is_playing_elsewhere();
    if position == 0 && !context.is_empty() && (single || from.is_none()) && !must_stop_after {
        return send_command(&core, Cmd::PlayUri(context)).await;
    }
    let is_custom_order = context.is_empty();
    let mut body = if is_custom_order {
        json!({"uris":around})
    } else if single {
        json!({"uris":[context]})
    } else {
        json!({"context_uri":context})
    };
    if let (false, false, Some(from)) = (single, is_custom_order, &from) {
        body["offset"] = json!({"uri":from});
    }
    if position > 0 {
        body["position_ms"] = json!(position);
    }
    let mut result = start_playback(&core, load_id, &body).await;
    if matches!(result, Err(ApiError::Refused(400 | 403, _)))
        && let Some(from) = &from
    {
        // This context can't be opened at a given song, so send the songs themselves.
        let at = around.iter().position(|u| u == from).unwrap_or(0);
        let uris: Vec<_> = if around.is_empty() {
            vec![from.clone()]
        } else {
            around[at..].iter().take(500).cloned().collect()
        };
        result = start_playback(&core, load_id, &json!({"uris":uris,"position_ms":position})).await;
    }
    if let Err(error) = result
        && core.play_request.load(Ordering::SeqCst) == load_id
    {
        core.send_news(News::PlayFailed);
        let mut state = lock(&core.state).clone();
        if state.track.is_some() {
            state.position_ms = current_position(&core, &state);
            core.send_news(News::Player(Event::State(state)));
        }
        core.report_error(error);
    }
}
async fn start_playback(core: &Core, request: u64, body: &Value) -> Result<(), ApiError> {
    for attempt in 0..2 {
        let device = target_device_id(core).await?;
        *lock(&core.remote_changed_at) = Some(Instant::now());
        *lock(&core.remote_expected) = None;
        if core.play_request.load(Ordering::SeqCst) != request {
            return Ok(());
        }
        match core
            .api
            .call(
                Method::PUT,
                &format!("/me/player/play?device_id={device}"),
                Some(body.clone()),
            )
            .await
        {
            Err(ApiError::Refused(404, _)) if attempt == 0 => *lock(&core.device_id) = None,
            other => return other.map(|_| ()),
        }
    }
    Ok(())
}
async fn target_device_id(core: &Core) -> Result<String, ApiError> {
    if let Some(device) = lock(&core.route).clone() {
        return Ok(device.id);
    }
    local_device_id(core).await
}
async fn local_device_id(core: &Core) -> Result<String, ApiError> {
    if let Some(id) = lock(&core.device_id).clone() {
        return Ok(id);
    }
    let name = soloist::device_name();
    for attempt in 0..6 {
        let answer = core.api.get("/me/player/devices").await?;
        let found = answer["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["name"] == name.as_str())
            .and_then(|d| d["id"].as_str());
        if let Some(found) = found {
            *lock(&core.device_id) = Some(found.to_owned());
            return Ok(found.to_owned());
        }
        if attempt == 0 {
            let _ = core.player.send(Cmd::Activate);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(ApiError::Refused(
        404,
        "the player isn't connected yet".into(),
    ))
}

/// Version 0.1.0 kept a list of the songs played on this computer.
fn delete_play_count(core: &Shared) {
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
async fn load_page(core: Core, key: String) {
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
        _ if key == "home" => load_home(&core).await,
        _ if key == "library" => load_library(&core).await,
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
            if content != saved {
                store::save_json(&file, &content);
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
fn parse_tracks(list: &Value) -> Vec<Track> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Track::from_api(t, None))
        .collect()
}
fn non_empty_shelves(list: Vec<(&str, Vec<Card>)>) -> Vec<(String, Vec<Card>)> {
    list.into_iter()
        .filter(|(_, c)| !c.is_empty())
        .map(|(n, c)| (n.to_owned(), c))
        .collect()
}

async fn load_home(core: &Core) -> Result<Option<Content>, ApiError> {
    let api = &core.api;
    let (recent, top, artists, albums) = tokio::join!(
        api.get("/me/player/recently-played?limit=50"),
        api.get("/me/top/tracks?time_range=short_term&limit=30"),
        api.get("/me/top/artists?time_range=medium_term&limit=20"),
        api.get("/me/albums?limit=30"),
    );
    // Missing shelves are fine unless all of them are missing.
    if let (Err(error), Err(_), Err(_), Err(_)) = (&recent, &top, &artists, &albums) {
        return Err(error.clone());
    }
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
async fn load_followed_artists(core: &Core) -> Result<Vec<Value>, ApiError> {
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
async fn load_library(core: &Core) -> Result<Option<Content>, ApiError> {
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
async fn load_search(core: &Core, words: &str) -> Result<Option<Content>, ApiError> {
    if let Some(uri) = parse_link(words).filter(|uri| uri_kind(uri) == "track") {
        return load_song(core, &uri).await;
    }
    find_results(core, words, 0).await.map(Some)
}
async fn load_more_results(core: Core, key: String, from: usize) {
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
async fn artist_top_tracks(core: &Core, uri: &str, name: &str) -> Vec<Track> {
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

fn parse_song_page(page: &Value) -> Vec<Track> {
    page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Track::from_api(
                if i["item"].is_object() {
                    &i["item"]
                } else {
                    &i["track"]
                },
                None,
            )
        })
        .collect()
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
    let mut card = if liked {
        Card {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            ..Default::default()
        }
    } else {
        Card::from_api(&core.api.get(&format!("/playlists/{}", uri_id(key))).await?)
            .unwrap_or_default()
    };
    if !liked
        && saved.done
        && saved.error.is_none()
        && !card.version.is_empty()
        && saved.card.version == card.version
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
            core.api
                .get(&format!("{base}?limit={PAGE}&offset={offset}"))
                .await
        })
        .buffered(3);
    while let Some(page) = pages.next().await {
        if !core.is_latest_load(key, load_id) {
            return Ok(None);
        }
        let more = match page {
            Ok(page) => parse_song_page(&page),
            Err(error) if is_first_load => {
                core.report_error(error);
                core.send_news(News::MoreTracks(key.to_owned(), vec![], true));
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
        done: true,
        ..Default::default()
    };
    if is_first_load && !done {
        core.send_news(News::MoreTracks(key.to_owned(), vec![], true));
        store::save_json(&core.page_path(key), &content);
        return Ok(None);
    }
    Ok(Some(content))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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
                        let mut log = lock(&log);
                        log.push(format!("{line} {body}"));
                        log.iter()
                            .filter(|l| l.starts_with(&format!("{line} ")))
                            .count()
                    };
                    let (code, value) = answer(&line, body, times);
                    let value = value.to_string();
                    let response = format!(
                        "HTTP/1.1 {code} X\r\nRetry-After: 1\r\nConnection: close\r\n\
                         Content-Length: {}\r\n\r\n{value}",
                        value.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        api.resume("id", "refresh".into()).await;
        let root =
            std::env::temp_dir().join(format!("ghostify-core-{:016x}", rand::random::<u64>()));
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
            page_loads: Default::default(),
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

    #[tokio::test]
    async fn the_old_list_of_played_songs_is_deleted_and_nothing_else() {
        let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
        let old = [
            core.dirs.state.join("history.jsonl"),
            core.page_path("replay:here"),
        ];
        let kept = [
            core.dirs.state.join("last.json"),
            core.page_path("replay:short_term"),
        ];
        for file in old.iter().chain(&kept) {
            std::fs::write(file, "{}").unwrap();
        }
        delete_play_count(&core);
        delete_play_count(&core);
        assert!(old.iter().all(|f| !f.exists()));
        assert!(kept.iter().all(|f| f.exists()));
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_library_lists_every_followed_artist() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                return token();
            }
            if line.contains("/me/albums") {
                return (200, json!({"items": []}));
            }
            let first = line
                .split_once("after=")
                .map_or(0, |(_, last)| last.parse::<usize>().unwrap() + 1);
            let last = (first + 50).min(130);
            let items: Vec<_> = (first..last)
                .map(|n| json!({"uri": format!("spotify:artist:{n}"), "name": format!("Artist {n}")}))
                .collect();
            let next = (last < 130).then_some("more");
            let after = (last < 130).then(|| (last - 1).to_string());
            (
                200,
                json!({"artists": {"items": items, "next": next, "cursors": {"after": after}}}),
            )
        })
        .await;
        let library = load_library(&core).await.unwrap().unwrap();
        let (name, artists) = &library.shelves[0];
        assert_eq!((name.as_str(), artists.len()), ("Artists", 130));
        assert_eq!(artists[129].name, "Artist 129");
        done(&core);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_half_loaded_library_never_replaces_the_saved_one() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            l if l.contains("/me/albums") => (200, json!({"items": []})),
            l if l.contains("after=") => (500, json!({})),
            _ => (
                200,
                json!({"artists": {
                    "items": [{"uri": "spotify:artist:0", "name": "Artist 0"}],
                    "next": "more",
                    "cursors": {"after": "0"},
                }}),
            ),
        })
        .await;
        let artist = |n: usize| Card {
            uri: format!("spotify:artist:{n}"),
            name: format!("Artist {n}"),
            ..Default::default()
        };
        let saved = Content {
            shelves: vec![("Artists".into(), (0..60).map(artist).collect())],
            done: true,
            ..Default::default()
        };
        store::save_json(&core.page_path("library"), &saved);
        load_page(core.clone(), "library".into()).await;
        let kept: Content = store::load_json(&core.page_path("library"));
        assert_eq!(kept.shelves[0].1.len(), 60);
        assert_eq!(heard.try_iter().count(), 1);
        done(&core);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn long_playlists_arrive_whole_and_in_order_even_when_spotify_stumbles() {
        let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (
                200,
                json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v1","images":[]}),
            ),
            l if l.contains("offset=50") && times == 1 => (429, json!({})),
            l if l.contains("offset=100") && times == 1 => (502, json!({})),
            l if l.contains("offset=0") && times == 1 => (401, json!({})),
            l => {
                let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
                let items: Vec<_> = (offset..(offset + 50).min(130))
                    .map(|n| json!({"item":song(n)}))
                    .collect();
                (200, json!({"items":items,"total":130}))
            }
        })
        .await;
        load_page(core.clone(), "spotify:playlist:p".into()).await;
        let mut names = vec![];
        let mut finished = false;
        for news in heard.try_iter() {
            match news {
                News::Page(_, page) => names = page.tracks,
                News::MoreTracks(_, more, end) => {
                    names.extend(more);
                    finished |= end;
                }
                _ => {}
            }
        }
        assert!(finished);
        assert_eq!(
            names.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
            (0..130).map(|n| format!("Song {n}")).collect::<Vec<_>>()
        );
        let before = lock(&seen).len();
        load_page(core.clone(), "spotify:playlist:p".into()).await;
        assert_eq!(lock(&seen).len(), before + 1);
        assert!(
            matches!(heard.try_iter().next(), Some(News::Page(_, page)) if page.tracks.len() == 130)
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_that_wont_open_in_the_middle_is_played_song_by_song() {
        let (core, heard, seen, _cmds) = pretend(|line, body, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (
                200,
                json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
            ),
            _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
            _ => (204, Value::Null),
        })
        .await;
        let around = ["a", "b", "c"]
            .map(|n| format!("spotify:track:{n}"))
            .to_vec();
        play(
            core.clone(),
            "liked".into(),
            Some("spotify:track:b".into()),
            false,
            around,
            0,
        )
        .await;
        let last = lock(&seen).last().unwrap().clone();
        assert!(
            last.starts_with("PUT /me/player/play?device_id=d ")
                && last.contains(r#""uris":["spotify:track:b","spotify:track:c"]"#),
            "{last}"
        );
        assert!(heard.try_iter().next().is_none());
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_slow_failure_still_gets_its_pause() {
        let (core, _heard, seen, _cmds) = pretend(|_, _, _| {
            think(3_200);
            (503, json!({}))
        })
        .await;
        for _ in 0..5 {
            assert_eq!(core.api.get("/me").await, Err(ApiError::Offline));
        }
        assert_eq!(lock(&seen).len(), 1);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_player_is_reported_and_an_outage_isnt_hammered() {
        let (core, heard, seen, mut cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                token()
            } else {
                (200, json!({"devices":[]}))
            }
        })
        .await;
        play(
            core.clone(),
            "spotify:album:a".into(),
            Some("spotify:track:b".into()),
            false,
            vec![],
            0,
        )
        .await;
        assert!(matches!(cmds.try_recv(), Ok(Cmd::Activate)));
        assert!(matches!(heard.try_iter().next(), Some(News::PlayFailed)));
        assert!(lock(&seen).len() < 10);
        done(&core);

        let (core, _heard, seen, _cmds) = pretend(|_, _, _| (503, json!({}))).await;
        for _ in 0..50 {
            assert_eq!(core.api.get("/me").await, Err(ApiError::Offline));
        }
        assert_eq!(lock(&seen).len(), 1);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_account_goes_back_to_the_sign_in_page_with_the_reason() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                token()
            } else {
                (403, json!({"error":{"message":"not registered"}}))
            }
        })
        .await;
        *lock(&core.account) = Account::default();
        on_signed_in(core.clone()).await;
        let news: Vec<_> = heard.try_iter().collect();
        assert!(matches!(
            &news[..],
            [News::SignInFailed(why), News::SignedOut] if why.contains("not registered")
        ));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_break_during_sign_in_is_explained_until_it_is_over() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "GET /me" if times <= 3 => (429, json!({})),
            "GET /me" => (200, json!({"id":"me"})),
            _ => (200, json!({"items":[]})),
        })
        .await;
        *lock(&core.account) = Account::default();
        on_signed_in(core.clone()).await;
        let news: Vec<_> = heard.try_iter().collect();
        assert!(matches!(
            &news[..],
            [News::SignInDelayed(why), News::Account(_), ..] if why.contains("break")
        ));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn another_device_is_asked_less_often_when_nothing_is_about_to_change() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            _ => (204, Value::Null),
        })
        .await;
        let gap = |position_ms: u64, playing: bool| {
            *lock(&core.state) = Playback {
                playing,
                ..at("spotify:track:a", position_ms)
            };
            *lock(&core.state_updated_at) = Instant::now();
            remote_poll_gap(&core).as_secs()
        };
        assert_eq!(gap(60_000, true), 15);
        assert_eq!(gap(198_000, true), 4);
        assert_eq!(gap(198_000, false), 15);

        transfer_playback(core.clone(), Some(phone())).await;
        *lock(&core.remote_changed_at) = None;
        assert_eq!(gap(60_000, true), 15);
        send_command(&core, Cmd::Pause).await;
        assert_eq!(gap(60_000, true), 4);
        *lock(&core.remote_changed_at) = Some(Instant::now() - Duration::from_secs(11));
        assert_eq!(gap(60_000, true), 15);
        done(&core);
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
    #[tokio::test(flavor = "multi_thread")]
    async fn our_queue_is_handed_over_one_song_at_a_time_near_the_end() {
        let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        *lock(&core.queue) = vec![named("x"), named("y")];
        on_playback_change(&core, &at("a", 100_000), &now, &mut saved);
        on_tick(&core);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(cmds.try_recv().is_err(), "too early");
        on_playback_change(&core, &at("a", 192_000), &now, &mut saved);
        for _ in 0..4 {
            on_tick(&core);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::Enqueue("x".into())));
        assert!(cmds.try_recv().is_err(), "only one per song");
        assert!(
            heard
                .try_iter()
                .any(|n| matches!(n, News::Queue(q) if q.len() == 1))
        );
        on_playback_change(&core, &at("x", 195_000), &now, &mut saved);
        on_tick(&core);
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
        on_playback_change(&core, &at("a", 100_000), &now, &mut saved);
        on_tick(&core);
        assert!(lock(&core.sleep).is_some());
        on_playback_change(&core, &at("a", 199_600), &now, &mut saved);
        on_tick(&core);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::Pause));
        assert!(heard.try_iter().any(|n| matches!(n, News::SleepEnded)));
        *lock(&core.sleep) = Some(Sleep::At(Instant::now()));
        on_tick(&core);
        tokio::time::sleep(Duration::from_millis(5200)).await;
        let sent: Vec<_> = std::iter::from_fn(|| cmds.try_recv().ok()).collect();
        assert_eq!(sent.first(), Some(&Cmd::Volume(36)));
        assert_eq!(sent[sent.len() - 2..], [Cmd::Pause, Cmd::Volume(40)]);
        done(&core);
    }
    /// Starts the fade and does `ask` in the middle of it. Returns what the player was told after.
    async fn during_the_fade(ask: Ask) -> Vec<Cmd> {
        let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (asks, tell) = live(&core);
        let playing = at("spotify:track:a", 100_000);
        tell.send(Event::State(playing.clone())).unwrap();
        nap(100).await;
        asks.send(Ask::Sleep(Some(Sleep::At(Instant::now()))))
            .unwrap();
        nap(1500).await;
        assert!(sent(&mut cmds).contains(&Cmd::Volume(36)));

        let quieter = Playback {
            volume: 36,
            ..playing
        };
        tell.send(Event::State(quieter)).unwrap();
        nap(50).await;
        let shown = heard.try_iter().filter_map(|news| match news {
            News::Player(Event::State(state)) => Some(state.volume),
            _ => None,
        });
        assert_eq!(shown.last(), Some(40), "the slider stays where it was");

        sent(&mut cmds);
        asks.send(ask).unwrap();
        nap(4500).await;
        done(&core);
        sent(&mut cmds)
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn using_the_player_while_it_fades_out_cancels_the_sleep_timer() {
        let (played, turned_up) = tokio::join!(
            during_the_fade(Ask::Player(Cmd::Play)),
            during_the_fade(Ask::Player(Cmd::Volume(70))),
        );
        assert_eq!(played, [Cmd::Volume(40), Cmd::Play]);
        assert_eq!(turned_up, [Cmd::Volume(70)]);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn commands_follow_the_music_to_another_device() {
        let (core, heard, seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player" => (
                200,
                json!({
                    "device": {
                        "id": "p", "name": "Phone", "type": "Smartphone", "volume_percent": 30,
                    },
                    "is_playing": true,
                    "progress_ms": 5000,
                    "item": song(1),
                }),
            ),
            _ => (204, Value::Null),
        })
        .await;
        let phone = Device {
            id: "p".into(),
            name: "Phone".into(),
            kind: "Smartphone".into(),
            active: false,
        };
        *lock(&core.state) = at("a", 0);
        transfer_playback(core.clone(), Some(phone)).await;
        assert!(
            heard
                .try_iter()
                .any(|n| matches!(n, News::Route(Some(d)) if d.name == "Phone"))
        );
        send_command(&core, Cmd::Seek(9000)).await;
        play(
            core.clone(),
            "spotify:album:z".into(),
            None,
            false,
            vec![],
            0,
        )
        .await;
        assert!(cmds.try_recv().is_err(), "nothing goes to the player here");
        let log = lock(&seen).clone();
        assert!(
            log.iter()
                .any(|l| l.starts_with("PUT /me/player ") && l.contains(r#""play":true"#)),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|l| l.starts_with("PUT /me/player/seek?device_id=p&position_ms=9000")),
            "{log:?}"
        );
        assert!(
            log.last()
                .unwrap()
                .contains(r#""context_uri":"spotify:album:z""#),
            "{log:?}"
        );
        let (far, mut states) = mpsc::unbounded_channel();
        poll_remote_playback(core.clone(), far).await;
        let state = states.try_recv().unwrap();
        assert_eq!(
            (
                state.volume,
                state.position_ms,
                state.track.unwrap().name.as_str()
            ),
            (30, 5000, "Song 1")
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn big_playlist_edits_go_a_hundred_at_a_time() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                token()
            } else {
                (200, json!({"snapshot_id":"s"}))
            }
        })
        .await;
        let uris: Vec<String> = (0..230).map(|n| format!("spotify:track:{n}")).collect();
        edit_playlist(&core, Method::DELETE, "spotify:playlist:p", &uris)
            .await
            .unwrap();
        let log = lock(&seen).clone();
        let edits: Vec<_> = log
            .iter()
            .filter(|l| l.starts_with("DELETE /playlists/p/items "))
            .collect();
        assert_eq!(
            edits
                .iter()
                .map(|l| l.matches("spotify:track:").count())
                .collect::<Vec<_>>(),
            [100, 100, 30]
        );
        assert!(edits[0].contains(r#""items":[{"uri":"spotify:track:0"}"#));
        done(&core);
    }
    /// Runs the real main loop; the test plays the part of the player.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_from_before_a_press_doesnt_undo_it() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "GET /me/player" => {
                think(300);
                let device = json!({"id": "p", "name": "Phone", "type": "Smartphone"});
                (
                    200,
                    json!({"device": device, "is_playing": times == 1, "item": song(1)}),
                )
            }
            _ => (200, json!({})),
        })
        .await;
        *lock(&core.route) = Some(phone());
        let (tell, mut states) = mpsc::unbounded_channel();
        let poll = tokio::spawn(poll_remote_playback(core.clone(), tell.clone()));
        nap(100).await;
        send_command(&core, Cmd::Pause).await;
        poll.await.unwrap();
        assert!(states.try_recv().is_err(), "it still said playing");
        poll_remote_playback(core.clone(), tell).await;
        assert!(states.try_recv().is_ok(), "later answers count");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_phone_that_is_slow_to_pause_isnt_shown_playing_again() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "PUT /me/player/pause?device_id=p" if times == 2 => (403, json!({})),
            "GET /me/player" => {
                let device = json!({"id": "p", "name": "Phone", "type": "Smartphone"});
                let state = json!({"device": device, "is_playing": true, "item": song(1)});
                (200, state)
            }
            _ => (200, json!({})),
        })
        .await;
        *lock(&core.route) = Some(phone());
        let (tell, mut states) = mpsc::unbounded_channel();
        send_command(&core, Cmd::Pause).await;
        poll_remote_playback(core.clone(), tell.clone()).await;
        assert!(states.try_recv().is_err(), "Spotify hadn't caught up");

        send_command(&core, Cmd::Pause).await;
        poll_remote_playback(core.clone(), tell).await;
        assert!(states.try_recv().is_ok(), "the phone refused to pause");
        done(&core);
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

    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_opened_twice_while_it_loads_has_each_song_once() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (
                200,
                json!({"uri": "spotify:playlist:p", "name": "Mine", "snapshot_id": "v1"}),
            ),
            l => {
                think(40);
                let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
                let items: Vec<_> = (offset..(offset + 50).min(330))
                    .map(|n| json!({"item": song(n)}))
                    .collect();
                (200, json!({"items": items, "total": 330}))
            }
        })
        .await;
        let (ask, _tell) = live(&core);
        for _ in 0..2 {
            ask.send(Ask::Load("spotify:playlist:p".into())).unwrap();
            nap(70).await;
        }
        nap(1200).await;
        let mut shown = vec![];
        for news in heard.try_iter() {
            match news {
                News::Page(_, page) => shown = page.tracks,
                News::MoreTracks(_, more, _) => shown.extend(more),
                _ => {}
            }
        }
        assert_eq!(shown.len(), 330);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_taken_off_a_list_doesnt_flash_back() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "DELETE /playlists/p/items" => (200, json!({"snapshot_id":"v2"})),
            "GET /playlists/p" => (
                200,
                json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v2"}),
            ),
            l if l.starts_with("GET /playlists/p/items") => songs_of(&["a", "c"]),
            l if l.starts_with("GET /me/tracks") => songs_of(&["a", "c"]),
            _ => (200, json!({})),
        })
        .await;
        for key in ["spotify:playlist:p", "liked"] {
            kept(&core, key, &["a", "b", "c"]);
        }
        let (ask, _tell) = live(&core);
        ask.send(Ask::RemoveFromPlaylist {
            playlist: "spotify:playlist:p".into(),
            songs: vec![(1, named("spotify:track:b"))],
            copies_left: vec![],
        })
        .unwrap();
        ask.send(Ask::Like(vec!["spotify:track:b".into()], false))
            .unwrap();
        nap(300).await;
        ask.send(Ask::Load("liked".into())).unwrap();
        nap(300).await;
        let pages: Vec<_> = heard
            .try_iter()
            .filter_map(|n| {
                if let News::Page(key, page) = n {
                    Some((key, page))
                } else {
                    None
                }
            })
            .collect();
        for key in ["spotify:playlist:p", "liked"] {
            let pages: Vec<_> = pages
                .iter()
                .filter(|(k, _)| k == key)
                .map(|(_, p)| (uris(&p.tracks), p.card.count))
                .collect();
            assert!(
                !pages.is_empty()
                    && pages
                        .iter()
                        .all(|p| *p == (vec!["spotify:track:a", "spotify:track:c"], 2)),
                "{key}: {pages:?}"
            );
        }
        done(&core);
    }
    /// A playlist that behaves like Spotify's: removing a song removes all its copies.
    fn pretend_playlist(
        list: &Arc<Mutex<Vec<String>>>,
        most_adds: usize,
    ) -> impl Fn(&str, &str, usize) -> (u16, Value) + Send + Sync + 'static {
        let list = list.clone();
        move |line: &str, body: &str, times: usize| {
            let mut list = lock(&list);
            let body: Value = serde_json::from_str(body).unwrap_or_default();
            match line {
                "POST /token" => token(),
                "DELETE /playlists/p/items" => {
                    let gone = body["items"].as_array().unwrap();
                    list.retain(|uri| gone.iter().all(|item| item["uri"] != uri.as_str()));
                    (200, json!({}))
                }
                "POST /playlists/p/items" if times <= most_adds => {
                    let place = body["position"].as_u64().unwrap() as usize;
                    let uris = body["uris"].as_array().unwrap();
                    let uris = uris.iter().map(|uri| uri.as_str().unwrap().to_owned());
                    list.splice(place..place, uris);
                    (200, json!({}))
                }
                "POST /playlists/p/items" => (403, json!({})),
                "GET /playlists/p" => (
                    200,
                    json!({"uri": "spotify:playlist:p", "snapshot_id": format!("new{times}")}),
                ),
                line if line.starts_with("GET /playlists/p/items") => {
                    let names: Vec<&str> = list.iter().map(|uri| uri_id(uri)).collect();
                    songs_of(&names)
                }
                _ => (200, json!({})),
            }
        }
    }
    fn list_of(names: &[&str]) -> Arc<Mutex<Vec<String>>> {
        let uri = |name: &&str| format!("spotify:track:{name}");
        Arc::new(Mutex::new(names.iter().map(uri).collect()))
    }
    fn placed(songs: &[(usize, &str)]) -> Vec<PlacedSong> {
        let song =
            |(place, name): &(usize, &str)| (*place, named(&format!("spotify:track:{name}")));
        songs.iter().map(song).collect()
    }
    fn names_in(list: &Mutex<Vec<String>>) -> String {
        lock(list).iter().map(|uri| uri_id(uri)).collect()
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn removing_one_copy_keeps_the_others_in_place_even_twice_in_a_row() {
        let list = list_of(&["a", "b", "a", "c", "a"]);
        let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, usize::MAX)).await;
        let key = "spotify:playlist:p";
        kept(&core, key, &["a", "b", "a", "c", "a"]);
        let (ask, _tell) = live(&core);
        ask.send(Ask::RemoveFromPlaylist {
            playlist: key.into(),
            songs: placed(&[(2, "a")]),
            copies_left: placed(&[(0, "a"), (4, "a")]),
        })
        .unwrap();
        ask.send(Ask::RemoveFromPlaylist {
            playlist: key.into(),
            songs: placed(&[(0, "a")]),
            copies_left: placed(&[(3, "a")]),
        })
        .unwrap();
        nap(500).await;
        assert_eq!(names_in(&list), "bca");
        let saved: Content = store::load_json(&core.page_path(key));
        assert_eq!(
            uris(&saved.tracks),
            ["spotify:track:b", "spotify:track:c", "spotify:track:a"]
        );
        let removed: Vec<_> = heard
            .try_iter()
            .filter_map(|news| match news {
                News::SongsRemoved(_, songs) => Some(songs),
                _ => None,
            })
            .collect();
        assert_eq!(removed, [placed(&[(2, "a")]), placed(&[(0, "a")])]);
        for songs in removed.into_iter().rev() {
            let key = key.into();
            ask.send(Ask::RestoreSongs { key, songs }).unwrap();
        }
        nap(500).await;
        assert_eq!(names_in(&list), "abaca");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn undo_offers_the_copies_that_couldnt_be_put_back() {
        let list = list_of(&["a", "b", "a"]);
        let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, 0)).await;
        let key = "spotify:playlist:p";
        remove_from_playlist(
            core.clone(),
            key.into(),
            placed(&[(2, "a")]),
            placed(&[(0, "a")]),
        )
        .await;
        assert_eq!(names_in(&list), "b");
        let offered = heard.try_iter().find_map(|news| match news {
            News::SongsRemoved(_, songs) => Some(songs),
            _ => None,
        });
        assert_eq!(offered, Some(placed(&[(0, "a"), (2, "a")])));
        nap(200).await;
        done(&core);
    }
    fn offered_to_undo(heard: &std_mpsc::Receiver<News>) -> Vec<PlacedSong> {
        let songs = heard.try_iter().find_map(|news| match news {
            News::SongsRemoved(_, songs) => Some(songs),
            _ => None,
        });
        songs.unwrap_or_default()
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn undo_leaves_out_the_copies_that_are_already_back() {
        let list = list_of(&["a", "b", "a", "c", "a"]);
        let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, 1)).await;
        let key = "spotify:playlist:p";
        let copies_left = placed(&[(0, "a"), (4, "a")]);
        remove_from_playlist(core.clone(), key.into(), placed(&[(2, "a")]), copies_left).await;
        assert_eq!(names_in(&list), "abc");
        assert_eq!(offered_to_undo(&heard), placed(&[(2, "a"), (4, "a")]));
        nap(200).await;
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn songs_spotify_refused_to_remove_arent_offered_to_undo() {
        let names: Vec<String> = (0..150).map(|n| format!("{n:03}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let list = list_of(&names);
        let answer = pretend_playlist(&list, usize::MAX);
        let (core, heard, _seen, _cmds) = pretend(move |line, body, times| {
            if line.starts_with("DELETE") && times == 2 {
                return (403, json!({}));
            }
            answer(line, body, times)
        })
        .await;
        let all: Vec<_> = names.iter().copied().enumerate().collect();
        let key = "spotify:playlist:p";
        remove_from_playlist(core.clone(), key.into(), placed(&all), vec![]).await;
        assert_eq!(lock(&list).len(), 50);
        assert_eq!(offered_to_undo(&heard), placed(&all[..100]));
        nap(200).await;
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_local_file_doesnt_stop_the_other_songs_from_being_removed() {
        let list = list_of(&["a", "b"]);
        let answer = pretend_playlist(&list, usize::MAX);
        let (core, heard, _seen, _cmds) = pretend(move |line, body, times| {
            if body.contains("spotify:local:") {
                return (400, json!({}));
            }
            answer(line, body, times)
        })
        .await;
        let mut songs = placed(&[(0, "a")]);
        songs.push((1, named("spotify:local:::Mine:100")));
        let key = "spotify:playlist:p";
        remove_from_playlist(core.clone(), key.into(), songs, vec![]).await;
        assert_eq!(names_in(&list), "b");
        assert_eq!(offered_to_undo(&heard), placed(&[(0, "a")]));
        nap(200).await;
        done(&core);
    }
    #[test]
    fn songs_that_were_neighbours_go_back_together() {
        let song = |position: usize| (position, named(&format!("spotify:track:{position}")));
        let starts = |songs: &[PlacedSong], length| -> Vec<(usize, usize)> {
            let groups = group_neighbours(songs, length);
            groups.iter().map(|(at, uris)| (*at, uris.len())).collect()
        };
        assert_eq!(starts(&[song(1), song(2), song(5)], 9), [(1, 2), (5, 1)]);
        // The list got shorter in the meantime.
        assert_eq!(starts(&[song(8), song(9)], 3), [(3, 2)]);
        let many: Vec<_> = (0..90).map(song).collect();
        assert_eq!(starts(&many, 9), [(0, 40), (40, 40), (80, 10)]);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn removed_songs_go_back_to_their_old_places() {
        let (core, heard, _seen, _cmds) = pretend(|line, body, _| match line {
            "POST /token" => token(),
            "POST /playlists/p/items" => {
                let sent = body.to_string();
                assert!(
                    sent.contains("\"position\":0") && sent.contains("track:a")
                        || sent.contains("\"position\":2") && sent.contains("track:c"),
                    "{sent}"
                );
                (200, json!({"snapshot_id":"v3"}))
            }
            "GET /playlists/p" => (
                200,
                json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v3"}),
            ),
            l if l.starts_with("GET /playlists/p/items") => songs_of(&["a", "b", "c"]),
            l if l.starts_with("PUT /me/library") => (200, json!({})),
            l if l.starts_with("GET /me/tracks") => songs_of(&["a", "c", "b"]),
            _ => (200, json!({})),
        })
        .await;
        for key in ["spotify:playlist:p", "liked"] {
            kept(&core, key, &["b"]);
        }
        let (ask, _tell) = live(&core);
        for (key, expected) in [
            ("spotify:playlist:p", ["a", "b", "c"]),
            ("liked", ["a", "c", "b"]),
        ] {
            let songs = [(0, "a"), (2, "c")]
                .map(|(position, name)| (position, named(&format!("spotify:track:{name}"))));
            ask.send(Ask::RestoreSongs {
                key: key.into(),
                songs: songs.to_vec(),
            })
            .unwrap();
            nap(300).await;
            let pages: Vec<_> = heard
                .try_iter()
                .filter_map(|news| match news {
                    News::Page(at, page) if at == key => {
                        Some(page.tracks.into_iter().map(|t| t.uri).collect::<Vec<_>>())
                    }
                    _ => None,
                })
                .collect();
            let expected = expected.map(|name| format!("spotify:track:{name}"));
            assert!(
                !pages.is_empty() && pages.iter().all(|page| *page == expected),
                "{key}: {pages:?}"
            );
        }
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_search_goes_on_where_it_stopped() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                return token();
            }
            let offset: usize = line.rsplit("offset=").next().unwrap().parse().unwrap();
            if offset == 50 {
                return (500, json!({}));
            }
            let songs: Vec<Value> = (offset..(offset + 10).min(55))
                .map(|n| json!({"uri":format!("spotify:track:{n}"),"name":"Song"}))
                .collect();
            (200, json!({"tracks":{"items":songs,"total":55}}))
        })
        .await;
        let first = load_search(&core, "rain").await.unwrap().unwrap();
        assert_eq!((first.tracks.len(), first.more_from), (20, Some(20)));
        load_more_results(core.clone(), "search:rain".into(), 40).await;
        load_more_results(core.clone(), "search:rain".into(), 50).await;
        let news: Vec<_> = heard.try_iter().collect();
        let [
            News::MoreResults(_, 40, Some(half)),
            News::MoreResults(_, 50, None),
        ] = &news[..]
        else {
            panic!("{} news", news.len());
        };
        assert_eq!((half.tracks.len(), half.more_from), (10, Some(50)));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pasted_song_link_shows_the_song_and_its_album() {
        const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
        let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /tracks/4uLU6hMCjMI75M1A2tKUQC" => (
                200,
                json!({"uri":"spotify:track:x","name":"Song",
                    "album":{"uri":"spotify:album:y","name":"Album"}}),
            ),
            _ => (500, json!({})),
        })
        .await;
        let link = format!("https://open.spotify.com/track/{ID}?si=1");
        let page = load_search(&core, &link).await.unwrap().unwrap();
        assert_eq!(uris(&page.tracks), ["spotify:track:x"]);
        assert_eq!(page.shelves[0].1[0].name, "Album");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_playlist_doesnt_flash_back_and_a_new_name_shows() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /playlists/p" => (
                200,
                json!({"uri":"spotify:playlist:p","name":"New name","snapshot_id":"v1"}),
            ),
            l if l.starts_with("GET /me/playlists") => (
                200,
                json!({"items":[{"uri":"spotify:playlist:p","name":"New name"}]}),
            ),
            _ => (200, json!({})),
        })
        .await;
        let card = |n: &str| Card {
            uri: format!("spotify:playlist:{n}"),
            name: "Old name".into(),
            ..Default::default()
        };
        store::save_json(&core.page_path("playlists"), &vec![card("p"), card("q")]);
        kept(&core, "spotify:playlist:p", &["a"]);
        let (ask, _tell) = live(&core);
        ask.send(Ask::UnfollowPlaylist("spotify:playlist:q".into()))
            .unwrap();
        nap(300).await;
        let lists: Vec<_> = heard
            .try_iter()
            .filter_map(|n| {
                if let News::Playlists(l) = n {
                    Some(l.len())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(lists, [1]);
        ask.send(Ask::RenamePlaylist {
            uri: "spotify:playlist:p".into(),
            name: "New name".into(),
        })
        .unwrap();
        nap(300).await;
        let Some(News::Page(_, page)) = heard
            .try_iter()
            .filter(|n| matches!(n, News::Page(..)))
            .last()
        else {
            panic!()
        };
        assert_eq!(
            (page.card.name.as_str(), page.tracks.len()),
            ("New name", 1)
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dragged_volume_doesnt_flood_spotify_and_ends_where_it_was_left() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                return token();
            }
            think(30);
            (204, Value::Null)
        })
        .await;
        let (ask, _tell) = live(&core);
        nap(50).await;
        *lock(&core.route) = Some(phone());
        let drag_started_at = Instant::now();
        for v in 20..80 {
            ask.send(Ask::Player(Cmd::Volume(v))).unwrap();
            nap(8).await;
        }
        // Each answer takes 30 ms, and only one request may be on its way.
        let most = drag_started_at.elapsed().as_millis() as usize / 30 + 4;
        ask.send(Ask::Player(Cmd::Pause)).unwrap();
        nap(600).await;
        let log: Vec<_> = lock(&seen)
            .iter()
            .filter(|l| l.starts_with("PUT"))
            .cloned()
            .collect();
        assert!(log.len() <= most, "{} requests", log.len());
        assert!(
            log[log.len() - 2].contains("volume_percent=79")
                && log[log.len() - 1].contains("/pause"),
            "{log:?}"
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn likes_reach_spotify_one_after_the_other_and_a_failure_takes_back_all_the_rest() {
        let busy = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (b, m) = (busy.clone(), most.clone());
        let (core, heard, _seen, _cmds) = pretend(move |line, _, _| {
            if line == "POST /token" {
                return token();
            }
            m.fetch_max(b.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            think(60);
            b.fetch_sub(1, Ordering::SeqCst);
            if line.contains("spotify:track:45") {
                (500, json!({}))
            } else {
                (200, json!({}))
            }
        })
        .await;
        let (ask, _tell) = live(&core);
        for on in [true, false, true] {
            ask.send(Ask::Like(vec!["spotify:track:x".into()], on))
                .unwrap();
        }
        nap(400).await;
        assert_eq!(most.load(Ordering::SeqCst), 1, "at the same time");
        ask.send(Ask::Like(
            (0..130).map(|n| format!("spotify:track:{n}")).collect(),
            true,
        ))
        .unwrap();
        let mut taken_back = 0;
        // A busy computer can take seconds.
        for _ in 0..100 {
            nap(100).await;
            taken_back += heard
                .try_iter()
                .filter(|n| matches!(n, News::Liked(_, false)))
                .count();
            if taken_back >= 90 {
                break;
            }
        }
        assert_eq!(taken_back, 90);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_phone_keeps_the_music_while_spotify_still_names_this_computer() {
        let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player" => (
                200,
                json!({
                    "device": {
                        "id": "us", "name": soloist::device_name(), "type": "Computer",
                    },
                    "is_playing": true,
                    "item": song(1),
                }),
            ),
            _ => (204, Value::Null),
        })
        .await;
        transfer_playback(core.clone(), Some(phone())).await;
        poll_remote_playback(core.clone(), mpsc::unbounded_channel().0).await;
        assert_eq!(lock(&core.route).as_ref().map(|d| d.id.as_str()), Some("p"));
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_restarted_player_goes_on_where_the_music_was() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (
                200,
                json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
            ),
            _ => (204, Value::Null),
        })
        .await;
        let (_ask, tell) = live(&core);
        tell.send(Event::State(Playback {
            context: "spotify:album:z".into(),
            ..at("spotify:track:a", 60_000)
        }))
        .unwrap();
        nap(1500).await;
        tell.send(Event::Pid(None)).unwrap();
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        let log = lock(&seen).last().unwrap().clone();
        let body: Value = serde_json::from_str(
            log.split_once(" {")
                .map(|(_, b)| format!("{{{b}"))
                .unwrap()
                .as_str(),
        )
        .unwrap();
        assert!(body["position_ms"].as_u64().unwrap() >= 61_400, "{body}");
        *lock(&core.state) = at("spotify:track:a", 0);
        tell.send(Event::Pid(None)).unwrap();
        nap(50).await;
        *lock(&core.route) = Some(phone());
        let before = lock(&seen).len();
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        assert_eq!(
            lock(&seen)[before..]
                .iter()
                .filter(|l| l.contains("/play?"))
                .count(),
            0
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn moving_through_the_last_song_before_pressing_play_counts() {
        let (core, _heard, seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (
                200,
                json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
            ),
            _ => (204, Value::Null),
        })
        .await;
        *lock(&core.last_played) = LastPlayed {
            track: Some(named("spotify:track:a")),
            context: "spotify:album:z".into(),
            position_ms: 5_000,
        };
        let (ask, _tell) = live(&core);
        ask.send(Ask::Player(Cmd::Seek(90_000))).unwrap();
        ask.send(Ask::Player(Cmd::Play)).unwrap();
        nap(300).await;
        assert!(sent(&mut cmds).is_empty());
        assert!(
            lock(&seen)
                .last()
                .unwrap()
                .contains(r#""position_ms":90000"#),
            "{:?}",
            lock(&seen).last()
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_after_this_song_doesnt_stop_a_song_picked_by_hand() {
        let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        tell.send(Event::State(at("spotify:track:a", 60_000)))
            .unwrap();
        nap(50).await;
        ask.send(Ask::Sleep(Some(Sleep::EndOfSong))).unwrap();
        ask.send(Ask::Play {
            context: "spotify:album:z".into(),
            from: None,
            shuffle: false,
            around: vec![],
        })
        .unwrap();
        nap(50).await;
        tell.send(Event::State(at("spotify:track:b", 0))).unwrap();
        nap(200).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:z".into())]);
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
                on_playback_change(&core, &at(uri, position), &now, &mut saved);
                on_tick(&core);
                nap(30).await;
            }
            on_playback_change(&core, &at(uri, 199_900), &now, &mut saved);
        }
        assert_eq!(
            sent(&mut cmds),
            ["x", "x", "y"].map(|u| Cmd::Enqueue(u.into()))
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_similar_song_found_late_doesnt_replace_what_was_picked_since() {
        let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            l if l.contains("top-tracks") => {
                think(300);
                (200, json!({"tracks":[song(7)]}))
            }
            _ => (500, json!({})),
        })
        .await;
        let (ask, tell) = live(&core);
        let mut last = at("spotify:track:a", 60_000);
        last.track.as_mut().unwrap().artists = vec![Named {
            name: "Z".into(),
            uri: "spotify:artist:z".into(),
        }];
        tell.send(Event::State(last)).unwrap();
        tell.send(Event::Queue(vec![])).unwrap();
        nap(50).await;
        ask.send(Ask::Player(Cmd::Next)).unwrap();
        nap(100).await;
        ask.send(Ask::Play {
            context: "spotify:album:mine".into(),
            from: None,
            shuffle: false,
            around: vec![],
        })
        .unwrap();
        nap(700).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:mine".into())]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_list_picked_up_again_goes_on_after_its_first_song() {
        let (core, _heard, seen, _cmds) = pretend(|line, body, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (
                200,
                json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
            ),
            _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
            _ => (204, Value::Null),
        })
        .await;
        kept(&core, "liked", &["a", "b", "c"]);
        *lock(&core.last_played) = LastPlayed {
            track: Some(named("spotify:track:b")),
            context: "spotify:user:me:collection".into(),
            position_ms: 5_000,
        };
        resume_last_played(core.clone()).await;
        assert!(
            lock(&seen)
                .last()
                .unwrap()
                .contains(r#""uris":["spotify:track:b","spotify:track:c"]"#),
            "{:?}",
            lock(&seen).last()
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_radio_is_picked_up_again_at_its_last_song() {
        let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /me/player/devices" => (
                200,
                json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
            ),
            _ => (204, Value::Null),
        })
        .await;
        *lock(&core.last_played) = LastPlayed {
            track: Some(named("spotify:track:b")),
            context: "spotify:station:track:a".into(),
            position_ms: 5_000,
        };
        resume_last_played(core.clone()).await;
        let request = lock(&seen).last().unwrap().clone();
        assert!(
            request.contains(r#""uris":["spotify:track:b"]"#),
            "{request}"
        );
        assert!(request.contains(r#""position_ms":5000"#), "{request}");
        assert!(!request.contains("station"), "{request}");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn when_a_song_doesnt_start_the_one_still_playing_shows() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                token()
            } else {
                (200, json!({"devices":[]}))
            }
        })
        .await;
        *lock(&core.state) = at("spotify:track:a", 60_000);
        *lock(&core.state_updated_at) = Instant::now();
        play(
            core.clone(),
            "spotify:album:b".into(),
            Some("spotify:track:b".into()),
            false,
            vec![],
            0,
        )
        .await;
        let shown = heard
            .try_iter()
            .skip_while(|news| !matches!(news, News::PlayFailed))
            .any(|news| match news {
                News::Player(Event::State(state)) => {
                    state.playing
                        && state.position_ms > 60_000
                        && state.track.unwrap().uri == "spotify:track:a"
                }
                _ => false,
            });
        assert!(shown);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn what_comes_next_is_known_again_after_a_visit_to_the_phone() {
        let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
            if line == "POST /token" {
                token()
            } else {
                (204, Value::Null)
            }
        })
        .await;
        let (_ask, tell) = live(&core);
        tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
        tell.send(Event::Queue(vec![])).unwrap();
        nap(50).await;
        *lock(&core.route) = Some(phone());
        *lock(&core.route_changed_at) = Instant::now() - Duration::from_secs(9);
        tell.send(Event::Queue(vec![named("spotify:track:b")]))
            .unwrap();
        tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
        nap(100).await;
        assert!(
            !core.is_playing_elsewhere() && final_track(&core).is_none(),
            "one more is coming"
        );
        assert!(
            heard
                .try_iter()
                .skip_while(|n| !matches!(n, News::Route(None)))
                .any(|n| matches!(n, News::Player(Event::Queue(q)) if q.len() == 1))
        );
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_isnt_lost_from_the_queue_while_the_player_is_down() {
        let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        tell.send(Event::Status(Status::Ready)).unwrap();
        tell.send(Event::Pid(None)).unwrap();
        nap(50).await;
        ask.send(Ask::Queue {
            tracks: vec![named("x")],
            first: false,
        })
        .unwrap();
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
        for n in ["a", "b"] {
            ask.send(Ask::Play {
                context: format!("spotify:album:{n}"),
                from: None,
                shuffle: false,
                around: vec![],
            })
            .unwrap();
            nap(50).await;
        }
        assert!(!sent(&mut cmds).iter().any(|c| matches!(c, Cmd::PlayUri(_))));
        tell.send(Event::Status(Status::Ready)).unwrap();
        nap(300).await;
        assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:b".into())]);
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paused_song_isnt_written_down_over_and_over() {
        let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        let paused = Playback {
            playing: false,
            ..at("a", 5_000)
        };
        let file = core.dirs.state.join("last.json");
        on_playback_change(&core, &paused, &now, &mut saved);
        std::fs::remove_file(&file).unwrap();
        for _ in 0..3 {
            on_playback_change(&core, &paused, &now, &mut saved);
        }
        assert!(!file.exists(), "written again");
        done(&core);
    }
    #[test]
    fn moving_songs_brings_them_together_in_order() {
        for (picked, to) in [
            (vec![0], 3),
            (vec![5], 0),
            (vec![1, 2, 5, 7], 4),
            (vec![2, 3, 4], 3),
            (vec![0, 9], 10),
            (vec![0, 4, 9], 0),
            (vec![3], 3),
            (vec![3], 4),
        ] {
            let mut list: Vec<usize> = (0..10).collect();
            let all = plan_moves(&picked, to);
            apply_moves(&mut list, &all);
            let rest = |range: std::ops::Range<usize>| {
                range.filter(|n| !picked.contains(n)).collect::<Vec<_>>()
            };
            assert_eq!(
                list,
                [rest(0..to), picked.clone(), rest(to..10)].concat(),
                "{picked:?} to {to}"
            );
        }
        assert!(
            plan_moves(&[3], 3).is_empty()
                && plan_moves(&[3], 4).is_empty()
                && plan_moves(&[2, 3], 3).is_empty()
        );
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn moved_songs_stay_moved_without_reading_the_playlist_again() {
        let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
            "POST /token" => token(),
            "PUT /playlists/p/items" => (200, json!({"snapshot_id":format!("v{}", times + 1)})),
            _ => (500, json!({})),
        })
        .await;
        let page = Content {
            card: Card {
                uri: "spotify:playlist:p".into(),
                version: "v1".into(),
                count: 5,
                ..Default::default()
            },
            tracks: ["a", "b", "c", "d", "e"].map(named).to_vec(),
            done: true,
            ..Default::default()
        };
        store::save_json(&core.page_path("spotify:playlist:p"), &page);
        move_in_playlist(
            core.clone(),
            "spotify:playlist:p".into(),
            "v1".into(),
            plan_moves(&[0, 4], 2),
        )
        .await;
        let sent: Vec<Value> = lock(&seen)
            .iter()
            .filter_map(|l| serde_json::from_str(l.strip_prefix("PUT /playlists/p/items ")?).ok())
            .collect();
        assert_eq!(
            sent,
            [
                json!({"range_start":0,"range_length":1,"insert_before":2,"snapshot_id":"v1"}),
                json!({"range_start":4,"range_length":1,"insert_before":2,"snapshot_id":"v2"})
            ]
        );
        let Some(News::Page(_, page)) = heard.try_iter().last() else {
            panic!()
        };
        assert_eq!(
            page.tracks
                .iter()
                .map(|t| t.uri.as_str())
                .collect::<Vec<_>>(),
            ["b", "a", "e", "c", "d"]
        );
        assert_eq!(page.card.version, "v3");
        done(&core);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn the_music_goes_on_when_the_list_runs_out_unless_the_listener_stopped_it() {
        let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
            "POST /token" => token(),
            "GET /artists/z/top-tracks" => (200, json!({"tracks":[song(1), song(2)]})),
            _ => (500, json!({})),
        })
        .await;
        let (now, _rx) = watch::channel(Playback::default());
        let mut saved = Instant::now();
        let playing = |n: usize, position| {
            let mut state = at(&format!("spotify:track:{n}"), position);
            state.track.as_mut().unwrap().artists = vec![crate::model::Named {
                name: "Z".into(),
                uri: "spotify:artist:z".into(),
            }];
            state
        };
        let wait = || tokio::time::sleep(Duration::from_millis(300));
        *lock(&core.player_queue) = Some(["x", "y", "z"].map(named).to_vec());
        on_playback_change(&core, &playing(1, 195_000), &now, &mut saved);
        on_tick(&core);
        assert!(lock(&core.autoplay).after_uri.is_empty());
        // Finds a song near the end, but waits for the end to play it.
        *lock(&core.player_queue) = Some(vec![]);
        on_tick(&core);
        wait().await;
        on_tick(&core);
        assert!(lock(&core.autoplay).next_uri.is_some() && cmds.try_recv().is_err());
        let ended = Playback {
            playing: false,
            ..playing(1, 199_900)
        };
        on_playback_change(&core, &ended, &now, &mut saved);
        for _ in 0..3 {
            on_tick(&core);
        }
        wait().await;
        assert_eq!(cmds.try_recv(), Ok(Cmd::PlayUri("spotify:track:2".into())));
        assert!(cmds.try_recv().is_err());
        lock(&core.recent_uris).clear();
        on_playback_change(&core, &playing(3, 195_000), &now, &mut saved);
        on_tick(&core);
        wait().await;
        assert!(lock(&core.autoplay).next_uri.is_some());
        cancel_autoplay(&core);
        on_playback_change(
            &core,
            &Playback {
                playing: false,
                ..playing(3, 199_000)
            },
            &now,
            &mut saved,
        );
        on_tick(&core);
        wait().await;
        assert!(cmds.try_recv().is_err());
        core.keep_playing.store(false, Ordering::Relaxed);
        on_playback_change(&core, &playing(4, 195_000), &now, &mut saved);
        on_tick(&core);
        assert!(lock(&core.autoplay).after_uri != "spotify:track:4");
        done(&core);
    }
}
