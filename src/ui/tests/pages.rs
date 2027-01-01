//! Tests of the pages and of search.
use super::*;
use crate::core::ArtistStats;

#[test]
fn a_delayed_sign_in_says_why_instead_of_loading() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.account = None;
    bench.app.settings.client_id = "a".repeat(32);
    bench.app.open_page("home");
    bench.settle();
    assert!(bench.shows("Top Picks for You"));
    let why = "Spotify wants a break until 7:26 PM.";
    bench.app.handle_news(&ctx, News::SignInDelayed(why.into()));
    assert!(bench.shows(why) && !bench.shows("Top Picks for You"));

    bench.app.signed_out = true;
    bench.app.signing_in = true;
    bench.settle();
    assert!(bench.shows(why) && !bench.shows("Finish signing in in your browser."));

    bench
        .app
        .handle_news(&ctx, News::Account(Account::default()));
    bench.settle();
    assert!(bench.shows("Top Picks for You") && !bench.shows(why));
}

#[test]
fn more_search_results_load_at_the_end_of_the_page() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let key = "search:rain";
    let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
    let album = |n: usize| Card {
        uri: format!("spotify:album:{n}"),
        name: format!("Album {n}"),
        ..Default::default()
    };
    let found = |tracks: &[Track], albums: Range<usize>, more_from| Content {
        tracks: tracks.to_vec(),
        shelves: vec![("Albums".into(), albums.map(album).collect())],
        done: true,
        more_from,
        ..Default::default()
    };
    bench.app.query = "rain".into();
    bench.app.open_page("search");
    bench.app.handle_news(
        &ctx,
        News::Page(key.into(), found(&songs[..3], 0..2, Some(20))),
    );
    bench.step(vec![]);
    bench.asked();
    bench.app.more_results.clear();
    bench.step(vec![]);
    bench.step(vec![]);
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::LoadMoreResults(at, 20)] if at == key),
        "asked once: {asked:?}"
    );
    bench
        .app
        .handle_news(&ctx, News::MoreResults(key.into(), 20, None));
    bench.step(vec![]);
    assert!(
        bench.asked().is_empty(),
        "waits for the user after a failure"
    );
    bench.app.more_results.clear();
    let more = found(&songs[2..6], 1..4, None);
    bench
        .app
        .handle_news(&ctx, News::MoreResults(key.into(), 99, Some(more.clone())));
    assert_eq!(
        bench.app.pages[key].tracks.len(),
        3,
        "results of an older search"
    );
    bench
        .app
        .handle_news(&ctx, News::MoreResults(key.into(), 20, Some(more)));
    let page = &bench.app.pages[key];
    assert_eq!(page.tracks, songs[..6]);
    assert_eq!(page.shelves[0].1.len(), 4);
    bench.step(vec![]);
    assert!(bench.asked().is_empty(), "nothing is left to load");
}

#[test]
fn a_pasted_link_opens_its_page() {
    const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
    let mut bench = Bench::new();
    let mut paste = |text: String| {
        bench.app.query.clear();
        bench.app.focus_search = true;
        bench.step(vec![]);
        bench.step(vec![]);
        bench.step(vec![egui::Event::Paste(text)]);
        (bench.app.page().to_owned(), bench.app.query.clone())
    };
    let album = format!("spotify:album:{ID}");
    let link = format!("https://open.spotify.com/album/{ID}?si=5");
    assert_eq!(paste(link), (album.clone(), String::new()));
    let song = format!("https://open.spotify.com/track/{ID}?si=5");
    assert_eq!(paste(song.clone()), ("search".into(), song));
    assert_eq!(paste("rain".into()), ("search".into(), "rain".into()));
}

#[test]
fn only_finished_searches_are_remembered_and_can_be_repeated() {
    let mut bench = Bench::new();
    bench.app.focus_search = true;
    bench.step(vec![]);
    bench.step(vec![]);
    bench.step(vec![egui::Event::Text("rai".into())]);
    assert!(bench.app.settings.recent_searches.is_empty());
    bench.step(vec![egui::Event::Text("n".into())]);
    bench.press(Key::Enter, Default::default());
    assert_eq!(bench.app.settings.recent_searches, ["rain"]);
    for words in [
        "snow",
        "RAIN",
        "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC",
    ] {
        bench.app.query = words.into();
        bench.app.remember_search();
    }
    assert_eq!(bench.app.settings.recent_searches, ["RAIN", "snow"]);
    bench.app.query.clear();
    bench.app.open_page("spotify:playlist:0");
    bench.app.focus_search = true;
    for _ in 0..3 {
        bench.step(vec![]);
    }
    assert!(bench.app.recents_open);
    // The second row, below the search box and the menu's title.
    let snow = pos2(400.0, 26.0 + 18.0 + 6.0 + 6.0 + 26.0 + 34.0 + 25.0);
    bench.step(vec![egui::Event::PointerMoved(snow)]);
    bench.button(snow, true);
    bench.step(vec![]);
    bench.button(snow, false);
    assert_eq!(bench.app.query, "snow");
    assert_eq!(bench.app.page(), "search");
    assert_eq!(bench.app.settings.recent_searches, ["snow", "RAIN"]);
    assert!(!bench.app.recents_open);
}

