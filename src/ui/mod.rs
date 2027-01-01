//! The main window and the mini player window.
#[cfg(debug_assertions)]
mod demo;
mod dialogs;
mod dragging;
mod edit_playlist;
mod keys;
mod kit;
mod library;
mod mini_window;
mod motion;
mod navigation;
mod news;
mod pace;
mod pages;
mod picture;
mod playback;
mod player;
mod record;
mod setup;
mod share;
mod shortcuts;
mod sidebar;
mod soft;
#[cfg(test)]
mod tests;
pub mod theme;
mod toasts;
mod tray;
mod update;
mod wax;
mod window;

use crate::{
    art::{Cover, Covers},
    core::{Account, Ask, Content, Handle, NEW_RELEASES, News, PlacedSong, Sleep, Update},
    lock::lock,
    lyrics::Lyrics,
    model::*,
    platform::{self, autostart::Autostart},
    soloist::{Cmd, Event, Status},
    spectrum::Analyzer,
    store::{Dirs, Look, Settings, Sizes, Theme, Visualizer, WaxColor},
};
use dialogs::*;
use dragging::*;
use edit_playlist::PlaylistForm;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use eframe::egui_glow;
use kit::*;
pub use mini_window::mini_viewport_id;
use mini_window::*;
use news::*;
use pace::{FrameRate, Pacer};
use pages::{RowOrder, Sort};
use playback::*;
use share::Share;
use sidebar::*;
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
use toasts::*;
pub use tray::{wait_for_tray, wait_in_tray};
use update::Updates;
use window::*;

/// egui keeps every size of every letter in one texture, and starts over when that is almost as large
/// as it may get. Without a limit, graphics chips allow up to a gigabyte.
const LARGEST_TEXTURE: usize = 4096;
/// The sidebar shrinks before a page gets less than this.
const COMFORTABLE_PAGE_WIDTH: f32 = 560.0;
/// In a smaller window, the queue covers part of the page.
const MIN_PAGE_WIDTH: f32 = 380.0;
/// How long things take to get to their new places when the window gets another size.
const REFLOW_TIME: f32 = 0.22;
/// The lyrics need this much, so they make way for the queue in a smaller window.
const LYRICS_MIN_WIDTH: f32 = 640.0;
const TOP_BAR_HEIGHT: f32 = 52.0;
/// How many seconds a page takes to come in.
const PAGE_TRANSITION_TIME: f32 = 0.24;
const PLAYER_BAR_HEIGHT: f32 = 96.0;
const QUEUE_PANEL_WIDTH: f32 = 310.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    None,
    Lyrics,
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
    volume_set_at: Option<Instant>,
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
    /// What is typed in the "Add to playlist" menu.
    playlist_search: String,

    player_open: bool,
    side_panel: Side,
    /// Whether the window is wide enough for the lyrics, beside the queue if that is open.
    lyrics_fit: bool,
    /// How much the page has to scroll to stay in its place.
    scroll_further: f32,
    /// The page and where it has to be scrolled to in the next frame.
    next_scroll: Option<(String, f32)>,
    /// How far down the page the playing song is, while the page is drawn.
    song_mark_y: Option<f32>,
    goes_to_playing_song: bool,
    queue_open: bool,
    /// Page key and selected rows.
    selection: (String, BTreeSet<usize>),
    /// Where a Shift-click range starts.
    selection_anchor: usize,
    sort: Option<(Sort, bool)>,
    /// The last sorted or filtered list. Cleared whenever a page's songs change.
    row_order: Option<RowOrder>,
    /// The page being drawn, and which of its songs to take off it afterwards.
    removed_rows: Option<(String, Vec<usize>)>,
    /// Pages that are waiting for more songs or results, or couldn't get them.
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
    /// The songs with a known play count on the artist page being drawn.
    play_counts: Vec<(String, u64)>,
    reorder_pending: bool,
    devices: Option<Vec<Device>>,
    route: Option<Device>,
    /// The radio started last, and the name of what it is based on.
    radio: Option<(String, String)>,
    sleep: Option<Sleep>,
    dialog: Option<Dialog>,
    updates: Updates,
    wax: wax::Wax,
    record_angle: f32,
    record_speed: f32,
    arm_position: f32,
    record_updated_at: Instant,
    record_swap: motion::RecordSwap,
    like_burst: Option<motion::LikeBurst>,
    song_fade: Option<player::SongFade>,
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
    /// When the page replaced the grey shapes that were shown until then.
    page_came_at: Option<Instant>,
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
            volume_set_at: None,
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
            playlist_search: String::new(),
            player_open: false,
            side_panel: Side::Lyrics,
            lyrics_fit: true,
            scroll_further: 0.0,
            next_scroll: None,
            song_mark_y: None,
            goes_to_playing_song: false,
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
            play_counts: vec![],
            reorder_pending: false,
            devices: None,
            route: None,
            radio: None,
            sleep: None,
            dialog: None,
            updates: Updates::default(),
            wax: Default::default(),
            record_angle: 0.0,
            record_speed: 0.0,
            arm_position: record::ARM_AT_REST,
            record_updated_at: Instant::now(),
            record_swap: Default::default(),
            like_burst: None,
            song_fade: None,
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
            page_came_at: None,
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
        let same = *lock(&self.window_ctx) == *ctx;
        if same {
            return;
        }
        *lock(&self.window_ctx) = ctx.clone();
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

    pub fn stop(&mut self) {
        if let Some(mut core) = self.core.take() {
            core.send(Ask::Settings(self.settings.clone()));
            core.stop();
        }
    }

    pub fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub fn send(&self, ask: Ask) {
        #[cfg(test)]
        self.sent_asks.borrow_mut().push(ask.clone());
        if let Some(core) = &self.core {
            core.send(ask);
        }
    }

    pub fn send_command(&self, cmd: Cmd) {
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
}

/// Shares the app between its two windows.
pub struct Windows(pub Arc<Mutex<App>>);

impl Windows {
    pub fn new(app: App) -> Self {
        Self(Arc::new(Mutex::new(app)))
    }

    pub fn app(&self) -> std::sync::MutexGuard<'_, App> {
        lock(&self.0)
    }
}

impl eframe::App for Windows {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        limit_letters(input);
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut app = self.app();
        app.receive_news(ctx);
        app.covers.update(ctx);
        app.look_for_update(ctx);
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
                    lock(&app).draw_mini_window(ui)
                });
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}

/// egui needs the same limit in both windows, or it would draw all letters again every frame.
fn limit_letters(input: &mut egui::RawInput) {
    if let Some(largest) = &mut input.max_texture_side {
        *largest = (*largest).min(LARGEST_TEXTURE);
    }
}

/// Starts everything that runs besides the window. `mini_up` tells whether the mini player is open.
fn start_core(
    dirs: &Dirs,
    settings: &Settings,
    window_ctx: Arc<Mutex<egui::Context>>,
    mini_up: Arc<AtomicBool>,
) -> anyhow::Result<Handle> {
    Handle::start(dirs.clone(), settings.clone(), move || {
        let wake = lock(&window_ctx).clone();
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
