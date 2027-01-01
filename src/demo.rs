//! Demo mode with fake data, for viewing every screen without an account. `ghostify --demo <folder
//! with 1.png to 4.png> <folder for screenshots> [scene,scene]`
use crate::{
    core::{Account, ArtistStats, Content, NEW_RELEASES},
    lyrics::{self, Lyrics},
    model::*,
    store::{Dirs, Settings, Visualizer},
    ui::{App, Windows},
};
use eframe::egui::{self, ScreenshotCallback, ViewportCommand};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const SONGS: [(&str, &str, &str, usize); 8] = [
    (
        "Balancing Act",
        "The Underscore Orkestra",
        "Balancing Act",
        1,
    ),
    ("April Showers", "ProleteR", "Curses From Past Times EP", 3),
    ("Black Train", "Boogie Belgique", "Blueberry Hill (LP)", 2),
    (
        "A Moment for Myself",
        "Candlegravity",
        "A Moment for Myself",
        4,
    ),
    ("Muhammad Ali", "ProleteR", "Curses From Past Times EP", 3),
    ("Хайрын дуу өвөл", "Ghostify", "Мөнх цас", 4),
    ("夜に駆ける", "テスト", "日本語のアルバム", 2),
    (
        "A Very Long Song Title That Keeps Going Well Past The Edge Of The Row",
        "Somebody With A Long Name, And Another",
        "The Album With An Equally Long Title",
        1,
    ),
];
/// How long a scene runs before its picture is taken.
pub const SHOT_DELAY: Duration = Duration::from_millis(1500);
const SCENES: [&str; 29] = [
    "home",
    "forgotten",
    "playlist",
    "library",
    "search",
    "settings",
    "player",
    "lyrics",
    "queue",
    "lyricsqueue",
    "wave",
    "glow",
    "mini",
    "setup",
    "signin",
    "vinyl",
    "vinylwords",
    "poster",
    "posterwords",
    "update",
    "editplaylist",
    "select",
    "dialog",
    "failed",
    "replay",
    "album",
    "artist",
    "drag",
    "dragto",
];

pub struct Pretend {
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
}

impl Pretend {
    fn new(folder: &str) -> Self {
        let art = |n: usize| {
            let url = format!("file://{folder}/{n}.png");
            Art {
                small: url.clone(),
                medium: url.clone(),
                large: url,
            }
        };
        let tracks: Vec<Track> = (0..60)
            .map(|i| {
                let (name, artist, album, n) = SONGS[i % SONGS.len()];
                Track {
                    uri: format!("spotify:track:{i}"),
                    name: name.into(),
                    artists: artist
                        .split(", ")
                        .map(|a| Named {
                            name: a.into(),
                            uri: format!("spotify:artist:{a}"),
                        })
                        .collect(),
                    album: Named {
                        name: album.into(),
                        uri: format!("spotify:album:{n}"),
                    },
                    duration_ms: 185_000 + i as u64 * 7000,
                    explicit: false,
                    art: art(n),
                }
            })
            .collect();
        let cards = (0..16)
            .map(|i| {
                let (_, artist, album, n) = SONGS[i % SONGS.len()];
                Card {
                    uri: format!("spotify:album:c{i}"),
                    name: album.into(),
                    subtitle: artist.into(),
                    art: art(n),
                    version: "2012".into(),
                    count: 12,
                    ..Default::default()
                }
            })
            .collect();
        Self { tracks, cards }
    }

