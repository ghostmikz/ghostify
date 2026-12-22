//! The window.
mod kit;
mod pages;
mod player;
mod setup;
pub mod theme;

use crate::{art::{Cover, Covers}, core::{Account, Ask, Content, Handle, News}, lyrics::Lyrics, model::*, soloist::{Cmd, Event, Status}, spectrum::Analyzer, store::{Dirs, Settings, Visualizer}};
use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Id, Key, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand, pos2, vec2};
use kit::*;
use std::{collections::HashMap, sync::{Arc, atomic::Ordering}, time::{Duration, Instant}};
use theme::*;

const SIDEBAR: f32 = 236.0;
const TOP: f32 = 48.0;
const MINI: Vec2 = Vec2::new(340.0, 452.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side { None, Lyrics, Queue }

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
    mini: bool,
    full: bool,
    big: Vec2,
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
        let core = live.then(|| Handle::start(dirs.clone(), settings.clone(), move || wake.request_repaint())).transpose()?;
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
            open: false, side: Side::None, mini: false, full: false, big: vec2(1180.0, 760.0),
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
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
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
        let (ctrl, alt, pressed) = ctx.input(|i| (i.modifiers.command, i.modifiers.alt, [Key::F, Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::L, Key::M, Key::Q].map(|k| i.key_pressed(k))));
        let [f, left, right, up, down, l, m, q] = pressed;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.full { self.set_full(ctx, false); } else if self.open { self.open = false; }
        }
        if ctx.input(|i| i.key_pressed(Key::F11)) { self.set_full(ctx, !self.full); }
        if ctrl && f { self.go("search"); self.focus_search = true; }
        if ctrl && q { ctx.send_viewport_cmd(ViewportCommand::Close); }
        if typing { return; }
        if ctx.input(|i| i.key_pressed(Key::Space)) { self.play_pause(); }
        if ctrl && right { self.cmd(Cmd::Next); }
        if ctrl && left { self.cmd(Cmd::Previous); }
        if ctrl && up { self.set_volume((self.now.volume + 5).min(100), true); }
        if ctrl && down { self.set_volume(self.now.volume.saturating_sub(5), true); }
        if ctrl && l { self.show_side(Side::Lyrics); }
        if ctrl && m { self.set_mini(ctx, !self.mini); }
        if alt && left { self.back(); }
        if alt && right { self.forward(); }
    }
    fn show_side(&mut self, side: Side) {
        self.side = if self.open && self.side == side { Side::None } else { side };
        self.open = true;
        self.need_lyrics();
    }
    fn set_full(&mut self, ctx: &egui::Context, on: bool) {
        if self.mini { self.set_mini(ctx, false); }
        self.full = on;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }
    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        if on == self.mini { return; }
        if on {
            self.big = ctx.content_rect().size();
            if self.full { self.full = false; ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)); }
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        self.mini = on;
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(if on { vec2(260.0, 340.0) } else { vec2(760.0, 520.0) }));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(if on { MINI } else { self.big }));
        self.need_lyrics();
    }
    fn round(&self, ctx: &egui::Context) -> u8 {
        let flat = self.full || ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if flat { 0 } else { 14 }
    }

    /// The bar we draw instead of the desktop's: drag to move, double-click to fill the screen.
    fn title_bar(&mut self, ui: &mut Ui, window: Rect) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), TOP));
        let response = ui.interact(bar, ui.scope_id().with("title"), Sense::click_and_drag());
        if response.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag); }
        if response.double_clicked() && !self.mini {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }
    fn window_buttons(&mut self, ui: &mut Ui, window: Rect) {
        let y = window.top() + 24.0;
        let x = window.right() - 24.0;
        if self.icon_button(ui, "close", Icon::Close, pos2(x, y), 15.0, SECOND, "Close").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Close); }
        if !self.mini && self.icon_button(ui, "max", Icon::Max, pos2(x - 32.0, y), 15.0, SECOND, "Maximize").clicked() {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
        let x = if self.mini { x - 32.0 } else { x - 64.0 };
        if self.icon_button(ui, "min", Icon::Min, pos2(x, y), 15.0, SECOND, "Minimize").clicked() { ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)); }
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
        ui.painter().rect_filled(area, CornerRadius { nw: round, sw: round, ne: 0, se: 0 }, SURFACE);
        let x = area.left();
        self.icons.paint(ui.painter(), Icon::Ghost, pos2(x + 30.0, area.top() + 28.0), 26.0, TEXT);
        line(ui, pos2(x + 50.0, area.top() + 28.0), Align2::LEFT_CENTER, 150.0, "Ghostly", heavy(17.0), TEXT);
        let mut y = area.top() + 62.0;
        let page = self.page().to_owned();
        for (icon, name, key) in [(Icon::Home, "Home", "home"), (Icon::Search, "Search", "search"), (Icon::Library, "Library", "library"), (Icon::Settings, "Settings", "settings")] {
            let here = page == key || key == "search" && page.starts_with("search");
            let rect = Rect::from_min_size(pos2(x + 10.0, y), vec2(area.width() - 20.0, 38.0));
            let response = ui.interact(rect, Id::unique(("nav", key)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
            let t = ui.ctx().animate_bool_with_time(response.id, here, 0.15);
            if here || response.hovered() { ui.painter().rect_filled(rect, 19.0, white(0.05 + 0.07 * t)); }
            let color = if here { TEXT } else { SECOND };
            self.icons.paint(ui.painter(), icon, pos2(x + 32.0, rect.center().y), 19.0, color);
            line(ui, pos2(x + 52.0, rect.center().y), Align2::LEFT_CENTER, 140.0, name, semibold(14.0), if here { TEXT } else { Color32::from_gray(200) });
            if response.clicked() {
                if key == "search" { self.focus_search = true; }
                self.go(key);
            }
            y += 40.0;
        }
        y += 12.0;
        line(ui, pos2(x + 22.0, y), Align2::LEFT_TOP, 160.0, "Playlists", bold(13.0), SECOND);
        y += 26.0;
        let list = Rect::from_min_max(pos2(x, y), area.max - vec2(0.0, 8.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt("playlists"), |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let liked = Card { uri: "liked".into(), name: "Liked Songs".into(), subtitle: self.pages.get("liked").map(|p| format!("{} songs", p.card.count)).unwrap_or_default(), ..Default::default() };
                let rows = self.playlists.len() + 1;
                let (all, _) = ui.allocate_exact_size(vec2(area.width(), rows as f32 * 50.0), Sense::hover());
                let clip = ui.clip_rect();
                let first = ((clip.top() - all.top()) / 50.0).max(0.0) as usize;
                let last = (((clip.bottom() - all.top()) / 50.0).max(0.0) as usize + 1).min(rows);
                for i in first..last {
                    let card = if i == 0 { liked.clone() } else { self.playlists[i - 1].clone() };
                    let rect = Rect::from_min_size(pos2(all.left() + 10.0, all.top() + i as f32 * 50.0), vec2(area.width() - 20.0, 48.0));
                    let response = ui.interact(rect, Id::unique(("list", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
                    let here = page == card.uri;
                    if here || response.hovered() { ui.painter().rect_filled(rect, 12.0, white(if here { 0.12 } else { 0.05 })); }
                    let art = Rect::from_min_size(rect.min + vec2(6.0, 5.0), Vec2::splat(38.0));
                    if i == 0 {
                        ui.painter().rect_filled(art, 7.0, ACCENT);
                        self.icons.paint(ui.painter(), Icon::StarFilled, art.center(), 20.0, TEXT);
                    } else { self.cover(ui, art, &card.art.small, 7.0); }
                    let playing = self.now.context == card.uri || i == 0 && self.now.context.ends_with(":collection");
                    let width = rect.right() - art.right() - 20.0;
                    let two = !card.subtitle.is_empty();
                    line(ui, pos2(art.right() + 11.0, rect.center().y - if two { 8.0 } else { 0.0 }), Align2::LEFT_CENTER, width, &card.name, medium(13.5), if playing { ACCENT } else { TEXT });
                    if two { line(ui, pos2(art.right() + 11.0, rect.center().y + 9.0), Align2::LEFT_CENTER, width, &card.subtitle, regular(12.0), SECOND); }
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
        let mut y = window.bottom() - if self.mini { 20.0 } else { 118.0 };
        for (text, at) in self.toasts.iter().rev() {
            let age = at.elapsed().as_secs_f32();
            let t = ease(age / 0.2) * (1.0 - ease((age - 3.1) / 0.3));
            let galley = painter.layout(text.clone(), medium(13.5), white(t), window.width() - 80.0);
            let rect = Rect::from_center_size(pos2(window.center().x, y - galley.size().y / 2.0 + (1.0 - t) * 8.0), galley.size() + vec2(34.0, 20.0));
            painter.rect(rect, 18.0, fade(CARD_HIGH, t), Stroke::new(1.0, white(0.08 * t)), StrokeKind::Inside);
            painter.galley(rect.min + vec2(17.0, 10.0), galley, TEXT);
            y -= rect.height() + 8.0;
        }
        if !self.toasts.is_empty() { ui.ctx().request_repaint_after(Duration::from_millis(16)); }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.hear(ctx);
        self.covers.update(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        self.keys(&ctx);
        let window = ui.max_rect();
        let round = self.round(&ctx);
        ui.painter().rect_filled(window, round, BLACK);

        let showing = self.open || self.mini;
        let looking = showing && self.settings.visualizer != Visualizer::Off && ctx.input(|i| i.viewport().minimized != Some(true));
        if let Some(core) = &self.core { core.tap.wanted.store(looking && self.now.playing, Ordering::Relaxed); }
        if looking && self.core.is_some() {
            let playing = self.now.playing;
            let moving = self.core.as_ref().is_some_and(|c| self.analyzer.step(&c.tap, playing, dt));
            if playing || moving { ctx.request_repaint(); }
        } else if self.now.playing {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.update_backdrop(&ctx);

        if self.account.is_none() && (self.signed_out || self.settings.client_id.is_empty()) {
            self.title_bar(ui, window);
            self.window_buttons(ui, window);
            self.sign_in(ui, window);
        } else if self.mini {
            self.title_bar(ui, window);
            self.mini_player(ui, window);
            self.window_buttons(ui, window);
        } else {
            let t = ctx.animate_bool_with_time_and_easing(Id::unique("open"), self.open, 0.28, ease);
            if t < 1.0 {
                self.title_bar(ui, window);
                self.sidebar(ui, Rect::from_min_size(window.min, vec2(SIDEBAR, window.height())));
                let content = Rect::from_min_max(pos2(window.left() + SIDEBAR, window.top()), window.max);
                self.show_page(ui, content);
                self.player_bar(ui, content);
                self.window_buttons(ui, window);
                self.player_setup(ui, content);
            }
            if t > 0.0 {
                let moved = window.translate(vec2(0.0, (1.0 - t) * window.height()));
                egui::Area::new(Id::unique("player")).order(egui::Order::Middle).fixed_pos(moved.min).constrain(false).movable(false).show(&ctx, |ui| {
                    ui.set_clip_rect(window);
                    ui.allocate_rect(moved, Sense::click_and_drag());
                    self.title_bar(ui, moved);
                    self.now_playing(ui, moved);
                    self.window_buttons(ui, moved);
                });
            }
        }
        if round > 0 { ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("frame"))).rect_stroke(window, round, Stroke::new(1.0, white(0.09)), StrokeKind::Inside); }
        self.toasts(ui, window);
        self.edges(ui, window);
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if let Some(mut core) = self.core.take() {
            core.send(Ask::Settings(self.settings.clone()));
            core.stop();
        }
    }
}

#[cfg(debug_assertions)]
impl App {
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
            "search" => { self.trail.push("search".into()); self.query = "rain".into(); }
            "settings" => self.go("settings"),
            "player" => { self.open = true; self.side = Side::None; }
            "lyrics" => { self.open = true; self.side = Side::Lyrics; }
            "queue" => { self.open = true; self.side = Side::Queue; }
            "wave" | "glow" => { self.open = true; self.side = Side::None; self.settings.visualizer = if scene == "wave" { Visualizer::Wave } else { Visualizer::Glow }; }
            "mini" => { self.settings.visualizer = Visualizer::Bars; self.set_mini(ctx, true); }
            "setup" => { self.set_mini(ctx, false); self.go("home"); self.status = Status::NeedsKey; }
            "signin" => { self.signed_out = true; self.account = None; }
            _ => {}
        }
    }
}
