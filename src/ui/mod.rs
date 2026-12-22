//! The window.
mod kit;
mod pages;
mod player;
mod record;
mod soft;
mod setup;
pub mod theme;

use crate::{art::{Cover, Covers}, core::{Account, Ask, Content, Handle, News, Sleep}, lyrics::Lyrics, model::*, soloist::{Cmd, Event, Status}, spectrum::Analyzer, store::{Dirs, Look, Settings, Sizes, Theme, Visualizer}};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use kit::*;
use std::{collections::{BTreeSet, HashMap}, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use theme::*;

const SIDEBAR: f32 = 236.0;
const TOP: f32 = 52.0;
const BAR: f32 = 96.0;
const PANEL: f32 = 310.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side { None, Lyrics }

/// How often a window draws while music plays. The bar's small visualizer is
/// fine with half, which spares the battery.
#[derive(Clone, Copy)]
enum Pace { Full, Half }

/// What a mini window of some size has room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape { Full, Cover, Strip }
impl Shape {
    fn of(size: Vec2) -> Self {
        if size.y < 140.0 && size.x >= 220.0 { Self::Strip }
        else if size.x < 240.0 || size.y < 320.0 { Self::Cover }
        else { Self::Full }
    }
    /// The next one round, and the size it starts at.
    fn next(self) -> Vec2 {
        match self {
            Self::Full => vec2(220.0, 220.0),
            Self::Cover => vec2(340.0, 80.0),
            Self::Strip => Sizes::default().mini.into(),
        }
    }
}

/// A question in the middle of the window, with the text typed so far.
enum Dialog {
    New(Vec<String>),
    Rename(Card),
    Drop(Card),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort { Title, Artist, Album, Time }

pub struct App {
    core: Option<Handle>,
    /// The window's context. A new window, after the tray, brings a new one.
    screen: Arc<Mutex<egui::Context>>,
    folder: std::path::PathBuf,
    quitting: bool,
    raised: bool,
    settings: Settings,
    covers: Covers,
    icons: Icons,
    analyzer: Analyzer,

    account: Option<Account>,
    signed_out: bool,
    signing_in: bool,
    problem: Option<String>,
    client_id: String,
    key: String,
    key_sent: bool,
    changing_key: bool,
    setup_hidden: bool,

    status: Status,
    now: Playback,
    /// When `now` was true, so the position can move on between reports.
    anchor: Instant,
    seeking: Option<f32>,
    volume_hold: Option<Instant>,
    queue: Vec<Track>,
    liked: HashMap<String, bool>,
    lyrics: Option<(String, Option<Result<Option<Lyrics>, String>>)>,
    /// When the listener last scrolled the lyrics by hand.
    lyrics_touched: Option<Instant>,

    playlists: Vec<Card>,
    pages: HashMap<String, Content>,
    trail: Vec<String>,
    ahead: Vec<String>,
    query: String,
    typed: Option<Instant>,
    focus_search: bool,
    filter: String,

    open: bool,
    side: Side,
    queue_open: bool,
    /// The chosen rows: which page, and which songs.
    picked: (String, BTreeSet<usize>),
    /// Where a Shift-click counts from.
    pivot: usize,
    sort: Option<(Sort, bool)>,
    /// Songs just taken off a page that's being drawn.
    gone: Option<(String, Vec<String>)>,
    /// Songs queued by hand, which play before the rest of the list.
    own: Vec<Track>,
    lifted: Option<usize>,
    #[cfg(test)]
    asked: std::cell::RefCell<Vec<Ask>>,
    /// Songs being dragged, and what is under them this frame.
    held: Option<Held>,
    onto: Option<Onto>,
    /// The list on show can be rearranged, and whether a move is still on its way to Spotify.
    movable: bool,
    moving: bool,
    devices: Option<Vec<Device>>,
    route: Option<Device>,
    sleep: Option<Sleep>,
    dialog: Option<(Dialog, String)>,
    /// How far the record has turned, how fast it goes, and where the needle is.
    turned: f32,
    speed: f32,
    arm: f32,
    spun: Instant,
    /// The needle is in the listener's hand.
    needle: bool,
    /// The big player folds into the mini window's shape, not the bar.
    to_mini: bool,
    /// The mini window opens when the fold gets there.
    mini_soon: bool,
    /// How much of the mini window is in view, and whether it's on its way out.
    mini_shown: f32,
    mini_leaving: Option<Instant>,
    mini_frame_at: Instant,
    turned_page: (String, Instant),
    /// The size the mini window opened with. It has to stay put, or egui resizes the window to it.
    mini_start: [f32; 2],
    /// When a window last changed size, until that is saved.
    resized: Option<Instant>,
    /// The theme egui's own parts were last given.
    dressed: Option<bool>,
    /// Pretends the pointer is over the mini player or the bar's cover, for a screenshot.
    mini_hover: bool,
    /// Holds the fold still, to look at it in a screenshot.
    morph: Option<f32>,
    unmuted: Option<u8>,
    mini: bool,
    /// Tells other threads that the mini window needs waking too.
    mini_up: Arc<AtomicBool>,
    full: bool,
    backdrop: Option<Arc<Cover>>,
    backdrop_before: Option<Arc<Cover>>,
    backdrop_at: Instant,
    toasts: Vec<(String, Instant)>,
    last_frame: Instant,
    demo_mode: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, dirs: Dirs, settings: Settings, live: bool) -> anyhow::Result<Self> {
        theme::install(ctx);
        let screen = Arc::new(Mutex::new(ctx.clone()));
        let wake = screen.clone();
        let mini_up = Arc::new(AtomicBool::new(false));
        let up = mini_up.clone();
        let core = live.then(|| Handle::start(dirs.clone(), settings.clone(), move || {
            let wake = wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
            wake.request_repaint_of(ViewportId::ROOT);
            if up.load(Ordering::Relaxed) { wake.request_repaint_of(mini_id()); }
        })).transpose()?;
        let last: serde_json::Value = if live { crate::store::load(&dirs.state.join("last.json")) } else { Default::default() };
        let track: Option<Track> = serde_json::from_value(last["track"].clone()).ok().flatten();
        let mut app = Self {
            core,
            screen, quitting: false, raised: false,
            covers: Covers::new(dirs.cache.join("covers"), ctx.clone()), folder: dirs.cache.join("covers"),
            icons: Icons::default(), analyzer: Analyzer::default(),
            account: None, signed_out: false, signing_in: false, problem: None,
            client_id: settings.client_id.clone(), key: String::new(), key_sent: false, changing_key: false, setup_hidden: false,
            status: Status::Starting,
            now: Playback { track, volume: settings.volume, position_ms: last["position_ms"].as_u64().unwrap_or(0), context: last["context"].as_str().unwrap_or_default().into(), ..Default::default() },
            anchor: Instant::now(), seeking: None, volume_hold: None, queue: vec![], liked: HashMap::new(), lyrics: None, lyrics_touched: None,
            playlists: vec![], pages: HashMap::new(), trail: vec![], ahead: vec![], query: String::new(), typed: None, focus_search: false, filter: String::new(),
            open: false, side: Side::Lyrics, queue_open: false, picked: Default::default(), pivot: 0, sort: None, gone: None, own: vec![], lifted: None,
            #[cfg(test)]
            asked: Default::default(),
            held: None, onto: None, movable: false, moving: false, devices: None, route: None, sleep: None, dialog: None, turned: 0.0, speed: 0.0, arm: -0.35, spun: Instant::now(), needle: false, to_mini: false, mini_soon: false, mini_shown: 0.0, mini_leaving: None, mini_frame_at: Instant::now(), turned_page: (String::new(), Instant::now()), morph: None, mini_hover: false, mini_start: settings.sizes.sane().mini, resized: None, dressed: None, unmuted: None, mini: false, mini_up: mini_up.clone(), full: false,
            backdrop: None, backdrop_before: None, backdrop_at: Instant::now(), toasts: vec![], last_frame: Instant::now(), demo_mode: false,
            settings,
        };
        app.go("home");
        Ok(app)
    }
    /// Settles into a new window. Nothing drawn for the last one can be used here.
    pub fn move_in(&mut self, ctx: &egui::Context) {
        // For testing the way to the tray and back.
        #[cfg(debug_assertions)]
        if std::env::var_os("GHOSTLY_TEST_CLOSE").is_some() {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                ctx.request_repaint_of(ViewportId::ROOT);
            });
        }
        let same = *self.screen.lock().unwrap_or_else(|e| e.into_inner()) == *ctx;
        if same { return; }
        *self.screen.lock().unwrap_or_else(|e| e.into_inner()) = ctx.clone();
        self.dressed = None;
        theme::install(ctx);
        self.covers = Covers::new(self.folder.clone(), ctx.clone());
        self.icons = Icons::default();
        self.backdrop = None;
        self.backdrop_before = None;
        self.full = false;
        self.raised = false;
        self.need_lyrics();
    }
    /// Whether closing the window should leave the music playing.
    fn stays(&self) -> bool {
        self.settings.tray && self.core.as_ref().is_some_and(|c| c.tray.up.load(Ordering::Relaxed))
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
    fn ask(&self, ask: Ask) {
        #[cfg(test)]
        self.asked.borrow_mut().push(ask.clone());
        if let Some(core) = &self.core { core.send(ask); }
    }
    fn cmd(&self, cmd: Cmd) {
        self.ask(Ask::Player(cmd));
    }
    fn save(&self) {
        if let Some(core) = &self.core && core.tray.wanted.swap(self.settings.tray, Ordering::Relaxed) != self.settings.tray { core.tray.changed.notify_one(); }
        self.ask(Ask::Settings(self.settings.clone()));
    }
    pub fn toast(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.toasts.retain(|(t, _)| *t != text);
        self.toasts.push((text, Instant::now()));
        if self.toasts.len() > 3 { self.toasts.remove(0); }
    }

    // ---- going places ----
    fn page(&self) -> &str {
        self.trail.last().map(String::as_str).unwrap_or("home")
    }
    pub fn go(&mut self, key: &str) {
        if key.is_empty() { return; }
        self.open = false;
        if self.page() != key || self.trail.is_empty() {
            self.trail.push(key.to_owned());
            if self.trail.len() > 60 { self.trail.remove(0); }
            self.ahead.clear();
            self.leave();
        }
        self.refresh(key);
    }
    fn refresh(&mut self, key: &str) {
        if matches!(key, "settings" | "search") { return; }
        // Failed pages are asked for afresh, not shown again.
        if self.pages.get(key).is_some_and(|p| p.error.is_some()) { self.pages.remove(key); }
        // Pages in memory stay bounded over a long session.
        if self.pages.len() > 40 {
            let search = format!("search:{}", self.query.trim());
            let trail = &self.trail[self.trail.len().saturating_sub(12)..];
            self.pages.retain(|k, _| trail.contains(k) || k == "home" || k == "library" || *k == search);
        }
        if self.account.is_some() { self.ask(Ask::Load(key.to_owned())); }
        self.ask_saved(key);
    }
    fn back(&mut self) {
        if self.open { self.open = false; }
        else if self.trail.len() > 1 {
            self.ahead.extend(self.trail.pop());
            self.leave();
            let key = self.page().to_owned();
            if !self.pages.contains_key(&key) { self.refresh(&key); }
        }
    }
    fn forward(&mut self) {
        if let Some(key) = self.ahead.pop() {
            if !self.pages.contains_key(&key) { self.refresh(&key); }
            self.trail.push(key);
            self.leave();
        }
    }
    fn leave(&mut self) {
        self.filter.clear();
        self.sort = None;
        self.picked = Default::default();
    }

    // ---- playing ----
    pub fn position(&self) -> u64 {
        let moved = if self.now.playing { self.anchor.elapsed().as_millis() as u64 } else { 0 };
        let end = self.now.track.as_ref().map_or(0, |t| t.duration_ms);
        (self.now.position_ms + moved).min(if end == 0 { u64::MAX } else { end })
    }
    fn hold(&mut self) {
        self.now.position_ms = self.position();
        self.anchor = Instant::now();
    }
    /// Every button answers at once; the player's own report follows and wins.
    pub fn play_pause(&mut self) {
        if self.now.track.is_none() { return; }
        self.hold();
        self.now.playing = !self.now.playing;
        self.cmd(if self.now.playing { Cmd::Play } else { Cmd::Pause });
    }
    fn seek(&mut self, ms: u64) {
        self.now.position_ms = ms;
        self.anchor = Instant::now();
        self.cmd(Cmd::Seek(ms));
    }
    fn set_volume(&mut self, volume: u8, done: bool) {
        if volume != self.now.volume { self.cmd(Cmd::Volume(volume)); }
        self.now.volume = volume;
        if self.route.is_none() { self.settings.volume = volume; }
        self.volume_hold = Some(Instant::now());
        if done { self.save(); }
    }
    fn set_shuffle(&mut self) {
        self.now.shuffle = !self.now.shuffle;
        self.cmd(Cmd::Shuffle(self.now.shuffle));
    }
    fn set_repeat(&mut self) {
        self.now.repeat = match self.now.repeat { Repeat::Off => Repeat::Context, Repeat::Context => Repeat::Track, Repeat::Track => Repeat::Off };
        self.cmd(Cmd::Repeat(self.now.repeat));
    }
    /// Plays `track` with the rest of its list after it.
    fn play_from(&mut self, context: &str, tracks: &[Track], at: usize) {
        let Some(track) = tracks.get(at) else { return };
        let lone = !matches!(kind(context), "playlist" | "album") && context != "liked";
        let from = (!lone).then(|| track.uri.clone());
        let around = if lone { vec![] } else { tracks[at..].iter().take(500).map(|t| t.uri.clone()).collect() };
        self.ask(Ask::Play { context: if lone { track.uri.clone() } else { context.into() }, from, shuffle: false, around });
        self.show_now(track.clone());
    }
    fn play_all(&mut self, context: &str, shuffle: bool) {
        self.ask(Ask::Play { context: context.into(), from: None, shuffle, around: vec![] });
        if !shuffle && !self.now.shuffle && let Some(track) = self.pages.get(context).and_then(|p| p.tracks.first()).cloned() {
            self.show_now(track);
        }
    }
    /// Plays songs in just this order, as when a list is sorted.
    fn play_these(&mut self, tracks: Vec<Track>) {
        let Some(first) = tracks.first().cloned() else { return };
        self.ask(Ask::Play { context: String::new(), from: Some(first.uri.clone()), shuffle: false, around: tracks.into_iter().take(500).map(|t| t.uri).collect() });
        self.show_now(first);
    }
    fn enqueue(&mut self, tracks: Vec<Track>, first: bool) {
        let many = tracks.len();
        self.ask(Ask::Queue { tracks, first });
        self.toast(match (many, first) {
            (1, true) => "Plays next".into(),
            (1, false) => "Added to the queue".into(),
            (n, true) => format!("{n} songs play next"),
            (n, false) => format!("{n} songs added to the queue"),
        });
    }
    fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        self.ask(Ask::Sleep(sleep));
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
                if left >= 60 { format!("{} min", left.div_ceil(60)) } else { format!("{left} s") }
            }
            Some(Sleep::EndOfSong) => "After this song".into(),
            None => String::new(),
        }
    }
    fn mine(&self, playlist: &Card) -> bool {
        self.account.as_ref().is_some_and(|a| a.name == playlist.subtitle)
    }
    fn show_now(&mut self, track: Track) {
        self.now.track = Some(track);
        self.now.position_ms = 0;
        self.now.playing = true;
        self.anchor = Instant::now();
        self.on_track();
    }
    fn on_track(&mut self) {
        let Some(track) = self.now.track.clone() else { return };
        if !self.liked.contains_key(&track.uri) && self.account.is_some() { self.ask(Ask::CheckLiked(track.uri.clone())); }
        self.need_lyrics();
    }
    fn need_lyrics(&mut self) {
        if !(self.mini || self.open && self.side == Side::Lyrics) { return; }
        let Some(track) = self.now.track.clone() else { return };
        if self.lyrics.as_ref().is_none_or(|(uri, _)| *uri != track.uri) {
            self.lyrics = Some((track.uri.clone(), None));
            self.lyrics_touched = None;
            self.ask(Ask::Lyrics(track));
        }
    }
    fn like(&mut self, uri: &str) {
        let on = !self.liked.get(uri).copied().unwrap_or(false);
        self.like_all(vec![uri.to_owned()], on);
    }
    fn like_all(&mut self, uris: Vec<String>, on: bool) {
        self.liked.extend(uris.iter().map(|u| (u.clone(), on)));
        self.ask(Ask::Like(uris, on));
        self.toast(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" });
    }

    /// Whether an album, artist or somebody else's playlist is in the library. None for what can't be saved.
    fn saved(&self, uri: &str) -> Option<bool> {
        let known = self.liked.get(uri).copied();
        match kind(uri) {
            "album" | "artist" => Some(known.unwrap_or(false)),
            "playlist" => {
                let here = self.playlists.iter().find(|p| p.uri == uri);
                if here.is_some_and(|p| self.mine(p)) { None } else { Some(known.unwrap_or(here.is_some())) }
            }
            _ => None,
        }
    }
    fn ask_saved(&mut self, uri: &str) {
        if matches!(kind(uri), "album" | "artist") && !self.liked.contains_key(uri) && self.account.is_some() { self.ask(Ask::CheckLiked(uri.to_owned())); }
    }
    fn save_card(&mut self, card: &Card, on: bool) {
        self.liked.insert(card.uri.clone(), on);
        self.ask(Ask::Like(vec![card.uri.clone()], on));
        self.toast(match (kind(&card.uri), on) {
            ("artist", true) => format!("Following {}", card.name),
            ("artist", false) => format!("Not following {} any more", card.name),
            (_, true) => "Added to your library".into(),
            (_, false) => "Removed from your library".into(),
        });
    }

    // ---- dragging songs ----
    fn hand(&self, ctx: &egui::Context) -> Option<Pos2> {
        self.held.as_ref()?.still.or_else(|| ctx.input(|i| i.pointer.latest_pos()))
    }
    /// Draws what's in the hand, and puts it down when the button is let go.
    fn carry(&mut self, ctx: &egui::Context) {
        let onto = self.onto.take();
        self.movable = false;
        let Some(hand) = self.hand(ctx) else { self.held = None; return };
        let Some(held) = &self.held else { return };
        let still = held.still.is_some();
        if self.open || self.dialog.is_some() || self.account.is_none() { self.held = None; return; }
        if !still && !ctx.input(|i| i.pointer.primary_down()) {
            let held = self.held.take();
            // Let go outside of the window, nothing happens.
            if ctx.input(|i| i.pointer.primary_released()) && let (Some(held), Some(onto)) = (held, onto) { self.put_down(held, onto); }
            return;
        }
        ctx.set_cursor_icon(if onto.is_some() { CursorIcon::Grabbing } else { CursorIcon::NoDrop });
        let (name, art) = (if held.tracks.len() == 1 { held.tracks[0].name.clone() } else { format!("{} songs", held.tracks.len()) }, held.tracks[0].art.small.clone());
        let about = match &onto {
            Some(Onto::Place(_)) => "Move here".to_owned(),
            Some(Onto::Playlist(card)) => format!("Add to {}", card.name),
            Some(Onto::Liked) => "Add to Liked Songs".into(),
            None => held.tracks[0].artist_line(),
        };
        egui::Area::new(Id::unique("held")).order(egui::Order::Tooltip).interactable(false).constrain(false).fixed_pos(hand + vec2(14.0, 12.0)).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(230.0, 52.0), Sense::hover());
            ui.painter().add(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(rect, 13));
            ui.painter().rect_filled(rect, 13.0, card_high());
            ui.painter().rect_stroke(rect, 13.0, Stroke::new(1.0, border()), StrokeKind::Inside);
            self.cover(ui, Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(40.0)), &art, 9.0);
            line(ui, pos2(rect.left() + 57.0, rect.center().y - 9.0), Align2::LEFT_CENTER, 160.0, &name, medium(13.5), fg());
            line(ui, pos2(rect.left() + 57.0, rect.center().y + 9.0), Align2::LEFT_CENTER, 160.0, &about, regular(12.0), if onto.is_some() { ACCENT } else { dim() });
        });
    }
    fn put_down(&mut self, held: Held, onto: Onto) {
        let uris: Vec<String> = held.tracks.iter().map(|t| t.uri.clone()).collect();
        match onto {
            Onto::Playlist(playlist) => self.ask(Ask::AddToPlaylist { playlist, uris }),
            Onto::Liked => self.like_all(uris, true),
            Onto::Place(to) => {
                let moves = crate::core::moves(&held.at, to);
                let Some(page) = self.pages.get_mut(&held.key).filter(|_| !moves.is_empty()) else { return };
                crate::core::apply(&mut page.tracks, &moves);
                let version = page.card.version.clone();
                let first = to - held.at.iter().filter(|i| **i < to).count();
                self.pivot = first;
                self.picked = (held.key.clone(), (first..first + held.at.len()).collect());
                self.moving = !self.demo_mode;
                self.ask(Ask::MoveInPlaylist { playlist: held.key, version, moves });
            }
        }
    }

    // ---- news ----
    fn hear(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let news: Vec<_> = core.news.try_iter().collect();
        for news in news { self.take_in(ctx, news); }
    }
    fn take_in(&mut self, ctx: &egui::Context, news: News) {
        match news {
            News::Account(account) => {
                let new = self.account.as_ref() != Some(&account);
                self.account = Some(account);
                self.signed_out = false;
                self.signing_in = false;
                self.problem = None;
                if new {
                    let key = self.page().to_owned();
                    self.refresh(&key);
                    self.on_track();
                }
            }
            News::SignedOut => {
                self.signed_out = true;
                self.signing_in = false;
                self.account = None;
                self.pages.clear();
                self.query.clear();
                self.playlists.clear();
                self.liked.clear();
            }
            News::SignInFailed(why) => { self.signing_in = false; self.problem = Some(why); }
            News::Playlists(list) => {
                self.liked.retain(|uri, _| kind(uri) != "playlist");
                self.playlists = list;
            }
            News::Page(key, content) => {
                if key == "liked" { self.liked.extend(content.tracks.iter().map(|t| (t.uri.clone(), true))); }
                if key == "library" {
                    for card in content.shelves.iter().flat_map(|(_, cards)| cards) { self.liked.entry(card.uri.clone()).or_insert(true); }
                }
                // The page was read again, so places count from what it says now.
                if kind(&key) == "playlist" { self.moving = false; }
                if self.held.as_ref().is_some_and(|h| h.key == key) { self.held = None; }
                // Chosen songs are known by their places, which may be other songs now.
                if self.pages.get(&key).is_some_and(|old| old.tracks != content.tracks) {
                    if self.picked.0 == key { self.picked = Default::default(); }
                    if self.page() == key { egui::Popup::close_all(ctx); }
                }
                self.pages.insert(key, content);
            }
            News::Added(playlist) => if self.page() == playlist { self.refresh(&playlist); } else { self.pages.remove(&playlist); },
            News::More(key, tracks, done) => if let Some(page) = self.pages.get_mut(&key) {
                page.tracks.extend(tracks);
                page.done = done;
            },
            News::Liked(uri, on) => { self.liked.insert(uri, on); }
            News::Lyrics(uri, result) => if self.lyrics.as_ref().is_some_and(|(u, _)| *u == uri) { self.lyrics = Some((uri, Some(result))); },
            News::Toast(text) => self.toast(text),
            News::DidntPlay => { self.hold(); self.now.playing = false; }
            News::Queue(own) => { self.own = own; self.lifted = None; }
            News::Slept => {
                self.sleep = None;
                // The music may fade out now. That isn't the volume to keep.
                self.volume_hold = Some(Instant::now() + Duration::from_secs(6));
            }
            News::Devices(devices) => self.devices = Some(devices),
            News::Route(route) => {
                let place = route.as_ref().map_or("this computer".to_owned(), |d| d.name.clone());
                if self.route != route { self.toast(format!("Playing on {place}")); }
                self.route = route;
                if self.route.is_some() { self.queue.clear(); }
            }
            News::Quit => self.quit(ctx),
            News::TrayLost => if self.settings.tray { self.raised = true; },
            News::Raise => {
                self.raised = true;
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
            }
            News::Player(event) => match event {
                Event::Status(status) => {
                    if matches!(status, Status::NeedsKey | Status::Failed(_)) { self.key_sent = false; }
                    if status == Status::NeedsKey && self.settings.player_key_saved {
                        self.settings.player_key_saved = false;
                        self.save();
                    }
                    if status == Status::Ready { self.setup_hidden = false; }
                    if matches!(status, Status::Restarting | Status::Failed(_)) && self.route.is_none() { self.hold(); self.now.playing = false; }
                    self.status = status;
                }
                Event::KeySaved => {
                    self.settings.player_key_saved = true;
                    self.key.clear();
                    self.key_sent = false;
                    self.changing_key = false;
                    self.save();
                }
                Event::State(state) => self.report(state),
                Event::Queue(queue) => self.queue = queue,
                Event::Problem(text) => {
                    self.key_sent = false;
                    if self.status != Status::Ready && self.route.is_none() { self.hold(); self.now.playing = false; }
                    self.toast(text);
                }
                Event::Pid(_) => {}
            },
        }
    }
    fn report(&mut self, state: Playback) {
        // An idle player has nothing to say; keep showing where we left off.
        if state.track.is_none() {
            self.hold();
            self.now.playing = false;
            return;
        }
        let changed = self.now.track.as_ref().map(|t| &t.uri) != state.track.as_ref().map(|t| &t.uri);
        let volume = if self.volume_hold.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) { self.now.volume } else { state.volume };
        // A phone's volume is its own; here the music shouldn't start that loud.
        if self.route.is_none() && volume != self.settings.volume {
            self.settings.volume = volume;
            self.save();
        }
        self.now = Playback { volume, ..state };
        self.anchor = Instant::now();
        if changed { self.on_track(); }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1)) { self.back(); }
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra2)) { self.forward(); }
        let typing = ctx.egui_wants_keyboard_input();
        let (ctrl, alt, pressed) = ctx.input(|i| (i.modifiers.command, i.modifiers.alt, [Key::F, Key::ArrowLeft, Key::ArrowRight, Key::L, Key::M, Key::Q, Key::U, Key::Space, Key::Escape, Key::F11].map(|k| {
            // Held down, a key counts once.
            i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == k))
        })));
        // But the volume keeps going.
        let [up, down] = [Key::ArrowUp, Key::ArrowDown].map(|k| ctx.input(|i| i.key_pressed(k)));
        let [f, left, right, l, m, q, u, space, escape, f11] = pressed;
        if escape {
            if self.dialog.is_some() { self.dialog = None; } else if self.held.take().is_some() {} else if self.full { self.set_full(ctx, false); } else if !self.picked.1.is_empty() && !self.open { self.picked.1.clear(); } else if self.open { self.open = false; }
        }
        if f11 { self.set_full(ctx, !self.full); }
        if ctrl && f { self.open = false; self.focus_search = true; }
        if ctrl && q { self.quit(ctx); }
        if self.dialog.is_some() { return; }
        if typing { return; }
        if space { self.play_pause(); }
        if ctrl && right { self.cmd(Cmd::Next); }
        if ctrl && left { self.cmd(Cmd::Previous); }
        if ctrl && up { self.set_volume((self.now.volume + 5).min(100), true); }
        if ctrl && down { self.set_volume(self.now.volume.saturating_sub(5), true); }
        if ctrl && l { self.show_lyrics(); }
        if ctrl && u { self.queue_open = !self.queue_open; }
        if ctrl && m { self.set_mini(ctx, !self.mini || self.mini_leaving.is_some()); }
        if alt && left { self.back(); }
        if alt && right { self.forward(); }
    }
    fn show_lyrics(&mut self) {
        self.side = if self.open && self.side == Side::Lyrics { Side::None } else { Side::Lyrics };
        self.open = true;
        self.need_lyrics();
    }
    fn set_full(&mut self, ctx: &egui::Context, on: bool) {
        self.full = on;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Fullscreen(on));
    }
    pub fn sizes(&self) -> Sizes { self.settings.sizes }
    /// Notes a window's size, and saves it once the dragging is over.
    fn remember(&mut self, ctx: &egui::Context, sizes: Sizes) {
        if sizes != self.settings.sizes {
            self.settings.sizes = sizes;
            self.resized = Some(Instant::now());
        }
        let Some(at) = self.resized else { return };
        if at.elapsed() > Duration::from_millis(600) {
            self.resized = None;
            self.save();
        } else { ctx.request_repaint_after(Duration::from_millis(650)); }
    }
    /// Puts on the light or dark theme.
    fn dress(&mut self, ctx: &egui::Context) {
        let light = match self.settings.theme {
            Theme::System => crate::scheme::LIGHT.load(Ordering::Relaxed),
            theme => theme == Theme::Light,
        };
        if self.dressed == Some(light) { return; }
        self.dressed = Some(light);
        theme::LIGHT.store(light, Ordering::Relaxed);
        theme::style(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
        if self.mini { ctx.request_repaint_of(mini_id()); }
    }
    /// The mini player is a window of its own; the big one stays as it is.
    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        if !on {
            // It shrinks away first, and `end_mini` closes it.
            if self.mini && self.mini_leaving.is_none() { self.mini_leaving = Some(Instant::now()); }
            ctx.request_repaint_of(mini_id());
            ctx.request_repaint_after_for(Duration::from_millis(400), ViewportId::ROOT);
            return;
        }
        self.mini_leaving = None;
        if self.open {
            // From the big player: fold it up first, into the shape of the mini one.
            self.open = false;
            self.to_mini = true;
            self.mini_soon = true;
        } else if !self.mini { self.start_mini(ctx); }
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    fn start_mini(&mut self, ctx: &egui::Context) {
        self.mini_soon = false;
        if self.mini { return; }
        self.mini = true;
        self.mini_start = self.settings.sizes.sane().mini;
        self.mini_shown = 0.0;
        self.mini_frame_at = Instant::now();
        self.mini_up.store(true, Ordering::Relaxed);
        ctx.request_repaint_of(ViewportId::ROOT);
        self.need_lyrics();
    }
    fn end_mini(&mut self, ctx: &egui::Context) {
        self.mini = false;
        self.mini_leaving = None;
        self.mini_up.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    /// From the mini window back to the big player.
    fn unfold(&mut self, ctx: &egui::Context) {
        self.set_mini(ctx, false);
        self.to_mini = true;
        self.open = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        self.need_lyrics();
    }
    fn round(&self, ctx: &egui::Context) -> u8 {
        let flat = ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        if flat { 0 } else { 12 }
    }

    /// The bar we draw instead of the desktop's: drag to move, double-click to fill the screen.
    fn title_bar(&mut self, ui: &mut Ui, window: Rect, grows: bool, high: f32) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), high));
        let response = ui.interact(bar, ui.scope_id().with("title"), Sense::click_and_drag());
        if response.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        if response.double_clicked() && grows {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }
    fn window_buttons(&mut self, ui: &mut Ui, window: Rect) {
        let y = window.top() + 26.0;
        let x = window.right() - 26.0;
        let color = if self.open && !self.queue_open { white(0.72) } else { dim() };
        if self.icon_button(ui, "close", Icon::Close, pos2(x, y), 14.0, color, "Close").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
        if self.icon_button(ui, "max", Icon::Max, pos2(x - 32.0, y), 14.0, color, "Maximize").clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
        if self.icon_button(ui, "min", Icon::Min, pos2(x - 64.0, y), 14.0, color, "Minimize").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)); }
    }
    fn edges(&self, ui: &Ui, window: Rect) {
        use egui::ResizeDirection as D;
        if self.round(ui.ctx()) == 0 { return; }
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let near = |a: f32, b: f32| (a - b).abs() < 6.0;
        let (n, s, w, e) = (near(p.y, window.top()), near(p.y, window.bottom()), near(p.x, window.left()), near(p.x, window.right()));
        let (way, cursor) = match (n, s, w, e) {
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
        if ui.input(|i| i.pointer.primary_pressed()) { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(way)); }
    }

    fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        const LIST: f32 = 52.0;
        let x = area.left();
        self.logo(ui, pos2(x + 30.0, area.top() + 28.0), 26.0);
        line(ui, pos2(x + 52.0, area.top() + 28.0), Align2::LEFT_CENTER, 150.0, "Ghostly", heavy(19.0), fg());
        let mut y = area.top() + TOP + 8.0;
        let page = self.page().to_owned();
        for (icon, name, key) in [(Icon::Home, "Home", "home"), (Icon::Library, "Library", "library"), (Icon::Replay, "Replay", "replay:short_term"), (Icon::Settings, "Settings", "settings")] {
            let here = page == key || name == "Replay" && page.starts_with("replay:");
            let rect = Rect::from_min_size(pos2(x + 10.0, y), vec2(area.width() - 18.0, 38.0));
            let response = ui.interact(rect, Id::unique(("nav", key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
            let t = ui.ctx().animate_bool_with_time(response.id, here, 0.15);
            if here || response.hovered() { ui.painter().rect_filled(rect, 19.0, veil(0.06 + 0.09 * t)); }
            let color = if here { fg() } else { mild() };
            self.icons.paint(ui.painter(), icon, pos2(x + 31.0, rect.center().y), 18.0, color);
            line(ui, pos2(x + 53.0, rect.center().y), Align2::LEFT_CENTER, 140.0, name, semibold(14.5), color);
            if response.clicked() { self.go(key); }
            y += 40.0;
        }
        y += 14.0;
        line(ui, pos2(x + 22.0, y + 9.0), Align2::LEFT_CENTER, 160.0, "Playlists", bold(15.0), fg());
        if self.icon_button(ui, "new-playlist", Icon::Plus, pos2(area.right() - 26.0, y + 9.0), 15.0, dim(), "New playlist").clicked() { self.dialog = Some((Dialog::New(vec![]), String::new())); }
        y += 30.0;
        let list = Rect::from_min_max(pos2(x, y), area.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt("playlists"), |ui| {
            ui.set_clip_rect(list);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let liked = Card { uri: "liked".into(), name: "Liked Songs".into(), subtitle: self.pages.get("liked").map(|p| format!("{} songs", p.card.count)).unwrap_or_default(), ..Default::default() };
                let rows = self.playlists.len() + 1;
                let (all, _) = ui.allocate_exact_size(vec2(area.width(), rows as f32 * LIST), Sense::hover());
                let clip = ui.clip_rect();
                if let Some(hand) = self.hand(ui.ctx()) && clip.contains(hand) { scroll_near_edge(ui, clip, hand); }
                let first = ((clip.top() - all.top()) / LIST).max(0.0) as usize;
                let last = (((clip.bottom() - all.top()) / LIST).max(0.0) as usize + 1).min(rows);
                for i in first..last {
                    let card = if i == 0 { liked.clone() } else { self.playlists[i - 1].clone() };
                    let rect = Rect::from_min_size(pos2(all.left() + 10.0, all.top() + i as f32 * LIST), vec2(area.width() - 18.0, LIST - 2.0));
                    let response = ui.interact(rect, Id::unique(("list", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
                    let here = page == card.uri;
                    let taker = if i == 0 { Some(Onto::Liked) } else if self.mine(&card) { Some(Onto::Playlist(card.clone())) } else { None };
                    if let (Some(held), Some(hand), Some(onto)) = (&self.held, self.hand(ui.ctx()), taker) && held.key != card.uri && rect.intersect(clip).contains(hand) {
                        self.onto = Some(onto);
                        ui.painter().rect_filled(rect, 12.0, ACCENT.gamma_multiply(0.22));
                        ui.painter().rect_stroke(rect, 12.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
                    } else if here || response.hovered() { ui.painter().rect_filled(rect, 12.0, veil(if here { 0.13 } else { 0.06 })); }
                    let art = Rect::from_min_size(rect.min + vec2(6.0, 5.0), Vec2::splat(40.0));
                    if i == 0 {
                        ui.painter().rect_filled(art, 9.0, ACCENT);
                        self.icons.paint(ui.painter(), Icon::StarFilled, art.center(), 20.0, Color32::WHITE);
                    } else { self.cover(ui, art, &card.art.small, 9.0); }
                    let playing = self.now.context == card.uri || i == 0 && self.now.context.ends_with(":collection");
                    let width = rect.right() - art.right() - 20.0;
                    let two = !card.subtitle.is_empty();
                    line(ui, pos2(art.right() + 11.0, rect.center().y - if two { 8.0 } else { 0.0 }), Align2::LEFT_CENTER, width, &card.name, medium(14.0), if playing { ACCENT } else { fg() });
                    if two { line(ui, pos2(art.right() + 11.0, rect.center().y + 9.5), Align2::LEFT_CENTER, width, &card.subtitle, regular(12.0), dim()); }
                    if response.clicked() { self.go(&card.uri); }
                    if response.double_clicked() { self.play_all(&card.uri, false); }
                    response.context_menu(|ui| {
                        ui.set_min_width(150.0);
                        if ui.button("Play").clicked() { self.play_all(&card.uri, false); ui.close(); }
                        if ui.button("Shuffle").clicked() { self.play_all(&card.uri, true); ui.close(); }
                        if i > 0 { self.playlist_menu(ui, &card); }
                    });
                }
            });
        });
    }
    fn playlist_menu(&mut self, ui: &mut Ui, card: &Card) {
        let mine = self.mine(card);
        if mine && ui.button("Rename").clicked() { self.dialog = Some((Dialog::Rename(card.clone()), card.name.clone())); ui.close(); }
        if ui.button(if mine { "Delete" } else { "Remove from library" }).clicked() { self.dialog = Some((Dialog::Drop(card.clone()), String::new())); ui.close(); }
    }
    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some((dialog, mut text)) = self.dialog.take() else { return };
        let (title, button) = match &dialog {
            Dialog::New(_) => ("New playlist".to_owned(), "Create"),
            Dialog::Rename(_) => ("Rename playlist".to_owned(), "Save"),
            Dialog::Drop(card) => if self.mine(card) { (format!("Delete {}?", card.name), "Delete") } else { (format!("Remove {}?", card.name), "Remove") },
        };
        let mut open = true;
        let modal = egui::Modal::new(Id::unique("dialog")).frame(egui::Frame::new().fill(card_fill()).corner_radius(20).stroke(Stroke::new(1.0, border()))).show(ctx, |ui| {
            let typed = !matches!(dialog, Dialog::Drop(_));
            let (card, _) = ui.allocate_exact_size(vec2(400.0, 176.0), Sense::hover());
            line(ui, card.min + vec2(24.0, 36.0), Align2::LEFT_CENTER, 352.0, &title, bold(19.0), fg());
            let mut done = false;
            if typed {
                let field = self.field(ui, Rect::from_min_size(card.min + vec2(24.0, 62.0), vec2(352.0, 44.0)), &mut text, "Name", false);
                done = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !done { field.request_focus(); }
            } else {
                let mine = matches!(&dialog, Dialog::Drop(card) if self.mine(card));
                let galley = ui.painter().layout(if mine { "Spotify keeps deleted playlists for 90 days. You can bring one back on spotify.com under Recover playlists." } else { "It leaves your library. You can add it again in Spotify." }.into(), regular(13.5), mild(), 352.0);
                ui.painter().galley(card.min + vec2(24.0, 60.0), galley, fg());
            }
            let y = card.bottom() - 60.0;
            if self.pill(ui, "cancel", Rect::from_min_size(pos2(card.left() + 24.0, y), vec2(170.0, 40.0)), None, "Cancel", false).clicked() { open = false; }
            done |= self.pill(ui, "confirm", Rect::from_min_size(pos2(card.right() - 194.0, y), vec2(170.0, 40.0)), None, button, true).clicked();
            let name = text.trim().to_owned();
            if done && (!typed || !name.is_empty()) {
                open = false;
                match &dialog {
                    Dialog::New(uris) => self.ask(Ask::NewPlaylist { name, uris: uris.clone() }),
                    Dialog::Rename(card) => self.ask(Ask::RenamePlaylist { uri: card.uri.clone(), name }),
                    Dialog::Drop(card) => {
                        self.playlists.retain(|p| p.uri != card.uri);
                        if self.page() == card.uri { self.go("home"); }
                        self.ask(Ask::DropPlaylist(card.uri.clone()));
                    }
                }
            }
        });
        if open && !modal.should_close() { self.dialog = Some((dialog, text)); }
    }

    fn toasts(&mut self, ui: &Ui, window: Rect) {
        self.toasts.retain(|(_, at)| at.elapsed() < Duration::from_millis(3400));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts")));
        let mut y = window.bottom() - BAR - 18.0;
        for (text, at) in self.toasts.iter().rev() {
            let age = at.elapsed().as_secs_f32();
            let t = ease(age / 0.2) * (1.0 - ease((age - 3.1) / 0.3));
            let galley = painter.layout(text.clone(), medium(13.5), veil(t), window.width() - 80.0);
            let rect = Rect::from_center_size(pos2(window.center().x, y - galley.size().y / 2.0 + (1.0 - t) * 8.0), galley.size() + vec2(28.0, 18.0));
            painter.rect(rect, rect.height() / 2.0, fade(card_high(), t), Stroke::new(1.0, veil(0.08 * t)), StrokeKind::Inside);
            painter.galley(rect.min + vec2(14.0, 9.0), galley, fg());
            y -= rect.height() + 8.0;
        }
        if !self.toasts.is_empty() { ui.ctx().request_repaint_after(Duration::from_millis(16)); }
    }
}

impl App {
    /// Keeps the visualizer moving, and otherwise draws only as often as the clock needs.
    fn animate(&mut self, ctx: &egui::Context, pace: Pace) {
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        let on = self.settings.visualizer != Visualizer::Off;
        if let Some(core) = &self.core { core.tap.look(on && self.now.playing); }
        // A mini window nobody can see isn't redrawn, so it can't finish leaving by itself.
        if self.mini_leaving.is_some_and(|at| at.elapsed() > Duration::from_millis(350)) { self.end_mini(ctx); }
        let playing = self.now.playing;
        if on && let Some(core) = &self.core {
            let moving = self.analyzer.step(&core.tap, playing, dt);
            if playing || moving {
                match pace { Pace::Full => ctx.request_repaint(), Pace::Half => ctx.request_repaint_after(Duration::from_millis(33)) }
            }
        }
        if playing { ctx.request_repaint_after(Duration::from_millis(250)); }
        self.update_backdrop(ctx);
    }
    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // The mini window belongs to this one, so with it open "close" tucks this one away.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.mini && self.stays() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        self.keys(&ctx);
        self.dress(&ctx);
        self.animate(&ctx, if self.open { Pace::Full } else { Pace::Half });
        let window = ui.max_rect();
        let round = self.round(&ctx);
        let (max, full) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        if !full { self.remember(&ctx, Sizes { main: if max { self.settings.sizes.main } else { window.size().into() }, maximized: max, ..self.settings.sizes }); }
        ui.painter().rect_filled(window, round, bg());
        if self.account.is_none() && (self.signed_out || self.settings.client_id.is_empty()) {
            self.title_bar(ui, window, true, TOP);
            self.window_buttons(ui, window);
            self.sign_in(ui, window);
        } else {
            let above = Rect::from_min_max(window.min, window.max - vec2(0.0, BAR));
            let panel = ctx.animate_bool_with_time_and_easing(Id::unique("panel"), self.queue_open, 0.18, ease) * PANEL;
            let view = Rect::from_min_max(above.min, above.max - vec2(panel, 0.0));
            let t = ctx.animate_bool_with_time_and_easing(Id::unique("open"), self.open, 0.42, glide);
            let t = self.morph.unwrap_or(t);
            if t < 1.0 {
                self.title_bar(ui, window, true, TOP);
                self.sidebar(ui, Rect::from_min_size(window.min, vec2(SIDEBAR, above.height())));
                let content = Rect::from_min_max(pos2(window.left() + SIDEBAR, window.top()), view.max);
                self.show_page(ui, content);
                self.player_setup(ui, content);
            }
            // The queue grows down over the bar as the big player opens.
            if t < 1.0 { self.player_bar(ui, Rect::from_min_max(pos2(window.left(), above.bottom()), window.max)); }
            if panel > 0.0 { self.queue_panel(ui, Rect::from_min_max(pos2(above.right() - panel, above.top()), pos2(window.right(), egui::lerp(above.bottom()..=window.bottom(), t)))); }
            if t < 1.0 || panel > 0.0 { self.window_buttons(ui, window); }
            if self.mini_soon && t < 0.1 { self.start_mini(&ctx); }
            // Once it's all the way open or shut, where it came from no longer matters.
            if t == 0.0 && !self.open && !self.mini_soon || t == 1.0 && self.open { self.to_mini = false; }
            if t > 0.0 {
                let view = Rect::from_min_max(window.min, window.max - vec2(panel, 0.0));
                let from = if self.to_mini { Rect::from_center_size(view.center(), Vec2::from(self.settings.sizes.sane().mini).min(view.size())) } else { player::bar_of(Rect::from_min_max(pos2(window.left(), above.bottom()), window.max)) };
                // On its way down it's only a picture, so what is under it can be pressed already.
                egui::Area::new(Id::unique("player")).order(egui::Order::Middle).interactable(self.open).fixed_pos(view.min).constrain(false).movable(false).show(&ctx, |ui| {
                    let _cover = on_cover(true);
                    ui.set_clip_rect(view);
                    ui.allocate_rect(view, if self.open { Sense::click_and_drag() } else { Sense::hover() });
                    if self.open { self.title_bar(ui, view, true, TOP); } else { ui.disable(); }
                    self.now_playing(ui, view, from, t);
                    ui.set_clip_rect(view);
                    if self.open && panel == 0.0 { self.window_buttons(ui, window); }
                });
            }
        }
        self.carry(&ctx);
        self.show_dialog(&ctx);
        if round > 0 { ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("frame"))).rect_stroke(window, round, Stroke::new(1.0, veil(0.09)), StrokeKind::Inside); }
        self.toasts(ui, window);
        self.edges(ui, window);
    }
    fn mini_frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.set_mini(&ctx, false);
        }
        self.hear(&ctx);
        self.covers.update(&ctx);
        self.keys(&ctx);
        self.dress(&ctx);
        self.animate(&ctx, Pace::Full);
        let _cover = on_cover(true);
        let window = ui.max_rect();
        if self.mini_leaving.is_none() && self.mini_shown == 1.0 { self.remember(&ctx, Sizes { mini: window.size().into(), ..self.settings.sizes }); }
        let dt = self.mini_frame_at.elapsed().as_secs_f32().min(0.05);
        self.mini_frame_at = Instant::now();
        let leaving = self.mini_leaving.is_some();
        self.mini_shown = (self.mini_shown + if leaving { -dt / 0.18 } else { dt / 0.26 }).clamp(0.0, 1.0);
        if self.mini_shown > 0.0 && self.mini_shown < 1.0 { ctx.request_repaint(); }
        if leaving && self.mini_shown == 0.0 { return self.end_mini(&ctx); }
        let shape = Shape::of(window.size());
        // The small ones can be moved by any empty spot.
        self.title_bar(ui, window, false, if shape == Shape::Full { TOP } else { window.height() });
        let t = ease(self.mini_shown);
        ui.set_opacity(t);
        self.mini_player(ui, Rect::from_center_size(window.center(), window.size() * egui::lerp(0.88..=1.0, t)), shape);
        self.edges(ui, window);
    }
}

