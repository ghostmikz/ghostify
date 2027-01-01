//! Tests of what a page shows until it has loaded.
use super::*;

const KNOWN: &str = "spotify:playlist:1";
const UNKNOWN: &str = "spotify:album:x";

/// Opens a page and waits, without anything coming in for it.
fn wait_for(bench: &mut Bench, key: &str) {
    bench.app.open_page(key);
    bench.settle();
}

fn rects(bench: &mut Bench) -> Vec<Rect> {
    let drawn = bench.draw(vec![]);
    let rects = drawn.iter().filter_map(|drawn| match &drawn.shape {
        egui::Shape::Rect(shape) => Some(shape.rect),
        _ => None,
    });
    rects.collect()
}

fn song_covers(bench: &mut Bench) -> Vec<Rect> {
    let mut covers = rects(bench);
    covers.retain(|r| r.size() == Vec2::splat(42.0));
    covers
}

fn failure() -> Content {
    Content {
        error: Some("no internet".into()),
        done: true,
        ..Default::default()
    }
}

#[test]
fn a_known_playlist_can_be_played_before_its_songs_are_there() {
    let mut bench = Bench::new();
    wait_for(&mut bench, KNOWN);
    assert!(bench.shows("40 songs") && bench.shows("Shuffle") && bench.shows("Title"));
    bench.asked();
    let play = middle_of(&mut bench, "Play");
    bench.step(vec![egui::Event::PointerMoved(play)]);
    bench.button(play, true);
    bench.button(play, false);
    assert!(matches!(&bench.asked()[..], [Ask::Play { context, .. }] if context == KNOWN));
}

#[test]
fn a_short_playlist_gets_no_more_shapes_than_it_has_songs() {
    let mut bench = Bench::new();
    bench.app.playlists[1].count = 3;
    wait_for(&mut bench, KNOWN);
    assert_eq!(song_covers(&mut bench).len(), 3);
}

#[test]
fn the_songs_take_the_places_of_the_shapes() {
    let mut bench = Bench::new();
    let shown = song_covers(&mut bench);
    assert!(shown.len() > 5);
    bench.app.pages.clear();
    let shapes = song_covers(&mut bench);
    assert_eq!(shapes[..shown.len()], shown);
}

#[test]
fn an_unknown_page_doesnt_make_up_a_number_of_songs() {
    let mut bench = Bench::new();
    wait_for(&mut bench, UNKNOWN);
    assert!(!bench.shows("0 songs") && !bench.shows("Play"));
    wait_for(&mut bench, "liked");
    assert!(!bench.shows("0 songs") && bench.shows("Play"));
}

#[test]
fn the_shapes_stay_inside_the_page() {
    let mut bench = Bench::new();
    for width in [460.0, 700.0, 1200.0] {
        bench.size.x = width;
        for key in [
            "home",
            "library",
            "liked",
            KNOWN,
            UNKNOWN,
            "spotify:artist:x",
            "replay:short_term",
        ] {
            wait_for(&mut bench, key);
            let end = rects(&mut bench)
                .iter()
                .map(|r| r.right())
                .fold(0.0, f32::max);
            assert!(end <= width, "{key} ends at {end} of {width}");
        }
    }
}

#[test]
fn songs_come_in_one_after_the_other_only_after_a_wait() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let page = bench.app.pages["spotify:playlist:0"].clone();
    wait_for(&mut bench, KNOWN);
    let news = News::Page(KNOWN.into(), page.clone());
    bench.app.handle_news(&ctx, news);
    assert!(bench.app.page_came_at.is_some());
    bench.app.page_came_at = Some(Instant::now() - Duration::from_millis(100));
    assert!(bench.app.arrival(&ctx, 0) > bench.app.arrival(&ctx, 3));
    bench.settle();
    bench.settle();
    assert_eq!(bench.app.arrival(&ctx, 40), 1.0);

    // This one was saved, so it is there at once.
    let saved = "spotify:playlist:2";
    bench.app.open_page(saved);
    bench.step(vec![]);
    bench.app.handle_news(&ctx, News::Page(saved.into(), page));
    assert_eq!(bench.app.arrival(&ctx, 0), 1.0);
}

