//! Tests of the "Add to playlist" menu and of adding songs a playlist already has.
use super::*;

fn bench_with(playlists: &[&str]) -> Bench {
    let mut bench = Bench::new();
    let card = |(n, name): (usize, &&str)| Card {
        uri: format!("spotify:playlist:{n}"),
        name: name.to_string(),
        subtitle: "me".into(),
        ..Default::default()
    };
    bench.app.playlists = playlists.iter().enumerate().map(card).collect();
    bench.settle();
    bench.asked();
    bench
}

/// Where the menu shows this text. The sidebar lists the playlists too, but is drawn before it.
fn in_menu(bench: &mut Bench, text: &str) -> Option<Pos2> {
    let drawn = bench.draw(vec![]);
    let mut places = drawn.iter().filter_map(|drawn| match &drawn.shape {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    places.rfind(|at| at.x > 560.0)
}

fn press_at(bench: &mut Bench, at: Pos2, button: egui::PointerButton) {
    bench.step(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        bench.step(vec![egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Default::default(),
        }]);
    }
}

fn open_menu(bench: &mut Bench) {
    press_at(bench, row(2), egui::PointerButton::Secondary);
    let item = in_menu(bench, "Add to playlist").unwrap();
    for _ in 0..4 {
        bench.step(vec![egui::Event::PointerMoved(item)]);
    }
}

fn type_text(bench: &mut Bench, text: &str) {
    for letter in text.chars() {
        bench.step(vec![egui::Event::Text(letter.into())]);
    }
    bench.step(vec![]);
}

const NAMES: [&str; 3] = ["Morning", "Night Drive", "Nightcore"];

#[test]
fn typing_right_after_opening_the_menu_finds_a_playlist() {
    let mut bench = bench_with(&NAMES);
    open_menu(&mut bench);
    for name in NAMES {
        assert!(in_menu(&mut bench, name).is_some(), "{name}");
    }
    type_text(&mut bench, "NIGHT d");
    assert!(in_menu(&mut bench, "Morning").is_none());
    assert!(in_menu(&mut bench, "Nightcore").is_none());
    let found = in_menu(&mut bench, "Night Drive").unwrap();
    press_at(&mut bench, found, egui::PointerButton::Primary);
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::AddToPlaylist { playlist, uris, allow_copies: false }]
            if playlist.name == "Night Drive" && uris[..] == ["spotify:track:2"]),
        "{asked:?}"
    );
    bench.step(vec![]);
    assert!(in_menu(&mut bench, "Add to playlist").is_none());
}

#[test]
fn enter_picks_the_first_playlist_found() {
    let mut bench = bench_with(&NAMES);
    open_menu(&mut bench);
    bench.press(Key::Enter, Default::default());
    assert!(bench.asked().is_empty());
    bench.step(vec![egui::Event::PointerMoved(row(20))]);
    bench.press(Key::Escape, Default::default());
    bench.settle();

    open_menu(&mut bench);
    type_text(&mut bench, "night");
    bench.press(Key::Enter, Default::default());
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::AddToPlaylist { playlist, .. }]
            if playlist.name == "Night Drive"),
        "{asked:?}"
    );
}

#[test]
fn the_menu_stays_open_while_searching_and_starts_empty_the_next_time() {
    let mut bench = bench_with(&NAMES);
    open_menu(&mut bench);
    let field = in_menu(&mut bench, "Find a playlist").unwrap();
    press_at(&mut bench, field, egui::PointerButton::Primary);
    type_text(&mut bench, "zzz");
    assert!(in_menu(&mut bench, "No playlist with that name").is_some());
    assert!(in_menu(&mut bench, "New playlist").is_some());
    press_at(&mut bench, pos2(700.0, 30.0), egui::PointerButton::Primary);
    bench.settle();
    assert!(in_menu(&mut bench, "New playlist").is_none());
    open_menu(&mut bench);
    assert!(in_menu(&mut bench, "Morning").is_some());
    assert!(in_menu(&mut bench, "Find a playlist").is_some());
    assert!(
        bench
            .asked()
            .iter()
            .all(|a| !matches!(a, Ask::AddToPlaylist { .. }))
    );
}