pub fn mini_id() -> ViewportId {
    ViewportId::from_hash_of("mini")
}
/// What eframe runs: the app, shared between its two windows.
pub struct Windows(pub Arc<Mutex<App>>);
impl Windows {
    pub fn new(app: App) -> Self {
        Self(Arc::new(Mutex::new(app)))
    }
    pub fn app(&self) -> std::sync::MutexGuard<'_, App> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl eframe::App for Windows {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut app = self.app();
        app.hear(ctx);
        app.covers.update(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.app().frame(ui);
        if self.app().mini {
            let app = self.0.clone();
            let start = self.app().mini_start;
            let builder = ViewportBuilder::default().with_app_id("dev.ghostmikz.Ghostly").with_title("Ghostly mini player")
                .with_inner_size(start).with_min_inner_size(Sizes::LEAST_MINI).with_decorations(false).with_transparent(true);
            ui.ctx().show_viewport_deferred(mini_id(), builder, move |ui, _| app.lock().unwrap_or_else(|e| e.into_inner()).mini_frame(ui));
        }
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}
/// Songs picked up from a page: their places there, and the songs themselves.
struct Held {
    key: String,
    at: Vec<usize>,
    tracks: Vec<Track>,
    /// Holds the hand in one spot, for screenshots.
    still: Option<Pos2>,
}
enum Onto {
    Playlist(Card),
    Liked,
    /// In front of this row.
    Place(usize),
}
/// Lets a list slide along while something is held at its edge.
fn scroll_near_edge(ui: &mut Ui, clip: Rect, hand: Pos2) {
    const EDGE: f32 = 56.0;
    let push = ((clip.top() + EDGE - hand.y) / EDGE).clamp(0.0, 1.0) - ((hand.y - clip.bottom() + EDGE) / EDGE).clamp(0.0, 1.0);
    if push != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        ui.scroll_with_delta_animation(vec2(0.0, push * 900.0 * dt), egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}
/// Waits in the tray after the window closed. True means: open it again.
pub fn rest(app: &Arc<Mutex<App>>) -> bool {
    let lock = || app.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut app = lock();
        app.raised = false;
        app.mini = false;
        app.mini_up.store(false, Ordering::Relaxed);
        if app.resized.take().is_some() { app.save(); }
        if app.quitting || !app.stays() { return false; }
        if let Some(core) = &app.core { core.tap.look(false); }
    }
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let mut app = lock();
        // A context of its own: the old window's is gone.
        app.hear(&egui::Context::default());
        if app.quitting { return false; }
        if std::mem::take(&mut app.raised) { return true; }
    }
}

