//! Tests of how often the window draws.
use super::*;

#[test]
fn the_playing_bars_keep_moving_without_redrawing_the_window_too_often() {
    let mut bench = Bench::new();
    play_a_song(&mut bench);
    for focused in [true, false] {
        bench.focused = focused;
        for _ in 0..20 {
            bench.step(vec![]);
        }
        let pause = bench.next_frame_in.as_millis();
        assert!((40..70).contains(&pause), "{pause} ms, focused: {focused}");
    }
}

#[test]
fn only_the_strip_draws_at_half_rate() {
    let mut bench = Bench::new();
    play_a_song(&mut bench);
    bench.app.settings.look = Look::Vinyl;
    bench.app.mini = true;
    let mut pause_at = |size: Vec2| {
        let mut pause = Duration::ZERO;
        for _ in 0..20 {
            bench.time += 0.05;
            bench.app.mini_visibility = 1.0;
            let mut input = egui::RawInput {
                viewport_id: mini_viewport_id(),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                time: Some(bench.time),
                ..Default::default()
            };
            input.viewports.entry(mini_viewport_id()).or_default();
            let app = &mut bench.app;
            let mut output = bench.ctx.run_ui(input, |ui| app.draw_mini_window(ui));
            output.textures_delta.clear();
            pause = output.viewport_output[&mini_viewport_id()].repaint_delay;
        }
        pause.as_millis()
    };
    let strip = pause_at(vec2(340.0, 80.0));
    assert!((10..35).contains(&strip), "{strip} ms");
    assert_eq!(pause_at(vec2(360.0, 520.0)), 0);
}

#[test]
fn the_bars_on_the_playing_song_move_until_it_is_paused() {
    let mut bench = Bench::new();
    bench.app.settings.visualizer = Visualizer::Off;
    bench.app.playback.track = Some(Track {
        uri: "spotify:track:1".into(),
        duration_ms: 200_000,
        ..Default::default()
    });
    // Heights of the accent-coloured shapes in the number column.
    let bars = |bench: &mut Bench| {
        bench.time += 0.05;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))),
            time: Some(bench.time),
            ..Default::default()
        };
        let app = &mut bench.app;
        let mut out = bench
            .ctx
            .clone()
            .run_ui(input, |ui| app.draw_main_window(ui));
        out.textures_delta.clear();
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == ACCENT && r.rect.width() < 3.0 => {
                    Some(r.rect.height())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    bench.app.playback.playing = true;
    for _ in 0..10 {
        bars(&mut bench);
    }
    let (one, two) = (bars(&mut bench), bars(&mut bench));
    assert!(one.len() == 5 && one != two, "{one:?} {two:?}");
    bench.app.playback.playing = false;
    for _ in 0..10 {
        bars(&mut bench);
    }
    assert!(
        bars(&mut bench)
            .iter()
            .all(|tall| (tall - 2.2).abs() < 0.01)
    );
}