    /// The pages a scene shows, by their keys.
    fn pages(&self, name: &str, playlists: &[Card]) -> Vec<(String, Content)> {
        let Self { tracks, cards } = self;
        let page = |card: Card, tracks: &[Track], shelves: Vec<(&str, Vec<Card>)>| Content {
            card,
            tracks: tracks.to_vec(),
            shelves: shelves
                .into_iter()
                .map(|(n, c)| (n.to_owned(), c))
                .collect(),
            done: true,
            ..Default::default()
        };
        let artists: Vec<Card> = cards
            .iter()
            .map(|c| Card {
                uri: c.uri.replace("album", "artist"),
                name: c.subtitle.clone(),
                subtitle: "Artist".into(),
                ..c.clone()
            })
            .collect();
        let forgotten = Card {
            uri: "forgotten".into(),
            name: "Forgotten Songs".into(),
            subtitle: "Favourites of the past year that you haven't played lately".into(),
            art: tracks[3].art.clone(),
            count: tracks.len() as u32,
            ..Default::default()
        };
        match name {
            "forgotten" => vec![(forgotten.uri.clone(), page(forgotten, tracks, vec![]))],
            "home" | "dialog" | "failed" | "update" | "editplaylist" => {
                let releases = cards.iter().rev().cloned().collect();
                let home = Content {
                    forgotten: Some(forgotten),
                    ..page(
                        Card::default(),
                        tracks,
                        vec![
                            ("Recently Played", cards.clone()),
                            ("Your Artists", artists.clone()),
                        ],
                    )
                };
                vec![
                    (
                        NEW_RELEASES.into(),
                        page(Card::default(), &[], vec![("New Releases", releases)]),
                    ),
                    ("home".into(), home),
                ]
            }
            "playlist" | "select" | "queue" | "drag" | "dragto" => vec![(
                playlists[0].uri.clone(),
                page(
                    Card {
                        count: tracks.len() as u32,
                        ..playlists[0].clone()
                    },
                    tracks,
                    vec![],
                ),
            )],
            name if name.starts_with("album") => vec![(
                cards[0].uri.clone(),
                page(cards[0].clone(), &tracks[..12], vec![]),
            )],
            "artist" => vec![(
                artists[0].uri.clone(),
                Content {
                    stats: Some(ArtistStats {
                        monthly_listeners: 6_581_990,
                        plays: tracks[..5]
                            .iter()
                            .zip([345_789_786, 98_352_056, 54_341_270, 9_215_066, 654_951])
                            .map(|(song, times)| (song.uri.clone(), times))
                            .collect(),
                        ..Default::default()
                    }),
                    ..page(artists[0].clone(), tracks, vec![("Albums", cards.clone())])
                },
            )],
            "replay" => vec![(
                "replay:short_term".into(),
                page(
                    Card::default(),
                    tracks,
                    vec![("Top Artists", artists), ("Top Albums", cards.clone())],
                ),
            )],
            "library" => vec![(
                "library".into(),
                page(
                    Card::default(),
                    &[],
                    vec![("Albums", cards.clone()), ("Artists", artists)],
                ),
            )],
            "search" => vec![(
                "search:rain".into(),
                page(Card::default(), tracks, vec![("Artists", artists)]),
            )],
            _ => vec![],
        }
    }
}

struct Demo {
    windows: Windows,
    pretend: Pretend,
    out: PathBuf,
    scene: usize,
    since: Instant,
    asked: bool,
    done: Arc<AtomicUsize>,
    scenes: Vec<String>,
}

impl Demo {
    fn set(&mut self, ctx: &egui::Context) {
        let Pretend { tracks, cards } = &self.pretend;
        let playlists: Vec<Card> = cards
            .iter()
            .enumerate()
            .map(|(i, c)| Card {
                uri: format!("spotify:playlist:{i}"),
                name: [
                    "Late Night Drive",
                    "Шөнийн дуу",
                    "Focus",
                    "Old Records",
                    "Rainy Days",
                ][i % 5]
                    .into(),
                subtitle: "ghostmikz".into(),
                description: "For long walks when it rains, and the way home.".into(),
                ..c.clone()
            })
            .collect();
        let words = "[00:01.00]Every line arrives on time\n\
            [00:08.00]Soft and slow and never loud\n\
            [00:15.00]This one is long enough that it has to wrap onto a second row\n\
            [00:22.00]The current line is bright\n\
            [00:29.00]And the others wait\n\
            [00:36.00]\n\
            [00:43.00]Click a line to jump to it\n\
            [00:50.00]Scroll and it lets you read\n\
            [00:57.00]Then finds its place again\n\
            [01:04.00]One more to fill the page";
        let name = self.scenes[self.scene].clone();
        let light = name.starts_with("light-");
        self.windows.app().demo_theme(light);
        let name = name.trim_start_matches("light-");
        self.windows.app().demo(
            name,
            ctx,
            with_word_times(lyrics::parse(words)),
            playlists.clone(),
            tracks.clone(),
            self.pretend.pages(name, &playlists),
        );
    }
}

/// Gives every letter the same time.
fn with_word_times(lines: Vec<(u64, String)>) -> Lyrics {
    const LETTER_MS: u64 = 150;
    let times = |(line_ms, line): &(u64, String)| {
        let starts = line.match_indices(' ').map(|(space, _)| space + 1);
        let starts: Vec<_> = std::iter::once(0).chain(starts).collect();
        let ends = starts.iter().skip(1).copied().chain([line.len()]);
        let words = starts.iter().zip(ends).map(|(&start, end)| lyrics::Word {
            start,
            start_ms: line_ms + start as u64 * LETTER_MS,
            end_ms: line_ms + end as u64 * LETTER_MS,
        });
        words.collect()
    };
    Lyrics {
        words: lines.iter().map(times).collect(),
        lines,
        synced: true,
        ..Default::default()
    }
}