#[cfg(debug_assertions)]
impl App {
    pub fn frame_age(&self) -> f32 { self.last_frame.elapsed().as_secs_f32() }
    pub fn mini_open(&self) -> bool { self.mini }
    pub fn demo_mini(&mut self, ctx: &egui::Context, on: bool) { self.set_mini(ctx, on); }
    pub fn demo_theme(&mut self, light: bool) { self.settings.theme = if light { Theme::Light } else { Theme::Dark }; }
    pub fn demo_account(&mut self, account: Account) {
        self.account = Some(account);
        self.status = Status::Ready;
        self.demo_mode = true;
    }
    pub fn demo(&mut self, scene: &str, ctx: &egui::Context, words: Lyrics, playlists: Vec<Card>, tracks: Vec<Track>, pages: Vec<(String, Content)>) {
        self.playlists = playlists;
        self.queue = tracks[1..30].to_vec();
        self.liked.insert(tracks[2].uri.clone(), true);
        self.now = Playback { track: Some(tracks[0].clone()), playing: scene != "playlist", active: true, position_ms: 23_000, volume: 64, shuffle: true, repeat: Repeat::Context, context: "spotify:playlist:0".into() };
        self.anchor = Instant::now();
        self.lyrics = Some((tracks[0].uri.clone(), Some(Ok(Some(words)))));
        self.lyrics_touched = None;
        self.status = Status::Ready;
        self.open = false;
        self.queue_open = false;
        self.dialog = None;
        self.morph = None;
        self.held = None;
        self.arm = 0.12;
        self.signed_out = false;
        self.setup_hidden = false;
        self.query.clear();
        self.account.get_or_insert(Account { id: "g".into(), name: "ghostmikz".into(), premium: true });
        self.settings.visualizer = Visualizer::Bars;
        self.settings.look = Look::Cover;
        for (key, content) in pages { self.go(&key); self.pages.insert(key, content); }
        match scene {
            "search" => { self.trail.push("search".into()); self.query = "rain".into(); self.picked = ("search:rain".into(), [3].into()); }
            "settings" => self.go("settings"),
            "player" => { self.open = true; self.side = Side::None; }
            "lyrics" => { self.open = true; self.side = Side::Lyrics; }
            "queue" => { self.go("spotify:playlist:0"); self.queue_open = true; self.own = tracks[4..7].to_vec(); }
            "lyricsqueue" => { self.open = true; self.side = Side::Lyrics; self.queue_open = true; }
            "vinyl" | "vinylwords" | "poster" | "posterwords" => {
                self.open = true;
                self.settings.look = if scene.starts_with("vinyl") { Look::Vinyl } else { Look::Poster };
                self.side = if scene.ends_with("words") { Side::Lyrics } else { Side::None };
            }
            "select" => { self.go("spotify:playlist:0"); self.picked = ("spotify:playlist:0".into(), [1, 2, 4].into()); self.sort = Some((Sort::Title, true)); }
            "drag" | "dragto" => {
                self.go("spotify:playlist:0");
                self.picked = ("spotify:playlist:0".into(), [1, 2, 4].into());
                let still = Some(if scene == "drag" { pos2(620.0, 560.0) } else { pos2(120.0, 460.0) });
                self.held = Some(Held { key: "spotify:playlist:0".into(), at: vec![1, 2, 4], tracks: [1, 2, 4].map(|i| tracks[i].clone()).to_vec(), still });
            }
            "dialog" => { self.go("home"); self.dialog = Some((Dialog::New(vec![]), "Winter nights".into())); }
            "failed" => { self.go("home"); self.status = Status::Failed("The player keeps stopping.".into()); }
            "barhover" => self.mini_hover = true,
            s if s.starts_with("morph") => {
                // Halfway through the way between the bar or the mini window and the big player.
                self.settings.look = if s.contains("vinyl") { Look::Vinyl } else { Look::Cover };
                self.side = Side::None;
                self.to_mini = s.contains("mini");
                self.morph = Some(s.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(5) as f32 / 10.0);
            }
            s if s.starts_with("soft") => {
                self.open = true;
                self.side = Side::None;
                self.settings.look = Look::Cover;
                self.settings.visualizer = if s.contains("wave") { Visualizer::Wave } else { Visualizer::Bars };
                self.settings.visualizer_blur = s.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(4);
            }
            s if s.starts_with("glow") && s != "glow" => {
                self.open = true;
                self.side = Side::None;
                self.settings.look = Look::Cover;
                self.settings.visualizer = Visualizer::Glow;
                self.settings.visualizer_blur = s[4..].parse().unwrap_or(4);
            }
            "wave" | "glow" => { self.open = true; self.side = Side::None; self.settings.visualizer = if scene == "wave" { Visualizer::Wave } else { Visualizer::Glow }; }
            s if s.starts_with("mini") || s == "hidden" => {
                self.settings.look = if scene.contains("vinyl") { Look::Vinyl } else if scene.contains("poster") { Look::Poster } else { Look::Cover };
                self.mini_hover = scene.ends_with("hover");
                self.settings.sizes.mini = if scene.contains("small") { [220.0, 220.0] } else if scene.contains("strip") { [340.0, 80.0] } else { [340.0, 452.0] };
                if !self.mini { self.start_mini(ctx); }
            }
            "setup" => { self.go("home"); self.status = Status::NeedsKey; }
            "signin" => { self.signed_out = true; self.account = None; }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window without a screen, moved through by hand.
    struct Bench { ctx: egui::Context, app: App, time: f64, root: std::path::PathBuf }
    impl Bench {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("ghostly-ui-{:016x}", rand::random::<u64>()));
            let ctx = egui::Context::default();
            let dirs = Dirs { config: root.join("config"), state: root.join("state"), cache: root.join("cache") };
            let mut app = App::new(&ctx, dirs, Settings::default(), false).unwrap();
            app.account = Some(Account { id: "me".into(), name: "me".into(), premium: true });
            app.status = Status::Ready;
            let list = |n: usize, by: &str| Card { uri: format!("spotify:playlist:{n}"), name: format!("List {n}"), subtitle: by.into(), version: "v1".into(), count: 40, ..Default::default() };
            app.playlists = vec![list(0, "me"), list(1, "me"), list(2, "somebody")];
            let tracks = (0..40).map(|n| Track { uri: format!("spotify:track:{n}"), name: format!("Song {n}"), duration_ms: 1000, ..Default::default() }).collect();
            app.go("spotify:playlist:0");
            app.pages.insert("spotify:playlist:0".into(), Content { card: list(0, "me"), tracks, done: true, ..Default::default() });
            let mut bench = Self { ctx, app, time: 0.0, root };
            bench.settle();
            bench
        }
        fn step(&mut self, events: Vec<egui::Event>) {
            self.time += 0.05;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))), time: Some(self.time), events, focused: true, ..Default::default() };
            let app = &mut self.app;
            self.ctx.clone().run_ui(input, |ui| app.frame(ui)).textures_delta.clear();
        }
        /// Waits for a new page to slide in, which goes by the real clock.
        fn settle(&mut self) {
            self.step(vec![]);
            std::thread::sleep(Duration::from_millis(500));
            for _ in 0..2 { self.step(vec![]); }
        }
        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.step(vec![egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.step(vec![egui::Event::PointerMoved(from)]);
            self.button(from, true);
            for part in 1..=6 { self.step(vec![egui::Event::PointerMoved(from.lerp(to, part as f32 / 6.0))]); }
            self.button(to, false);
            self.step(vec![]);
        }
        fn asked(&self) -> Vec<Ask> { self.app.asked.take().into_iter().filter(|a| !matches!(a, Ask::Settings(_))).collect() }
        fn songs(&self) -> Vec<&str> { self.app.pages["spotify:playlist:0"].tracks.iter().take(6).map(|t| t.name.trim_start_matches("Song ")).collect() }
    }
    impl Drop for Bench {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); }
    }
    /// The middle of a song's row, and of a list in the sidebar.
    fn row(n: usize) -> Pos2 { pos2(560.0, 346.0 + 52.0 * n as f32) }
    fn list(n: usize) -> Pos2 { pos2(120.0, 278.0 + 50.0 * n as f32) }

    #[test]
    fn songs_can_be_dragged_within_a_list_and_onto_others() {
        let mut bench = Bench::new();
        bench.asked();
        // Song 0 to between 2 and 3.
        bench.drag(row(0), row(3) - vec2(0.0, 20.0));
        assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
        assert!(matches!(&bench.asked()[..], [Ask::MoveInPlaylist { version, moves, .. }] if version == "v1" && moves[..] == [(0, 1, 3)]));
        // Until Spotify has answered, places can't be trusted, so nothing moves.
        bench.drag(row(0), row(3));
        assert!(bench.asked().is_empty());
        assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
        bench.app.moving = false;
        // Onto another list of one's own, Liked Songs, somebody else's list, and the list it's from.
        bench.drag(row(1), list(2));
        assert!(matches!(&bench.asked()[..], [Ask::AddToPlaylist { playlist, uris }] if playlist.uri == "spotify:playlist:1" && uris[..] == ["spotify:track:2"]));
        bench.drag(row(1), list(0));
        assert!(matches!(&bench.asked()[..], [Ask::Like(uris, true)] if uris[..] == ["spotify:track:2"]));
        bench.drag(row(1), list(3));
        bench.drag(row(1), list(1));
        assert!(bench.asked().is_empty() && bench.app.held.is_none());
        // Sorted by name there are no places to move to.
        bench.app.sort = Some((Sort::Title, true));
        bench.drag(row(0), row(3));
        assert!(bench.asked().is_empty());
        // And a double click still plays.
        bench.app.sort = None;
        for _ in 0..2 { bench.button(row(2), true); bench.button(row(2), false); }
        assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
    }
    #[test]
    fn the_bars_on_the_playing_song_move_until_it_is_paused() {
        let mut bench = Bench::new();
        bench.app.settings.visualizer = Visualizer::Off;
        bench.app.now.track = Some(Track { uri: "spotify:track:1".into(), duration_ms: 200_000, ..Default::default() });
        // The heights of everything drawn in the accent colour where the song's number goes.
        let bars = |bench: &mut Bench| {
            bench.time += 0.05;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))), time: Some(bench.time), ..Default::default() };
            let app = &mut bench.app;
            let mut out = bench.ctx.clone().run_ui(input, |ui| app.frame(ui));
            out.textures_delta.clear();
            out.shapes.iter().filter_map(|s| match &s.shape { egui::Shape::Rect(r) if r.fill == ACCENT && r.rect.width() < 3.0 => Some(r.rect.height()), _ => None }).collect::<Vec<_>>()
        };
        bench.app.now.playing = true;
        for _ in 0..10 { bars(&mut bench); }
        let (one, two) = (bars(&mut bench), bars(&mut bench));
        assert!(one.len() == 5 && one != two, "{one:?} {two:?}");
        bench.app.now.playing = false;
        for _ in 0..10 { bars(&mut bench); }
        assert!(bars(&mut bench).iter().all(|tall| (tall - 2.2).abs() < 0.01));
    }
    #[test]
    fn the_big_player_opened_from_the_mini_one_closes_like_any_other() {
        for from_mini in [false, true] {
            let mut bench = Bench::new();
            bench.app.now.track = Some(Track { uri: "spotify:track:1".into(), duration_ms: 200_000, ..Default::default() });
            let ctx = bench.ctx.clone();
            if from_mini { bench.app.start_mini(&ctx); bench.step(vec![]); bench.app.unfold(&ctx); } else { bench.app.open = true; }
            // The square button works while the player opens, when it's open, and while it closes.
            let press = |bench: &mut Bench| {
                let pos = pos2(1200.0 - 58.0, 26.0);
                let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                let mut sent = vec![];
                for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
                    bench.time += 0.05;
                    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))), time: Some(bench.time), events, focused: true, ..Default::default() };
                    let app = &mut bench.app;
                    let mut out = bench.ctx.clone().run_ui(input, |ui| app.frame(ui));
                    out.textures_delta.clear();
                    sent.extend(out.viewport_output.into_values().flat_map(|v| v.commands).filter(|c| !matches!(c, ViewportCommand::Minimized(false) | ViewportCommand::Focus)));
                }
                sent
            };
            let grow = [ViewportCommand::Maximized(true)];
            for _ in 0..2 { bench.step(vec![]); }
            assert_eq!(press(&mut bench), grow, "opening, from mini: {from_mini}");
            for _ in 0..20 { bench.step(vec![]); }
            assert!(bench.app.open && !bench.app.to_mini);
            assert_eq!(press(&mut bench), grow, "open, from mini: {from_mini}");
            for _ in 0..20 { bench.step(vec![]); }
            bench.step(vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
            assert!(!bench.app.open && !bench.app.to_mini);
            assert_eq!(press(&mut bench), grow, "closing, from mini: {from_mini}");
        }
    }
    #[test]
    fn an_album_can_be_saved_and_let_go_again() {
        let mut bench = Bench::new();
        bench.app.go("spotify:album:a");
        let card = Card { uri: "spotify:album:a".into(), name: "A".into(), count: 1, ..Default::default() };
        let track = Track { uri: "spotify:track:1".into(), ..Default::default() };
        bench.app.pages.insert(card.uri.clone(), Content { card, tracks: vec![track], done: true, ..Default::default() });
        assert!(bench.asked().iter().any(|a| matches!(a, Ask::CheckLiked(uri) if uri == "spotify:album:a")));
        bench.settle();
        for on in [true, false] {
            bench.step(vec![egui::Event::PointerMoved(pos2(785.0, 240.0))]);
            bench.button(pos2(785.0, 240.0), true);
            bench.button(pos2(785.0, 240.0), false);
            let asked = bench.asked();
            assert!(matches!(&asked[..], [Ask::Like(uris, now)] if uris[..] == ["spotify:album:a"] && *now == on), "{on} {asked:?}");
            assert_eq!(bench.app.saved("spotify:album:a"), Some(on));
        }
        assert_eq!((bench.app.saved("spotify:playlist:0"), bench.app.saved("spotify:playlist:2"), bench.app.saved("spotify:playlist:9")), (None, Some(true), Some(false)));
    }
    #[test]
    fn a_held_key_presses_once() {
        let mut bench = Bench::new();
        bench.app.now = Playback { track: Some(Track { uri: "spotify:track:1".into(), duration_ms: 200_000, ..Default::default() }), playing: true, ..Default::default() };
        bench.asked();
        let key = |key, repeat, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat, modifiers };
        let ctrl = egui::Modifiers::COMMAND;
        for i in 0..6 { bench.step(vec![key(Key::Space, i > 0, Default::default())]); }
        assert!(matches!(&bench.asked()[..], [Ask::Player(Cmd::Pause)]));
        for i in 0..6 {
            bench.step(vec![egui::Event::ModifiersChanged(ctrl), key(Key::ArrowRight, i > 0, ctrl)]);
        }
        assert_eq!(bench.asked().iter().filter(|a| matches!(a, Ask::Player(Cmd::Next))).count(), 1);
    }
    #[test]
    fn the_phones_volume_isnt_kept_for_this_computer() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let state = |volume| News::Player(Event::State(Playback { track: Some(Track { uri: "spotify:track:1".into(), ..Default::default() }), playing: true, active: true, volume, ..Default::default() }));
        bench.app.take_in(&ctx, state(35));
        assert_eq!(bench.app.settings.volume, 35);
        bench.app.take_in(&ctx, News::Route(Some(Device { id: "p".into(), name: "Phone".into(), ..Default::default() })));
        bench.app.take_in(&ctx, state(100));
        assert_eq!((bench.app.now.volume, bench.app.settings.volume), (100, 35));
        bench.app.set_volume(90, true);
        assert_eq!((bench.app.now.volume, bench.app.settings.volume), (90, 35));
    }
    #[test]
    fn falling_asleep_doesnt_leave_the_volume_down() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let state = |volume| News::Player(Event::State(Playback { track: Some(Track { uri: "spotify:track:1".into(), ..Default::default() }), playing: true, active: true, volume, ..Default::default() }));
        bench.app.take_in(&ctx, state(60));
        bench.app.take_in(&ctx, News::Slept);
        std::thread::sleep(Duration::from_millis(1100));
        for volume in [40, 20, 6] { bench.app.take_in(&ctx, state(volume)); }
        assert_eq!(bench.app.settings.volume, 60);
    }
    #[test]
    fn chosen_songs_stay_the_same_songs_when_the_list_changes() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.step(vec![egui::Event::PointerMoved(row(2))]);
        bench.button(row(2), true);
        bench.button(row(2), false);
        assert_eq!(bench.app.picked.1, [2].into());
        let mut page = bench.app.pages["spotify:playlist:0"].clone();
        page.tracks.insert(0, Track { uri: "spotify:track:new".into(), ..Default::default() });
        bench.app.take_in(&ctx, News::Page("spotify:playlist:0".into(), page));
        bench.asked();
        bench.step(vec![egui::Event::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        assert!(!bench.asked().iter().any(|a| matches!(a, Ask::RemoveFromPlaylist { uris, .. } if uris[..] != ["spotify:track:2"])));
    }
    #[test]
    fn play_on_a_page_answers_at_once_and_only_names_a_song_it_knows() {
        for shuffle in [false, true] {
            let mut bench = Bench::new();
            bench.app.now.shuffle = shuffle;
            let play = pos2(236.0 + 30.0 + 208.0 + 30.0 + 50.0, 242.0);
            bench.step(vec![egui::Event::PointerMoved(play)]);
            bench.button(play, true);
            bench.button(play, false);
            assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
            assert_eq!(bench.app.now.track.as_ref().map(|t| t.name.as_str()), (!shuffle).then_some("Song 0"));
        }
    }
    #[test]
    fn the_count_follows_songs_taken_off_liked_songs() {
        let mut bench = Bench::new();
        let page = Content { card: Card { uri: "liked".into(), name: "Liked Songs".into(), count: 40, ..Default::default() }, ..bench.app.pages["spotify:playlist:0"].clone() };
        bench.app.go("liked");
        bench.app.pages.insert("liked".into(), page);
        bench.settle();
        bench.app.picked = ("liked".into(), [1, 3].into());
        bench.step(vec![egui::Event::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        let page = &bench.app.pages["liked"];
        assert_eq!((page.tracks.len(), page.card.count), (38, 38));
    }
    #[test]
    fn while_the_phone_plays_the_list_from_here_isnt_shown() {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.take_in(&ctx, News::Player(Event::Queue(vec![Track::default()])));
        bench.app.take_in(&ctx, News::Route(Some(Device::default())));
        assert!(bench.app.queue.is_empty());
    }
    /// Presses anything anywhere, in windows of any size, with news coming in between.
    /// More of it: GHOSTLY_MONKEY=20000 cargo test monkey
    #[test]
    fn a_monkey_at_the_window_breaks_nothing() {
        use rand::{Rng, SeedableRng, seq::IndexedRandom};
        let steps: usize = std::env::var("GHOSTLY_MONKEY").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
        let seed: u64 = std::env::var("GHOSTLY_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        println!("seed {seed}");
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
        let mut bench = Bench::new();
        let small = egui::Context::default();
        theme::install(&small);
        let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
        let named = |kind: &str, n: usize| Card { uri: format!("spotify:{kind}:{n}"), name: format!("{kind} {n}"), subtitle: "me".into(), count: 3, ..Default::default() };
        let keys = [Key::Space, Key::Escape, Key::F11, Key::Enter, Key::Delete, Key::Tab, Key::A, Key::F, Key::L, Key::M, Key::U, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Backspace];
        let pages = ["home", "library", "liked", "settings", "search", "replay:here", "replay:short_term", "spotify:playlist:0", "spotify:playlist:2", "spotify:album:1", "spotify:artist:1"];
        let mut size = vec2(1200.0, 770.0);
        let mut pos;
        for _ in 0..steps {
            let mut events = vec![];
            let modifiers = [egui::Modifiers::NONE, egui::Modifiers::NONE, egui::Modifiers::COMMAND, egui::Modifiers::SHIFT, egui::Modifiers::ALT].choose(&mut rng).copied().unwrap();
            events.push(egui::Event::ModifiersChanged(modifiers));
            match rng.random_range(0..12) {
                0..=6 => {
                    pos = pos2(rng.random_range(0.0..size.x), rng.random_range(0.0..size.y));
                    events.push(egui::Event::PointerMoved(pos));
                    let button = if rng.random_ratio(1, 5) { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                    events.push(egui::Event::PointerButton { pos, button, pressed: rng.random_bool(0.6), modifiers });
                    if rng.random_bool(0.5) { events.push(egui::Event::PointerButton { pos, button, pressed: false, modifiers }); }
                }
                7 => events.push(egui::Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, rng.random_range(-600.0..600.0)), modifiers, phase: egui::TouchPhase::Move }),
                8 | 9 => {
                    let key = *keys.choose(&mut rng).unwrap();
                    for pressed in [true, false] { events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }); }
                }
                10 => events.push(egui::Event::Text("ab c".into())),
                _ => events.push(egui::Event::PointerGone),
            }
            let ctx = bench.ctx.clone();
            let count = rng.random_range(0..30);
            let some = songs.iter().skip(rng.random_range(0..10)).take(count).cloned().collect::<Vec<_>>();
            let news = match rng.random_range(0..40) {
                0 => { size = vec2(rng.random_range(780.0..1900.0), rng.random_range(560.0..1100.0)); None }
                1 | 2 => { bench.app.go(pages.choose(&mut rng).unwrap()); None }
                3 | 4 => {
                    let key = bench.app.page().to_owned();
                    let key = if key == "search" { format!("search:{}", bench.app.query.trim()) } else { key };
                    let shelves = if rng.random_bool(0.6) { vec![("Your Artists".into(), (0..7).map(|n| named("artist", n)).collect()), ("Recently Played".into(), (0..count).map(|n| named("album", n)).collect())] } else { vec![] };
                    let error = rng.random_ratio(1, 9).then(|| "No".to_owned());
                    let card = Card { uri: key.clone(), name: if matches!(kind(&key), "playlist" | "album" | "artist") { "A name".into() } else { String::new() }, count: some.len() as u32, version: "v".into(), ..Default::default() };
                    Some(News::Page(key, Content { card, tracks: some, shelves, done: rng.random_bool(0.8), error, plays: 3 }))
                }
                5 => Some(News::Queue(some)),
                6 => Some(News::Player(Event::Queue(some))),
                7 | 8 => Some(News::Player(Event::State(Playback { track: some.first().cloned(), playing: rng.random(), active: true, position_ms: rng.random_range(0..2000), volume: rng.random_range(0..=100), ..Default::default() }))),
                9 => Some(News::Route(rng.random_bool(0.5).then(|| Device { id: "p".into(), name: "Phone".into(), ..Default::default() }))),
                10 => Some(News::Devices(vec![Device { name: "Phone".into(), ..Default::default() }])),
                11 => Some(News::Player(Event::Status([Status::Ready, Status::NeedsKey, Status::Pairing("x".into()), Status::Failed("why".into()), Status::Downloading(0.4)].choose(&mut rng).cloned().unwrap()))),
                12 => Some(News::Slept),
                13 => bench.app.lyrics.as_ref().map(|(uri, _)| News::Lyrics(uri.clone(), Ok(Some(Lyrics { lines: (0..count as u64).map(|n| (n * 90, format!("line {n}"))).collect(), synced: true, instrumental: false })))),
                14 => Some(News::DidntPlay),
                15 if rng.random_ratio(1, 4) => Some(News::SignedOut),
                16..=18 => Some(News::Account(Account { id: "me".into(), name: "me".into(), premium: true })),
                19 => Some(News::Playlists((0..count % 5).map(|n| named("playlist", n)).collect())),
                20 => { bench.app.settings.look = *Look::ALL.choose(&mut rng).unwrap(); bench.app.settings.visualizer = *Visualizer::ALL.choose(&mut rng).unwrap(); bench.app.pretend_levels(); None }
                _ => None,
            };
            if let Some(news) = news { bench.app.take_in(&ctx, news); }
            bench.time += rng.random_range(0.01..0.3);
            let input = |size, events| egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(bench.time), events, focused: true, ..Default::default() };
            let app = &mut bench.app;
            if app.mini && rng.random_bool(0.7) {
                let mini = vec2(rng.random_range(140.0..700.0), rng.random_range(72.0..700.0));
                small.clone().run_ui(input(mini, events.clone()), |ui| app.mini_frame(ui)).textures_delta.clear();
            }
            ctx.run_ui(input(size, events), |ui| app.frame(ui)).textures_delta.clear();
            assert!(app.settings.sizes.main.iter().all(|v| v.is_finite()));
            app.asked.take();
        }
    }
}
