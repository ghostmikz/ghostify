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
