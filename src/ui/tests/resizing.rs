//! Tests of small windows, and of windows that get another size.
use super::*;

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
