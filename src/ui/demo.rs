//! Scenes with pretend data, for the demo mode.
use super::{share::ShareStyle, *};

const DEMO_CHANGES: [(&str, &[&str]); 2] = [
    (
        "New",
        &[
            "Lyrics light up word by word, if the song has times for them.",
            "You can change a playlist's description and cover.",
        ],
    ),
    (
        "Fixed",
        &["Songs you queued yourself are still there after you quit."],
    ),
];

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
        self.updates = Updates::default();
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
                self.dialog = Some(Dialog::New {
                    uris: vec![],
                    name: "Winter nights".into(),
                });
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
            "update" => {
                self.open_page("home");
                let update = Update {
                    version: "0.1.15".into(),
                    page: String::new(),
                    changes: DEMO_CHANGES
                        .map(|(heading, list)| {
                            (heading.into(), list.iter().map(|s| s.to_string()).collect())
                        })
                        .to_vec(),
                };
                self.updates.found = Some(update.clone());
                self.dialog = Some(Dialog::Update(update));
            }
            "editplaylist" => {
                let form = PlaylistForm::new(&self.playlists[0]);
                self.open_page("home");
                self.dialog = Some(Dialog::Edit(form));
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
            // share-cover, sharesquare-lyrics
            s if s.starts_with("share") => {
                self.player_open = true;
                self.settings.look = Look::Vinyl;
                self.side_panel = Side::None;
                self.open_share();
                if let Some(Dialog::Share(share)) = &mut self.dialog {
                    share.is_square = s.starts_with("sharesquare");
                    share.style = match s.split_once('-') {
                        Some((_, "record")) => ShareStyle::Record,
                        Some((_, "poster")) => ShareStyle::Poster,
                        Some((_, "lyrics")) => ShareStyle::Lyrics,
                        _ => ShareStyle::Cover,
                    };
                }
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
