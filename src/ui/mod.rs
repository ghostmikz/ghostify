//! The main window and the mini player window.
mod kit;
mod motion;
mod pace;
mod pages;
mod player;
mod record;
mod setup;
mod shortcuts;
mod soft;
pub mod theme;
mod wax;

use crate::{
    art::{Cover, Covers},
    core::{Account, Ask, Content, Handle, News, PlacedSong, Sleep},
    lyrics::Lyrics,
    model::*,
    platform::{self, autostart::Autostart},
    soloist::{Cmd, Event, Status},
    spectrum::Analyzer,
    store::{Dirs, Look, Settings, Sizes, Theme, Visualizer, WaxColor},
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use eframe::egui_glow;
use kit::*;
use pace::{FrameRate, Pacer};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use theme::*;

const SIDEBAR_WIDTH: f32 = 236.0;
/// Below this, the sidebar goes on to its slim width.
const MIN_SIDEBAR_WIDTH: f32 = 180.0;
/// The sidebar with only its icons and covers.
const SLIM_SIDEBAR_WIDTH: f32 = 72.0;
/// The sidebar shrinks before a page gets less than this.
const COMFORTABLE_PAGE_WIDTH: f32 = 560.0;
/// In a smaller window, the queue covers part of the page.
const MIN_PAGE_WIDTH: f32 = 380.0;
/// How long things take to get to their new places when the window gets another size.
const REFLOW_TIME: f32 = 0.22;
/// The lyrics need this much, so they make way for the queue in a smaller window.
const LYRICS_MIN_WIDTH: f32 = 640.0;
const TOP_BAR_HEIGHT: f32 = 52.0;
const PLAYER_BAR_HEIGHT: f32 = 96.0;
/// The space between a new mini player and the side of the big window.
const MINI_MARGIN: f32 = 20.0;
/// The tray icon tries again every ten seconds, so this gives it a few chances.
const TRAY_WAIT: Duration = Duration::from_secs(35);
const QUEUE_PANEL_WIDTH: f32 = 310.0;
/// The first frame opens the window, the next two fill it, and the last one shows it.
const MINI_WARM_UP: u32 = 4;
/// A big window that misses more draws in a row than this, in about a second, isn't on the screen.
const MISSED_DRAWS_ALLOWED: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    None,
    Lyrics,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MiniShape {
    Full,
    Cover,
    Strip,
}
impl MiniShape {
    fn for_size(size: Vec2) -> Self {
        if size.y < 140.0 && size.x >= 220.0 {
            Self::Strip
        } else if size.x < 240.0 || size.y < 320.0 {
            Self::Cover
        } else {
            Self::Full
        }
    }
    /// The starting size of the next shape in the cycle.
    fn next_size(self) -> Vec2 {
        match self {
            Self::Full => vec2(220.0, 220.0),
            Self::Cover => vec2(340.0, 80.0),
            Self::Strip => Sizes::default().mini.into(),
        }
    }
}

enum Dialog {
    New(Vec<String>),
    Rename(Card),
    Drop(Card),
    Shortcuts,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Title,
    Artist,
    Album,
    Time,
}

struct Toast {
    text: String,
    shown_at: Instant,
    undo: Option<Removal>,
}
/// Songs that can still be put back in their list.
struct Removal {
    key: String,
    songs: Vec<PlacedSong>,
}
impl Toast {
    fn seconds(&self) -> f32 {
        if self.undo.is_some() { 8.0 } else { 3.4 }
    }
}

struct RowOrder {
    key: String,
    filter: String,
    sort: Option<(Sort, bool)>,
    rows: Vec<usize>,
}

pub struct App {
    core: Option<Handle>,
    /// Replaced when a new window opens from the tray.
    window_ctx: Arc<Mutex<egui::Context>>,
    covers_dir: std::path::PathBuf,
    quitting: bool,
    raised: bool,
    /// When the user closed the big window and only the mini player stayed.
    big_closed_at: Option<Instant>,
    /// How many more frames the big window has to draw to prove that it's on the screen.
    big_frames_wanted: u8,
    /// Passes since the big window last drew. Wayland doesn't let a minimized window draw.
    passes_without_drawing: u32,
    can_unminimize: bool,
    /// The big window is closing only to be opened again.
    reopening: bool,
    settings: Settings,
    covers: Covers,
    icons: Icons,
    analyzer: Analyzer,

    account: Option<Account>,
    signed_out: bool,
    signing_in: bool,
    sign_in_error: Option<String>,
    sign_in_delay: Option<String>,
    client_id: String,
    player_key: String,
    key_sent: bool,
    changing_key: bool,
    setup_hidden: bool,

    status: Status,
    playback: Playback,
    playback_updated_at: Instant,
    seeking: Option<f32>,
    /// The window the user drags in to move through the song.
    seeking_in: ViewportId,
    last_jump: Option<Jump>,
    volume_hold: Option<Instant>,
    queue: Vec<Track>,
    liked: HashMap<String, bool>,
    lyrics: Option<(String, Option<crate::core::LyricsResult>)>,
    lyrics_scrolled_at: Option<Instant>,

    playlists: Vec<Card>,
    pages: HashMap<String, Content>,
    back_stack: Vec<String>,
    forward_stack: Vec<String>,
    query: String,
    query_changed_at: Option<Instant>,
    focus_search: bool,
    recents_open: bool,
    filter: String,

    player_open: bool,
    side_panel: Side,
    /// Whether the window is wide enough for the lyrics, beside the queue if that is open.
    lyrics_fit: bool,
    /// How much the page has to scroll to stay in its place.
    scroll_further: f32,
    /// The page and where it has to be scrolled to in the next frame.
    next_scroll: Option<(String, f32)>,
    queue_open: bool,
    /// Page key and selected rows.
    selection: (String, BTreeSet<usize>),
    /// Where a Shift-click range starts.
    selection_anchor: usize,
    sort: Option<(Sort, bool)>,
    /// The last sorted or filtered list. Cleared whenever a page's songs change.
    row_order: Option<RowOrder>,
    /// Songs removed from the page currently being drawn.
    /// The page, and which of its songs to take off it.
    removed_rows: Option<(String, Vec<usize>)>,
    /// Search pages that are waiting for more results.
    more_results: HashMap<String, MoreResults>,
    autostart: Autostart,
    opens_at_login: bool,
    hand_queued: Vec<Track>,
    dragged_queue_row: Option<usize>,
    #[cfg(test)]
    sent_asks: std::cell::RefCell<Vec<Ask>>,
    dragged: Option<DraggedTracks>,
    drop_target: Option<DropTarget>,
    can_reorder: bool,
    reorder_pending: bool,
    devices: Option<Vec<Device>>,
    route: Option<Device>,
    /// The radio started last, and the name of what it is based on.
    radio: Option<(String, String)>,
    sleep: Option<Sleep>,
    dialog: Option<(Dialog, String)>,
    wax: wax::Wax,
    record_angle: f32,
    record_speed: f32,
    arm_position: f32,
    record_updated_at: Instant,
    record_swap: motion::RecordSwap,
    like_burst: Option<motion::LikeBurst>,
    cover_flight: Option<motion::CoverFlight>,
    ghost: motion::SleepyGhost,
    needle_held: bool,
    /// The last frame in which the full player was opening or closing.
    slid_at: Option<Instant>,
    /// Frames the mini window still has to draw before it may be seen.
    mini_hidden_frames: u32,
    /// It is closed, but keeps its picture until the big window has drawn what comes after it.
    mini_lingers: bool,
    mini_visibility: f32,
    mini_closing_at: Option<Instant>,
    mini_frame_at: Instant,
    page_transition: (String, Instant),
    /// Must stay constant, or egui resizes the window back to it.
    mini_initial_size: [f32; 2],
    /// `None` lets the desktop choose. Wayland always does.
    mini_initial_position: Option<Pos2>,
    /// Set while a size change is waiting to be saved.
    resized_at: Option<Instant>,
    applied_theme: Option<bool>,
    /// Simulates hovering in screenshots.
    demo_hover: bool,
    /// Freezes the player animation in screenshots.
    demo_morph: Option<f32>,
    volume_before_mute: Option<u8>,
    mini: bool,
    /// Tells other threads to repaint the mini player too.
    mini_alive: Arc<AtomicBool>,
    fullscreen: bool,
    backdrop: Option<Arc<Cover>>,
    backdrop_before: Option<Arc<Cover>>,
    backdrop_changed_at: Instant,
    toasts: Vec<Toast>,
    last_frame: Instant,
    pacer: Pacer,
    /// By its title bar or by an edge.
    dragged_window: Option<ViewportId>,
    windows_not_waiting: HashSet<ViewportId>,
    demo_mode: bool,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        dirs: Dirs,
        settings: Settings,
        live: bool,
    ) -> anyhow::Result<Self> {
        theme::install(ctx);
        let screen = Arc::new(Mutex::new(ctx.clone()));
        let mini_up = Arc::new(AtomicBool::new(false));
        let core = live
            .then(|| start_core(&dirs, &settings, screen.clone(), mini_up.clone()))
            .transpose()?;
        let playback = if live {
            last_playback(&dirs, &settings)
        } else {
            Playback {
                volume: settings.volume,
                ..Default::default()
            }
        };
        let mut app = Self {
            core,
            window_ctx: screen,
            quitting: false,
            raised: false,
            big_closed_at: None,
            big_frames_wanted: 0,
            passes_without_drawing: 0,
            can_unminimize: platform::can_unminimize(),
            reopening: false,
            covers: Covers::new(dirs.cache.join("covers"), ctx.clone()),
            covers_dir: dirs.cache.join("covers"),
            more_results: HashMap::new(),
            opens_at_login: false,
            autostart: Autostart::new(&dirs.config),
            icons: Icons::default(),
            analyzer: Analyzer::default(),
            account: None,
            signed_out: false,
            signing_in: false,
            sign_in_error: None,
            sign_in_delay: None,
            client_id: settings.client_id.clone(),
            player_key: String::new(),
            key_sent: false,
            changing_key: false,
            setup_hidden: false,
            status: Status::Starting,
            playback,
            playback_updated_at: Instant::now(),
            seeking: None,
            seeking_in: ViewportId::ROOT,
            last_jump: None,
            volume_hold: None,
            queue: vec![],
            liked: HashMap::new(),
            lyrics: None,
            lyrics_scrolled_at: None,
            playlists: vec![],
            pages: HashMap::new(),
            back_stack: vec![],
            forward_stack: vec![],
            query: String::new(),
            query_changed_at: None,
            focus_search: false,
            recents_open: false,
            filter: String::new(),
            player_open: false,
            side_panel: Side::Lyrics,
            lyrics_fit: true,
            scroll_further: 0.0,
            next_scroll: None,
            queue_open: false,
            selection: Default::default(),
            selection_anchor: 0,
            sort: None,
            row_order: None,
            removed_rows: None,
            hand_queued: vec![],
            dragged_queue_row: None,
            #[cfg(test)]
            sent_asks: Default::default(),
            dragged: None,
            drop_target: None,
            can_reorder: false,
            reorder_pending: false,
            devices: None,
            route: None,
            radio: None,
            sleep: None,
            dialog: None,
            wax: Default::default(),
            record_angle: 0.0,
            record_speed: 0.0,
            arm_position: record::ARM_AT_REST,
            record_updated_at: Instant::now(),
            record_swap: Default::default(),
            like_burst: None,
            cover_flight: None,
            ghost: Default::default(),
            needle_held: false,
            slid_at: None,
            mini_hidden_frames: 0,
            mini_lingers: false,
            mini_visibility: 0.0,
            mini_closing_at: None,
            mini_frame_at: Instant::now(),
            page_transition: (String::new(), Instant::now()),
            demo_morph: None,
            demo_hover: false,
            mini_initial_size: settings.sizes.sanitized().mini,
            mini_initial_position: None,
            resized_at: None,
            applied_theme: None,
            volume_before_mute: None,
            mini: false,
            mini_alive: mini_up,
            fullscreen: false,
            backdrop: None,
            backdrop_before: None,
            backdrop_changed_at: Instant::now(),
            toasts: vec![],
            last_frame: Instant::now(),
            pacer: Pacer::default(),
            dragged_window: None,
            windows_not_waiting: HashSet::new(),
            demo_mode: false,
            settings,
        };
        app.open_page("home");
        Ok(app)
    }
    /// Textures belong to a window, so a new window needs new ones.
    pub fn attach_window(&mut self, ctx: &egui::Context) {
        #[cfg(debug_assertions)]
        if std::env::var_os("GHOSTIFY_TEST_CLOSE").is_some() {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                ctx.request_repaint_of(ViewportId::ROOT);
            });
        }
        let same = *self.window_ctx.lock().unwrap_or_else(|e| e.into_inner()) == *ctx;
        if same {
            return;
        }
        *self.window_ctx.lock().unwrap_or_else(|e| e.into_inner()) = ctx.clone();
        self.applied_theme = None;
        theme::install(ctx);
        self.covers = Covers::new(self.covers_dir.clone(), ctx.clone());
        self.icons = Icons::default();
        self.backdrop = None;
        self.backdrop_before = None;
        self.wax = Default::default();
        self.fullscreen = false;
        self.raised = false;
        self.big_closed_at = None;
        self.big_frames_wanted = 0;
        self.passes_without_drawing = 0;
        self.request_lyrics();
    }
    fn stays_in_tray(&self) -> bool {
        self.settings.tray
            && self
                .core
                .as_ref()
                .is_some_and(|c| c.tray.visible.load(Ordering::Relaxed))
    }
    pub fn stop(&mut self) {
        if let Some(mut core) = self.core.take() {
            core.send(Ask::Settings(self.settings.clone()));
            core.stop();
        }
    }
    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn send(&self, ask: Ask) {
        #[cfg(test)]
        self.sent_asks.borrow_mut().push(ask.clone());
        if let Some(core) = &self.core {
            core.send(ask);
        }
    }
    fn send_command(&self, cmd: Cmd) {
        self.send(Ask::Player(cmd));
    }
    fn save_settings(&self) {
        if let Some(core) = &self.core
            && core.tray.wanted.swap(self.settings.tray, Ordering::Relaxed) != self.settings.tray
        {
            core.tray.changed.notify_one();
        }
        self.send(Ask::Settings(self.settings.clone()));
    }
    pub fn toast(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), None);
    }
    fn show_toast(&mut self, text: String, undo: Option<Removal>) {
        self.toasts.retain(|t| t.text != text || t.undo.is_some());
        self.toasts.push(Toast {
            text,
            shown_at: Instant::now(),
            undo,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }
    fn offer_undo(&mut self, key: String, songs: Vec<PlacedSong>) {
        let text = match songs.len() {
            1 => "Song removed".to_owned(),
            count => format!("{count} songs removed"),
        };
        self.show_toast(text, Some(Removal { key, songs }));
    }
    fn undo_removal(&mut self, toast: usize) {
        let Some(Removal { key, songs }) = self.toasts.remove(toast).undo else {
            return;
        };
        if key == "liked" {
            self.liked
                .extend(songs.iter().map(|(_, song)| (song.uri.clone(), true)));
        }
        self.send(Ask::RestoreSongs { key, songs });
    }

    fn page(&self) -> &str {
        self.back_stack.last().map(String::as_str).unwrap_or("home")
    }
    fn add_results(&mut self, key: &str, from: usize, results: Option<Content>) {
        // A newer search may have replaced the page that asked for these.
        let Some(page) = self
            .pages
            .get_mut(key)
            .filter(|page| page.more_from == Some(from))
        else {
            return;
        };
        let Some(results) = results else {
            self.more_results
                .insert(key.to_owned(), MoreResults::Failed);
            return;
        };
        self.more_results.remove(key);
        page.more_from = results.more_from;
        let known: HashSet<String> = page.tracks.iter().map(|t| t.uri.clone()).collect();
        page.tracks.extend(
            results
                .tracks
                .into_iter()
                .filter(|t| !known.contains(&t.uri)),
        );
        for (name, cards) in results.shelves {
            match page.shelves.iter_mut().find(|(shelf, _)| *shelf == name) {
                Some((_, shown)) => {
                    let known: HashSet<String> = shown.iter().map(|c| c.uri.clone()).collect();
                    shown.extend(cards.into_iter().filter(|c| !known.contains(&c.uri)));
                }
                None => page.shelves.push((name, cards)),
            }
        }
    }
    pub fn open_page(&mut self, key: &str) {
        if key.is_empty() {
            return;
        }
        if key == "settings" {
            self.opens_at_login = self.autostart.is_on();
        }
        self.player_open = false;
        if self.page() != key || self.back_stack.is_empty() {
            self.back_stack.push(key.to_owned());
            if self.back_stack.len() > 60 {
                self.back_stack.remove(0);
            }
            self.forward_stack.clear();
            self.reset_page_view();
        }
        self.reload_page(key);
    }
    fn reload_page(&mut self, key: &str) {
        if matches!(key, "settings" | "search") {
            return;
        }
        // Retry pages that failed.
        if self.pages.get(key).is_some_and(|p| p.error.is_some()) {
            self.pages.remove(key);
        }
        if self.pages.len() > 40 {
            let search = format!("search:{}", self.query.trim());
            let trail = &self.back_stack[self.back_stack.len().saturating_sub(12)..];
            self.pages
                .retain(|k, _| trail.contains(k) || k == "home" || k == "library" || *k == search);
        }
        if self.account.is_some() {
            self.send(Ask::Load(key.to_owned()));
        }
        self.request_saved_state(key);
    }
    fn go_back(&mut self) {
        if self.player_open {
            self.player_open = false;
        } else if self.back_stack.len() > 1 {
            self.forward_stack.extend(self.back_stack.pop());
            self.reset_page_view();
            let key = self.page().to_owned();
            if !self.pages.contains_key(&key) {
                self.reload_page(&key);
            }
        }
    }
    fn go_forward(&mut self) {
        if let Some(key) = self.forward_stack.pop() {
            if !self.pages.contains_key(&key) {
                self.reload_page(&key);
            }
            self.back_stack.push(key);
            self.reset_page_view();
        }
    }
    fn reset_page_view(&mut self) {
        self.filter.clear();
        self.sort = None;
        self.selection = Default::default();
    }

    pub fn position(&self) -> u64 {
        let moved = if self.playback.playing {
            self.playback_updated_at.elapsed().as_millis() as u64
        } else {
            0
        };
        let end = self.playback.track.as_ref().map_or(0, |t| t.duration_ms);
        (self.playback.position_ms + moved).min(if end == 0 { u64::MAX } else { end })
    }
    fn commit_position(&mut self) {
        self.playback.position_ms = self.position();
        self.playback_updated_at = Instant::now();
    }
    /// Buttons update the UI at once; the player's next report corrects it.
    pub fn play_pause(&mut self) {
        if self.playback.track.is_none() {
            return;
        }
        self.commit_position();
        self.playback.playing = !self.playback.playing;
        self.send_command(if self.playback.playing {
            Cmd::Play
        } else {
            Cmd::Pause
        });
    }
    fn seek(&mut self, ms: u64) {
        self.last_jump = Some(Jump {
            at: Instant::now(),
            from_ms: self.position(),
        });
        self.playback.position_ms = ms;
        self.playback_updated_at = Instant::now();
        self.send_command(Cmd::Seek(ms));
    }
    /// The player may still report the old place for a moment after a jump, which would move the
    /// position back and forth.
    fn is_from_before_jump(&self, reported_ms: u64) -> bool {
        const PLAYER_CATCHES_UP_IN: Duration = Duration::from_secs(2);
        const PLAYED_ON_MS: u64 = 3_000;
        self.last_jump.as_ref().is_some_and(|jump| {
            let from_old_place = reported_ms.abs_diff(jump.from_ms);
            jump.at.elapsed() < PLAYER_CATCHES_UP_IN
                && from_old_place < PLAYED_ON_MS
                && from_old_place < reported_ms.abs_diff(self.position())
        })
    }
    fn set_volume(&mut self, volume: u8, done: bool) {
        if volume != self.playback.volume {
            self.send_command(Cmd::Volume(volume));
        }
        self.playback.volume = volume;
        if self.route.is_none() {
            self.settings.volume = volume;
        }
        self.volume_hold = Some(Instant::now());
        if done {
            self.save_settings();
        }
    }
    fn toggle_shuffle(&mut self) {
        self.playback.shuffle = !self.playback.shuffle;
        self.send_command(Cmd::Shuffle(self.playback.shuffle));
    }
    fn cycle_repeat(&mut self) {
        self.playback.repeat = match self.playback.repeat {
            Repeat::Off => Repeat::Context,
            Repeat::Context => Repeat::Track,
            Repeat::Track => Repeat::Off,
        };
        self.send_command(Cmd::Repeat(self.playback.repeat));
    }
    fn play_from(&mut self, context: &str, tracks: &[Track], at: usize) {
        let Some(track) = tracks.get(at) else { return };
        let lone = !matches!(uri_kind(context), "playlist" | "album") && context != "liked";
        let from = (!lone).then(|| track.uri.clone());
        let around = if lone {
            vec![]
        } else {
            tracks[at..]
                .iter()
                .take(500)
                .map(|t| t.uri.clone())
                .collect()
        };
        self.send(Ask::Play {
            context: if lone {
                track.uri.clone()
            } else {
                context.into()
            },
            from,
            shuffle: false,
            around,
        });
        self.show_track(track.clone());
    }
    fn play_all(&mut self, context: &str, shuffle: bool) {
        self.send(Ask::Play {
            context: context.into(),
            from: None,
            shuffle,
            around: vec![],
        });
        if !shuffle
            && !self.playback.shuffle
            && let Some(track) = self
                .pages
                .get(context)
                .and_then(|p| p.tracks.first())
                .cloned()
        {
            self.show_track(track);
        }
    }
    /// `seed` is what the radio's songs should be like, and `name` what it's called.
    fn radio_menu_item(&mut self, ui: &mut Ui, seed: &str, name: &str) {
        // Only the player on this computer is known to open a radio.
        if self.route.is_some() {
            return;
        }
        let Some(radio) = radio_uri(seed) else { return };
        if ui.button("Start radio").clicked() {
            self.play_all(&radio, false);
            self.toast(format!("Starting {name} Radio"));
            self.radio = Some((radio, name.to_owned()));
            ui.close();
        }
    }
    fn play_tracks(&mut self, tracks: Vec<Track>) {
        let Some(first) = tracks.first().cloned() else {
            return;
        };
        self.send(Ask::Play {
            context: String::new(),
            from: Some(first.uri.clone()),
            shuffle: false,
            around: tracks.into_iter().take(500).map(|t| t.uri).collect(),
        });
        self.show_track(first);
    }
    fn enqueue(&mut self, tracks: Vec<Track>, first: bool) {
        let many = tracks.len();
        self.send(Ask::Queue { tracks, first });
        self.toast(match (many, first) {
            (1, true) => "Plays next".into(),
            (1, false) => "Added to the queue".into(),
            (n, true) => format!("{n} songs play next"),
            (n, false) => format!("{n} songs added to the queue"),
        });
    }
    fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        self.send(Ask::Sleep(sleep));
        self.toast(match sleep {
            None => "Sleep timer off".into(),
            Some(Sleep::EndOfSong) => "Music stops after this song".into(),
            Some(Sleep::At(_)) => format!("Music stops in {}", self.sleep_left()),
        });
    }
    fn sleep_left(&self) -> String {
        match self.sleep {
            Some(Sleep::At(at)) => {
                let left = at.saturating_duration_since(Instant::now()).as_secs();
                if left >= 60 {
                    format!("{} min", left.div_ceil(60))
                } else {
                    format!("{left} s")
                }
            }
            Some(Sleep::EndOfSong) => "After this song".into(),
            None => String::new(),
        }
    }
    fn is_own_playlist(&self, playlist: &Card) -> bool {
        self.account
            .as_ref()
            .is_some_and(|a| a.name == playlist.subtitle)
    }
    fn show_track(&mut self, track: Track) {
        self.playback.track = Some(track);
        self.playback.position_ms = 0;
        self.playback.playing = true;
        self.playback_updated_at = Instant::now();
        self.on_track_change();
    }
    fn on_track_change(&mut self) {
        let Some(track) = self.playback.track.clone() else {
            return;
        };
        if !self.liked.contains_key(&track.uri) && self.account.is_some() {
            self.send(Ask::CheckLiked(track.uri.clone()));
        }
        self.request_lyrics();
    }
    fn request_lyrics(&mut self) {
        if !(self.mini || self.player_open && self.side_panel == Side::Lyrics) {
            return;
        }
        let Some(track) = self.playback.track.clone() else {
            return;
        };
        if self
            .lyrics
            .as_ref()
            .is_none_or(|(uri, _)| *uri != track.uri)
        {
            self.lyrics = Some((track.uri.clone(), None));
            self.lyrics_scrolled_at = None;
            self.send(Ask::Lyrics(track));
        }
    }
    fn toggle_like(&mut self, uri: &str) {
        let on = !self.liked.get(uri).copied().unwrap_or(false);
        self.set_liked(vec![uri.to_owned()], on);
        self.like_burst = on.then(|| motion::LikeBurst {
            uri: uri.to_owned(),
            started_at: Instant::now(),
        });
    }
    fn set_liked(&mut self, uris: Vec<String>, on: bool) {
        self.liked.extend(uris.iter().map(|u| (u.clone(), on)));
        self.send(Ask::Like(uris, on));
        self.toast(if on {
            "Added to Liked Songs"
        } else {
            "Removed from Liked Songs"
        });
    }

    /// `None` for items that can't be saved, such as the user's own playlists.
    fn is_saved(&self, uri: &str) -> Option<bool> {
        let known = self.liked.get(uri).copied();
        match uri_kind(uri) {
            "album" | "artist" => Some(known.unwrap_or(false)),
            "playlist" => {
                let here = self.playlists.iter().find(|p| p.uri == uri);
                if here.is_some_and(|p| self.is_own_playlist(p)) {
                    None
                } else {
                    Some(known.unwrap_or(here.is_some()))
                }
            }
            _ => None,
        }
    }
    fn request_saved_state(&mut self, uri: &str) {
        if matches!(uri_kind(uri), "album" | "artist")
            && !self.liked.contains_key(uri)
            && self.account.is_some()
        {
            self.send(Ask::CheckLiked(uri.to_owned()));
        }
    }
    fn set_card_saved(&mut self, card: &Card, on: bool) {
        self.liked.insert(card.uri.clone(), on);
        self.send(Ask::Like(vec![card.uri.clone()], on));
        self.toast(match (uri_kind(&card.uri), on) {
            ("artist", true) => format!("Following {}", card.name),
            ("artist", false) => format!("Not following {} any more", card.name),
            (_, true) => "Added to your library".into(),
            (_, false) => "Removed from your library".into(),
        });
    }

    fn drag_pointer(&self, ctx: &egui::Context) -> Option<Pos2> {
        self.dragged
            .as_ref()?
            .still
            .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
    }
    fn update_drag(&mut self, ctx: &egui::Context) {
        let onto = self.drop_target.take();
        self.can_reorder = false;
        let Some(hand) = self.drag_pointer(ctx) else {
            self.dragged = None;
            return;
        };
        let Some(held) = &self.dragged else { return };
        let still = held.still.is_some();
        if self.player_open || self.dialog.is_some() || self.account.is_none() {
            self.dragged = None;
            return;
        }
        if !still && !ctx.input(|i| i.pointer.primary_down()) {
            let held = self.dragged.take();
            if ctx.input(|i| i.pointer.primary_released())
                && let (Some(held), Some(onto)) = (held, onto)
            {
                self.finish_drop(held, onto);
            }
            return;
        }
        ctx.set_cursor_icon(if onto.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NoDrop
        });
        let (name, art) = (
            if held.tracks.len() == 1 {
                held.tracks[0].name.clone()
            } else {
                format!("{} songs", held.tracks.len())
            },
            held.tracks[0].art.small.clone(),
        );
        let about = match &onto {
            Some(DropTarget::Place(_)) => "Move here".to_owned(),
            Some(DropTarget::Playlist(card)) => format!("Add to {}", card.name),
            Some(DropTarget::Liked) => "Add to Liked Songs".into(),
            None => held.tracks[0].artist_names(),
        };
        egui::Area::new(Id::unique("held"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .constrain(false)
            .fixed_pos(hand + vec2(14.0, 12.0))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(230.0, 52.0), Sense::hover());
                ui.painter().add(
                    egui::Shadow {
                        offset: [0, 6],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    }
                    .as_shape(rect, 13),
                );
                ui.painter().rect_filled(rect, 13.0, card_high());
                ui.painter().rect_stroke(
                    rect,
                    13.0,
                    Stroke::new(1.0, border()),
                    StrokeKind::Inside,
                );
                self.cover(
                    ui,
                    Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(40.0)),
                    &art,
                    9.0,
                );
                text_line(
                    ui,
                    pos2(rect.left() + 57.0, rect.center().y - 9.0),
                    Align2::LEFT_CENTER,
                    160.0,
                    &name,
                    medium(13.5),
                    fg(),
                );
                text_line(
                    ui,
                    pos2(rect.left() + 57.0, rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    160.0,
                    &about,
                    regular(12.0),
                    if onto.is_some() { ACCENT } else { dim() },
                );
            });
    }
    fn finish_drop(&mut self, held: DraggedTracks, onto: DropTarget) {
        let uris: Vec<String> = held.tracks.iter().map(|t| t.uri.clone()).collect();
        match onto {
            DropTarget::Playlist(playlist) => self.send(Ask::AddToPlaylist { playlist, uris }),
            DropTarget::Liked => self.set_liked(uris, true),
            DropTarget::Place(to) => {
                let moves = crate::core::plan_moves(&held.at, to);
                let Some(page) = self.pages.get_mut(&held.key).filter(|_| !moves.is_empty()) else {
                    return;
                };
                crate::core::apply_moves(&mut page.tracks, &moves);
                let version = page.card.version.clone();
                let first = to - held.at.iter().filter(|i| **i < to).count();
                self.selection_anchor = first;
                self.selection = (held.key.clone(), (first..first + held.at.len()).collect());
                self.reorder_pending = !self.demo_mode;
                self.send(Ask::MoveInPlaylist {
                    playlist: held.key,
                    version,
                    moves,
                });
            }
        }
    }

    fn receive_news(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let news: Vec<_> = core.news.try_iter().collect();
        for news in news {
            self.handle_news(ctx, news);
        }
    }
    fn handle_news(&mut self, ctx: &egui::Context, news: News) {
        match news {
            News::Account(account) => {
                let new = self.account.as_ref() != Some(&account);
                self.account = Some(account);
                self.signed_out = false;
                self.signing_in = false;
                self.sign_in_error = None;
                self.sign_in_delay = None;
                if new {
                    let key = self.page().to_owned();
                    self.reload_page(&key);
                    self.on_track_change();
                }
            }
            News::SignedOut => {
                self.signed_out = true;
                self.signing_in = false;
                self.sign_in_delay = None;
                self.account = None;
                self.pages.clear();
                self.more_results.clear();
                self.query.clear();
                self.playlists.clear();
                self.liked.clear();
            }
            News::SignInFailed(why) => {
                self.signing_in = false;
                self.sign_in_error = Some(why);
            }
            News::SignInDelayed(why) => self.sign_in_delay = Some(why),
            News::Playlists(list) => {
                self.liked.retain(|uri, _| uri_kind(uri) != "playlist");
                self.playlists = list;
            }
            News::Page(key, content) => self.receive_page(ctx, key, content),
            News::PlaylistChanged(playlist) => {
                if self.page() == playlist {
                    self.reload_page(&playlist);
                } else {
                    self.pages.remove(&playlist);
                }
            }
            News::SongsRemoved(key, songs) => self.offer_undo(key, songs),
            News::MoreTracks(key, tracks, done) => {
                self.row_order = None;
                if let Some(page) = self.pages.get_mut(&key) {
                    page.tracks.extend(tracks);
                    page.done = done;
                }
            }
            News::MoreResults(key, from, results) => self.add_results(&key, from, results),
            News::Liked(uri, on) => {
                self.liked.insert(uri, on);
            }
            News::Lyrics(uri, result) => {
                if self.lyrics.as_ref().is_some_and(|(u, _)| *u == uri) {
                    self.lyrics = Some((uri, Some(result)));
                }
            }
            News::Toast(text) => self.toast(text),
            News::PlayFailed => {
                self.commit_position();
                self.playback.playing = false;
            }
            News::Queue(own) => {
                self.hand_queued = own;
                self.dragged_queue_row = None;
            }
            News::SleepEnded => {
                self.sleep = None;
                // Don't save the volume while the sleep timer fades out.
                self.volume_hold = Some(Instant::now() + Duration::from_secs(6));
            }
            News::Devices(devices) => self.devices = Some(devices),
            News::Route(route) => {
                let place = route
                    .as_ref()
                    .map_or("this computer".to_owned(), |d| d.name.clone());
                if self.route != route {
                    self.toast(format!("Playing on {place}"));
                }
                self.route = route;
                if self.route.is_some() {
                    self.queue.clear();
                }
            }
            News::Quit => self.quit(ctx),
            News::TrayLost => {
                if self.settings.tray {
                    self.raised = true;
                }
            }
            News::Raise => {
                self.raised = true;
                self.show_big_window(ctx);
            }
            News::Player(event) => self.handle_player_event(event),
        }
    }
    fn receive_page(&mut self, ctx: &egui::Context, key: String, content: Content) {
        if key == "liked" {
            self.liked
                .extend(content.tracks.iter().map(|t| (t.uri.clone(), true)));
        }
        if key == "library" {
            for card in content.shelves.iter().flat_map(|(_, cards)| cards) {
                self.liked.entry(card.uri.clone()).or_insert(true);
            }
        }
        if uri_kind(&key) == "playlist" {
            self.reorder_pending = false;
        }
        if self.dragged.as_ref().is_some_and(|h| h.key == key) {
            self.dragged = None;
        }
        // The selection is stored by position, which may now be a different song.
        if self
            .pages
            .get(&key)
            .is_some_and(|old| old.tracks != content.tracks)
        {
            if self.selection.0 == key {
                self.selection = Default::default();
            }
            if self.page() == key {
                egui::Popup::close_all(ctx);
            }
        }
        self.row_order = None;
        self.more_results.remove(&key);
        self.pages.insert(key, content);
    }
    fn handle_player_event(&mut self, event: Event) {
        match event {
            Event::Status(status) => {
                if matches!(status, Status::NeedsKey | Status::Failed(_)) {
                    self.key_sent = false;
                }
                if status == Status::NeedsKey && self.settings.player_key_saved {
                    self.settings.player_key_saved = false;
                    self.save_settings();
                }
                if status == Status::Ready {
                    self.setup_hidden = false;
                }
                if matches!(status, Status::Restarting | Status::Failed(_)) && self.route.is_none()
                {
                    self.commit_position();
                    self.playback.playing = false;
                }
                self.status = status;
            }
            Event::KeySaved => {
                self.settings.player_key_saved = true;
                self.player_key.clear();
                self.key_sent = false;
                self.changing_key = false;
                self.save_settings();
            }
            Event::State(state) => self.apply_playback(state),
            Event::Queue(queue) => self.queue = queue,
            Event::Problem(text) => {
                self.key_sent = false;
                if self.status != Status::Ready && self.route.is_none() {
                    self.commit_position();
                    self.playback.playing = false;
                }
                self.toast(text);
            }
            Event::Pid(_) => {}
        }
    }
    fn apply_playback(&mut self, state: Playback) {
        // An idle player reports no track; keep showing the last one.
        if state.track.is_none() {
            self.commit_position();
            self.playback.playing = false;
            return;
        }
        let changed =
            self.playback.track.as_ref().map(|t| &t.uri) != state.track.as_ref().map(|t| &t.uri);
        let volume = if self
            .volume_hold
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            self.playback.volume
        } else {
            state.volume
        };
        // Don't save another device's volume as this computer's.
        if self.route.is_none() && volume != self.settings.volume {
            self.settings.volume = volume;
            self.save_settings();
        }
        let position_ms = if !changed && self.is_from_before_jump(state.position_ms) {
            self.position()
        } else {
            state.position_ms
        };
        self.playback = Playback {
            volume,
            position_ms,
            ..state
        };
        self.playback_updated_at = Instant::now();
        if changed {
            self.on_track_change();
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1)) {
            self.go_back();
        }
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra2)) {
            self.go_forward();
        }
        // Volume may repeat while its key is held; everything else fires once per press.
        let pressed_once = |wanted: Key| {
            ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted
                    )
                })
            })
        };
        let egui::Modifiers {
            command: ctrl, alt, ..
        } = ctx.input(|i| i.modifiers);
        if pressed_once(Key::Escape) {
            if self.dialog.is_some() {
                self.dialog = None;
            } else if self.dragged.take().is_some() {
            } else if self.fullscreen {
                self.set_fullscreen(ctx, false);
            } else if !self.selection.1.is_empty() && !self.player_open {
                self.selection.1.clear();
            } else if self.player_open {
                self.player_open = false;
            }
        }
        if pressed_once(Key::F11) {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
        if ctrl && pressed_once(Key::F) {
            self.player_open = false;
            self.focus_search = true;
        }
        if ctrl && pressed_once(Key::Q) {
            self.quit(ctx);
        }
        if ctrl && pressed_once(Key::Slash) {
            self.open_shortcuts(ctx);
        }
        if self.dialog.is_some() || ctx.text_edit_focused() {
            return;
        }
        if pressed_once(Key::Questionmark) {
            self.open_shortcuts(ctx);
        }
        if ctrl
            && pressed_once(Key::Z)
            && let Some(toast) = self.toasts.iter().rposition(|t| t.undo.is_some())
        {
            self.undo_removal(toast);
        }
        if pressed_once(Key::Space) {
            self.play_pause();
        }
        // It would also press the button that has the focus. Enter does that.
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space));
        if ctrl && pressed_once(Key::ArrowRight) {
            self.send_command(Cmd::Next);
        }
        if ctrl && pressed_once(Key::ArrowLeft) {
            self.send_command(Cmd::Previous);
        }
        if ctrl && ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            self.set_volume((self.playback.volume + 5).min(100), true);
        }
        if ctrl && ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            self.set_volume(self.playback.volume.saturating_sub(5), true);
        }
        if ctrl && pressed_once(Key::L) {
            self.toggle_lyrics();
        }
        if ctrl && pressed_once(Key::U) {
            self.queue_open = !self.queue_open;
        }
        if ctrl && pressed_once(Key::M) {
            self.set_mini(ctx, !self.mini || self.mini_closing_at.is_some());
        }
        if alt && pressed_once(Key::ArrowLeft) {
            self.go_back();
        }
        if alt && pressed_once(Key::ArrowRight) {
            self.go_forward();
        }
    }
    fn toggle_lyrics(&mut self) {
        if self.player_open && self.is_showing_lyrics() {
            self.side_panel = Side::None;
        } else {
            self.side_panel = Side::Lyrics;
            self.queue_open &= self.lyrics_fit;
        }
        self.player_open = true;
        self.request_lyrics();
    }
    fn is_showing_lyrics(&self) -> bool {
        self.side_panel == Side::Lyrics && self.lyrics_fit
    }
    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Fullscreen(on));
    }
    pub fn window_sizes(&self) -> Sizes {
        self.settings.sizes
    }
    /// Saves once resizing has stopped.
    fn remember_sizes(&mut self, ctx: &egui::Context, sizes: Sizes) {
        if sizes != self.settings.sizes {
            self.settings.sizes = sizes;
            self.resized_at = Some(Instant::now());
        }
        let Some(at) = self.resized_at else { return };
        if at.elapsed() > Duration::from_millis(600) {
            self.resized_at = None;
            self.save_settings();
        } else {
            ctx.request_repaint_after(Duration::from_millis(650));
        }
    }
    fn apply_theme(&mut self, ctx: &egui::Context) {
        let light = match self.settings.theme {
            Theme::System => platform::DESKTOP_IS_LIGHT.load(Ordering::Relaxed),
            theme => theme == Theme::Light,
        };
        if self.applied_theme == Some(light) {
            return;
        }
        self.applied_theme = Some(light);
        theme::LIGHT.store(light, Ordering::Relaxed);
        theme::style(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
        if self.mini {
            ctx.request_repaint_of(mini_viewport_id());
        }
    }
    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        if !on {
            if self.mini && !platform::MINI_PLAYER_FADES {
                return self.update_mini_closing(ctx);
            }
            // Play the closing animation first; `update_mini_closing` closes the window.
            if self.mini && self.mini_closing_at.is_none() {
                self.mini_closing_at = Some(Instant::now());
            }
            ctx.request_repaint_of(mini_viewport_id());
            ctx.request_repaint_after_for(Duration::from_millis(400), ViewportId::ROOT);
            return;
        }
        self.mini_closing_at = None;
        self.open_mini(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn open_mini(&mut self, ctx: &egui::Context) {
        if self.mini {
            return;
        }
        self.mini = true;
        self.mini_initial_size = self.settings.sizes.sanitized().mini;
        self.mini_initial_position = self.place_for_mini(ctx);
        self.mini_hidden_frames = if platform::MINI_PLAYER_FADES {
            0
        } else {
            MINI_WARM_UP
        };
        self.mini_lingers = false;
        self.mini_visibility = if platform::MINI_PLAYER_FADES {
            0.0
        } else {
            1.0
        };
        self.mini_frame_at = Instant::now();
        self.mini_alive.store(true, Ordering::Relaxed);
        ctx.request_repaint_of(ViewportId::ROOT);
        self.request_lyrics();
    }
    /// The bottom right of the big window, on desktops that let an app choose.
    fn place_for_mini(&self, ctx: &egui::Context) -> Option<Pos2> {
        let window = ctx.input_for(ViewportId::ROOT, |i| {
            let window = i.viewport();
            window.inner_rect.filter(|_| window.minimized != Some(true))
        })?;
        let mut view = window;
        if self.queue_open {
            view.max.x -= QUEUE_PANEL_WIDTH;
        }
        view.max -= vec2(MINI_MARGIN, PLAYER_BAR_HEIGHT);
        let place = view.max - Vec2::from(self.mini_initial_size);
        Some(place.max(window.min))
    }
    fn update_mini_closing(&mut self, ctx: &egui::Context) {
        self.mini = false;
        self.mini_hidden_frames = 0;
        self.mini_lingers = !platform::MINI_PLAYER_FADES;
        self.mini_closing_at = None;
        self.mini_alive.store(false, Ordering::Relaxed);
        if self.big_closed_at.take().is_some() {
            // Now both windows are closed.
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    /// The mini player only goes away when the big window draws, which it can't while minimized.
    fn hide_closed_mini(&self, ctx: &egui::Context) {
        if self.is_big_window_unseen() && !self.reopening {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn is_big_window_unseen(&self) -> bool {
        self.passes_without_drawing > MISSED_DRAWS_ALLOWED
    }
    fn expand_from_mini(&mut self, ctx: &egui::Context) {
        self.set_mini(ctx, false);
        self.player_open = true;
        self.show_big_window(ctx);
        self.request_lyrics();
    }
    fn show_big_window(&mut self, ctx: &egui::Context) {
        self.big_closed_at = None;
        self.big_frames_wanted = 3;
        self.passes_without_drawing = 0;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    /// Wayland ignores requests to bring a minimized window back, so open a new one instead.
    fn replace_stuck_window(&mut self, ctx: &egui::Context) {
        self.passes_without_drawing += 1;
        if self.big_frames_wanted == 0 || self.can_unminimize || self.reopening {
            return;
        }
        if self.is_big_window_unseen() {
            self.reopening = true;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        ctx.request_repaint_after_for(Duration::from_millis(50), ViewportId::ROOT);
    }
    fn corner_radius(&self, ctx: &egui::Context) -> u8 {
        if fills_screen(ctx) {
            0
        } else {
            platform::WINDOW_CORNER_RADIUS
        }
    }

    /// Drag to move, double-click to maximize.
    fn title_bar(&mut self, ui: &mut Ui, window: Rect, grows: bool, high: f32) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), high));
        // Tab skips it, because the keyboard can't do anything with it.
        let sense = Sense::CLICK | Sense::DRAG;
        let response = ui.interact(bar, ui.scope_id().with("title"), sense);
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragged_window = Some(ui.ctx().viewport_id());
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if response.double_clicked() && grows {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }
    fn window_buttons(&mut self, ui: &mut Ui, window: Rect) {
        let y = window.top() + 26.0;
        let x = window.right() - 26.0;
        let color = if self.player_open && !self.queue_open {
            white(0.72)
        } else {
            dim()
        };
        if self
            .icon_button(ui, "close", Icon::Close, pos2(x, y), 14.0, color, "Close")
            .clicked()
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        if self
            .icon_button(
                ui,
                "max",
                Icon::Max,
                pos2(x - 32.0, y),
                14.0,
                color,
                "Maximize",
            )
            .clicked()
        {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
        if self
            .icon_button(
                ui,
                "min",
                Icon::Min,
                pos2(x - 64.0, y),
                14.0,
                color,
                "Minimize",
            )
            .clicked()
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }
    fn handle_resize_edges(&mut self, ui: &Ui, window: Rect) {
        use egui::ResizeDirection as D;
        if platform::WINDOW_RESIZES_ITSELF || fills_screen(ui.ctx()) {
            return;
        }
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let near = |a: f32, b: f32| (a - b).abs() < 6.0;
        let (top, bottom, left, right) = (
            near(p.y, window.top()),
            near(p.y, window.bottom()),
            near(p.x, window.left()),
            near(p.x, window.right()),
        );
        let (way, cursor) = match (top, bottom, left, right) {
            (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNorthWest),
            (true, _, _, true) => (D::NorthEast, CursorIcon::ResizeNorthEast),
            (_, true, true, _) => (D::SouthWest, CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeSouthEast),
            (true, ..) => (D::North, CursorIcon::ResizeNorth),
            (_, true, ..) => (D::South, CursorIcon::ResizeSouth),
            (_, _, true, _) => (D::West, CursorIcon::ResizeWest),
            (_, _, _, true) => (D::East, CursorIcon::ResizeEast),
            _ => return,
        };
        ui.ctx().set_cursor_icon(cursor);
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.dragged_window = Some(ui.ctx().viewport_id());
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(way));
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let x = area.left();
        let names = sidebar_names_opacity(area.width());
        let middle = SLIM_SIDEBAR_WIDTH / 2.0;
        let logo_x = x + egui::lerp(middle..=30.0, names);
        self.logo(ui, pos2(logo_x, area.top() + 28.0), 29.0);
        if names > 0.0 {
            text_line(
                ui,
                pos2(x + 52.0, area.top() + 28.0),
                Align2::LEFT_CENTER,
                area.width() - 60.0,
                "Ghostify",
                heavy(19.0),
                fade(fg(), names),
            );
        }
        let mut y = area.top() + TOP_BAR_HEIGHT + 8.0;
        let page = self.page().to_owned();
        y = self.sidebar_links(ui, area, y, &page);
        y += 14.0;
        if names > 0.0 {
            text_line(
                ui,
                pos2(x + 22.0, y + 9.0),
                Align2::LEFT_CENTER,
                area.width() - 64.0,
                "Playlists",
                bold(15.0),
                fade(fg(), names),
            );
        }
        let plus_x = area.right() - egui::lerp(middle..=26.0, names);
        if self
            .icon_button(
                ui,
                "new-playlist",
                Icon::Plus,
                pos2(plus_x, y + 9.0),
                15.0,
                dim(),
                "New playlist",
            )
            .clicked()
        {
            self.dialog = Some((Dialog::New(vec![]), String::new()));
        }
        y += 30.0;
        let list = Rect::from_min_max(pos2(x, y), area.max);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(list).id_salt("playlists"),
            |ui| {
                ui.set_clip_rect(list);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.sidebar_playlists(ui, area.width(), &page));
            },
        );
    }
    /// Returns where the next thing below the links goes.
    fn sidebar_links(&mut self, ui: &mut Ui, area: Rect, top: f32, page: &str) -> f32 {
        let x = area.left();
        let mut y = top;
        let names = sidebar_names_opacity(area.width());
        for (icon, name, key) in [
            (Icon::Home, "Home", "home"),
            (Icon::Library, "Library", "library"),
            (Icon::Replay, "Replay", "replay:short_term"),
            (Icon::Settings, "Settings", "settings"),
        ] {
            let here = page == key || name == "Replay" && page.starts_with("replay:");
            let rect = Rect::from_min_size(pos2(x + 10.0, y), vec2(area.width() - 18.0, 38.0));
            let mut response = ui
                .interact(rect, Id::unique(("nav", key)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if names < 1.0 {
                response = response.on_hover_text(name);
            }
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
            let t = ui.ctx().animate_bool_with_time(response.id, here, 0.15);
            if here || response.hovered() {
                ui.painter()
                    .rect_filled(rect, 19.0, overlay(0.06 + 0.09 * t));
            }
            let color = if here { fg() } else { mild() };
            self.icons.paint(
                ui.painter(),
                icon,
                pos2(
                    x + egui::lerp(SLIM_SIDEBAR_WIDTH / 2.0..=31.0, names),
                    rect.center().y,
                ),
                18.0,
                color,
            );
            if names > 0.0 {
                text_line(
                    ui,
                    pos2(x + 53.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    rect.right() - x - 58.0,
                    name,
                    semibold(14.5),
                    fade(color, names),
                );
            }
            if response.clicked() {
                self.open_page(key);
            }
            y += 40.0;
        }
        y
    }
    /// Liked Songs, then the playlists.
    fn sidebar_playlists(&mut self, ui: &mut Ui, width: f32, page: &str) {
        const LIST: f32 = 52.0;
        let liked = Card {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            subtitle: self
                .pages
                .get("liked")
                .map(|p| format!("{} songs", p.card.count))
                .unwrap_or_default(),
            ..Default::default()
        };
        let rows = self.playlists.len() + 1;
        let (all, _) = ui.allocate_exact_size(vec2(width, rows as f32 * LIST), Sense::hover());
        let clip = ui.clip_rect();
        if let Some(hand) = self.drag_pointer(ui.ctx())
            && clip.contains(hand)
        {
            scroll_near_edge(ui, clip, hand);
        }
        let first = ((clip.top() - all.top()) / LIST).max(0.0) as usize;
        let last = (((clip.bottom() - all.top()) / LIST).max(0.0) as usize + 1).min(rows);
        for i in first..last {
            let card = if i == 0 {
                liked.clone()
            } else {
                self.playlists[i - 1].clone()
            };
            let rect = Rect::from_min_size(
                pos2(all.left() + 10.0, all.top() + i as f32 * LIST),
                vec2(width - 18.0, LIST - 2.0),
            );
            let names = sidebar_names_opacity(width);
            self.sidebar_playlist(ui, rect, i, &card, page, names);
        }
    }
    /// Row 0 is Liked Songs.
    fn sidebar_playlist(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        i: usize,
        card: &Card,
        page: &str,
        names: f32,
    ) {
        let clip = ui.clip_rect();
        let mut response = ui
            .interact(rect, Id::unique(("list", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if names < 1.0 {
            response = response.on_hover_text(&card.name);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
        let here = page == card.uri;
        let taker = if i == 0 {
            Some(DropTarget::Liked)
        } else if self.is_own_playlist(card) {
            Some(DropTarget::Playlist(card.clone()))
        } else {
            None
        };
        if let (Some(held), Some(hand), Some(onto)) =
            (&self.dragged, self.drag_pointer(ui.ctx()), taker)
            && held.key != card.uri
            && rect.intersect(clip).contains(hand)
        {
            self.drop_target = Some(onto);
            ui.painter()
                .rect_filled(rect, 12.0, ACCENT.gamma_multiply(0.22));
            ui.painter()
                .rect_stroke(rect, 12.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        } else if here || response.hovered() {
            ui.painter()
                .rect_filled(rect, 12.0, overlay(if here { 0.13 } else { 0.06 }));
        }
        let art = Rect::from_min_size(rect.min + vec2(6.0, 5.0), Vec2::splat(40.0));
        if i == 0 {
            ui.painter().rect_filled(art, 9.0, ACCENT);
            self.icons.paint(
                ui.painter(),
                Icon::StarFilled,
                art.center(),
                20.0,
                Color32::WHITE,
            );
        } else {
            self.cover(ui, art, &card.art.small, 9.0);
        }
        let playing = self.playback.context == card.uri
            || i == 0 && self.playback.context.ends_with(":collection");
        if names > 0.0 {
            let at = pos2(art.right() + 11.0, rect.center().y);
            paint_playlist_names(ui, card, at, rect.right() - 9.0, names, playing);
        }
        if playing && names < 1.0 {
            let stroke = Stroke::new(2.0, fade(ACCENT, 1.0 - names));
            ui.painter()
                .rect_stroke(art, 9.0, stroke, StrokeKind::Outside);
        }
        if response.clicked() {
            self.open_page(&card.uri);
        }
        if response.double_clicked() {
            self.play_all(&card.uri, false);
        }
        response.context_menu(|ui| {
            ui.set_min_width(150.0);
            if ui.button("Play").clicked() {
                self.play_all(&card.uri, false);
                ui.close();
            }
            if ui.button("Shuffle").clicked() {
                self.play_all(&card.uri, true);
                ui.close();
            }
            if i > 0 {
                self.playlist_menu(ui, card);
            }
        });
    }
    fn playlist_menu(&mut self, ui: &mut Ui, card: &Card) {
        let mine = self.is_own_playlist(card);
        self.radio_menu_item(ui, &card.uri, &card.name);
        if mine && ui.button("Rename").clicked() {
            self.dialog = Some((Dialog::Rename(card.clone()), card.name.clone()));
            ui.close();
        }
        if ui
            .button(if mine {
                "Delete"
            } else {
                "Remove from library"
            })
            .clicked()
        {
            self.dialog = Some((Dialog::Drop(card.clone()), String::new()));
            ui.close();
        }
    }
    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some((dialog, mut text)) = self.dialog.take() else {
            return;
        };
        let (title, button) = match &dialog {
            Dialog::New(_) => ("New playlist".to_owned(), "Create"),
            Dialog::Rename(_) => ("Rename playlist".to_owned(), "Save"),
            Dialog::Drop(card) => {
                if self.is_own_playlist(card) {
                    (format!("Delete {}?", card.name), "Delete")
                } else {
                    (format!("Remove {}?", card.name), "Remove")
                }
            }
            Dialog::Shortcuts => (String::new(), ""),
        };
        let frame = egui::Frame::new()
            .fill(card_fill())
            .corner_radius(20)
            .stroke(Stroke::new(1.0, border()));
        let modal =
            egui::Modal::new(Id::unique("dialog"))
                .frame(frame)
                .show(ctx, |ui| match dialog {
                    Dialog::Shortcuts => self.shortcuts_body(ui),
                    _ => self.dialog_body(ui, &dialog, &title, button, &mut text),
                });
        let open = modal.inner;
        if open && !modal.should_close() {
            self.dialog = Some((dialog, text));
        }
    }

    /// Returns whether the dialog stays open.
    fn dialog_body(
        &mut self,
        ui: &mut Ui,
        dialog: &Dialog,
        title: &str,
        confirm_label: &str,
        name: &mut String,
    ) -> bool {
        let (card, _) = ui.allocate_exact_size(vec2(400.0, 176.0), Sense::hover());
        text_line(
            ui,
            card.min + vec2(24.0, 36.0),
            Align2::LEFT_CENTER,
            352.0,
            title,
            bold(19.0),
            fg(),
        );
        let mut confirmed = false;
        if let Dialog::Drop(playlist) = dialog {
            let explanation = if self.is_own_playlist(playlist) {
                "Spotify keeps deleted playlists for 90 days. You can bring one back on \
                 spotify.com under Recover playlists."
            } else {
                "It leaves your library. You can add it again in Spotify."
            };
            let galley = ui
                .painter()
                .layout(explanation.into(), regular(13.5), mild(), 352.0);
            ui.painter()
                .galley(card.min + vec2(24.0, 60.0), galley, fg());
        } else {
            let area = Rect::from_min_size(card.min + vec2(24.0, 62.0), vec2(352.0, 44.0));
            let field = self.text_field(ui, area, name, "Name", false);
            confirmed = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !confirmed {
                field.request_focus();
            }
        }
        let button_size = vec2(170.0, 40.0);
        let y = card.bottom() - 60.0;
        let cancel_area = Rect::from_min_size(pos2(card.left() + 24.0, y), button_size);
        let confirm_area = Rect::from_min_size(pos2(card.right() - 194.0, y), button_size);
        let cancelled = self
            .pill(ui, "cancel", cancel_area, None, "Cancel", false)
            .clicked();
        confirmed |= self
            .pill(ui, "confirm", confirm_area, None, confirm_label, true)
            .clicked();

        let name = name.trim().to_owned();
        let needs_name = !matches!(dialog, Dialog::Drop(_));
        if !confirmed || needs_name && name.is_empty() {
            return !cancelled;
        }
        match dialog {
            Dialog::New(uris) => self.send(Ask::NewPlaylist {
                name,
                uris: uris.clone(),
            }),
            Dialog::Rename(card) => self.send(Ask::RenamePlaylist {
                uri: card.uri.clone(),
                name,
            }),
            Dialog::Drop(card) => {
                self.playlists.retain(|p| p.uri != card.uri);
                if self.page() == card.uri {
                    self.open_page("home");
                }
                self.send(Ask::UnfollowPlaylist(card.uri.clone()));
            }
            Dialog::Shortcuts => {}
        }
        false
    }

    fn toasts(&mut self, ui: &Ui, window: Rect) {
        const FADE_SECONDS: f32 = 0.3;
        self.toasts
            .retain(|t| t.shown_at.elapsed().as_secs_f32() < t.seconds());
        let ctx = ui.ctx();
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts"));
        let painter = ctx.layer_painter(layer);
        let mut y = window.bottom() - PLAYER_BAR_HEIGHT - 18.0;
        let mut undone = None;
        for (i, toast) in self.toasts.iter().enumerate().rev() {
            let age = toast.shown_at.elapsed().as_secs_f32();
            let fades_at = toast.seconds() - FADE_SECONDS;
            let t = ease_out(age / 0.2) * (1.0 - ease_out((age - fades_at) / FADE_SECONDS));
            let galley = painter.layout(
                toast.text.clone(),
                medium(13.5),
                overlay(t),
                window.width() - 140.0,
            );
            let undo_width = if toast.undo.is_some() { 58.0 } else { 0.0 };
            let rect = Rect::from_center_size(
                pos2(
                    window.center().x,
                    y - galley.size().y / 2.0 + (1.0 - t) * 8.0,
                ),
                galley.size() + vec2(28.0 + undo_width, 18.0),
            );
            painter.rect(
                rect,
                rect.height() / 2.0,
                fade(card_high(), t),
                Stroke::new(1.0, overlay(0.08 * t)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + vec2(14.0, 9.0), galley, fg());
            if toast.undo.is_some() {
                let button =
                    Rect::from_min_max(pos2(rect.right() - undo_width - 4.0, rect.top()), rect.max);
                if undo_button(ctx, &painter, button, i, t) {
                    undone = Some(i);
                }
            }
            y -= rect.height() + 8.0;
            let is_fading = age < 0.2 || age >= fades_at;
            ctx.request_repaint_after(if is_fading {
                Duration::ZERO
            } else {
                Duration::from_secs_f32(fades_at - age)
            });
        }
        if let Some(toast) = undone {
            self.undo_removal(toast);
        }
    }
}
fn undo_button(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    toast: usize,
    opacity: f32,
) -> bool {
    let response = egui::Area::new(Id::unique(("undo", toast)))
        .order(egui::Order::Tooltip)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.allocate_response(rect.size(), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Undo"));
    let color = if response.hovered() { fg() } else { ACCENT };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Undo",
        semibold(13.5),
        fade(color, opacity),
    );
    response.clicked()
}

impl App {
    /// Redraws continuously only while something moves. `pace` is `None` when nobody can see it.
    fn schedule_repaint(&mut self, ctx: &egui::Context, pace: Option<FrameRate>) {
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        let on = self.settings.visualizer != Visualizer::Off;
        if let Some(core) = &self.core {
            core.audio_tap.set_watched(on && self.playback.playing);
        }
        // A hidden mini player isn't redrawn, so finish closing it here.
        if self
            .mini_closing_at
            .is_some_and(|at| at.elapsed() > Duration::from_millis(350))
        {
            self.update_mini_closing(ctx);
        }
        let playing = self.playback.playing;
        if on && let Some(core) = &self.core {
            let moving = self.analyzer.update(&core.audio_tap, playing, dt);
            if let Some(pace) = pace
                && (playing || moving)
            {
                self.request_next_frame(ctx, pace);
            }
        }
        if playing {
            self.ghost.last_played_at = Instant::now();
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.update_backdrop(ctx);
    }
    fn draw_main_window(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.track_big_window(&ctx);
        self.handle_keys(&ctx);
        self.apply_theme(&ctx);
        let window = ui.max_rect();
        let pace = if self.player_open {
            FrameRate::Full
        } else {
            FrameRate::Half
        };
        self.schedule_repaint(&ctx, has_room(window).then_some(pace));
        if !has_room(window) {
            return;
        }
        self.stop_waiting_during_drag(ui);
        let round = self.corner_radius(&ctx);
        let (max, full) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });
        if !full {
            self.remember_sizes(
                &ctx,
                Sizes {
                    main: if max {
                        self.settings.sizes.main
                    } else {
                        window.size().into()
                    },
                    maximized: max,
                    ..self.settings.sizes
                },
            );
        }
        ui.painter().rect_filled(window, round, bg());
        if self.account.is_none() && (self.signed_out || self.settings.client_id.is_empty()) {
            self.title_bar(ui, window, true, TOP_BAR_HEIGHT);
            self.window_buttons(ui, window);
            self.sign_in(ui, window);
        } else {
            self.draw_signed_in(ui, window);
        }
        self.update_drag(&ctx);
        self.show_dialog(&ctx);
        if round > 0 {
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("frame"),
            ))
            .rect_stroke(
                window,
                round,
                Stroke::new(1.0, overlay(0.09)),
                StrokeKind::Inside,
            );
        }
        outline_focused(&ctx);
        self.toasts(ui, window);
        self.handle_resize_edges(ui, window);
    }
    /// Notices whether the big window is on the screen, and when the user closes it.
    fn track_big_window(&mut self, ctx: &egui::Context) {
        self.passes_without_drawing = 0;
        if self.big_frames_wanted > 0 {
            self.big_frames_wanted -= 1;
            ctx.request_repaint();
        }
        if self
            .big_closed_at
            .is_some_and(|at| at.elapsed() > Duration::from_secs(1))
            && ctx.input(|i| i.viewport().focused == Some(true))
        {
            // The user brought it back.
            self.big_closed_at = None;
        }
        // The mini player is a child of this window, so minimize instead of closing.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && !self.reopening
            && self.mini
            && self.stays_in_tray()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            self.big_closed_at = Some(Instant::now());
        }
    }
    fn draw_signed_in(&mut self, ui: &mut Ui, window: Rect) {
        let ctx = ui.ctx().clone();
        let above = Rect::from_min_max(window.min, window.max - vec2(0.0, PLAYER_BAR_HEIGHT));
        let panel = ctx.animate_bool_with_time_and_easing(
            Id::unique("panel"),
            self.queue_open,
            0.18,
            ease_out,
        ) * QUEUE_PANEL_WIDTH;
        let view = Rect::from_min_max(above.min, above.max - vec2(panel, 0.0));
        let beside_queue = window.width()
            - if self.queue_open {
                QUEUE_PANEL_WIDTH
            } else {
                0.0
            };
        self.lyrics_fit = beside_queue >= LYRICS_MIN_WIDTH;
        let sidebar = sidebar_width(&ctx, view.width());
        let t = motion::animate_opening(&ctx, self.player_open);
        let t = self.demo_morph.unwrap_or(t);
        let was_sliding = self.is_player_sliding();
        self.slid_at = (t > 0.0 && t < 1.0).then(Instant::now);
        if was_sliding && self.slid_at.is_none() && self.mini {
            ctx.request_repaint_of(mini_viewport_id());
        }
        if t < 1.0 {
            self.title_bar(ui, window, true, TOP_BAR_HEIGHT);
            self.sidebar(
                ui,
                Rect::from_min_size(window.min, vec2(sidebar, above.height())),
            );
            let content = Rect::from_min_max(pos2(window.left() + sidebar, window.top()), view.max);
            ui.scope(|ui| {
                ui.set_clip_rect(content.intersect(ui.clip_rect()));
                let width = content.width().max(MIN_PAGE_WIDTH);
                let page = Rect::from_min_size(content.min, vec2(width, content.height()));
                self.show_page(ui, page);
            });
            self.player_setup(ui, content);
        }
        if t < 1.0 {
            self.player_bar(
                ui,
                Rect::from_min_max(pos2(window.left(), above.bottom()), window.max),
            );
        }
        if panel > 0.0 {
            self.queue_panel(
                ui,
                Rect::from_min_max(
                    pos2(above.right() - panel, above.top()),
                    pos2(
                        window.right(),
                        egui::lerp(above.bottom()..=window.bottom(), t),
                    ),
                ),
            );
        }
        if t < 1.0 || panel > 0.0 {
            self.window_buttons(ui, window);
        }
        if t > 0.0 {
            self.draw_open_player(ui, window, panel, t);
        }
    }
    /// `t` goes from 0, the player bar, to 1, the full player.
    fn draw_open_player(&mut self, ui: &mut Ui, window: Rect, panel: f32, t: f32) {
        let view = Rect::from_min_max(window.min, window.max - vec2(panel, 0.0));
        let from = player::bar_rect(Rect::from_min_max(
            pos2(window.left(), window.bottom() - PLAYER_BAR_HEIGHT),
            window.max,
        ));
        // Let clicks through while the player closes.
        egui::Area::new(Id::unique("player"))
            .order(egui::Order::Middle)
            .interactable(self.player_open)
            .fixed_pos(view.min)
            .constrain(false)
            .movable(false)
            .show(&ui.ctx().clone(), |ui| {
                let _cover = on_cover(true);
                ui.set_clip_rect(view);
                ui.allocate_rect(
                    view,
                    if self.player_open {
                        Sense::CLICK | Sense::DRAG
                    } else {
                        Sense::hover()
                    },
                );
                if self.player_open {
                    self.title_bar(ui, view, true, TOP_BAR_HEIGHT);
                } else {
                    ui.disable();
                }
                self.now_playing(ui, view, from, t);
                ui.set_clip_rect(view);
                if self.player_open && panel == 0.0 {
                    self.window_buttons(ui, window);
                }
            });
    }
    /// Windows throws away what a hidden window draws, so open it off the screen first. Otherwise it
    /// would show up blank.
    fn reveal_mini(&mut self, ui: &Ui) {
        if self.mini_hidden_frames == 0 {
            return;
        }
        let is_first = self.mini_hidden_frames == MINI_WARM_UP;
        self.mini_hidden_frames -= 1;
        let is_ready = self.mini_hidden_frames == 0;
        ui.ctx().request_repaint();
        if !is_first && !is_ready {
            return;
        }
        ui.painter().add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| {
                platform::skip_window_animations();
                platform::keep_off_screen(!is_ready);
            })),
        });
        if is_first {
            ui.ctx().send_viewport_cmd(ViewportCommand::Visible(true));
        } else {
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    }
    fn draw_mini_window(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.set_mini(&ctx, false);
        }
        self.receive_news(&ctx);
        self.covers.update(&ctx);
        self.handle_keys(&ctx);
        self.apply_theme(&ctx);
        self.schedule_repaint(&ctx, Some(FrameRate::of_window(&ctx)));
        if !self.mini {
            if !self.mini_lingers || self.is_big_window_unseen() {
                return self.hide_closed_mini(&ctx);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let _cover = on_cover(true);
        let window = ui.max_rect();
        if !has_room(window) {
            return;
        }
        self.stop_waiting_during_drag(ui);
        if self.mini_closing_at.is_none() && self.mini_visibility == 1.0 {
            self.remember_sizes(
                &ctx,
                Sizes {
                    mini: window.size().into(),
                    ..self.settings.sizes
                },
            );
        }
        let dt = self.mini_frame_at.elapsed().as_secs_f32().min(0.05);
        self.mini_frame_at = Instant::now();
        let leaving = self.mini_closing_at.is_some();
        self.mini_visibility =
            (self.mini_visibility + if leaving { -dt / 0.18 } else { dt / 0.26 }).clamp(0.0, 1.0);
        if self.mini_visibility > 0.0 && self.mini_visibility < 1.0 {
            ctx.request_repaint();
        }
        if leaving && self.mini_visibility == 0.0 {
            return self.update_mini_closing(&ctx);
        }
        let shape = MiniShape::for_size(window.size());
        // Small shapes have no title bar, so drag them anywhere.
        self.title_bar(
            ui,
            window,
            false,
            if shape == MiniShape::Full {
                TOP_BAR_HEIGHT
            } else {
                window.height()
            },
        );
        let t = ease_out(self.mini_visibility);
        ui.set_opacity(t);
        self.mini_player(
            ui,
            Rect::from_center_size(window.center(), window.size() * egui::lerp(0.88..=1.0, t)),
            shape,
        );
        outline_focused(&ctx);
        self.handle_resize_edges(ui, window);
        self.reveal_mini(ui);
    }
}

pub fn mini_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("mini")
}
/// Shares the app between its two windows.
pub struct Windows(pub Arc<Mutex<App>>);
impl Windows {
    pub fn new(app: App) -> Self {
        Self(Arc::new(Mutex::new(app)))
    }
    pub fn app(&self) -> std::sync::MutexGuard<'_, App> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
/// It gives up its own width first, so that the page doesn't have to change.
fn sidebar_width(ctx: &egui::Context, window_width: f32) -> f32 {
    let left_over = (window_width - COMFORTABLE_PAGE_WIDTH).floor();
    let slim = ctx.animate_bool_with_time_and_easing(
        Id::unique("slim-sidebar"),
        left_over < MIN_SIDEBAR_WIDTH,
        REFLOW_TIME,
        ease_out,
    );
    let with_names = left_over.clamp(MIN_SIDEBAR_WIDTH, SIDEBAR_WIDTH);
    egui::lerp(with_names..=SLIM_SIDEBAR_WIDTH, slim)
}
/// How visible the names are in a sidebar that is on its way to its slim width.
fn sidebar_names_opacity(sidebar_width: f32) -> f32 {
    egui::remap_clamp(sidebar_width, 110.0..=MIN_SIDEBAR_WIDTH, 0.0..=1.0)
}
fn paint_playlist_names(ui: &Ui, card: &Card, at: Pos2, end: f32, opacity: f32, playing: bool) {
    let two = !card.subtitle.is_empty();
    text_line(
        ui,
        at - vec2(0.0, if two { 8.0 } else { 0.0 }),
        Align2::LEFT_CENTER,
        end - at.x,
        &card.name,
        medium(14.0),
        fade(if playing { ACCENT } else { fg() }, opacity),
    );
    if two {
        text_line(
            ui,
            at + vec2(0.0, 9.5),
            Align2::LEFT_CENTER,
            end - at.x,
            &card.subtitle,
            regular(12.0),
            fade(dim(), opacity),
        );
    }
}
/// Shows which button Enter would press.
fn outline_focused(ctx: &egui::Context) {
    if ctx.text_edit_focused() {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let Some(rect) = focused
        .and_then(|id| ctx.read_response(id))
        .map(|r| r.interact_rect)
    else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("focus"));
    let radius = (rect.height() / 2.0).min(12.0);
    ctx.layer_painter(layer).rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, ACCENT),
        StrokeKind::Outside,
    );
}
/// Windows shrinks a minimized window to a stub 27 points high, where nothing fits.
fn has_room(window: Rect) -> bool {
    const HIGHEST_STUB: f32 = 40.0;
    window.height() > HIGHEST_STUB
}
fn fills_screen(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    })
}
impl eframe::App for Windows {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut app = self.app();
        app.receive_news(ctx);
        app.covers.update(ctx);
        app.replace_stuck_window(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.app().draw_main_window(ui);
        let is_leaving = std::mem::take(&mut self.app().mini_lingers);
        if is_leaving {
            // An empty window would show for a moment if it were removed right away.
            ui.ctx()
                .send_viewport_cmd_to(mini_viewport_id(), ViewportCommand::Visible(false));
            ui.ctx().request_repaint();
        }
        if self.app().mini || is_leaving {
            let app = self.0.clone();
            let (size, position) = {
                let app = self.app();
                (app.mini_initial_size, app.mini_initial_position)
            };
            let mut builder = ViewportBuilder::default()
                .with_app_id("dev.ghostmikz.Ghostify")
                .with_title("Ghostify mini player")
                .with_inner_size(size)
                .with_min_inner_size(Sizes::MIN_MINI)
                .with_decorations(false)
                .with_transparent(true)
                .with_always_on_top()
                .with_visible(platform::MINI_PLAYER_FADES)
                .with_icon(theme::window_icon());
            if let Some(position) = position {
                builder = builder.with_position(position);
            }
            ui.ctx()
                .show_viewport_deferred(mini_viewport_id(), builder, move |ui, _| {
                    app.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .draw_mini_window(ui)
                });
        }
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}
#[derive(Clone, Copy, PartialEq)]
enum MoreResults {
    Loading,
    Failed,
}
/// Starts everything that runs besides the window. `mini_up` tells whether the mini player is open.
fn start_core(
    dirs: &Dirs,
    settings: &Settings,
    window_ctx: Arc<Mutex<egui::Context>>,
    mini_up: Arc<AtomicBool>,
) -> anyhow::Result<Handle> {
    Handle::start(dirs.clone(), settings.clone(), move || {
        let wake = window_ctx.lock().unwrap_or_else(|e| e.into_inner()).clone();
        wake.request_repaint_of(ViewportId::ROOT);
        if mini_up.load(Ordering::Relaxed) {
            wake.request_repaint_of(mini_viewport_id());
        }
    })
}
/// What was playing when the app was last closed.
fn last_playback(dirs: &Dirs, settings: &Settings) -> Playback {
    let last: serde_json::Value = crate::store::load_json(&dirs.state.join("last.json"));
    Playback {
        track: serde_json::from_value(last["track"].clone()).ok().flatten(),
        volume: settings.volume,
        position_ms: last["position_ms"].as_u64().unwrap_or(0),
        context: last["context"].as_str().unwrap_or_default().into(),
        ..Default::default()
    }
}
/// The last time the user moved to another place in the song.
struct Jump {
    at: Instant,
    from_ms: u64,
}
struct DraggedTracks {
    key: String,
    at: Vec<usize>,
    tracks: Vec<Track>,
    /// Fixes the drag position in screenshots.
    still: Option<Pos2>,
}
enum DropTarget {
    Playlist(Card),
    Liked,
    /// Insert before this row.
    Place(usize),
}
fn scroll_near_edge(ui: &mut Ui, clip: Rect, hand: Pos2) {
    const EDGE: f32 = 56.0;
    let push = ((clip.top() + EDGE - hand.y) / EDGE).clamp(0.0, 1.0)
        - ((hand.y - clip.bottom() + EDGE) / EDGE).clamp(0.0, 1.0);
    if push != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        ui.scroll_with_delta_animation(
            vec2(0.0, push * 900.0 * dt),
            egui::style::ScrollAnimation::none(),
        );
        ui.ctx().request_repaint();
    }
}
/// At login the desktop may show its tray later than it starts apps. Returns whether it came.
pub fn wait_for_tray(app: &Mutex<App>) -> bool {
    let started_at = Instant::now();
    while started_at.elapsed() < TRAY_WAIT {
        let mut app = app.lock().unwrap_or_else(|e| e.into_inner());
        app.receive_news(&egui::Context::default());
        if app.raised || app.quitting {
            return false;
        }
        if app.stays_in_tray() {
            return true;
        }
        drop(app);
        platform::rest(Duration::from_millis(200));
    }
    false
}
/// Returns true to open the window again.
pub fn wait_in_tray(app: &Arc<Mutex<App>>) -> bool {
    let lock = || app.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut app = lock();
        if std::mem::take(&mut app.reopening) && !app.quitting {
            if app.mini_closing_at.take().is_some() {
                app.mini = false;
                app.mini_alive.store(false, Ordering::Relaxed);
            }
            app.mini_initial_size = app.settings.sizes.sanitized().mini;
            return true;
        }
        app.raised = false;
        app.mini = false;
        app.mini_closing_at = None;
        app.mini_alive.store(false, Ordering::Relaxed);
        if app.resized_at.take().is_some() {
            app.save_settings();
        }
        if app.quitting || !app.stays_in_tray() {
            return false;
        }
        if let Some(core) = &app.core {
            core.audio_tap.set_watched(false);
        }
    }
    loop {
        platform::rest(Duration::from_millis(200));
        let mut app = lock();
        // The old window's context is gone.
        app.receive_news(&egui::Context::default());
        if app.quitting {
            return false;
        }
        if std::mem::take(&mut app.raised) {
            return true;
        }
    }
}

