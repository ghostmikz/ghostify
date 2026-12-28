//! Tests of the mini player beside the big window.
use super::*;

#[test]
fn the_mini_player_opens_in_the_corner_above_the_player_bar() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    assert_eq!(bench.app.place_for_mini(&ctx), None);

    bench.window = Some(Rect::from_min_size(pos2(300.0, 100.0), vec2(1200.0, 770.0)));
    bench.step(vec![]);
    let mini = Vec2::from(bench.app.mini_initial_size);
    let place = bench.app.place_for_mini(&ctx).unwrap();
    assert_eq!(place + mini, pos2(1480.0, 774.0));

    bench.app.queue_open = true;
    let beside_queue = bench.app.place_for_mini(&ctx).unwrap();
    assert_eq!(place.x - beside_queue.x, QUEUE_PANEL_WIDTH);

    bench.window = Some(Rect::from_min_size(pos2(300.0, 100.0), vec2(500.0, 300.0)));
    bench.step(vec![]);
    assert_eq!(bench.app.place_for_mini(&ctx), Some(pos2(300.0, 100.0)));
}

/// Draws the mini player for a while and returns what it asked of the big window.
fn draw_only_mini(bench: &mut Bench, seconds: f32) -> Vec<ViewportCommand> {
    let started_at = Instant::now();
    let mut asked = vec![];
    while started_at.elapsed().as_secs_f32() < seconds {
        std::thread::sleep(Duration::from_millis(10));
        bench.time += 0.01;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 452.0))),
            time: Some(bench.time),
            ..Default::default()
        };
        let app = &mut bench.app;
        let ctx = bench.ctx.clone();
        let mut out = ctx.run_ui(input, |ui| app.draw_mini_window(ui));
        out.textures_delta.clear();
        // Without real windows, everything goes to the big one.
        asked.extend(out.viewport_output.into_values().flat_map(|v| v.commands));
    }
    asked
}

#[test]
fn the_mini_player_closes_when_the_big_window_is_already_closed() {
    for big_closed in [false, true] {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.open_mini(&ctx);
        bench.app.big_closed_at = big_closed.then(Instant::now);
        draw_only_mini(&mut bench, 0.4);
        bench.app.set_mini(&ctx, false);
        // A busy computer draws fewer frames, and the fade takes a few of them.
        let started_at = Instant::now();
        let mut asked = draw_only_mini(&mut bench, 0.1);
        while bench.app.mini && started_at.elapsed().as_secs() < 10 {
            asked.extend(draw_only_mini(&mut bench, 0.1));
        }
        assert!(!bench.app.mini);
        let has_faded = bench.app.mini_visibility == 0.0;
        assert_eq!(has_faded, platform::MINI_PLAYER_FADES);
        let closes = asked.contains(&ViewportCommand::Close);
        assert_eq!(closes, big_closed, "a minimized window stays");
    }
}

#[test]
fn a_big_window_the_user_brought_back_outlives_the_mini_player() {
    for brought_back in [false, true] {
        let mut bench = Bench::new();
        bench.app.mini = true;
        bench.app.big_closed_at = Some(Instant::now() - Duration::from_secs(2));
        let mut input = egui::RawInput::default();
        input.viewports.entry(ViewportId::ROOT).or_default().focused = Some(brought_back);
        let app = &mut bench.app;
        let mut out = bench.ctx.clone().run_ui(input, |ui| {
            app.track_big_window(ui.ctx());
        });
        out.textures_delta.clear();
        assert_eq!(bench.app.big_closed_at.is_none(), brought_back);
    }
}

#[test]
fn draws_missed_before_the_window_was_wanted_dont_count() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.can_unminimize = false;
    bench.app.passes_without_drawing = 100;
    bench.app.show_big_window(&ctx);
    bench.app.replace_stuck_window(&ctx);
    assert!(!bench.app.reopening);
}

#[test]
fn a_window_the_system_can_bring_back_is_kept() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.can_unminimize = true;
    bench.app.show_big_window(&ctx);
    for _ in 0..50 {
        bench.app.replace_stuck_window(&ctx);
    }
    assert!(!bench.app.reopening);
}

