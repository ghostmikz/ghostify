//! Runs everything that waits on the network or the player, off the UI thread. The window sends an
//! [`Ask`] and hears back through [`News`].
mod account;
mod artist;
mod autoplay;
mod devices;
mod forgotten;
mod new_releases;
mod pages;
mod pictures;
mod playback;
mod playlists;
mod sleep;
#[cfg(test)]
mod tests;
mod updates;
mod waking;
mod worker;

use crate::{
    lock::lock,
    lyrics::{self, Lyrics},
    model::*,
    platform::{self, Remote, TrayFlags},
    soloist::{self, Cmd, Event, Status},
    spectrum::{self, AudioTap},
    spotify::{ApiError, Spotify},
    store::{self, Dirs, Settings},
};
use account::*;
pub use artist::ArtistStats;
use artist::*;
use autoplay::*;
use devices::*;
use forgotten::*;
use futures_util::{Stream, StreamExt, stream};
use jiff::ZonedDateTime;
pub use new_releases::NEW_RELEASES;
use new_releases::*;
use pages::*;
pub use pictures::NewCover;
use pictures::*;
use playback::*;
use playlists::*;
pub use playlists::{PlacedSong, PlaylistEdit, apply_moves, plan_moves};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use sleep::Sleep;
use sleep::*;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc as std_mpsc,
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
pub use updates::Update;
use updates::*;
use waking::*;
use worker::*;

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
        allow_copies: bool,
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
    EditPlaylist {
        uri: String,
        edit: PlaylistEdit,
    },
    /// Makes a playlist's cover out of the picture the user picked.
    PrepareCover {
        playlist: String,
        picture: PathBuf,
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
    /// `pixels` are red, green, blue and alpha, row by row.
    SavePicture {
        name: String,
        size: [u32; 2],
        pixels: Vec<u8>,
    },
    LookForUpdate,
    Quit,
}

/// `Ok(None)` means the song has no lyrics.
pub type LyricsResult = Result<Option<Lyrics>, String>;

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
    /// None of these songs were added, because the playlist has them all.
    AlreadyInPlaylist(Card, Vec<String>),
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
    /// The rest of this list couldn't be loaded.
    MoreTracksFailed(String),
    /// The search page, where these results start, and `None` if they couldn't be loaded.
    MoreResults(String, usize, Option<Content>),
    Liked(String, bool),
    Lyrics(String, LyricsResult),
    Toast(String),
    PlayFailed,
    Raise,
    /// Where it is now, or `None` if that didn't work.
    PictureSaved(Option<PathBuf>),
    /// The playlist it's for, and `None` if the picture couldn't be read.
    CoverReady(String, Option<NewCover>),
    Update(Update),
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
    /// The positions of songs Spotify still lists but no longer has. `tracks` leaves them out.
    pub gaps: Vec<usize>,
    pub shelves: Vec<(String, Vec<Card>)>,
    pub done: bool,
    pub error: Option<String>,
    /// Where the next search results start, if there are more.
    pub more_from: Option<usize>,
    /// Only on Home: the card that opens Forgotten Songs.
    pub forgotten: Option<Card>,
    /// Only on artist pages.
    pub stats: Option<ArtistStats>,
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
    /// By playlist, so that adding songs one by one doesn't read a long one every time.
    known_songs: Mutex<HashMap<String, KnownSongs>>,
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
    player_stopped_at: Mutex<Option<Instant>>,
    before_exit: Mutex<Option<BeforeExit>>,
    /// The player restarts to play a song the user chose, so the one from before stays off.
    new_song_waits: AtomicBool,
    /// The time of day, which goes on while the computer sleeps.
    clock: Box<dyn Fn() -> SystemTime + Send + Sync>,
    /// Newest load ID per page; older loads stop when they see a higher one.
    page_loads: Mutex<HashMap<String, u64>>,
    /// Held while asking the followed artists for new releases.
    release_check: tokio::sync::Mutex<()>,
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

    fn now(&self) -> ZonedDateTime {
        ZonedDateTime::try_from((self.clock)()).unwrap_or_else(|_| ZonedDateTime::now())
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

    /// Saves a loaded page, unless a newer load or an edit has begun. Those wait for the saving, so
    /// an old page never replaces a newer one.
    fn save_latest_page(&self, key: &str, load_id: u64, file: &Path, page: &Content) -> bool {
        let loads = lock(&self.page_loads);
        let is_latest = loads.get(key) == Some(&load_id);
        if is_latest {
            store::save_json(file, page);
        }
        is_latest
    }

    fn is_playing_elsewhere(&self) -> bool {
        lock(&self.route).is_some()
    }

    fn liked_songs_uri(&self) -> String {
        format!("spotify:user:{}:collection", lock(&self.account).id)
    }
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
        let queue = store::load_json(&dirs.state.join(QUEUE_FILE));
        let core: Core = Arc::new(Shared {
            last_played: Mutex::new(store::load_json(&dirs.state.join("last.json"))),
            known_songs: Default::default(),
            account: Mutex::new(store::load_json(&dirs.cache.join("account.json"))),
            api,
            dirs,
            news: news_tx,
            wake: Box::new(wake.clone()),
            player,
            device_id: Default::default(),
            state: Default::default(),
            play_request: Default::default(),
            queue: Mutex::new(queue),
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
            player_stopped_at: Default::default(),
            before_exit: Default::default(),
            new_song_waits: Default::default(),
            clock: Box::new(SystemTime::now),
            page_loads: Default::default(),
            release_check: Default::default(),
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

    /// Lets the user pick a picture. This has to start on the main thread, or macOS refuses.
    pub fn pick_cover(&self, playlist: String) {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Choose a cover")
            .add_filter("Pictures", &["jpg", "jpeg", "png", "webp"])
            .pick_file();
        let ask = self.ask.clone();
        if let Some(runtime) = &self.runtime {
            runtime.spawn(async move {
                if let Some(file) = picked.await {
                    let picture = file.path().to_owned();
                    let _ = ask.send(Ask::PrepareCover { playlist, picture });
                }
            });
        }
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
