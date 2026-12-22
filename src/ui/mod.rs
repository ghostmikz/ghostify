//! The window.
mod kit;
mod pages;
mod player;
mod setup;
pub mod theme;

use crate::{art::{Cover, Covers}, core::{Account, Ask, Content, Handle, News}, lyrics::Lyrics, model::*, soloist::{Cmd, Event, Status}, spectrum::Analyzer, store::{Dirs, Settings, Visualizer}};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
use kit::*;
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use theme::*;

const SIDEBAR: f32 = 228.0;
const TOP: f32 = 52.0;
const BAR: f32 = 78.0;
const PANEL: f32 = 310.0;
const MINI: Vec2 = Vec2::new(340.0, 452.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side { None, Lyrics }

pub struct App {
    core: Option<Handle>,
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
    /// The row last clicked: which page, and which song.
    picked: Option<(String, usize)>,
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
        let wake = ctx.clone();
        let mini_up = Arc::new(AtomicBool::new(false));
        let up = mini_up.clone();
        let core = live.then(|| Handle::start(dirs.clone(), settings.clone(), move || {
            wake.request_repaint_of(ViewportId::ROOT);
            if up.load(Ordering::Relaxed) { wake.request_repaint_of(mini_id()); }
        })).transpose()?;
        let last: serde_json::Value = if live { crate::store::load(&dirs.state.join("last.json")) } else { Default::default() };
        let track: Option<Track> = serde_json::from_value(last["track"].clone()).ok().flatten();
        let mut app = Self {
            core,
            covers: Covers::new(dirs.cache.join("covers"), ctx.clone()),
            icons: Icons::default(), analyzer: Analyzer::default(),
            account: None, signed_out: false, signing_in: false, problem: None,
            client_id: settings.client_id.clone(), key: String::new(), key_sent: false, changing_key: false, setup_hidden: false,
            status: Status::Starting,
            now: Playback { track, volume: settings.volume, position_ms: last["position_ms"].as_u64().unwrap_or(0), context: last["context"].as_str().unwrap_or_default().into(), ..Default::default() },
            anchor: Instant::now(), seeking: None, volume_hold: None, queue: vec![], liked: HashMap::new(), lyrics: None, lyrics_touched: None,
            playlists: vec![], pages: HashMap::new(), trail: vec![], ahead: vec![], query: String::new(), typed: None, focus_search: false, filter: String::new(),
            open: false, side: Side::Lyrics, queue_open: false, picked: None, unmuted: None, mini: false, mini_up: mini_up.clone(), full: false,
            backdrop: None, backdrop_before: None, backdrop_at: Instant::now(), toasts: vec![], last_frame: Instant::now(), demo_mode: false,
            settings,
        };
        app.go("home");
        Ok(app)
    }
    fn ask(&self, ask: Ask) {
        if let Some(core) = &self.core { core.send(ask); }
    }
    fn cmd(&self, cmd: Cmd) {
        self.ask(Ask::Player(cmd));
    }
    fn save(&self) {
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
            self.filter.clear();
            self.picked = None;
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
    }
    fn back(&mut self) {
        if self.open { self.open = false; }
        else if self.trail.len() > 1 {
            self.ahead.extend(self.trail.pop());
            self.filter.clear();
            let key = self.page().to_owned();
            if !self.pages.contains_key(&key) { self.refresh(&key); }
        }
    }
    fn forward(&mut self) {
        if let Some(key) = self.ahead.pop() {
            if !self.pages.contains_key(&key) { self.refresh(&key); }
            self.trail.push(key);
            self.filter.clear();
        }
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
        self.settings.volume = volume;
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
        if !shuffle && let Some(track) = self.pages.get(context).and_then(|p| p.tracks.first()).cloned() {
            self.show_now(track);
        }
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
        self.liked.insert(uri.to_owned(), on);
        self.ask(Ask::Like(uri.to_owned(), on));
        self.toast(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" });
    }

    // ---- news ----
    fn hear(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let news: Vec<_> = core.news.try_iter().collect();
        for news in news {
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
                News::Playlists(list) => self.playlists = list,
                News::Page(key, content) => {
                    if key == "liked" { self.liked.extend(content.tracks.iter().map(|t| (t.uri.clone(), true))); }
                    self.pages.insert(key, content);
                }
                News::More(key, tracks, done) => if let Some(page) = self.pages.get_mut(&key) {
                    page.tracks.extend(tracks);
                    page.done = done;
                },
                News::Liked(uri, on) => { self.liked.insert(uri, on); }
                News::Lyrics(uri, result) => if self.lyrics.as_ref().is_some_and(|(u, _)| *u == uri) { self.lyrics = Some((uri, Some(result))); },
                News::Toast(text) => self.toast(text),
                News::DidntPlay => { self.hold(); self.now.playing = false; }
                News::Raise => {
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
                        if matches!(status, Status::Restarting | Status::Failed(_)) { self.hold(); self.now.playing = false; }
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
                        if self.status != Status::Ready { self.hold(); self.now.playing = false; }
                        self.toast(text);
                    }
                    Event::Pid(_) => {}
                },
            }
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
        if volume != self.settings.volume {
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
        let (ctrl, alt, pressed) = ctx.input(|i| (i.modifiers.command, i.modifiers.alt, [Key::F, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::L, Key::M, Key::Q, Key::U].map(|k| i.key_pressed(k))));
        let [f, left, right, up, down, l, m, q, u] = pressed;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.full { self.set_full(ctx, false); } else if self.open { self.open = false; }
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) { self.set_full(ctx, !self.full); }
        if ctrl && f { self.open = false; self.focus_search = true; }
        if ctrl && q { ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close); }
        if typing { return; }
        if ctx.input(|i| i.key_pressed(Key::Space)) { self.play_pause(); }
        if ctrl && right { self.cmd(Cmd::Next); }
        if ctrl && left { self.cmd(Cmd::Previous); }
        if ctrl && up { self.set_volume((self.now.volume + 5).min(100), true); }
        if ctrl && down { self.set_volume(self.now.volume.saturating_sub(5), true); }
        if ctrl && l { self.show_lyrics(); }
        if ctrl && u { self.queue_open = !self.queue_open; }
        if ctrl && m { self.set_mini(ctx, !self.mini); }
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
    /// The mini player is a window of its own; the big one stays as it is.
    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        self.mini = on;
        self.mini_up.store(on, Ordering::Relaxed);
        if !on { ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden); }
        ctx.request_repaint_of(ViewportId::ROOT);
        self.need_lyrics();
    }
    fn round(&self, ctx: &egui::Context) -> u8 {
        let flat = ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false));
        if flat { 0 } else { 12 }
    }

    /// The bar we draw instead of the desktop's: drag to move, double-click to fill the screen.
    fn title_bar(&mut self, ui: &mut Ui, window: Rect, grows: bool) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), TOP));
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
        if self.icon_button(ui, "close", Icon::Close, pos2(x, y), 14.0, SECOND, "Close").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
        if self.icon_button(ui, "max", Icon::Max, pos2(x - 32.0, y), 14.0, SECOND, "Maximize").clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
        if self.icon_button(ui, "min", Icon::Min, pos2(x - 64.0, y), 14.0, SECOND, "Minimize").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)); }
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
        let round = self.round(ui.ctx());
        ui.painter().rect_filled(area, CornerRadius { nw: round, ..CornerRadius::ZERO }, SURFACE);
        let x = area.left();
        self.icons.paint(ui.painter(), Icon::Ghost, pos2(x + 28.0, area.top() + 26.0), 22.0, TEXT);
        line(ui, pos2(x + 47.0, area.top() + 26.0), Align2::LEFT_CENTER, 150.0, "Ghostly", bold(15.0), TEXT);
        let mut y = area.top() + TOP + 4.0;
        let page = self.page().to_owned();
        for (icon, name, key) in [(Icon::Home, "Home", "home"), (Icon::Library, "Library", "library"), (Icon::Settings, "Settings", "settings")] {
            let here = page == key;
            let rect = Rect::from_min_size(pos2(x + 10.0, y), vec2(area.width() - 20.0, 32.0));
            let response = ui.interact(rect, Id::unique(("nav", key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
            let t = ui.ctx().animate_bool_with_time(response.id, here, 0.15);
            if here || response.hovered() { ui.painter().rect_filled(rect, 7.0, white(0.05 + 0.06 * t)); }
            let color = if here { TEXT } else { SECOND };
            self.icons.paint(ui.painter(), icon, pos2(x + 28.0, rect.center().y), 16.0, color);
            line(ui, pos2(x + 47.0, rect.center().y), Align2::LEFT_CENTER, 140.0, name, medium(13.5), if here { TEXT } else { Color32::from_gray(200) });
            if response.clicked() { self.go(key); }
            y += 34.0;
        }
        y += 12.0;
        line(ui, pos2(x + 20.0, y), Align2::LEFT_TOP, 160.0, "Playlists", semibold(12.0), SECOND);
        y += 22.0;
        let list = Rect::from_min_max(pos2(x, y), area.max - vec2(0.0, 8.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt("playlists"), |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let liked = Card { uri: "liked".into(), name: "Liked Songs".into(), subtitle: self.pages.get("liked").map(|p| format!("{} songs", p.card.count)).unwrap_or_default(), ..Default::default() };
                let rows = self.playlists.len() + 1;
                let (all, _) = ui.allocate_exact_size(vec2(area.width(), rows as f32 * 42.0), Sense::hover());
                let clip = ui.clip_rect();
                let first = ((clip.top() - all.top()) / 42.0).max(0.0) as usize;
                let last = (((clip.bottom() - all.top()) / 42.0).max(0.0) as usize + 1).min(rows);
                for i in first..last {
                    let card = if i == 0 { liked.clone() } else { self.playlists[i - 1].clone() };
                    let rect = Rect::from_min_size(pos2(all.left() + 10.0, all.top() + i as f32 * 42.0), vec2(area.width() - 20.0, 40.0));
                    let response = ui.interact(rect, Id::unique(("list", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
                    let here = page == card.uri;
                    if here || response.hovered() { ui.painter().rect_filled(rect, 7.0, white(if here { 0.12 } else { 0.05 })); }
                    let art = Rect::from_min_size(rect.min + vec2(6.0, 4.0), Vec2::splat(32.0));
                    if i == 0 {
                        ui.painter().rect_filled(art, 5.0, ACCENT);
                        self.icons.paint(ui.painter(), Icon::StarFilled, art.center(), 16.0, TEXT);
                    } else { self.cover(ui, art, &card.art.small, 5.0); }
                    let playing = self.now.context == card.uri || i == 0 && self.now.context.ends_with(":collection");
                    let width = rect.right() - art.right() - 20.0;
                    let two = !card.subtitle.is_empty();
                    line(ui, pos2(art.right() + 11.0, rect.center().y - if two { 7.0 } else { 0.0 }), Align2::LEFT_CENTER, width, &card.name, regular(13.0), if playing { ACCENT } else { TEXT });
                    if two { line(ui, pos2(art.right() + 11.0, rect.center().y + 8.0), Align2::LEFT_CENTER, width, &card.subtitle, regular(11.5), SECOND); }
                    if response.clicked() { self.go(&card.uri); }
                    if response.double_clicked() { self.play_all(&card.uri, false); }
                    response.context_menu(|ui| {
                        if ui.button("Play").clicked() { self.play_all(&card.uri, false); ui.close(); }
                        if ui.button("Shuffle").clicked() { self.play_all(&card.uri, true); ui.close(); }
                    });
                }
            });
        });
    }

    fn toasts(&mut self, ui: &Ui, window: Rect) {
        self.toasts.retain(|(_, at)| at.elapsed() < Duration::from_millis(3400));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts")));
        let mut y = window.bottom() - BAR - 18.0;
        for (text, at) in self.toasts.iter().rev() {
            let age = at.elapsed().as_secs_f32();
            let t = ease(age / 0.2) * (1.0 - ease((age - 3.1) / 0.3));
            let galley = painter.layout(text.clone(), medium(13.5), white(t), window.width() - 80.0);
            let rect = Rect::from_center_size(pos2(window.center().x, y - galley.size().y / 2.0 + (1.0 - t) * 8.0), galley.size() + vec2(28.0, 18.0));
            painter.rect(rect, 9.0, fade(CARD_HIGH, t), Stroke::new(1.0, white(0.08 * t)), StrokeKind::Inside);
            painter.galley(rect.min + vec2(14.0, 9.0), galley, TEXT);
            y -= rect.height() + 8.0;
        }
        if !self.toasts.is_empty() { ui.ctx().request_repaint_after(Duration::from_millis(16)); }
    }
}

impl App {
    /// Keeps the picture moving while `showing` a visualizer, and otherwise only as often as the clock needs.
    fn animate(&mut self, ctx: &egui::Context, showing: bool) {
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        let on = self.settings.visualizer != Visualizer::Off;
        if let Some(core) = &self.core { core.tap.wanted.store((self.open || self.mini) && on && self.now.playing, Ordering::Relaxed); }
        let playing = self.now.playing;
        if showing && on && let Some(core) = &self.core {
            let moving = self.analyzer.step(&core.tap, playing, dt);
            if playing || moving { ctx.request_repaint(); }
        }
        if playing { ctx.request_repaint_after(Duration::from_millis(250)); }
        self.update_backdrop(ctx);
    }
    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        self.animate(&ctx, self.open);
        let window = ui.max_rect();
        let round = self.round(&ctx);
        ui.painter().rect_filled(window, round, BLACK);
        if self.account.is_none() && (self.signed_out || self.settings.client_id.is_empty()) {
            self.title_bar(ui, window, true);
            self.window_buttons(ui, window);
            self.sign_in(ui, window);
        } else {
            let above = Rect::from_min_max(window.min, window.max - vec2(0.0, BAR));
            let panel = ctx.animate_bool_with_time_and_easing(Id::unique("panel"), self.queue_open, 0.18, ease) * PANEL;
            let view = Rect::from_min_max(above.min, above.max - vec2(panel, 0.0));
            let t = ctx.animate_bool_with_time_and_easing(Id::unique("open"), self.open, 0.2, ease);
            if t < 1.0 {
                self.title_bar(ui, window, true);
                self.sidebar(ui, Rect::from_min_size(window.min, vec2(SIDEBAR, above.height())));
                let content = Rect::from_min_max(pos2(window.left() + SIDEBAR, window.top()), view.max);
                self.show_page(ui, content);
                self.player_setup(ui, content);
            }
            if panel > 0.0 { self.queue_panel(ui, Rect::from_min_max(pos2(above.right() - panel, above.top()), above.max)); }
            if t < 1.0 { self.window_buttons(ui, window); }
            self.player_bar(ui, Rect::from_min_max(pos2(window.left(), above.bottom()), window.max));
            if t > 0.0 {
                egui::Area::new(Id::unique("player")).order(egui::Order::Middle).fixed_pos(view.min).constrain(false).movable(false).show(&ctx, |ui| {
                    ui.set_clip_rect(above);
                    ui.set_opacity(t);
                    ui.allocate_rect(view, Sense::click_and_drag());
                    self.title_bar(ui, view, true);
                    self.now_playing(ui, view);
                    self.window_buttons(ui, above);
                });
            }
        }
        if round > 0 { ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("frame"))).rect_stroke(window, round, Stroke::new(1.0, white(0.09)), StrokeKind::Inside); }
        self.toasts(ui, window);
        self.edges(ui, window);
    }
    fn mini_frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.set_mini(&ctx, false);
            return;
        }
        self.hear(&ctx);
        self.covers.update(&ctx);
        self.keys(&ctx);
        self.animate(&ctx, true);
        let window = ui.max_rect();
        self.title_bar(ui, window, false);
        self.mini_player(ui, window);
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
            let builder = ViewportBuilder::default().with_app_id("dev.ghostmikz.Ghostly").with_title("Ghostly mini player")
                .with_inner_size(MINI).with_min_inner_size([240.0, 320.0]).with_decorations(false).with_transparent(true);
            ui.ctx().show_viewport_deferred(mini_id(), builder, move |ui, _| app.lock().unwrap_or_else(|e| e.into_inner()).mini_frame(ui));
        }
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        let mut app = self.app();
        if let Some(mut core) = app.core.take() {
            core.send(Ask::Settings(app.settings.clone()));
            core.stop();
        }
    }
}

#[cfg(debug_assertions)]
impl App {
    pub fn frame_age(&self) -> f32 { self.last_frame.elapsed().as_secs_f32() }
    pub fn mini_open(&self) -> bool { self.mini }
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
        for (key, content) in pages { self.go(&key); self.pages.insert(key, content); }
        match scene {
            "search" => { self.trail.push("search".into()); self.query = "rain".into(); self.picked = Some(("search:rain".into(), 3)); }
            "settings" => self.go("settings"),
            "player" => { self.open = true; self.side = Side::None; }
            "lyrics" => { self.open = true; self.side = Side::Lyrics; }
            "queue" => { self.go("spotify:playlist:0"); self.queue_open = true; }
            "lyricsqueue" => { self.open = true; self.side = Side::Lyrics; self.queue_open = true; }
            "wave" | "glow" => { self.open = true; self.side = Side::None; self.settings.visualizer = if scene == "wave" { Visualizer::Wave } else { Visualizer::Glow }; }
            "mini" | "hidden" => { self.settings.visualizer = Visualizer::Bars; self.set_mini(ctx, true); }
            "setup" => { self.go("home"); self.status = Status::NeedsKey; }
            "signin" => { self.signed_out = true; self.account = None; }
            _ => {}
        }
    }
}
