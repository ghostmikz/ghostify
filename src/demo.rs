//! Pretend music for looking at every screen without an account.
//! `ghostly --demo <folder with 1.png to 4.png> <folder for screenshots> [scene,scene]`
use crate::{core::{Account, Content}, lyrics::{self, Lyrics}, model::*, store::{Dirs, Settings, Visualizer}, ui::App};
use eframe::egui::{self, ScreenshotCallback, ViewportCommand};
use std::{path::PathBuf, sync::{Arc, atomic::{AtomicUsize, Ordering}}, time::{Duration, Instant}};

const SONGS: [(&str, &str, &str, usize); 8] = [
    ("Balancing Act", "The Underscore Orkestra", "Balancing Act", 1), ("April Showers", "ProleteR", "Curses From Past Times EP", 3),
    ("Black Train", "Boogie Belgique", "Blueberry Hill (LP)", 2), ("A Moment for Myself", "Candlegravity", "A Moment for Myself", 4),
    ("Muhammad Ali", "ProleteR", "Curses From Past Times EP", 3), ("Хайрын дуу өвөл", "Ghostly", "Мөнх цас", 4),
    ("夜に駆ける", "テスト", "日本語のアルバム", 2), ("A Very Long Song Title That Keeps Going Well Past The Edge Of The Row", "Somebody With A Long Name, And Another", "The Album With An Equally Long Title", 1),
];
pub struct Pretend {
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
}
impl Pretend {
    fn new(folder: &str) -> Self {
        let art = |n: usize| { let u = format!("file://{folder}/{n}.png"); Art { small: u.clone(), medium: u.clone(), large: u } };
        let tracks: Vec<Track> = (0..60).map(|i| {
            let (name, artist, album, n) = SONGS[i % SONGS.len()];
            Track { uri: format!("spotify:track:{i}"), name: name.into(), artists: artist.split(", ").map(|a| Named { name: a.into(), uri: format!("spotify:artist:{a}") }).collect(),
                album: Named { name: album.into(), uri: format!("spotify:album:{n}") }, duration_ms: 185_000 + i as u64 * 7000, explicit: false, art: art(n) }
        }).collect();
        let cards = (0..16).map(|i| {
            let (_, artist, album, n) = SONGS[i % SONGS.len()];
            Card { uri: format!("spotify:album:c{i}"), name: album.into(), subtitle: artist.into(), art: art(n), version: "2012".into(), count: 12 }
        }).collect();
        Self { tracks, cards }
    }
}

struct Demo {
    app: App,
    pretend: Pretend,
    out: PathBuf,
    scene: usize,
    since: Instant,
    asked: bool,
    done: Arc<AtomicUsize>,
    scenes: Vec<String>,
}
const SCENES: [&str; 13] = ["home", "playlist", "library", "search", "settings", "player", "lyrics", "queue", "wave", "glow", "mini", "setup", "signin"];

impl Demo {
    fn set(&mut self, ctx: &egui::Context) {
        let Pretend { tracks, cards } = &self.pretend;
        let page = |card: Card, tracks: &[Track], shelves: Vec<(&str, Vec<Card>)>| Content { card, tracks: tracks.to_vec(), shelves: shelves.into_iter().map(|(n, c)| (n.to_owned(), c)).collect(), done: true, error: None };
        let artists: Vec<Card> = cards.iter().map(|c| Card { uri: c.uri.replace("album", "artist"), name: c.subtitle.clone(), subtitle: "Artist".into(), ..c.clone() }).collect();
        let playlists: Vec<Card> = cards.iter().enumerate().map(|(i, c)| Card { uri: format!("spotify:playlist:{i}"), name: ["Late Night Drive", "Шөнийн дуу", "Focus", "Old Records", "Rainy Days"][i % 5].into(), subtitle: "ghostmikz".into(), ..c.clone() }).collect();
        let words = "[00:01.00]Every line arrives on time\n[00:08.00]Soft and slow and never loud\n[00:15.00]This one is long enough that it has to wrap onto a second row\n[00:22.00]The current line is bright\n[00:29.00]And the others wait\n[00:36.00]\n[00:43.00]Click a line to jump to it\n[00:50.00]Scroll and it lets you read\n[00:57.00]Then finds its place again\n[01:04.00]One more to fill the page";
        let name = self.scenes[self.scene].clone();
        let name = name.as_str();
        self.app.demo(name, ctx, Lyrics { lines: lyrics::parse(words), synced: true, instrumental: false }, playlists.clone(), tracks.clone(), match name {
            "home" => vec![("home".into(), page(Card::default(), tracks, vec![("Recently Played", cards.clone()), ("Your Artists", artists.clone())]))],
            "playlist" => vec![(playlists[0].uri.clone(), page(playlists[0].clone(), tracks, vec![]))],
            "library" => vec![("library".into(), page(Card::default(), &[], vec![("Albums", cards.clone()), ("Artists", artists)]))],
            "search" => vec![("search:rain".into(), page(Card::default(), tracks, vec![("Artists", artists)]))],
            _ => vec![],
        });
    }
}
impl eframe::App for Demo {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) { self.app.logic(ctx, frame); }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.done.load(Ordering::SeqCst) > self.scene {
            self.scene += 1;
            self.asked = false;
            self.since = Instant::now();
            if self.scene == self.scenes.len() { std::process::exit(0); }
            self.set(&ctx);
        }
        self.app.pretend_levels();
        self.app.ui(ui, frame);
        if self.since.elapsed() > Duration::from_millis(1500) && !self.asked {
            self.asked = true;
            let (path, done) = (self.out.join(format!("{}.png", self.scenes[self.scene])), self.done.clone());
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(ScreenshotCallback::new(move |image| {
                let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                let [w, h] = image.resolution();
                if let Err(error) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8) { eprintln!("{error}"); }
                done.fetch_add(1, Ordering::SeqCst);
            })));
        }
        ctx.request_repaint();
    }
}
pub fn run(dirs: Dirs, options: eframe::NativeOptions) -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (covers, out) = (args[2].clone(), PathBuf::from(&args[3]));
    let scenes: Vec<String> = args.get(4).map_or(SCENES.map(str::to_owned).to_vec(), |a| a.split(',').map(str::to_owned).collect());
    std::fs::create_dir_all(&out)?;
    eframe::run_native("Ghostly", options, Box::new(move |cc| {
        let settings = Settings { visualizer: Visualizer::Bars, ..Default::default() };
        let mut demo = Demo { app: App::new(&cc.egui_ctx, dirs, settings, false)?, pretend: Pretend::new(&covers), out, scene: 0, since: Instant::now(), asked: false, done: Default::default(), scenes };
        demo.app.demo_account(Account { id: "g".into(), name: "ghostmikz".into(), premium: true });
        demo.set(&cc.egui_ctx);
        Ok(Box::new(demo))
    })).map_err(|e| anyhow::anyhow!("{e}"))
}