#[test]
fn a_song_that_is_already_there_can_be_added_anyway() {
    let mut bench = bench_with(&NAMES);
    let ctx = bench.ctx.clone();
    let playlist = bench.app.playlists[1].clone();
    let uris = vec!["spotify:track:2".to_owned()];
    let news = || News::AlreadyInPlaylist(playlist.clone(), uris.clone());
    bench.app.handle_news(&ctx, news());
    // Asking twice shows one message, and undo has nothing to do with it.
    bench.app.handle_news(&ctx, news());
    assert_eq!(bench.app.toasts.len(), 1);
    bench.press(Key::Z, egui::Modifiers::COMMAND);
    assert!(bench.asked().is_empty());
    bench.step(vec![egui::Event::ModifiersChanged(Default::default())]);
    assert!(bench.shows("Already in Night Drive"));
    let button = middle_of(&mut bench, "Add anyway");
    press_at(&mut bench, button, egui::PointerButton::Primary);
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::AddToPlaylist { playlist, uris, allow_copies: true }]
            if playlist.name == "Night Drive" && uris[..] == ["spotify:track:2"]),
        "{asked:?}"
    );
    assert!(bench.app.toasts.is_empty());
    let all = News::AlreadyInPlaylist(playlist, vec!["a".into(), "b".into()]);
    bench.app.handle_news(&ctx, all);
    assert!(bench.shows("All 2 songs are already in Night Drive"));
}

#[test]
fn enter_without_a_match_keeps_the_keyboard_in_the_search() {
    let mut bench = bench_with(&NAMES);
    press_at(&mut bench, row(2), egui::PointerButton::Primary);
    bench.asked();
    open_menu(&mut bench);
    type_text(&mut bench, "zzz");
    bench.press(Key::Enter, Default::default());
    // These would pause the music and take the chosen song off the playlist.
    bench.press(Key::Space, Default::default());
    bench.press(Key::Delete, Default::default());
    bench.step(vec![]);
    let asked = bench.asked();
    assert!(asked.is_empty(), "{asked:?}");
    for _ in 0..3 {
        bench.press(Key::Backspace, Default::default());
    }
    type_text(&mut bench, "morn");
    assert!(in_menu(&mut bench, "Morning").is_some());
    assert!(in_menu(&mut bench, "Nightcore").is_none());
}

#[test]
fn enter_in_the_search_doesnt_play_the_chosen_song() {
    let mut bench = bench_with(&NAMES);
    press_at(&mut bench, row(2), egui::PointerButton::Primary);
    assert_eq!(bench.app.selection.1, [2].into());
    bench.asked();
    open_menu(&mut bench);
    type_text(&mut bench, "night");
    bench.press(Key::Enter, Default::default());
    bench.step(vec![]);
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::AddToPlaylist { .. }]),
        "{asked:?}"
    );
}

#[test]
fn words_are_found_in_any_order() {
    let mut bench = bench_with(&NAMES);
    open_menu(&mut bench);
    type_text(&mut bench, "drive  night");
    assert!(in_menu(&mut bench, "Night Drive").is_some());
    assert!(in_menu(&mut bench, "Nightcore").is_none());
}

#[test]
fn a_short_list_of_playlists_is_shown_whole() {
    let names = ["Morning", "Шөнийн дуу", "夜に駆ける", "Last"];
    let mut bench = bench_with(&names);
    open_menu(&mut bench);
    for name in names {
        let drawn = bench.draw(vec![]);
        let is_whole = drawn.iter().rev().find_map(|drawn| match &drawn.shape {
            egui::Shape::Text(t) if t.galley.text() == name => {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                Some(drawn.clip_rect.y_range().contains(rect.bottom() - 1.0))
            }
            _ => None,
        });
        assert_eq!(is_whole, Some(true), "{name}");
    }
}

#[test]
fn the_search_lets_go_of_the_keyboard_when_the_menu_closes() {
    let mut bench = bench_with(&NAMES);
    play_a_song(&mut bench);
    open_menu(&mut bench);
    type_text(&mut bench, "morn");
    bench.press(Key::Enter, Default::default());
    bench.step(vec![]);
    bench.step(vec![]);
    bench.asked();
    bench.press(Key::Space, Default::default());
    let asked = bench.asked();
    assert!(matches!(&asked[..], [Ask::Player(Cmd::Pause)]), "{asked:?}");

    open_menu(&mut bench);
    let new = in_menu(&mut bench, "New playlist").unwrap();
    press_at(&mut bench, new, egui::PointerButton::Primary);
    bench.step(vec![]);
    type_text(&mut bench, "Rain");
    assert!(
        matches!(&bench.app.dialog, Some(Dialog::New { name, .. }) if name == "Rain"),
        "the name went somewhere else"
    );
}
