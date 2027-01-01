//! Tests of the lyrics.
use super::*;
use crate::lyrics::Word;

/// A song with one line, whose words are sung one second after the other.
fn sing(bench: &mut Bench, position_ms: u64, playing: bool) {
    bench.app.settings.visualizer = Visualizer::Off;
    bench.app.playback = Playback {
        track: Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        }),
        position_ms,
        playing,
        ..Default::default()
    };
    bench.app.playback_updated_at = Instant::now();
    let word = |start, start_ms| Word {
        start,
        start_ms,
        end_ms: start_ms + 1000,
    };
    let lyrics = Lyrics {
        lines: vec![(10_000, "one two".into()), (60_000, "three".into())],
        words: vec![vec![word(0, 10_000), word(4, 11_000)], vec![]],
        synced: true,
        ..Default::default()
    };
    bench.app.lyrics = Some(("spotify:track:1".into(), Some(Ok(Some(lyrics)))));
    bench.app.side_panel = Side::Lyrics;
    bench.app.player_open = true;
}

/// How bright the first and the last letter of the line are.
fn brightness(bench: &mut Bench) -> [u8; 2] {
    let drawn = bench.draw(vec![]);
    let line = drawn.iter().rev().find_map(|drawn| match &drawn.shape {
        egui::Shape::Text(text) if text.galley.text() == "one two" => Some(text.galley.clone()),
        _ => None,
    });
    let visuals = &line.unwrap().rows[0].row.visuals;
    let letters = &visuals.mesh.vertices[visuals.glyph_vertex_range.clone()];
    [letters[0].color.a(), letters.last().unwrap().color.a()]
}

#[test]
fn words_light_up_as_they_are_sung() {
    let mut bench = Bench::new();
    let at = |bench: &mut Bench, position_ms| {
        sing(bench, position_ms, false);
        for _ in 0..30 {
            bench.step(vec![]);
        }
        brightness(bench)
    };
    let [first, last] = at(&mut bench, 11_000);
    assert!(first > last + 80, "{first} {last}");
    let [first, last] = at(&mut bench, 13_000);
    assert!(first == last && first > 200, "{first} {last}");
}

#[test]
fn the_window_draws_every_frame_only_while_words_are_sung() {
    let mut bench = Bench::new();
    let pause_at = |bench: &mut Bench, position_ms, playing| {
        sing(bench, position_ms, playing);
        for _ in 0..40 {
            bench.step(vec![]);
        }
        bench.next_frame_in.as_millis()
    };
    assert_eq!(pause_at(&mut bench, 10_500, true), 0);
    assert!(pause_at(&mut bench, 10_500, false) > 100, "paused");
    assert!(pause_at(&mut bench, 30_000, true) > 100, "a long pause");
}

#[test]
fn resizing_the_window_adds_no_letters_of_odd_sizes() {
    let mut bench = Bench::new();
    sing(&mut bench, 0, false);
    for synced in [true, false] {
        if let Some((_, Some(Ok(Some(lyrics))))) = &mut bench.app.lyrics {
            lyrics.synced = synced;
        }
        for width in (1000..1500).step_by(7) {
            bench.size.x = width as f32;
            for drawn in bench.draw(vec![]) {
                if let egui::Shape::Text(text) = drawn.shape
                    && ["one two", "three"].contains(&text.galley.text())
                {
                    let size = text.galley.job.sections[0].format.font_id.size;
                    assert_eq!(size.fract(), 0.0, "{size} in a window of {width}");
                }
            }
        }
    }
}

#[test]
fn the_letters_take_up_a_limited_space() {
    let limit = |side| {
        let mut input = egui::RawInput {
            max_texture_side: side,
            ..Default::default()
        };
        limit_letters(&mut input);
        input.max_texture_side
    };
    assert_eq!(limit(Some(16_384)), Some(LARGEST_TEXTURE));
    assert_eq!(limit(Some(2048)), Some(2048), "an old graphics chip");
    assert_eq!(limit(None), None, "egui keeps the one it knows");
}