impl eframe::App for Demo {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.windows.raw_input_hook(ctx, input);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.windows.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.done.load(Ordering::SeqCst) > self.scene {
            self.scene += 1;
            self.asked = false;
            self.since = Instant::now();
            if self.scene == self.scenes.len() {
                std::process::exit(0);
            }
            self.set(&ctx);
        }
        self.windows.app().demo_levels();
        self.windows.ui(ui, frame);
        if self.since.elapsed() > SHOT_DELAY
            && !self.asked
            && !matches!(self.scenes[0].as_str(), "hidden" | "minisizes")
        {
            self.asked = true;
            let (path, done) = (
                self.out.join(format!("{}.png", self.scenes[self.scene])),
                self.done.clone(),
            );
            let window = if self.scenes[self.scene].starts_with("mini") {
                crate::ui::mini_viewport_id()
            } else {
                egui::ViewportId::ROOT
            };
            ctx.send_viewport_cmd_to(
                window,
                ViewportCommand::Screenshot(ScreenshotCallback::new(move |image| {
                    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                    let [w, h] = image.resolution();
                    if let Err(error) = image::save_buffer(
                        &path,
                        &bytes,
                        w as u32,
                        h as u32,
                        image::ColorType::Rgba8,
                    ) {
                        eprintln!("{error}");
                    }
                    done.fetch_add(1, Ordering::SeqCst);
                })),
            );
        }
        if self.scenes[0] != "hidden" {
            ctx.request_repaint();
        }
    }
}

/// Checks that windows keep the size they are given and that the mini player remembers its own.
fn check_sizes(windows: Windows, ctx: egui::Context) {
    std::thread::spawn(move || {
        let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
        let resize = |id, size: [f32; 2]| {
            ctx.send_viewport_cmd_to(id, ViewportCommand::InnerSize(size.into()));
            ctx.request_repaint_of(id);
            nap(900);
        };
        nap(1500);
        resize(egui::ViewportId::ROOT, [1000.0, 700.0]);
        println!(
            "main after asking for 1000 x 700: {:?}",
            windows.app().window_sizes().main
        );
        for size in [[220.0, 220.0], [340.0, 80.0], [340.0, 452.0], [300.0, 90.0]] {
            resize(crate::ui::mini_viewport_id(), size);
            println!(
                "mini after asking for {size:?}: {:?}",
                windows.app().window_sizes().mini
            );
        }
        windows.app().demo_mini(&ctx, false);
        nap(900);
        println!("closed: {}", !windows.app().mini_open());
        windows.app().demo_mini(&ctx, true);
        nap(1500);
        println!("mini opened again: {:?}", windows.app().window_sizes().mini);
        std::process::exit(0);
    });
}

fn check_windows(windows: Windows, ctx: egui::Context) {
    std::thread::spawn(move || {
        let age = || windows.app().frame_age();
        let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
        windows.app().demo_spinning_record();
        nap(1500);
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Minimized(true));
        ctx.request_repaint_of(egui::ViewportId::ROOT);
        nap(1500);
        let ages: Vec<f32> = (0..60)
            .map(|_| {
                nap(33);
                age()
            })
            .collect();
        println!(
            "big window hidden: mini frames are {:.0} ms old on average, {:.0} ms at worst",
            ages.iter().sum::<f32>() / ages.len() as f32 * 1000.0,
            ages.iter().copied().fold(0.0, f32::max) * 1000.0
        );
        ctx.send_viewport_cmd_to(crate::ui::mini_viewport_id(), ViewportCommand::Close);
        ctx.request_repaint_of(crate::ui::mini_viewport_id());
        nap(2500);
        let open = windows.app().mini_open();
        println!(
            "after closing: mini open {open}, last frame {:.1} s ago",
            age()
        );
        std::process::exit(0);
    });
}

pub fn run(dirs: Dirs, options: eframe::NativeOptions) -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (covers, out) = (args[2].clone(), PathBuf::from(&args[3]));
    let scenes: Vec<String> = args.get(4).map_or(SCENES.map(str::to_owned).to_vec(), |a| {
        a.split(',').map(str::to_owned).collect()
    });
    std::fs::create_dir_all(&out)?;
    eframe::run_native(
        "Ghostify",
        options,
        Box::new(move |cc| {
            let settings = Settings {
                visualizer: Visualizer::Bars,
                ..Default::default()
            };
            crate::platform::ignore_raw_mouse_movement();
            let mut app = App::new(&cc.egui_ctx, dirs, settings, false)?;
            app.demo_account(Account {
                id: "g".into(),
                name: "ghostmikz".into(),
                premium: true,
            });
            let mut demo = Demo {
                windows: Windows::new(app),
                pretend: Pretend::new(&covers),
                out,
                scene: 0,
                since: Instant::now(),
                asked: false,
                done: Default::default(),
                scenes,
            };
            demo.set(&cc.egui_ctx);
            if demo.scenes[0] == "hidden" {
                check_windows(Windows(demo.windows.0.clone()), cc.egui_ctx.clone());
            }
            if demo.scenes[0] == "minisizes" {
                check_sizes(Windows(demo.windows.0.clone()), cc.egui_ctx.clone());
            }
            Ok(Box::new(demo))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
