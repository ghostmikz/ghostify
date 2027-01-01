//! Presses everything at random, to find what breaks.
use super::*;
use crate::core::ArtistStats;
use rand::{Rng, SeedableRng, rngs::StdRng, seq::IndexedRandom};

const KEYS: [Key; 17] = [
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
const PAGES: [&str; 11] = [
    "home",
    "library",
    "liked",
    "settings",
    "search",
    "replay:short_term",
    "forgotten",
    "spotify:playlist:0",
    "spotify:playlist:2",
    "spotify:album:1",
    "spotify:artist:1",
];

fn number_from_env(name: &str, otherwise: u64) -> u64 {
    let given = std::env::var(name).ok();
    given.and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

fn random_input(rng: &mut StdRng, size: Vec2) -> Vec<egui::Event> {
    let mut events = vec![];
    let modifiers = [
        egui::Modifiers::NONE,
        egui::Modifiers::NONE,
        egui::Modifiers::COMMAND,
        egui::Modifiers::SHIFT,
        egui::Modifiers::ALT,
    ]
    .choose(rng)
    .copied()
    .unwrap();
    events.push(egui::Event::ModifiersChanged(modifiers));
    match rng.random_range(0..13) {
        0..=6 => {
            let pos = pos2(rng.random_range(0.0..size.x), rng.random_range(0.0..size.y));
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
            let key = *KEYS.choose(rng).unwrap();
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
    events
}

/// What the user or the demo mode changes in the window itself.
fn change_window(app: &mut App, rng: &mut StdRng, size: &mut Vec2) {
    match rng.random_range(0..8) {
        0 => {
            *size = vec2(
                rng.random_range(560.0..1900.0),
                rng.random_range(560.0..1100.0),
            );
        }
        1 | 2 => {
            app.open_page(PAGES.choose(rng).unwrap());
        }
        3 => {
            app.settings.look = *Look::ALL.choose(rng).unwrap();
            app.settings.visualizer = *Visualizer::ALL.choose(rng).unwrap();
            app.demo_levels();
        }
        4 | 5 => {
            let columns = [Sort::Title, Sort::Artist, Sort::Album, Sort::Time];
            app.sort = Some((*columns.choose(rng).unwrap(), rng.random()));
        }
        _ => {
            app.filter = ["", "song", "1", "song 2"]
                .choose(rng)
                .copied()
                .unwrap()
                .into();
        }
    }
}

fn named_card(kind: &str, n: usize) -> Card {
    Card {
        uri: format!("spotify:{kind}:{n}"),
        name: format!("{kind} {n}"),
        subtitle: "me".into(),
        count: 3,
        ..Default::default()
    }
}

fn random_page(app: &App, rng: &mut StdRng, tracks: Vec<Track>) -> News {
    let key = app.page().to_owned();
    let key = if key == "search" {
        format!("search:{}", app.query.trim())
    } else {
        key
    };
    let shelves = if rng.random_bool(0.6) {
        vec![
            (
                "Your Artists".into(),
                (0..7).map(|n| named_card("artist", n)).collect(),
            ),
            (
                "Recently Played".into(),
                (0..tracks.len()).map(|n| named_card("album", n)).collect(),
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
        count: tracks.len() as u32,
        version: "v".into(),
        ..Default::default()
    };
    let stats = rng.random_bool(0.5).then(|| ArtistStats {
        monthly_listeners: rng.random(),
        plays: tracks.iter().map(|t| (t.uri.clone(), 1_000)).collect(),
        ..Default::default()
    });
    News::Page(
        key,
        Content {
            card,
            tracks,
            gaps: vec![],
            shelves,
            done: rng.random_bool(0.8),
            error,
            more_from: rng.random_bool(0.5).then_some(20),
            forgotten: rng.random_bool(0.5).then(|| Card {
                uri: "forgotten".into(),
                ..named_card("forgotten", 0)
            }),
            stats,
        },
    )
}

/// News about the page or the song on the screen.
fn news_for_window(app: &App, rng: &mut StdRng, songs: Vec<Track>) -> Option<News> {
    match rng.random_range(0..7) {
        0 | 1 => Some(random_page(app, rng, songs)),
        2 => app.lyrics.as_ref().map(|(uri, _)| {
            News::Lyrics(
                uri.clone(),
                Ok(Some(Lyrics {
                    lines: (0..songs.len() as u64)
                        .map(|n| (n * 90, format!("line {n}")))
                        .collect(),
                    synced: true,
                    ..Default::default()
                })),
            )
        }),
        3 => {
            let key = format!("search:{}", app.query.trim());
            let from = app.pages.get(&key).and_then(|page| page.more_from);
            from.map(|from| {
                let found = Content {
                    tracks: songs,
                    more_from: rng.random_bool(0.6).then_some(from + 20),
                    ..Default::default()
                };
                News::MoreResults(key, from, rng.random_bool(0.8).then_some(found))
            })
        }
        4 => Some(News::MoreTracksFailed(app.page().to_owned())),
        5 => Some(News::MoreTracks(app.page().to_owned(), songs, rng.random())),
        _ => Some(News::SongsRemoved(
            app.page().to_owned(),
            songs.into_iter().enumerate().collect(),
        )),
    }
}

fn random_news(rng: &mut StdRng, songs: Vec<Track>) -> Option<News> {
    match rng.random_range(5..20) {
        5 => Some(News::Queue(songs)),
        6 => Some(News::Player(Event::Queue(songs))),
        7 | 8 => Some(News::Player(Event::State(Playback {
            track: songs.first().cloned(),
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
            .choose(rng)
            .cloned()
            .unwrap(),
        ))),
        12 => Some(News::SleepEnded),
        14 => Some(News::PlayFailed),
        15 if rng.random_ratio(1, 4) => Some(News::SignedOut),
        16..=18 => Some(News::Account(Account {
            id: "me".into(),
            name: "me".into(),
            premium: true,
        })),
        19 => Some(News::Playlists(
            (0..songs.len() % 5)
                .map(|n| named_card("playlist", n))
                .collect(),
        )),
        _ => None,
    }
}

/// Returns whether there was a sorted or filtered list to check.
fn check_order(app: &App) -> bool {
    let Some(order) = &app.row_order else {
        return false;
    };
    let Some(page) = app.pages.get(&order.key) else {
        return false;
    };
    let filter = order.filter.to_lowercase();
    let words: Vec<String> = filter.split_whitespace().map(str::to_owned).collect();
    assert_eq!(
        order.rows,
        crate::ui::pages::matching_rows(&page.tracks, &words, order.sort)
    );
    true
}

/// Random input in windows of any size. For a longer run: GHOSTIFY_MONKEY=20000 cargo test
/// monkey
#[test]
fn a_monkey_at_the_window_breaks_nothing() {
    let steps = number_from_env("GHOSTIFY_MONKEY", 400);
    let seed = number_from_env("GHOSTIFY_SEED", 1);
    println!("seed {seed}");
    let mut rng = StdRng::seed_from_u64(seed);
    let mut bench = Bench::new();
    let small = egui::Context::default();
    theme::install(&small);
    let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
    let mut orders_checked = 0;
    let mut size = vec2(1200.0, 770.0);
    for _ in 0..steps {
        let events = random_input(&mut rng, size);
        let (first, count) = (rng.random_range(0..10), rng.random_range(0..30));
        let some = songs.iter().skip(first).take(count).cloned().collect();
        let ctx = bench.ctx.clone();
        let app = &mut bench.app;
        let news = match rng.random_range(0..40) {
            0..8 => {
                change_window(app, &mut rng, &mut size);
                None
            }
            8..15 => news_for_window(app, &mut rng, some),
            15..30 => random_news(&mut rng, some),
            _ => None,
        };
        if let Some(news) = news {
            app.handle_news(&ctx, news);
        }
        bench.time += rng.random_range(0.01..0.3);
        let input = |size, events| egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(bench.time),
            events,
            focused: true,
            ..Default::default()
        };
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
        orders_checked += usize::from(check_order(app));
        app.sent_asks.take();
    }
    println!("{orders_checked} sorted or filtered lists checked");
}