/// Holds a button below the lyrics for some frames. They only show while the pointer is there, left
/// and right of how far the words are moved.
fn hold_timing_button(bench: &mut Bench, now: &str, side: f32, frames: usize) {
    let lyrics = middle_of(bench, "one two");
    bench.step(vec![egui::Event::PointerMoved(lyrics)]);
    for _ in 0..5 {
        bench.step(vec![]);
    }
    let at = middle_of(bench, now) + vec2(44.0 * side, 0.0);
    bench.step(vec![egui::Event::PointerMoved(at)]);
    bench.button(at, true);
    for _ in 0..frames {
        bench.step(vec![]);
    }
    bench.button(at, false);
}

#[test]
fn the_words_of_one_song_can_be_moved() {
    let mut bench = Bench::new();
    bench.app.settings.lyrics_offset_ms = 300;
    sing(&mut bench, 10_500, false);
    bench.settle();
    assert!(!bench.shows("+0.0 s"), "only while the pointer is there");
    hold_timing_button(&mut bench, "+0.0 s", 1.0, 0);
    hold_timing_button(&mut bench, "+0.1 s", 1.0, 0);
    assert_eq!(bench.app.total_lyrics_offset_ms(), 500);
    hold_timing_button(&mut bench, "+0.2 s", -1.0, 0);
    assert_eq!(bench.app.total_lyrics_offset_ms(), 400);
    assert_eq!(bench.app.settings.lyrics_offset_ms, 300);

    let song = bench.app.playback.track.as_mut().unwrap();
    song.uri = "spotify:track:2".into();
    assert_eq!(bench.app.total_lyrics_offset_ms(), 300, "another song");
    sing(&mut bench, 10_500, false);
    assert_eq!(
        bench.app.total_lyrics_offset_ms(),
        400,
        "the first one again"
    );

    hold_timing_button(&mut bench, "+0.1 s", 0.0, 0);
    assert!(bench.app.settings.song_lyrics_offsets_ms.is_empty());
    assert!(bench.shows("+0.0 s"));
}

#[test]
fn words_that_are_moved_later_light_up_later() {
    let mut bench = Bench::new();
    let [as_written, moved] = [0, 2000].map(|offset_ms| {
        let song = "spotify:track:1".to_owned();
        let offsets = &mut bench.app.settings.song_lyrics_offsets_ms;
        offsets.insert(song, offset_ms);
        sing(&mut bench, 12_500, false);
        for _ in 0..30 {
            bench.step(vec![]);
        }
        brightness(&mut bench)
    });
    let [first, last] = as_written;
    assert!(first == last && first > 200, "{as_written:?}");
    let [first, last] = moved;
    assert!(first > last + 80, "only the first word: {moved:?}");
}

#[test]
fn holding_a_timing_button_moves_the_words_further() {
    let mut bench = Bench::new();
    sing(&mut bench, 10_500, false);
    bench.settle();
    // Two seconds, of which the first 0.4 only count once.
    hold_timing_button(&mut bench, "+0.0 s", -1.0, 40);
    let moved = bench.app.total_lyrics_offset_ms();
    assert!((-2300..=-1900).contains(&moved), "{moved}");
    bench.settle();
    assert_eq!(bench.app.total_lyrics_offset_ms(), moved);
}

#[test]
fn holding_a_timing_button_at_the_limit_saves_nothing() {
    let mut bench = Bench::new();
    sing(&mut bench, 10_500, false);
    let song = "spotify:track:1".to_owned();
    let offsets = &mut bench.app.settings.song_lyrics_offsets_ms;
    offsets.insert(song, 15_000);
    bench.settle();
    bench.app.sent_asks.take();
    hold_timing_button(&mut bench, "+15.0 s", 1.0, 40);
    assert_eq!(bench.app.total_lyrics_offset_ms(), 15_000);
    assert!(bench.app.sent_asks.take().is_empty());
}

#[test]
fn lyrics_without_times_have_no_timing() {
    let mut bench = Bench::new();
    sing(&mut bench, 0, false);
    if let Some((_, Some(Ok(Some(lyrics))))) = &mut bench.app.lyrics {
        lyrics.synced = false;
    }
    bench.settle();
    let lyrics = middle_of(&mut bench, "one two");
    bench.step(vec![egui::Event::PointerMoved(lyrics)]);
    for _ in 0..5 {
        bench.step(vec![]);
    }
    assert!(!bench.shows("+0.0 s"));
}