#[test]
fn a_window_that_cant_come_back_is_replaced() {
    for (draws, from_mini) in [(true, false), (false, false), (false, true)] {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        bench.app.can_unminimize = false;
        bench.app.open_mini(&ctx);
        if from_mini {
            bench.app.expand_from_mini(&ctx);
        } else {
            bench.app.show_big_window(&ctx);
        }
        for _ in 0..10 {
            bench.app.replace_stuck_window(&ctx);
            if draws {
                bench.step(vec![]);
            }
        }
        assert_eq!(bench.app.reopening, !draws);
        if !draws {
            let dirs = dirs_in(&bench.root);
            let spare = App::new(&ctx, dirs, Settings::default(), false).unwrap();
            let app = Arc::new(Mutex::new(std::mem::replace(&mut bench.app, spare)));
            assert!(wait_in_tray(&app), "it opens again");
            let app = app.lock().unwrap();
            assert_eq!(app.mini, !from_mini);
            assert_eq!(app.player_open, from_mini);
        }
    }
}

#[test]
fn the_mini_player_rests_only_while_the_full_one_slides() {
    let mut bench = Bench::new();
    bench.step(vec![]);
    assert!(!bench.app.is_player_sliding());
    bench.app.player_open = true;
    bench.step(vec![]);
    bench.step(vec![]);
    assert!(bench.app.is_player_sliding());
    for _ in 0..20 {
        bench.step(vec![]);
    }
    assert!(bench.app.player_open && !bench.app.is_player_sliding());
}

#[test]
fn the_full_player_stays_open_beside_the_mini_one() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.player_open = true;
    for _ in 0..20 {
        bench.step(vec![]);
    }
    for is_mini in [true, false] {
        bench.app.set_mini(&ctx, is_mini);
        for _ in 0..20 {
            bench.step(vec![]);
        }
        assert!(bench.app.player_open);
    }
}

#[test]
fn the_big_player_opened_from_the_mini_one_closes_like_any_other() {
    for from_mini in [false, true] {
        let mut bench = Bench::new();
        bench.app.playback.track = Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        });
        let ctx = bench.ctx.clone();
        if from_mini {
            bench.app.open_mini(&ctx);
            bench.step(vec![]);
            bench.app.expand_from_mini(&ctx);
        } else {
            bench.app.player_open = true;
        }
        // The maximize button works while the player opens, is open and closes.
        let press = |bench: &mut Bench| {
            let pos = pos2(1200.0 - 58.0, 26.0);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let mut sent = vec![];
            for events in [
                vec![egui::Event::PointerMoved(pos)],
                vec![button(true)],
                vec![button(false)],
            ] {
                bench.time += 0.05;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 770.0))),
                    time: Some(bench.time),
                    events,
                    focused: true,
                    ..Default::default()
                };
                let app = &mut bench.app;
                let mut out = bench
                    .ctx
                    .clone()
                    .run_ui(input, |ui| app.draw_main_window(ui));
                out.textures_delta.clear();
                sent.extend(
                    out.viewport_output
                        .into_values()
                        .flat_map(|v| v.commands)
                        .filter(|c| {
                            !matches!(
                                c,
                                ViewportCommand::Minimized(false) | ViewportCommand::Focus
                            )
                        }),
                );
            }
            sent
        };
        let grow = [ViewportCommand::Maximized(true)];
        for _ in 0..2 {
            bench.step(vec![]);
        }
        assert_eq!(press(&mut bench), grow, "opening, from mini: {from_mini}");
        for _ in 0..20 {
            bench.step(vec![]);
        }
        assert!(bench.app.player_open);
        assert_eq!(press(&mut bench), grow, "open, from mini: {from_mini}");
        for _ in 0..20 {
            bench.step(vec![]);
        }
        bench.step(vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        assert!(!bench.app.player_open);
        assert_eq!(press(&mut bench), grow, "closing, from mini: {from_mini}");
    }
}