#[cfg(debug_assertions)]
impl App {
    pub fn frame_age(&self) -> f32 {
        self.last_frame.elapsed().as_secs_f32()
    }
    pub fn mini_open(&self) -> bool {
        self.mini
    }
    pub fn demo_spinning_record(&mut self) {
        self.settings.look = Look::Vinyl;
    }
    pub fn demo_mini(&mut self, ctx: &egui::Context, on: bool) {
        self.set_mini(ctx, on);
    }
    pub fn demo_theme(&mut self, light: bool) {
        self.settings.theme = if light { Theme::Light } else { Theme::Dark };
    }
    pub fn demo_account(&mut self, account: Account) {
        self.account = Some(account);
        self.status = Status::Ready;
        self.demo_mode = true;
    }
    pub fn demo(
        &mut self,
        scene: &str,
        ctx: &egui::Context,
        words: Lyrics,
        playlists: Vec<Card>,
        tracks: Vec<Track>,
        pages: Vec<(String, Content)>,
    ) {
        self.playlists = playlists;
        self.queue = tracks[1..30].to_vec();
        self.liked.insert(tracks[2].uri.clone(), true);
        self.playback = Playback {
            track: Some(tracks[0].clone()),
            playing: scene != "playlist",
            active: true,
            position_ms: 23_000,
            volume: 64,
            shuffle: true,
            repeat: Repeat::Context,
            context: "spotify:playlist:0".into(),
        };
        self.playback_updated_at = Instant::now();
        self.lyrics = Some((tracks[0].uri.clone(), Some(Ok(Some(words)))));
        self.lyrics_scrolled_at = None;
        self.status = Status::Ready;
        self.player_open = false;
        self.queue_open = false;
        self.dialog = None;
        self.demo_morph = None;
        self.dragged = None;
        self.arm_position = 0.12;
        self.signed_out = false;
        self.setup_hidden = false;
        self.query.clear();
        self.account.get_or_insert(Account {
            id: "g".into(),
            name: "ghostmikz".into(),
            premium: true,
        });
        self.settings.visualizer = Visualizer::Bars;
        self.settings.look = Look::Cover;
        for (key, content) in pages {
            self.open_page(&key);
            self.pages.insert(key, content);
        }
        self.demo_page_scene(scene, ctx, &tracks);
    }
    fn demo_page_scene(&mut self, scene: &str, ctx: &egui::Context, tracks: &[Track]) {
        match scene {
            "search" => {
                self.back_stack.push("search".into());
                self.query = "rain".into();
                self.selection = ("search:rain".into(), [3].into());
            }
            "settings" => self.open_page("settings"),
            "shortcuts" => {
                self.open_page("home");
                self.open_shortcuts(ctx);
            }
            "queue" => {
                self.open_page("spotify:playlist:0");
                self.queue_open = true;
                self.hand_queued = tracks[4..7].to_vec();
            }
            "records" => {
                self.settings.look = Look::Vinyl;
                self.open_page("settings");
            }
            "select" => {
                self.open_page("spotify:playlist:0");
                self.selection = ("spotify:playlist:0".into(), [1, 2, 4].into());
                self.sort = Some((Sort::Title, true));
            }
            "drag" | "dragto" => {
                self.open_page("spotify:playlist:0");
                self.selection = ("spotify:playlist:0".into(), [1, 2, 4].into());
                let still = Some(if scene == "drag" {
                    pos2(620.0, 560.0)
                } else {
                    pos2(120.0, 460.0)
                });
                self.dragged = Some(DraggedTracks {
                    key: "spotify:playlist:0".into(),
                    at: vec![1, 2, 4],
                    tracks: [1, 2, 4].map(|i| tracks[i].clone()).to_vec(),
                    still,
                });
            }
            "dialog" => {
                self.open_page("home");
                self.dialog = Some((Dialog::New(vec![]), "Winter nights".into()));
            }
            "failed" => {
                self.open_page("home");
                self.status = Status::Failed("The player keeps stopping.".into());
            }
            "recents" => {
                self.open_page("home");
                self.demo_hover = true;
                self.settings.recent_searches =
                    ["rain cafe", "proleter", "Хайрын дуу", "blueberry hill"]
                        .map(str::to_owned)
                        .to_vec();
            }
            "undo" => {
                self.open_page("spotify:playlist:0");
                self.offer_undo(
                    "spotify:playlist:0".into(),
                    (0..3).zip(tracks.iter().cloned()).collect(),
                );
            }
            "setup" => {
                self.open_page("home");
                self.status = Status::NeedsKey;
            }
            "signin" => {
                self.signed_out = true;
                self.account = None;
            }
            _ => self.demo_player_scene(scene, ctx),
        }
    }
    fn demo_player_scene(&mut self, scene: &str, ctx: &egui::Context) {
        match scene {
            "player" => {
                self.player_open = true;
                self.side_panel = Side::None;
            }
            "lyrics" => {
                self.player_open = true;
                self.side_panel = Side::Lyrics;
            }
            "lyricsqueue" => {
                self.player_open = true;
                self.side_panel = Side::Lyrics;
                self.queue_open = true;
            }
            "vinyl" | "vinylwords" | "poster" | "posterwords" => {
                self.player_open = true;
                self.settings.look = if scene.starts_with("vinyl") {
                    Look::Vinyl
                } else {
                    Look::Poster
                };
                self.side_panel = if scene.ends_with("words") {
                    Side::Lyrics
                } else {
                    Side::None
                };
            }
            // wax-gold, waxcover-swirl
            s if s.starts_with("wax") => {
                self.player_open = true;
                self.side_panel = Side::None;
                self.settings.look = Look::Vinyl;
                self.settings.wax_color = if s.starts_with("waxcover") {
                    WaxColor::Cover
                } else {
                    WaxColor::Black
                };
                self.settings.finish = crate::store::Finish::ALL
                    .into_iter()
                    .find(|f| s.ends_with(&format!("{f:?}").to_lowercase()))
                    .unwrap_or_default();
            }
            s if s.starts_with("soft") => {
                self.player_open = true;
                self.side_panel = Side::None;
                self.settings.look = Look::Cover;
                self.settings.visualizer = if s.contains("wave") {
                    Visualizer::Wave
                } else {
                    Visualizer::Bars
                };
                self.settings.visualizer_blur = s
                    .trim_start_matches(|c: char| !c.is_ascii_digit())
                    .parse()
                    .unwrap_or(4);
            }
            s if s.starts_with("glow") && s != "glow" => {
                self.player_open = true;
                self.side_panel = Side::None;
                self.settings.look = Look::Cover;
                self.settings.visualizer = Visualizer::Glow;
                self.settings.visualizer_blur = s[4..].parse().unwrap_or(4);
            }
            "wave" | "glow" => {
                self.player_open = true;
                self.side_panel = Side::None;
                self.settings.visualizer = if scene == "wave" {
                    Visualizer::Wave
                } else {
                    Visualizer::Glow
                };
            }
            _ => self.demo_motion_scene(scene, ctx),
        }
    }
    /// Animations, stopped at some point, and the mini player.
    fn demo_motion_scene(&mut self, scene: &str, ctx: &egui::Context) {
        match scene {
            "barhover" => self.demo_hover = true,
            s if ["swap", "burst", "albumfly", "sleepy"]
                .iter()
                .any(|name| s.starts_with(name)) =>
            {
                if s.starts_with("swap") {
                    self.player_open = true;
                    self.settings.look = Look::Vinyl;
                    self.side_panel = if s.contains("words") {
                        Side::Lyrics
                    } else {
                        Side::None
                    };
                }
                self.demo_motion(s, Instant::now() + crate::demo::SHOT_DELAY);
            }
            s if s.starts_with("morph") => {
                // Freeze the animation halfway.
                self.settings.look = if s.contains("vinyl") {
                    Look::Vinyl
                } else {
                    Look::Cover
                };
                self.side_panel = Side::None;
                self.demo_morph =
                    Some(s.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(5) as f32 / 10.0);
            }
            s if s.starts_with("mini") || s == "hidden" => {
                self.settings.look = if scene.contains("vinyl") {
                    Look::Vinyl
                } else if scene.contains("poster") {
                    Look::Poster
                } else {
                    Look::Cover
                };
                self.demo_hover = scene.ends_with("hover");
                self.settings.sizes.mini = if scene.contains("small") {
                    [220.0, 220.0]
                } else if scene.contains("strip") {
                    [340.0, 80.0]
                } else {
                    [340.0, 452.0]
                };
                if !self.mini {
                    self.open_mini(ctx);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A headless window driven by simulated input.
    fn dirs_in(root: &std::path::Path) -> Dirs {
        Dirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        }
    }
    struct Bench {
        ctx: egui::Context,
        app: App,
        time: f64,
        root: std::path::PathBuf,
        /// Where the window is on the screen.
        window: Option<Rect>,
        size: Vec2,
        focused: bool,
        next_frame_in: Duration,
        seconds_per_frame: f64,
    }
    impl Bench {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("ghostify-ui-{:016x}", rand::random::<u64>()));
            let ctx = egui::Context::default();
            let mut app = App::new(&ctx, dirs_in(&root), Settings::default(), false).unwrap();
            app.account = Some(Account {
                id: "me".into(),
                name: "me".into(),
                premium: true,
            });
            app.status = Status::Ready;
            let list = |n: usize, by: &str| Card {
                uri: format!("spotify:playlist:{n}"),
                name: format!("List {n}"),
                subtitle: by.into(),
                version: "v1".into(),
                count: 40,
                ..Default::default()
            };
            app.playlists = vec![list(0, "me"), list(1, "me"), list(2, "somebody")];
            let tracks = (0..40)
                .map(|n| Track {
                    uri: format!("spotify:track:{n}"),
                    name: format!("Song {n}"),
                    duration_ms: 1000,
                    ..Default::default()
                })
                .collect();
            app.open_page("spotify:playlist:0");
            app.pages.insert(
                "spotify:playlist:0".into(),
                Content {
                    card: list(0, "me"),
                    tracks,
                    done: true,
                    ..Default::default()
                },
            );
            let mut bench = Self {
                ctx,
                app,
                time: 0.0,
                root,
                window: None,
                size: vec2(1200.0, 770.0),
                focused: true,
                next_frame_in: Duration::MAX,
                seconds_per_frame: 0.05,
            };
            bench.settle();
            bench
        }
        fn step(&mut self, events: Vec<egui::Event>) {
            self.draw(events);
        }
        fn shows(&mut self, text: &str) -> bool {
            self.draw(vec![]).iter().any(
                |drawn| matches!(&drawn.shape, egui::Shape::Text(t) if t.galley.text() == text),
            )
        }
        /// The texts that end in dots because they don't fit.
        fn cut_off(&mut self) -> Vec<String> {
            let drawn = self.draw(vec![]);
            let texts = drawn.iter().filter_map(|drawn| match &drawn.shape {
                egui::Shape::Text(t) if t.galley.elided => Some(t.galley.text().to_owned()),
                _ => None,
            });
            texts.collect()
        }
        fn draw(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
            self.time += self.seconds_per_frame;
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                focused: self.focused,
                ..Default::default()
            };
            let root = input.viewports.entry(ViewportId::ROOT).or_default();
            root.inner_rect = self.window;
            let app = &mut self.app;
            let mut output = self
                .ctx
                .clone()
                .run_ui(input, |ui| app.draw_main_window(ui));
            output.textures_delta.clear();
            self.next_frame_in = output.viewport_output[&ViewportId::ROOT].repaint_delay;
            output.shapes
        }
        /// Waits for the page transition, which uses real time.
        fn settle(&mut self) {
            self.step(vec![]);
            std::thread::sleep(Duration::from_millis(500));
            for _ in 0..(REFLOW_TIME as f64 / self.seconds_per_frame) as usize + 2 {
                self.step(vec![]);
            }
        }
        fn press(&mut self, key: Key, modifiers: egui::Modifiers) {
            self.step(vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ]);
        }
        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.step(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.step(vec![egui::Event::PointerMoved(from)]);
            self.button(from, true);
            for part in 1..=6 {
                self.step(vec![egui::Event::PointerMoved(
                    from.lerp(to, part as f32 / 6.0),
                )]);
            }
            self.button(to, false);
            self.step(vec![]);
        }
        fn asked(&self) -> Vec<Ask> {
            self.app
                .sent_asks
                .take()
                .into_iter()
                .filter(|a| !matches!(a, Ask::Settings(_)))
                .collect()
        }
        fn songs(&self) -> Vec<&str> {
            self.app.pages["spotify:playlist:0"]
                .tracks
                .iter()
                .take(6)
                .map(|t| t.name.trim_start_matches("Song "))
                .collect()
        }
    }
    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
    fn row(n: usize) -> Pos2 {
        pos2(560.0, 346.0 + 52.0 * n as f32)
    }
    fn list(n: usize) -> Pos2 {
        pos2(120.0, 278.0 + 50.0 * n as f32)
    }

    fn play_a_song(bench: &mut Bench) {
        bench.app.playback.playing = true;
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
    }
    #[test]
    fn the_playing_bars_keep_moving_without_redrawing_the_window_too_often() {
        let mut bench = Bench::new();
        play_a_song(&mut bench);
        for focused in [true, false] {
            bench.focused = focused;
            for _ in 0..20 {
                bench.step(vec![]);
            }
            let pause = bench.next_frame_in.as_millis();
            assert!((40..70).contains(&pause), "{pause} ms, focused: {focused}");
        }
    }
    #[test]
    fn only_the_strip_draws_at_half_rate() {
        let mut bench = Bench::new();
        play_a_song(&mut bench);
        bench.app.settings.look = Look::Vinyl;
        bench.app.mini = true;
        let mut pause_at = |size: Vec2| {
            let mut pause = Duration::ZERO;
            for _ in 0..20 {
                bench.time += 0.05;
                bench.app.mini_visibility = 1.0;
                let mut input = egui::RawInput {
                    viewport_id: mini_viewport_id(),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(bench.time),
                    ..Default::default()
                };
                input.viewports.entry(mini_viewport_id()).or_default();
                let app = &mut bench.app;
                let mut output = bench.ctx.run_ui(input, |ui| app.draw_mini_window(ui));
                output.textures_delta.clear();
                pause = output.viewport_output[&mini_viewport_id()].repaint_delay;
            }
            pause.as_millis()
        };
        let strip = pause_at(vec2(340.0, 80.0));
        assert!((10..35).contains(&strip), "{strip} ms");
        assert_eq!(pause_at(vec2(360.0, 520.0)), 0);
    }
    #[test]
    fn nothing_is_cut_off_in_a_small_window() {
        let mut bench = Bench::new();
        let page = bench.app.pages.get_mut("spotify:playlist:0").unwrap();
        page.card.name = "Late Night Drive".into();
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:9".into(),
            name: "Balancing Act".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        let mut problems = vec![];
        for size in [
            vec2(560.0, 560.0),
            vec2(640.0, 560.0),
            vec2(768.0, 560.0),
            vec2(960.0, 600.0),
            vec2(1200.0, 770.0),
        ] {
            for queue_open in [false, true] {
                bench.size = size;
                bench.app.queue_open = queue_open;
                for page in ["spotify:playlist:0", "settings", "replay:short_term"] {
                    bench.app.open_page(page);
                    bench.settle();
                    for text in bench.cut_off() {
                        problems.push(format!("{text}, {page}, {size}, queue {queue_open}"));
                    }
                }
                bench.app.player_open = true;
                bench.settle();
                for text in bench.cut_off() {
                    problems.push(format!("{text}, big player, {size}, queue {queue_open}"));
                }
                bench.app.player_open = false;
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }
    /// Returns the furthest that a text of the page moves while the window gets a little narrower
    /// with every frame.
    fn furthest_jump(bench: &mut Bench, page: &str) -> (f32, String) {
        bench.app.open_page(page);
        bench.size = vec2(1500.0, 800.0);
        bench.settle();
        let mut furthest = (0.0, String::new());
        let mut before: HashMap<String, Pos2> = HashMap::new();
        while bench.size.x > 560.0 {
            bench.size.x -= 2.0;
            let mut now = HashMap::new();
            let mut repeated = HashSet::new();
            for drawn in bench.draw(vec![]) {
                if let egui::Shape::Text(t) = &drawn.shape
                    && t.pos.y < bench.size.y - PLAYER_BAR_HEIGHT
                {
                    let text = t.galley.job.text.clone();
                    if now.insert(text.clone(), t.pos).is_some() {
                        repeated.insert(text);
                    }
                }
            }
            now.retain(|text, _| !repeated.contains(text));
            for (text, at) in &now {
                if let Some(was) = before.get(text)
                    && was.distance(*at) > furthest.0
                {
                    furthest = (was.distance(*at), format!("{text} at {}", bench.size.x));
                }
            }
            before = now;
        }
        furthest
    }
    fn many_cards(name: &str) -> Vec<Card> {
        let card = |n| Card {
            uri: format!("spotify:album:{name}{n}"),
            name: format!("{name} {n}"),
            ..Default::default()
        };
        (0..60).map(card).collect()
    }
    #[test]
    fn nothing_jumps_while_the_window_gets_narrower() {
        let mut bench = Bench::new();
        bench.seconds_per_frame = 1.0 / 60.0;
        let mut home = Content {
            done: true,
            shelves: vec![
                ("Recently Played".into(), many_cards("Recent")),
                ("Your Artists".into(), many_cards("Artist")),
            ],
            tracks: bench.app.pages["spotify:playlist:0"].tracks.clone(),
            ..Default::default()
        };
        for (i, track) in home.tracks.iter_mut().enumerate() {
            track.album.uri = format!("spotify:album:{i}");
        }
        bench
            .app
            .pages
            .insert("replay:short_term".into(), home.clone());
        bench.app.pages.insert("home".into(), home);
        for page in [
            "home",
            "spotify:playlist:0",
            "settings",
            "replay:short_term",
        ] {
            let (distance, text) = furthest_jump(&mut bench, page);
            assert!(distance < 30.0, "{page}: {text} moved {distance}");
        }
    }
    #[test]
    fn the_library_keeps_its_place_when_the_window_gets_narrower() {
        let mut bench = Bench::new();
        bench.seconds_per_frame = 1.0 / 60.0;
        bench.size = vec2(1500.0, 800.0);
        let library = Content {
            done: true,
            shelves: vec![("Albums".into(), many_cards("Album"))],
            ..Default::default()
        };
        bench.app.pages.insert("library".into(), library);
        bench.app.open_page("library");
        bench.settle();
        bench.step(vec![egui::Event::PointerMoved(pos2(700.0, 400.0))]);
        for _ in 0..12 {
            bench.step(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -100.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            }]);
        }
        bench.settle();
        let height_of = |bench: &mut Bench, name: &str| {
            bench
                .draw(vec![])
                .iter()
                .find_map(|drawn| match &drawn.shape {
                    egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos.y),
                    _ => None,
                })
        };
        // The first card of the first row that is mostly on the screen.
        let first = (6..60)
            .step_by(6)
            .map(|n| format!("Album {n}"))
            .find(|name| height_of(&mut bench, name).is_some_and(|y| y > TOP_BAR_HEIGHT + 72.0))
            .unwrap();
        while bench.size.x > 560.0 {
            bench.size.x -= 2.0;
            let y = height_of(&mut bench, &first);
            let screen = TOP_BAR_HEIGHT..bench.size.y - PLAYER_BAR_HEIGHT;
            let is_on_screen = y.is_some_and(|y| screen.contains(&y));
            assert!(is_on_screen, "{first} is at {y:?}, {}", bench.size.x);
        }
    }
    #[test]
    fn the_queue_and_the_lyrics_take_turns_in_a_small_window() {
        let mut bench = Bench::new();
        bench.size = vec2(780.0, 560.0);
        bench.settle();
        bench.press(Key::L, egui::Modifiers::COMMAND);
        assert!(bench.app.player_open && bench.app.is_showing_lyrics());
        bench.press(Key::U, egui::Modifiers::COMMAND);
        bench.step(vec![]);
        assert!(bench.app.queue_open && !bench.app.is_showing_lyrics());
        bench.app.toggle_lyrics();
        bench.step(vec![]);
        assert!(!bench.app.queue_open && bench.app.is_showing_lyrics());
    }
    #[test]
    fn shortcuts_work_while_a_button_has_the_focus() {
        let mut bench = Bench::new();
        bench.app.playback.playing = true;
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:9".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        for _ in 0..4 {
            bench.press(Key::Tab, egui::Modifiers::NONE);
        }
        bench.step(vec![]);
        let focused = bench.ctx.memory(|m| m.focused());
        assert!(focused.is_some() && !bench.ctx.text_edit_focused());
        bench.asked();
        let page = bench.app.page().to_owned();
        bench.press(Key::Space, egui::Modifiers::NONE);
        bench.step(vec![]);
        let asked = bench.asked();
        assert!(matches!(asked[..], [Ask::Player(Cmd::Pause)]), "{asked:?}");
        assert_eq!(bench.app.page(), page, "Space pressed the button too");
        bench.press(Key::U, egui::Modifiers::COMMAND);
        assert!(bench.app.queue_open);
    }
    #[test]
    fn tab_never_stops_at_the_empty_title_bar() {
        let mut bench = Bench::new();
        for _ in 0..30 {
            bench.press(Key::Tab, egui::Modifiers::NONE);
            bench.step(vec![]);
            let focused = bench.ctx.memory(|m| m.focused());
            let area = focused.and_then(|id| bench.ctx.read_response(id)).unwrap();
            assert!(area.rect.width() < 1000.0, "{:?}", area.rect);
        }
    }
    #[test]
    fn a_question_mark_shows_the_shortcuts_unless_it_is_typed() {
        let mut bench = Bench::new();
        bench.press(Key::Questionmark, egui::Modifiers::SHIFT);
        assert!(bench.shows("Keyboard shortcuts"));
        bench.press(Key::Escape, egui::Modifiers::NONE);
        assert!(!bench.shows("Keyboard shortcuts"));

        bench.press(Key::F, egui::Modifiers::COMMAND);
        bench.step(vec![]);
        bench.press(Key::Questionmark, egui::Modifiers::SHIFT);
        assert!(!bench.shows("Keyboard shortcuts"));
        bench.press(Key::Slash, egui::Modifiers::COMMAND);
        assert!(bench.shows("Keyboard shortcuts"));
    }
    #[test]
    fn holding_the_button_after_a_drag_is_not_another_drag() {
        let mut bench = Bench::new();
        let (title, elsewhere) = (pos2(320.0, 14.0), pos2(600.0, 500.0));
        bench.settle();
        bench.step(vec![egui::Event::PointerMoved(title)]);
        bench.button(title, true);
        for x in [340.0, 360.0] {
            bench.step(vec![egui::Event::PointerMoved(pos2(x, 14.0))]);
        }
        assert_eq!(bench.app.dragged_window, Some(ViewportId::ROOT));
        bench.button(pos2(360.0, 14.0), false);
        bench.step(vec![egui::Event::PointerMoved(elsewhere)]);
        bench.button(elsewhere, true);
        bench.step(vec![]);
        assert_eq!(bench.app.dragged_window, None);
    }
    #[test]
    fn dragging_through_the_song_is_not_undone_by_the_other_window() {
        let mut bench = Bench::new();
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        let ctx = bench.ctx.clone();
        bench.app.open_mini(&ctx);
        bench.app.mini_hidden_frames = 0;
        bench.step(vec![]);
        let seek_bar = pos2(600.0, 770.0 - PLAYER_BAR_HEIGHT / 2.0 + 23.0);
        bench.step(vec![egui::Event::PointerMoved(seek_bar)]);
        bench.button(seek_bar, true);
        for x in [610.0, 630.0, 650.0] {
            bench.step(vec![egui::Event::PointerMoved(pos2(x, seek_bar.y))]);
            let held = bench.app.seeking;
            assert!(held.is_some());
            draw_mini_beside_big(&mut bench);
            assert_eq!(bench.app.seeking, held);
        }
        bench.button(pos2(650.0, seek_bar.y), false);
        assert_eq!(bench.app.seeking, None);
        assert!(
            bench
                .asked()
                .iter()
                .any(|a| matches!(a, Ask::Player(Cmd::Seek(_))))
        );
    }
    #[test]
    fn a_drag_whose_window_closed_is_forgotten() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.playback.track = Some(Track::default());
        bench.app.open_mini(&ctx);
        bench.app.seeking = Some(0.5);
        bench.app.seeking_in = mini_viewport_id();
        bench.step(vec![]);
        assert_eq!(bench.app.seeking, None);
    }
    fn draw_mini_beside_big(bench: &mut Bench) {
        let mut input = egui::RawInput {
            viewport_id: mini_viewport_id(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 452.0))),
            time: Some(bench.time),
            ..Default::default()
        };
        input
            .viewports
            .insert(mini_viewport_id(), Default::default());
        let app = &mut bench.app;
        bench
            .ctx
            .clone()
            .run_ui(input, |ui| app.draw_mini_window(ui))
            .textures_delta
            .clear();
    }
    #[test]
    fn a_report_from_before_a_jump_doesnt_undo_it() {
        let mut bench = Bench::new();
        let report = |position_ms| Playback {
            track: Some(Track {
                uri: "spotify:track:1".into(),
                duration_ms: 200_000,
                ..Default::default()
            }),
            position_ms,
            ..Default::default()
        };
        bench.app.apply_playback(report(10_000));
        bench.app.seek(150_000);
        bench.app.apply_playback(report(10_500));
        assert_eq!(bench.app.position(), 150_000);

        bench.app.apply_playback(report(150_300));
        assert_eq!(bench.app.position(), 150_300);

        // A song on repeat starts again right after a jump to its end.
        bench.app.seek(199_500);
        bench.app.apply_playback(report(0));
        assert_eq!(bench.app.position(), 0);
    }
    #[test]
    fn the_mini_player_opens_in_the_corner_above_the_player_bar() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        assert_eq!(bench.app.place_for_mini(&ctx), None);

        bench.window = Some(Rect::from_min_size(pos2(300.0, 100.0), vec2(1200.0, 770.0)));
        bench.step(vec![]);
        let mini = Vec2::from(bench.app.mini_initial_size);
        let place = bench.app.place_for_mini(&ctx).unwrap();
        assert_eq!(place + mini, pos2(1480.0, 774.0));

        bench.app.queue_open = true;
        let beside_queue = bench.app.place_for_mini(&ctx).unwrap();
        assert_eq!(place.x - beside_queue.x, QUEUE_PANEL_WIDTH);

        bench.window = Some(Rect::from_min_size(pos2(300.0, 100.0), vec2(500.0, 300.0)));
        bench.step(vec![]);
        assert_eq!(bench.app.place_for_mini(&ctx), Some(pos2(300.0, 100.0)));
    }
    #[test]
    fn a_delayed_sign_in_says_why_instead_of_loading() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.account = None;
        bench.app.settings.client_id = "a".repeat(32);
        bench.app.open_page("home");
        bench.settle();
        assert!(bench.shows("Loading"));
        let why = "Spotify wants a break until 7:26 PM.";
        bench.app.handle_news(&ctx, News::SignInDelayed(why.into()));
        assert!(bench.shows(why) && !bench.shows("Loading"));

        bench.app.signed_out = true;
        bench.app.signing_in = true;
        bench.settle();
        assert!(bench.shows(why) && !bench.shows("Finish signing in in your browser."));

        bench
            .app
            .handle_news(&ctx, News::Account(Account::default()));
        bench.settle();
        assert!(bench.shows("Loading") && !bench.shows(why));
    }
    #[test]
    fn a_sorted_or_filtered_list_keeps_up_with_its_songs() {
        let mut bench = Bench::new();
        let key = "spotify:playlist:0";
        let shown = |bench: &mut Bench| {
            bench.step(vec![]);
            let rows = &bench.app.row_order.as_ref().unwrap().rows;
            rows.iter()
                .map(|&row| bench.app.pages[key].tracks[row].name.clone())
                .collect::<Vec<_>>()
        };
        bench.app.sort = Some((Sort::Title, false));
        assert_eq!(shown(&mut bench)[0], "Song 9");
        let ctx = bench.ctx.clone();
        let extra = Track {
            name: "Song 99".into(),
            uri: "spotify:track:99".into(),
            ..Default::default()
        };
        bench
            .app
            .handle_news(&ctx, News::MoreTracks(key.into(), vec![extra], true));
        assert_eq!(shown(&mut bench)[0], "Song 99");
        bench.app.removed_rows = Some((key.into(), vec![40]));
        bench.step(vec![]);
        assert_eq!(shown(&mut bench)[0], "Song 9");
        let mut page = bench.app.pages[key].clone();
        page.tracks[3].name = "Zebra".into();
        bench.app.handle_news(&ctx, News::Page(key.into(), page));
        assert_eq!(shown(&mut bench)[0], "Zebra");
        bench.app.filter = "zeb".into();
        assert_eq!(shown(&mut bench), ["Zebra"]);
        bench.app.filter = "song 1".into();
        assert_eq!(shown(&mut bench).len(), 13);
        bench.app.sort = None;
        assert_eq!(shown(&mut bench)[0], "Song 1");
    }

    #[test]
    fn a_removed_song_can_be_put_back_with_the_button_or_ctrl_z() {
        for use_keyboard in [false, true] {
            let mut bench = Bench::new();
            let ctx = bench.ctx.clone();
            let playlist = "spotify:playlist:0";
            bench.asked();
            bench.app.removed_rows = Some((playlist.into(), vec![3, 7]));
            bench.step(vec![]);
            assert_eq!(bench.songs(), ["0", "1", "2", "4", "5", "6"]);
            let asked = bench.asked();
            let [Ask::RemoveFromPlaylist { songs, .. }] = &asked[..] else {
                panic!("{asked:?}");
            };
            let places: Vec<usize> = songs.iter().map(|(place, _)| *place).collect();
            assert_eq!(places, [3, 7]);
            assert!(bench.app.toasts.is_empty(), "offered before it was removed");
            bench
                .app
                .handle_news(&ctx, News::SongsRemoved(playlist.into(), songs.clone()));
            bench.step(vec![]);
            std::thread::sleep(Duration::from_millis(250));
            bench.step(vec![]);
            if use_keyboard {
                bench.press(Key::Z, egui::Modifiers::COMMAND);
            } else {
                let area = ctx
                    .memory(|m| m.area_rect(Id::unique(("undo", 0usize))))
                    .unwrap();
                bench.step(vec![egui::Event::PointerMoved(area.center())]);
                bench.button(area.center(), true);
                bench.button(area.center(), false);
            }
            let asked = bench.asked();
            assert!(
                matches!(&asked[..], [Ask::RestoreSongs { key, songs }]
                    if key == playlist && songs.len() == 2 && songs[1].0 == 7),
                "{use_keyboard} {asked:?}"
            );
            assert!(bench.app.toasts.is_empty());
        }
    }

    #[test]
    fn unliking_from_the_liked_page_offers_an_undo_that_likes_again() {
        let mut bench = Bench::new();
        let page = bench.app.pages["spotify:playlist:0"].clone();
        bench.app.open_page("liked");
        bench.app.pages.insert("liked".into(), page);
        bench.app.removed_rows = Some(("liked".into(), vec![3]));
        bench.step(vec![]);
        assert_eq!(bench.app.liked.get("spotify:track:3"), Some(&false));
        assert_eq!(bench.app.toasts.len(), 1);
        bench.asked();
        bench.app.undo_removal(0);
        assert_eq!(bench.app.liked.get("spotify:track:3"), Some(&true));
        assert!(matches!(&bench.asked()[..], [Ask::RestoreSongs { key, .. }] if key == "liked"));
    }

    #[test]
    fn more_search_results_load_at_the_end_of_the_page() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let key = "search:rain";
        let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
        let album = |n: usize| Card {
            uri: format!("spotify:album:{n}"),
            name: format!("Album {n}"),
            ..Default::default()
        };
        let found = |tracks: &[Track], albums: Range<usize>, more_from| Content {
            tracks: tracks.to_vec(),
            shelves: vec![("Albums".into(), albums.map(album).collect())],
            done: true,
            more_from,
            ..Default::default()
        };
        bench.app.query = "rain".into();
        bench.app.open_page("search");
        bench.app.handle_news(
            &ctx,
            News::Page(key.into(), found(&songs[..3], 0..2, Some(20))),
        );
        bench.step(vec![]);
        bench.asked();
        bench.app.more_results.clear();
        bench.step(vec![]);
        bench.step(vec![]);
        let asked = bench.asked();
        assert!(
            matches!(&asked[..], [Ask::LoadMoreResults(at, 20)] if at == key),
            "asked once: {asked:?}"
        );
        bench
            .app
            .handle_news(&ctx, News::MoreResults(key.into(), 20, None));
        bench.step(vec![]);
        assert!(
            bench.asked().is_empty(),
            "waits for the user after a failure"
        );
        bench.app.more_results.clear();
        let more = found(&songs[2..6], 1..4, None);
        bench
            .app
            .handle_news(&ctx, News::MoreResults(key.into(), 99, Some(more.clone())));
        assert_eq!(
            bench.app.pages[key].tracks.len(),
            3,
            "results of an older search"
        );
        bench
            .app
            .handle_news(&ctx, News::MoreResults(key.into(), 20, Some(more)));
        let page = &bench.app.pages[key];
        assert_eq!(page.tracks, songs[..6]);
        assert_eq!(page.shelves[0].1.len(), 4);
        bench.step(vec![]);
        assert!(bench.asked().is_empty(), "nothing is left to load");
    }

    #[test]
    fn a_pasted_link_opens_its_page() {
        const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
        let mut bench = Bench::new();
        let mut paste = |text: String| {
            bench.app.query.clear();
            bench.app.focus_search = true;
            bench.step(vec![]);
            bench.step(vec![]);
            bench.step(vec![egui::Event::Paste(text)]);
            (bench.app.page().to_owned(), bench.app.query.clone())
        };
        let album = format!("spotify:album:{ID}");
        let link = format!("https://open.spotify.com/album/{ID}?si=5");
        assert_eq!(paste(link), (album.clone(), String::new()));
        let song = format!("https://open.spotify.com/track/{ID}?si=5");
        assert_eq!(paste(song.clone()), ("search".into(), song));
        assert_eq!(paste("rain".into()), ("search".into(), "rain".into()));
    }

    #[test]
    fn only_finished_searches_are_remembered_and_can_be_repeated() {
        let mut bench = Bench::new();
        bench.app.focus_search = true;
        bench.step(vec![]);
        bench.step(vec![]);
        bench.step(vec![egui::Event::Text("rai".into())]);
        assert!(bench.app.settings.recent_searches.is_empty());
        bench.step(vec![egui::Event::Text("n".into())]);
        bench.press(Key::Enter, Default::default());
        assert_eq!(bench.app.settings.recent_searches, ["rain"]);
        for words in [
            "snow",
            "RAIN",
            "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
        ] {
            bench.app.query = words.into();
            bench.app.remember_search();
        }
        assert_eq!(bench.app.settings.recent_searches, ["RAIN", "snow"]);
        bench.app.query.clear();
        bench.app.open_page("spotify:playlist:0");
        bench.app.focus_search = true;
        for _ in 0..3 {
            bench.step(vec![]);
        }
        assert!(bench.app.recents_open);
        // The second row, below the search box and the menu's title.
        let snow = pos2(400.0, 26.0 + 18.0 + 6.0 + 6.0 + 26.0 + 34.0 + 25.0);
        bench.step(vec![egui::Event::PointerMoved(snow)]);
        bench.button(snow, true);
        bench.step(vec![]);
        bench.button(snow, false);
        assert_eq!(bench.app.query, "snow");
        assert_eq!(bench.app.page(), "search");
        assert_eq!(bench.app.settings.recent_searches, ["snow", "RAIN"]);
        assert!(!bench.app.recents_open);
    }

    #[test]
    fn a_radio_starts_from_a_songs_menu_and_shows_its_name() {
        /// Clicks every spot below a right-click on the first song, reopening the menu each time.
        fn radio_from_menu(bench: &mut Bench) -> Option<String> {
            (1..12).find_map(|n| {
                let at = row(0);
                bench.press(Key::Escape, Default::default());
                bench.step(vec![egui::Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    bench.step(vec![egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: Default::default(),
                    }]);
                }
                bench.step(vec![]);
                let item = at + vec2(30.0, 14.0 * n as f32);
                bench.step(vec![egui::Event::PointerMoved(item)]);
                bench.button(item, true);
                bench.button(item, false);
                bench.asked().into_iter().find_map(|ask| match ask {
                    Ask::Play { context, .. } if is_radio(&context) => Some(context),
                    _ => None,
                })
            })
        }
        let mut bench = Bench::new();
        let radio = "spotify:station:track:0";
        assert_eq!(radio_from_menu(&mut bench).as_deref(), Some(radio));
        bench.app.playback.track = Some(Track::default());
        bench.app.playback.context = radio.into();
        assert_eq!(bench.app.playback_source().unwrap(), "Song 0 Radio");
        bench.app.playback.context = "spotify:station:track:7".into();
        assert_eq!(bench.app.playback_source().unwrap(), "a radio");

        let mut bench = Bench::new();
        bench.app.route = Some(Device::default());
        assert_eq!(radio_from_menu(&mut bench), None);
    }

    #[test]
    fn liking_a_song_bursts_and_unliking_does_not() {
        let mut bench = Bench::new();
        let uri = "spotify:track:1";
        bench.app.toggle_like(uri);
        let burst = bench.app.like_burst.as_ref().unwrap();
        assert!(burst.progress(uri).is_some());
        assert!(burst.progress("spotify:track:2").is_none());
        bench.app.toggle_like(uri);
        assert!(bench.app.like_burst.is_none());
    }

    #[test]
    fn a_flying_cover_is_dropped_when_its_page_fails_or_closes() {
        let mut bench = Bench::new();
        let page = "spotify:playlist:0";
        let fly = |bench: &mut Bench| {
            bench.app.cover_flight = Some(motion::CoverFlight {
                page: page.into(),
                url: String::new(),
                from: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
                started_at: Instant::now(),
                target: None,
            });
            bench.step(vec![]);
        };
        fly(&mut bench);
        let target = bench.app.cover_flight.as_ref().unwrap().target.unwrap();
        assert_eq!(target.width(), 208.0);
        bench.app.pages.get_mut(page).unwrap().error = Some("Offline".into());
        bench.step(vec![]);
        assert!(bench.app.cover_flight.is_none());
        bench.app.pages.get_mut(page).unwrap().error = None;
        fly(&mut bench);
        bench.app.open_page("settings");
        bench.step(vec![]);
        assert!(bench.app.cover_flight.is_none());
    }

    #[test]
    fn songs_can_be_dragged_within_a_list_and_onto_others() {
        let mut bench = Bench::new();
        bench.asked();
        bench.drag(row(0), row(3) - vec2(0.0, 20.0));
        assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
        assert!(matches!(
            &bench.asked()[..],
            [Ask::MoveInPlaylist { version, moves, .. }]
                if version == "v1" && moves[..] == [(0, 1, 3)]
        ));
        // No reordering until Spotify confirms the previous move.
        bench.drag(row(0), row(3));
        assert!(bench.asked().is_empty());
        assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
        bench.app.reorder_pending = false;
        // Own playlist, Liked Songs, someone else's playlist, and the source playlist.
        bench.drag(row(1), list(2));
        assert!(matches!(
            &bench.asked()[..],
            [Ask::AddToPlaylist { playlist, uris }]
                if playlist.uri == "spotify:playlist:1" && uris[..] == ["spotify:track:2"]
        ));
        bench.drag(row(1), list(0));
        assert!(
            matches!(&bench.asked()[..], [Ask::Like(uris, true)] if uris[..] == ["spotify:track:2"])
        );
        bench.drag(row(1), list(3));
        bench.drag(row(1), list(1));
        assert!(bench.asked().is_empty() && bench.app.dragged.is_none());
        bench.app.sort = Some((Sort::Title, true));
        bench.drag(row(0), row(3));
        assert!(bench.asked().is_empty());
        bench.app.sort = None;
        for _ in 0..2 {
            bench.button(row(2), true);
            bench.button(row(2), false);
        }
        assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
    }
    #[test]
    fn the_bars_on_the_playing_song_move_until_it_is_paused() {
        let mut bench = Bench::new();
        bench.app.settings.visualizer = Visualizer::Off;
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        // Heights of the accent-coloured shapes in the number column.
        let bars = |bench: &mut Bench| {
            bench.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))),
                time: Some(bench.time),
                ..Default::default()
            };
            let app = &mut bench.app;
            let mut out = bench
                .ctx
                .clone()
                .run_ui(input, |ui| app.draw_main_window(ui));
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == ACCENT && r.rect.width() < 3.0 => {
                        Some(r.rect.height())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        bench.app.playback.playing = true;
        for _ in 0..10 {
            bars(&mut bench);
        }
        let (one, two) = (bars(&mut bench), bars(&mut bench));
        assert!(one.len() == 5 && one != two, "{one:?} {two:?}");
        bench.app.playback.playing = false;
        for _ in 0..10 {
            bars(&mut bench);
        }
        assert!(
            bars(&mut bench)
                .iter()
                .all(|tall| (tall - 2.2).abs() < 0.01)
        );
    }
    /// Draws the mini player for a while and returns what it asked of the big window.
    fn draw_only_mini(bench: &mut Bench, seconds: f32) -> Vec<ViewportCommand> {
        let started_at = Instant::now();
        let mut asked = vec![];
        while started_at.elapsed().as_secs_f32() < seconds {
            std::thread::sleep(Duration::from_millis(10));
            bench.time += 0.01;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 452.0))),
                time: Some(bench.time),
                ..Default::default()
            };
            let app = &mut bench.app;
            let ctx = bench.ctx.clone();
            let mut out = ctx.run_ui(input, |ui| app.draw_mini_window(ui));
            out.textures_delta.clear();
            // Without real windows, everything goes to the big one.
            asked.extend(out.viewport_output.into_values().flat_map(|v| v.commands));
        }
        asked
    }
    #[test]
    fn the_mini_player_closes_when_the_big_window_is_already_closed() {
        for big_closed in [false, true] {
            let mut bench = Bench::new();
            let ctx = bench.ctx.clone();
            bench.app.open_mini(&ctx);
            bench.app.big_closed_at = big_closed.then(Instant::now);
            draw_only_mini(&mut bench, 0.4);
            bench.app.set_mini(&ctx, false);
            let asked = draw_only_mini(&mut bench, 0.6);
            assert!(!bench.app.mini && bench.app.mini_visibility == 0.0);
            let closes = asked.contains(&ViewportCommand::Close);
            assert_eq!(closes, big_closed, "a minimized window stays");
        }
    }
    #[test]
    fn a_big_window_the_user_brought_back_outlives_the_mini_player() {
        for brought_back in [false, true] {
            let mut bench = Bench::new();
            bench.app.mini = true;
            bench.app.big_closed_at = Some(Instant::now() - Duration::from_secs(2));
            let mut input = egui::RawInput::default();
            input.viewports.entry(ViewportId::ROOT).or_default().focused = Some(brought_back);
            let app = &mut bench.app;
            let mut out = bench.ctx.clone().run_ui(input, |ui| {
                app.track_big_window(ui.ctx());
            });
            out.textures_delta.clear();
            assert_eq!(bench.app.big_closed_at.is_none(), brought_back);
        }
    }
    #[test]
    fn draws_missed_before_the_window_was_wanted_dont_count() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.can_unminimize = false;
        bench.app.passes_without_drawing = 100;
        bench.app.show_big_window(&ctx);
        bench.app.replace_stuck_window(&ctx);
        assert!(!bench.app.reopening);
    }
    #[test]
    fn a_window_the_system_can_bring_back_is_kept() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.can_unminimize = true;
        bench.app.show_big_window(&ctx);
        for _ in 0..50 {
            bench.app.replace_stuck_window(&ctx);
        }
        assert!(!bench.app.reopening);
    }
    #[test]
    fn a_window_that_cant_come_back_is_replaced() {
        for (draws, from_mini) in [(true, false), (false, false), (false, true)] {
            let mut bench = Bench::new();
            let ctx = bench.ctx.clone();
            bench.app.can_unminimize = false;
            bench.app.open_mini(&ctx);
            if from_mini {
                bench.app.expand_from_mini(&ctx);
            } else {
                bench.app.show_big_window(&ctx);
            }
            for _ in 0..10 {
                bench.app.replace_stuck_window(&ctx);
                if draws {
                    bench.step(vec![]);
                }
            }
            assert_eq!(bench.app.reopening, !draws);
            if !draws {
                let dirs = dirs_in(&bench.root);
                let spare = App::new(&ctx, dirs, Settings::default(), false).unwrap();
                let app = Arc::new(Mutex::new(std::mem::replace(&mut bench.app, spare)));
                assert!(wait_in_tray(&app), "it opens again");
                let app = app.lock().unwrap();
                assert_eq!(app.mini, !from_mini);
                assert_eq!(app.player_open, from_mini);
            }
        }
    }
    #[test]
    fn the_mini_player_rests_only_while_the_full_one_slides() {
        let mut bench = Bench::new();
        bench.step(vec![]);
        assert!(!bench.app.is_player_sliding());
        bench.app.player_open = true;
        bench.step(vec![]);
        bench.step(vec![]);
        assert!(bench.app.is_player_sliding());
        for _ in 0..20 {
            bench.step(vec![]);
        }
        assert!(bench.app.player_open && !bench.app.is_player_sliding());
    }
    #[test]
    fn the_full_player_stays_open_beside_the_mini_one() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.player_open = true;
        for _ in 0..20 {
            bench.step(vec![]);
        }
        for is_mini in [true, false] {
            bench.app.set_mini(&ctx, is_mini);
            for _ in 0..20 {
                bench.step(vec![]);
            }
            assert!(bench.app.player_open);
        }
    }
    #[test]
    fn the_big_player_opened_from_the_mini_one_closes_like_any_other() {
        for from_mini in [false, true] {
            let mut bench = Bench::new();
            bench.app.playback.track = Some(Track {
                uri: "spotify:track:1".into(),
                duration_ms: 200_000,
                ..Default::default()
            });
            let ctx = bench.ctx.clone();
            if from_mini {
                bench.app.open_mini(&ctx);
                bench.step(vec![]);
                bench.app.expand_from_mini(&ctx);
            } else {
                bench.app.player_open = true;
            }
            // The maximize button works while the player opens, is open and closes.
            let press = |bench: &mut Bench| {
                let pos = pos2(1200.0 - 58.0, 26.0);
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                let mut sent = vec![];
                for events in [
                    vec![egui::Event::PointerMoved(pos)],
                    vec![button(true)],
                    vec![button(false)],
                ] {
                    bench.time += 0.05;
                    let input = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))),
                        time: Some(bench.time),
                        events,
                        focused: true,
                        ..Default::default()
                    };
                    let app = &mut bench.app;
                    let mut out = bench
                        .ctx
                        .clone()
                        .run_ui(input, |ui| app.draw_main_window(ui));
                    out.textures_delta.clear();
                    sent.extend(
                        out.viewport_output
                            .into_values()
                            .flat_map(|v| v.commands)
                            .filter(|c| {
                                !matches!(
                                    c,
                                    ViewportCommand::Minimized(false) | ViewportCommand::Focus
                                )
                            }),
                    );
                }
                sent
            };
            let grow = [ViewportCommand::Maximized(true)];
            for _ in 0..2 {
                bench.step(vec![]);
            }
            assert_eq!(press(&mut bench), grow, "opening, from mini: {from_mini}");
            for _ in 0..20 {
                bench.step(vec![]);
            }
            assert!(bench.app.player_open);
            assert_eq!(press(&mut bench), grow, "open, from mini: {from_mini}");
            for _ in 0..20 {
                bench.step(vec![]);
            }
            bench.step(vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
            assert!(!bench.app.player_open);
            assert_eq!(press(&mut bench), grow, "closing, from mini: {from_mini}");
        }
    }
    #[test]
    fn every_record_can_be_picked_from_the_look_buttons_menu() {
        let mut bench = Bench::new();
        bench.app.settings.look = Look::Vinyl;
        bench.app.playback.track = Some(Track::default());
        bench.app.player_open = true;
        for _ in 0..30 {
            bench.step(vec![]);
        }
        let look_button = pos2(74.0, 28.0);
        bench.step(vec![egui::Event::PointerMoved(look_button)]);
        for pressed in [true, false] {
            bench.step(vec![egui::Event::PointerButton {
                pos: look_button,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Default::default(),
            }]);
        }
        bench.settle();
        let mut picked = vec![];
        for (x, y) in (0..8).flat_map(|x| [(x, 0), (x, 1)]) {
            let at = pos2(110.0 + x as f32 * 54.0, 110.0 + y as f32 * 54.0);
            bench.step(vec![egui::Event::PointerMoved(at)]);
            bench.button(at, true);
            bench.button(at, false);
            if !picked.contains(&bench.app.settings.finish) {
                picked.push(bench.app.settings.finish);
            }
        }
        assert_eq!(picked.len(), 16, "{picked:?}");
        assert!(bench.app.player_open);
        assert_eq!(bench.app.settings.look, Look::Vinyl);
    }
    #[test]
    fn an_album_can_be_saved_and_let_go_again() {
        let mut bench = Bench::new();
        bench.app.open_page("spotify:album:a");
        let card = Card {
            uri: "spotify:album:a".into(),
            name: "A".into(),
            count: 1,
            ..Default::default()
        };
        let track = Track {
            uri: "spotify:track:1".into(),
            ..Default::default()
        };
        bench.app.pages.insert(
            card.uri.clone(),
            Content {
                card,
                tracks: vec![track],
                done: true,
                ..Default::default()
            },
        );
        assert!(
            bench
                .asked()
                .iter()
                .any(|a| matches!(a, Ask::CheckLiked(uri) if uri == "spotify:album:a"))
        );
        bench.settle();
        for on in [true, false] {
            bench.step(vec![egui::Event::PointerMoved(pos2(785.0, 240.0))]);
            bench.button(pos2(785.0, 240.0), true);
            bench.button(pos2(785.0, 240.0), false);
            let asked = bench.asked();
            assert!(
                matches!(
                    &asked[..],
                    [Ask::Like(uris, now)] if uris[..] == ["spotify:album:a"] && *now == on
                ),
                "{on} {asked:?}"
            );
            assert_eq!(bench.app.is_saved("spotify:album:a"), Some(on));
        }
        assert_eq!(
            (
                bench.app.is_saved("spotify:playlist:0"),
                bench.app.is_saved("spotify:playlist:2"),
                bench.app.is_saved("spotify:playlist:9")
            ),
            (None, Some(true), Some(false))
        );
    }
    #[test]
    fn a_held_key_presses_once() {
        let mut bench = Bench::new();
        bench.app.playback = Playback {
            track: Some(Track {
                uri: "spotify:track:1".into(),
                duration_ms: 200_000,
                ..Default::default()
            }),
            playing: true,
            ..Default::default()
        };
        bench.asked();
        let key = |key, repeat, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let ctrl = egui::Modifiers::COMMAND;
        for i in 0..6 {
            bench.step(vec![key(Key::Space, i > 0, Default::default())]);
        }
        assert!(matches!(&bench.asked()[..], [Ask::Player(Cmd::Pause)]));
        for i in 0..6 {
            bench.step(vec![
                egui::Event::ModifiersChanged(ctrl),
                key(Key::ArrowRight, i > 0, ctrl),
            ]);
        }
        assert_eq!(
            bench
                .asked()
                .iter()
                .filter(|a| matches!(a, Ask::Player(Cmd::Next)))
                .count(),
            1
        );
    }
    #[test]
    fn the_phones_volume_isnt_kept_for_this_computer() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let state = |volume| {
            News::Player(Event::State(Playback {
                track: Some(Track {
                    uri: "spotify:track:1".into(),
                    ..Default::default()
                }),
                playing: true,
                active: true,
                volume,
                ..Default::default()
            }))
        };
        bench.app.handle_news(&ctx, state(35));
        assert_eq!(bench.app.settings.volume, 35);
        bench.app.handle_news(
            &ctx,
            News::Route(Some(Device {
                id: "p".into(),
                name: "Phone".into(),
                ..Default::default()
            })),
        );
        bench.app.handle_news(&ctx, state(100));
        assert_eq!(
            (bench.app.playback.volume, bench.app.settings.volume),
            (100, 35)
        );
        bench.app.set_volume(90, true);
        assert_eq!(
            (bench.app.playback.volume, bench.app.settings.volume),
            (90, 35)
        );
    }
    #[test]
    fn falling_asleep_doesnt_leave_the_volume_down() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let state = |volume| {
            News::Player(Event::State(Playback {
                track: Some(Track {
                    uri: "spotify:track:1".into(),
                    ..Default::default()
                }),
                playing: true,
                active: true,
                volume,
                ..Default::default()
            }))
        };
        bench.app.handle_news(&ctx, state(60));
        bench.app.handle_news(&ctx, News::SleepEnded);
        std::thread::sleep(Duration::from_millis(1100));
        for volume in [40, 20, 6] {
            bench.app.handle_news(&ctx, state(volume));
        }
        assert_eq!(bench.app.settings.volume, 60);
    }
    #[test]
    fn chosen_songs_stay_the_same_songs_when_the_list_changes() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.step(vec![egui::Event::PointerMoved(row(2))]);
        bench.button(row(2), true);
        bench.button(row(2), false);
        assert_eq!(bench.app.selection.1, [2].into());
        let mut page = bench.app.pages["spotify:playlist:0"].clone();
        page.tracks.insert(
            0,
            Track {
                uri: "spotify:track:new".into(),
                ..Default::default()
            },
        );
        bench
            .app
            .handle_news(&ctx, News::Page("spotify:playlist:0".into(), page));
        bench.asked();
        bench.step(vec![egui::Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        assert!(
            !bench
                .asked()
                .iter()
                .any(|a| matches!(a, Ask::RemoveFromPlaylist { songs, .. }
                if songs.len() != 1 || songs[0].1.uri != "spotify:track:2"))
        );
    }
    #[test]
    fn removing_one_copy_of_a_song_leaves_the_others() {
        let mut bench = Bench::new();
        let key = "spotify:playlist:0";
        let page = bench.app.pages.get_mut(key).unwrap();
        page.tracks[5] = page.tracks[3].clone();
        bench.asked();
        bench.app.selection = (key.into(), [5].into());
        bench.press(Key::Delete, Default::default());
        assert_eq!(bench.songs(), ["0", "1", "2", "3", "4", "6"]);
        assert_eq!(bench.app.pages[key].card.count, 39);
        let asked = bench.asked();
        assert!(
            matches!(&asked[..], [Ask::RemoveFromPlaylist { songs, copies_left, .. }]
                if songs.len() == 1 && songs[0].0 == 5
                    && copies_left.len() == 1 && copies_left[0].0 == 3),
            "{asked:?}"
        );
    }
    #[test]
    fn songs_stay_on_a_playlist_that_is_still_loading() {
        let mut bench = Bench::new();
        let key = "spotify:playlist:0";
        bench.app.pages.get_mut(key).unwrap().done = false;
        bench.asked();
        bench.app.selection = (key.into(), [5].into());
        bench.press(Key::Delete, Default::default());
        assert_eq!(bench.app.pages[key].tracks.len(), 40);
        assert!(bench.asked().is_empty());
        assert_eq!(bench.app.toasts.len(), 1);
    }
    #[test]
    fn play_on_a_page_answers_at_once_and_only_names_a_song_it_knows() {
        for shuffle in [false, true] {
            let mut bench = Bench::new();
            bench.app.playback.shuffle = shuffle;
            let play = pos2(236.0 + 30.0 + 208.0 + 30.0 + 50.0, 242.0);
            bench.step(vec![egui::Event::PointerMoved(play)]);
            bench.button(play, true);
            bench.button(play, false);
            assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
            assert_eq!(
                bench.app.playback.track.as_ref().map(|t| t.name.as_str()),
                (!shuffle).then_some("Song 0")
            );
        }
    }
    #[test]
    fn the_count_follows_songs_taken_off_liked_songs() {
        let mut bench = Bench::new();
        let page = Content {
            card: Card {
                uri: "liked".into(),
                name: "Liked Songs".into(),
                count: 40,
                ..Default::default()
            },
            ..bench.app.pages["spotify:playlist:0"].clone()
        };
        bench.app.open_page("liked");
        bench.app.pages.insert("liked".into(), page);
        bench.settle();
        bench.app.selection = ("liked".into(), [1, 3].into());
        bench.step(vec![egui::Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        let page = &bench.app.pages["liked"];
        assert_eq!((page.tracks.len(), page.card.count), (38, 38));
    }
    #[test]
    fn while_the_phone_plays_the_list_from_here_isnt_shown() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench
            .app
            .handle_news(&ctx, News::Player(Event::Queue(vec![Track::default()])));
        bench
            .app
            .handle_news(&ctx, News::Route(Some(Device::default())));
        assert!(bench.app.queue.is_empty());
    }
    /// Random input in windows of any size. For a longer run: GHOSTIFY_MONKEY=20000 cargo test
    /// monkey
    #[test]
    fn a_monkey_at_the_window_breaks_nothing() {
        use rand::{Rng, SeedableRng, seq::IndexedRandom};
        let steps: usize = std::env::var("GHOSTIFY_MONKEY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(400);
        let seed: u64 = std::env::var("GHOSTIFY_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        println!("seed {seed}");
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let mut bench = Bench::new();
        let small = egui::Context::default();
        theme::install(&small);
        let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
        let named = |kind: &str, n: usize| Card {
            uri: format!("spotify:{kind}:{n}"),
            name: format!("{kind} {n}"),
            subtitle: "me".into(),
            count: 3,
            ..Default::default()
        };
        let keys = [
            Key::Space,
            Key::Escape,
            Key::F11,
            Key::Enter,
            Key::Delete,
            Key::Tab,
            Key::A,
            Key::F,
            Key::L,
            Key::M,
            Key::U,
            Key::Z,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Backspace,
        ];
        let pages = [
            "home",
            "library",
            "liked",
            "settings",
            "search",
            "replay:short_term",
            "spotify:playlist:0",
            "spotify:playlist:2",
            "spotify:album:1",
            "spotify:artist:1",
        ];
        let mut orders_checked = 0;
        let mut size = vec2(1200.0, 770.0);
        let mut pos;
        for _ in 0..steps {
            let mut events = vec![];
            let modifiers = [
                egui::Modifiers::NONE,
                egui::Modifiers::NONE,
                egui::Modifiers::COMMAND,
                egui::Modifiers::SHIFT,
                egui::Modifiers::ALT,
            ]
            .choose(&mut rng)
            .copied()
            .unwrap();
            events.push(egui::Event::ModifiersChanged(modifiers));
            match rng.random_range(0..13) {
                0..=6 => {
                    pos = pos2(rng.random_range(0.0..size.x), rng.random_range(0.0..size.y));
                    events.push(egui::Event::PointerMoved(pos));
                    let button = if rng.random_ratio(1, 5) {
                        egui::PointerButton::Secondary
                    } else {
                        egui::PointerButton::Primary
                    };
                    events.push(egui::Event::PointerButton {
                        pos,
                        button,
                        pressed: rng.random_bool(0.6),
                        modifiers,
                    });
                    if rng.random_bool(0.5) {
                        events.push(egui::Event::PointerButton {
                            pos,
                            button,
                            pressed: false,
                            modifiers,
                        });
                    }
                }
                7 => events.push(egui::Event::MouseWheel {
                    source: egui::MouseWheelSource::Wheel,
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, rng.random_range(-600.0..600.0)),
                    modifiers,
                    phase: egui::TouchPhase::Move,
                }),
                8 | 9 => {
                    let key = *keys.choose(&mut rng).unwrap();
                    for pressed in [true, false] {
                        events.push(egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers,
                        });
                    }
                }
                10 => events.push(egui::Event::Text("ab c".into())),
                11 => events.push(egui::Event::Paste(
                    "https://open.spotify.com/album/4uLU6hMCjMI75M1A2tKUQC".into(),
                )),
                _ => events.push(egui::Event::PointerGone),
            }
            let ctx = bench.ctx.clone();
            let count = rng.random_range(0..30);
            let some = songs
                .iter()
                .skip(rng.random_range(0..10))
                .take(count)
                .cloned()
                .collect::<Vec<_>>();
            let news = match rng.random_range(0..40) {
                0 => {
                    size = vec2(
                        rng.random_range(560.0..1900.0),
                        rng.random_range(560.0..1100.0),
                    );
                    None
                }
                1 | 2 => {
                    bench.app.open_page(pages.choose(&mut rng).unwrap());
                    None
                }
                3 | 4 => {
                    let key = bench.app.page().to_owned();
                    let key = if key == "search" {
                        format!("search:{}", bench.app.query.trim())
                    } else {
                        key
                    };
                    let shelves = if rng.random_bool(0.6) {
                        vec![
                            (
                                "Your Artists".into(),
                                (0..7).map(|n| named("artist", n)).collect(),
                            ),
                            (
                                "Recently Played".into(),
                                (0..count).map(|n| named("album", n)).collect(),
                            ),
                        ]
                    } else {
                        vec![]
                    };
                    let error = rng.random_ratio(1, 9).then(|| "No".to_owned());
                    let card = Card {
                        uri: key.clone(),
                        name: if matches!(uri_kind(&key), "playlist" | "album" | "artist") {
                            "A name".into()
                        } else {
                            String::new()
                        },
                        count: some.len() as u32,
                        version: "v".into(),
                        ..Default::default()
                    };
                    Some(News::Page(
                        key,
                        Content {
                            card,
                            tracks: some,
                            shelves,
                            done: rng.random_bool(0.8),
                            error,
                            more_from: rng.random_bool(0.5).then_some(20),
                        },
                    ))
                }
                5 => Some(News::Queue(some)),
                6 => Some(News::Player(Event::Queue(some))),
                7 | 8 => Some(News::Player(Event::State(Playback {
                    track: some.first().cloned(),
                    playing: rng.random(),
                    active: true,
                    position_ms: rng.random_range(0..2000),
                    volume: rng.random_range(0..=100),
                    ..Default::default()
                }))),
                9 => Some(News::Route(rng.random_bool(0.5).then(|| Device {
                    id: "p".into(),
                    name: "Phone".into(),
                    ..Default::default()
                }))),
                39 => Some(News::SongsRemoved(
                    bench.app.page().to_owned(),
                    some.into_iter().enumerate().collect(),
                )),
                10 => Some(News::Devices(vec![Device {
                    name: "Phone".into(),
                    ..Default::default()
                }])),
                11 => Some(News::Player(Event::Status(
                    [
                        Status::Ready,
                        Status::NeedsKey,
                        Status::Pairing("x".into()),
                        Status::Failed("why".into()),
                        Status::Downloading(0.4),
                    ]
                    .choose(&mut rng)
                    .cloned()
                    .unwrap(),
                ))),
                12 => Some(News::SleepEnded),
                13 => bench.app.lyrics.as_ref().map(|(uri, _)| {
                    News::Lyrics(
                        uri.clone(),
                        Ok(Some(Lyrics {
                            lines: (0..count as u64)
                                .map(|n| (n * 90, format!("line {n}")))
                                .collect(),
                            synced: true,
                            instrumental: false,
                        })),
                    )
                }),
                14 => Some(News::PlayFailed),
                15 if rng.random_ratio(1, 4) => Some(News::SignedOut),
                16..=18 => Some(News::Account(Account {
                    id: "me".into(),
                    name: "me".into(),
                    premium: true,
                })),
                19 => Some(News::Playlists(
                    (0..count % 5).map(|n| named("playlist", n)).collect(),
                )),
                20 => {
                    bench.app.settings.look = *Look::ALL.choose(&mut rng).unwrap();
                    bench.app.settings.visualizer = *Visualizer::ALL.choose(&mut rng).unwrap();
                    bench.app.demo_levels();
                    None
                }
                21 | 22 => {
                    let columns = [Sort::Title, Sort::Artist, Sort::Album, Sort::Time];
                    bench.app.sort = Some((*columns.choose(&mut rng).unwrap(), rng.random()));
                    None
                }
                23 | 24 => {
                    bench.app.filter = ["", "song", "1", "song 2"]
                        .choose(&mut rng)
                        .copied()
                        .unwrap()
                        .into();
                    None
                }
                27 => {
                    let key = format!("search:{}", bench.app.query.trim());
                    let from = bench.app.pages.get(&key).and_then(|page| page.more_from);
                    from.map(|from| {
                        let found = Content {
                            tracks: some,
                            more_from: rng.random_bool(0.6).then_some(from + 20),
                            ..Default::default()
                        };
                        News::MoreResults(key, from, rng.random_bool(0.8).then_some(found))
                    })
                }
                25 | 26 => Some(News::MoreTracks(
                    bench.app.page().to_owned(),
                    some,
                    rng.random(),
                )),
                _ => None,
            };
            if let Some(news) = news {
                bench.app.handle_news(&ctx, news);
            }
            bench.time += rng.random_range(0.01..0.3);
            let input = |size, events| egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(bench.time),
                events,
                focused: true,
                ..Default::default()
            };
            let app = &mut bench.app;
            if app.mini && rng.random_bool(0.7) {
                let mini = vec2(
                    rng.random_range(140.0..700.0),
                    rng.random_range(72.0..700.0),
                );
                small
                    .clone()
                    .run_ui(input(mini, events.clone()), |ui| app.draw_mini_window(ui))
                    .textures_delta
                    .clear();
            }
            ctx.run_ui(input(size, events), |ui| app.draw_main_window(ui))
                .textures_delta
                .clear();
            assert!(app.settings.sizes.main.iter().all(|v| v.is_finite()));
            if let Some(order) = &app.row_order
                && let Some(page) = app.pages.get(&order.key)
            {
                let words: Vec<String> = order
                    .filter
                    .to_lowercase()
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                assert_eq!(
                    order.rows,
                    pages::matching_rows(&page.tracks, &words, order.sort)
                );
                orders_checked += 1;
            }
            app.sent_asks.take();
        }
        println!("{orders_checked} sorted or filtered lists checked");
    }
}