#[test]
fn a_radio_starts_from_a_songs_menu_and_shows_its_name() {
    /// Clicks every spot below a right-click on the first song, reopening the menu each time.
    fn radio_from_menu(bench: &mut Bench) -> Option<String> {
        (1..12).find_map(|n| {
            let at = row(0);
            bench.press(Key::Escape, Default::default());
            bench.step(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                bench.step(vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
            bench.step(vec![]);
            let item = at + vec2(30.0, 14.0 * n as f32);
            bench.step(vec![egui::Event::PointerMoved(item)]);
            bench.button(item, true);
            bench.button(item, false);
            bench.asked().into_iter().find_map(|ask| match ask {
                Ask::Play { context, .. } if is_radio(&context) => Some(context),
                _ => None,
            })
        })
    }
    let mut bench = Bench::new();
    let radio = "spotify:station:track:0";
    assert_eq!(radio_from_menu(&mut bench).as_deref(), Some(radio));
    bench.app.playback.track = Some(Track::default());
    bench.app.playback.context = radio.into();
    assert_eq!(bench.app.playback_source().unwrap(), "Song 0 Radio");
    bench.app.playback.context = "spotify:station:track:7".into();
    assert_eq!(bench.app.playback_source().unwrap(), "a radio");

    let mut bench = Bench::new();
    bench.app.route = Some(Device::default());
    assert_eq!(radio_from_menu(&mut bench), None);
}

#[test]
fn liking_a_song_bursts_and_unliking_does_not() {
    let mut bench = Bench::new();
    let uri = "spotify:track:1";
    bench.app.toggle_like(uri);
    let burst = bench.app.like_burst.as_ref().unwrap();
    assert!(burst.progress(uri).is_some());
    assert!(burst.progress("spotify:track:2").is_none());
    bench.app.toggle_like(uri);
    assert!(bench.app.like_burst.is_none());
}

#[test]
fn a_flying_cover_is_dropped_when_its_page_fails_or_closes() {
    let mut bench = Bench::new();
    let page = "spotify:playlist:0";
    let fly = |bench: &mut Bench| {
        bench.app.cover_flight = Some(motion::CoverFlight {
            page: page.into(),
            url: String::new(),
            from: Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
            started_at: Instant::now(),
            target: None,
        });
        bench.step(vec![]);
    };
    fly(&mut bench);
    let target = bench.app.cover_flight.as_ref().unwrap().target.unwrap();
    assert_eq!(target.width(), 208.0);
    bench.app.pages.get_mut(page).unwrap().error = Some("Offline".into());
    bench.step(vec![]);
    assert!(bench.app.cover_flight.is_none());
    bench.app.pages.get_mut(page).unwrap().error = None;
    fly(&mut bench);
    bench.app.open_page("settings");
    bench.step(vec![]);
    assert!(bench.app.cover_flight.is_none());
}

#[test]
fn an_album_can_be_saved_and_let_go_again() {
    let mut bench = Bench::new();
    bench.app.open_page("spotify:album:a");
    let card = Card {
        uri: "spotify:album:a".into(),
        name: "A".into(),
        count: 1,
        ..Default::default()
    };
    let track = Track {
        uri: "spotify:track:1".into(),
        ..Default::default()
    };
    bench.app.pages.insert(
        card.uri.clone(),
        Content {
            card,
            tracks: vec![track],
            done: true,
            ..Default::default()
        },
    );
    assert!(
        bench
            .asked()
            .iter()
            .any(|a| matches!(a, Ask::CheckLiked(uri) if uri == "spotify:album:a"))
    );
    bench.settle();
    for on in [true, false] {
        bench.step(vec![egui::Event::PointerMoved(pos2(785.0, 240.0))]);
        bench.button(pos2(785.0, 240.0), true);
        bench.button(pos2(785.0, 240.0), false);
        let asked = bench.asked();
        assert!(
            matches!(
                &asked[..],
                [Ask::Like(uris, now)] if uris[..] == ["spotify:album:a"] && *now == on
            ),
            "{on} {asked:?}"
        );
        assert_eq!(bench.app.is_saved("spotify:album:a"), Some(on));
    }
    assert_eq!(
        (
            bench.app.is_saved("spotify:playlist:0"),
            bench.app.is_saved("spotify:playlist:2"),
            bench.app.is_saved("spotify:playlist:9")
        ),
        (None, Some(true), Some(false))
    );
}

#[test]
fn the_forgotten_songs_card_opens_a_list_that_plays_in_its_own_order() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let songs = bench.app.pages["spotify:playlist:0"].tracks.clone();
    let card = Card {
        uri: "forgotten".into(),
        name: "Forgotten Songs".into(),
        ..Default::default()
    };
    let home = Content {
        tracks: songs[..5].to_vec(),
        forgotten: Some(card.clone()),
        done: true,
        ..Default::default()
    };
    bench.app.open_page("home");
    bench.app.handle_news(&ctx, News::Page("home".into(), home));
    bench.settle();
    bench.click(("pick", 1usize));
    assert_eq!(bench.app.page(), "forgotten");
    let list = Content {
        card,
        tracks: songs[10..].to_vec(),
        done: true,
        ..Default::default()
    };
    bench
        .app
        .handle_news(&ctx, News::Page("forgotten".into(), list));
    bench.settle();
    bench.asked();
    bench.app.selection = ("forgotten".into(), [2].into());
    bench.press(Key::Enter, Default::default());
    let asked = bench.asked();
    let [
        Ask::Play {
            context, around, ..
        },
        ..,
    ] = &asked[..]
    else {
        panic!("{asked:?}");
    };
    assert_eq!((context.as_str(), around.len()), ("", 28));
    assert_eq!(around[0], "spotify:track:12");
}

#[test]
fn new_releases_go_below_recently_played_and_open() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let shelf = |name: &str| {
        let card = Card {
            uri: format!("spotify:album:{name}"),
            name: format!("{name} album"),
            ..Default::default()
        };
        (name.to_owned(), vec![card])
    };
    let page = |shelves| Content {
        shelves,
        done: true,
        ..Default::default()
    };
    let home = page(vec![shelf("Recently Played"), shelf("Your Artists")]);
    bench.app.open_page("home");
    bench.app.handle_news(&ctx, News::Page("home".into(), home));
    bench.settle();
    assert!(!bench.shows("New Releases"));
    let releases = page(vec![shelf("New Releases")]);
    bench
        .app
        .handle_news(&ctx, News::Page(NEW_RELEASES.into(), releases));
    bench.settle();
    let titles = ["Recently Played", "New Releases", "Your Artists"];
    let shown: Vec<_> = bench
        .draw(vec![])
        .iter()
        .filter_map(|drawn| match &drawn.shape {
            egui::Shape::Text(t) => titles.into_iter().find(|title| t.galley.text() == *title),
            _ => None,
        })
        .collect();
    assert_eq!(shown, titles);
    let id = Id::unique(("shelf", "home".to_owned(), "New Releases"));
    bench.click_id(id.with("spotify:album:New Releases"));
    assert_eq!(bench.app.page(), "spotify:album:New Releases");
    assert!(bench.app.pages.contains_key(NEW_RELEASES));
}

#[test]
fn an_artist_has_monthly_listeners_and_play_counts() {
    let mut bench = Bench::new();
    let key = "spotify:artist:0";
    let mut page = bench.app.pages["spotify:playlist:0"].clone();
    page.card = Card {
        uri: key.into(),
        name: "Artist 0".into(),
        ..Default::default()
    };
    page.tracks[1].album.name = "A very long name ".repeat(20);
    page.stats = Some(ArtistStats {
        monthly_listeners: 47_464_489,
        plays: vec![("spotify:track:1".into(), 3_345_789_786)],
        ..Default::default()
    });
    bench.app.pages.insert(key.into(), page);
    bench.app.open_page(key);
    bench.settle();
    assert!(bench.shows("47,464,489 monthly listeners"));
    assert!(bench.shows("3,345,789,786"));
    assert!(!bench.cut_off().iter().any(|text| text.starts_with("3,")));

    bench.app.open_page("spotify:playlist:0");
    bench.settle();
    assert!(!bench.shows("3,345,789,786"), "only on artist pages");

    bench.app.pages.get_mut(key).unwrap().stats = None;
    bench.app.open_page(key);
    bench.settle();
    assert!(bench.shows("Artist 0") && !bench.shows("3,345,789,786"));
}
