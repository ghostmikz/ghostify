//! Tests of how often the window draws.
use super::*;

/// Draws whenever the app asks for it, as the real windows do. `draw` returns the pause until the
/// next frame, but on Windows the pacer asks for most of them from a thread of its own.
fn frames_in_a_second(
    ctx: &egui::Context,
    window: ViewportId,
    mut draw: impl FnMut() -> Duration,
) -> u32 {
    const SECOND: Duration = Duration::from_secs(1);
    let started_at = Instant::now();
    let next_at = Arc::new(Mutex::new(started_at));
    let asked_at = next_at.clone();
    let ask = move |pause: Duration| {
        let at = Instant::now() + pause.min(SECOND);
        let mut next_at = lock(&asked_at);
        *next_at = at.min(*next_at);
    };
    let ask_from_a_thread = ask.clone();
    ctx.set_request_repaint_callback(move |info| {
        if info.viewport_id == window {
            ask_from_a_thread(info.delay);
        }
    });
    let mut frames = 0;
    while started_at.elapsed() < SECOND {
        if *lock(&next_at) > Instant::now() {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        *lock(&next_at) = Instant::now() + SECOND;
        ask(draw());
        frames += 1;
    }
    frames
}

#[test]
fn the_playing_bars_keep_moving_without_redrawing_the_window_too_often() {
    let mut bench = Bench::new();
    play_a_song(&mut bench);
    for focused in [true, false] {
        bench.focused = focused;
        for _ in 0..20 {
            bench.step(vec![]);
        }
        let ctx = bench.ctx.clone();
        let frames = frames_in_a_second(&ctx, ViewportId::ROOT, || {
            bench.step(vec![]);
            bench.next_frame_in
        });
        assert!((10..=25).contains(&frames), "{frames}, focused: {focused}");
    }
}

#[test]
fn only_the_strip_draws_at_half_rate() {
    let mut bench = Bench::new();
    play_a_song(&mut bench);
    bench.app.settings.look = Look::Vinyl;
    bench.app.mini = true;
    let ctx = bench.ctx.clone();
    let mut frames_at = |size: Vec2| {
        let mut draw = || {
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
            output.viewport_output[&mini_viewport_id()].repaint_delay
        };
        for _ in 0..20 {
            draw();
        }
        frames_in_a_second(&ctx, mini_viewport_id(), draw)
    };
    let strip = frames_at(vec2(340.0, 80.0));
    assert!((20..=60).contains(&strip), "{strip}");
    // Only the screen limits it.
    let full = frames_at(vec2(360.0, 520.0));
    assert!(full > 100, "{full}");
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

#[test]
fn a_page_that_never_loads_stops_moving() {
    let mut bench = Bench::new();
    bench.app.open_page("spotify:album:x");
    bench.settle();
    let ctx = bench.ctx.clone();
    let frames = |bench: &mut Bench| {
        frames_in_a_second(&ctx, ViewportId::ROOT, || {
            bench.step(vec![]);
            bench.next_frame_in
        })
    };
    let waiting = frames(&mut bench);
    assert!((8..=20).contains(&waiting), "{waiting}");
    bench.app.page_transition.1 -= Duration::from_secs(11);
    let given_up = frames(&mut bench);
    assert!(given_up <= 3, "{given_up}");
}