#[test]
fn a_page_that_fails_keeps_what_is_known_of_it() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    wait_for(&mut bench, KNOWN);
    let news = News::Page(KNOWN.into(), failure());
    bench.app.handle_news(&ctx, news);
    assert!(bench.shows("no internet") && bench.shows("40 songs") && bench.shows("Play"));

    wait_for(&mut bench, UNKNOWN);
    let news = News::Page(UNKNOWN.into(), failure());
    bench.app.handle_news(&ctx, news);
    assert!(bench.shows("no internet") && bench.shows("Try again") && !bench.shows("Play"));
}

#[test]
fn a_page_that_loads_doesnt_grow_while_it_scrolls() {
    let mut bench = Bench::new();
    let most = (bench.size.y / 54.0).ceil() as usize;
    for key in ["liked", "search:rain", "spotify:artist:x"] {
        wait_for(&mut bench, key);
        for _ in 0..4 {
            bench.app.next_scroll = Some((key.into(), 5000.0));
            bench.step(vec![]);
        }
        let shown = song_covers(&mut bench).len();
        assert!(shown <= most, "{key} has {shown} rows");
    }
}

#[test]
fn new_releases_wait_for_the_rest_of_home() {
    let mut bench = Bench::new();
    let releases = Content {
        shelves: vec![("New Releases".into(), vec![Card::default()])],
        done: true,
        ..Default::default()
    };
    bench.app.pages.insert(NEW_RELEASES.into(), releases);
    wait_for(&mut bench, "home");
    assert!(bench.shows("Listen Now") && !bench.shows("New Releases"));
}

#[test]
fn shapes_show_as_many_songs_as_the_page_will() {
    let mut bench = Bench::new();
    bench.size.y = 1400.0;
    wait_for(&mut bench, "spotify:artist:x");
    assert_eq!(song_covers(&mut bench).len(), 10);
    bench.app.query = "rain".into();
    wait_for(&mut bench, "search");
    assert_eq!(song_covers(&mut bench).len(), 8);
}

/// Saves a picture and waits until it can be drawn.
fn load_cover(bench: &mut Bench) -> String {
    let file = bench.root.join("cover.png");
    std::fs::create_dir_all(&bench.root).unwrap();
    let picture = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 40]));
    picture.save(&file).unwrap();
    let url = format!("file://{}", file.display());
    for _ in 0..200 {
        if bench.app.covers.get(&url).is_some() {
            return url;
        }
        std::thread::sleep(Duration::from_millis(10));
        bench.app.covers.update(&bench.ctx);
    }
    panic!("the cover didn't load");
}

/// How often the cover is drawn at the size it has in the header.
fn big_covers(bench: &mut Bench, url: &str) -> usize {
    let texture = bench.app.covers.get(url).unwrap().texture.id();
    let drawn = bench.draw(vec![]);
    let covers = drawn.iter().filter(|drawn| {
        drawn.shape.texture_id() == texture && drawn.shape.visual_bounding_rect().width() > 150.0
    });
    covers.count()
}

/// Whether the page has the colour of its cover at the top.
fn is_colored(bench: &mut Bench) -> bool {
    let drawn = bench.draw(vec![]);
    drawn.iter().any(|drawn| {
        let size = drawn.shape.visual_bounding_rect().size();
        matches!(drawn.shape, egui::Shape::Mesh(_)) && size.x > 500.0 && size.y == 380.0
    })
}

#[test]
fn a_page_that_fails_keeps_its_cover_and_its_color() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let cover = load_cover(&mut bench);
    let card = &mut bench.app.playlists[1];
    card.art.medium = cover.clone();
    card.art.large = "http://nowhere/large".into();
    let card = card.clone();
    let from = Rect::from_min_size(pos2(500.0, 400.0), Vec2::splat(160.0));
    bench.app.start_cover_flight(&card, from);
    wait_for(&mut bench, KNOWN);
    assert_eq!(big_covers(&mut bench, &cover), 1);
    assert!(is_colored(&mut bench));
    bench
        .app
        .handle_news(&ctx, News::Page(KNOWN.into(), failure()));
    assert_eq!(big_covers(&mut bench, &cover), 1);
    assert!(is_colored(&mut bench));
}
