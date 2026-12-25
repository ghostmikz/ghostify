//! Tests of the keyboard.
use super::*;

#[test]
fn shortcuts_work_while_a_button_has_the_focus() {
    let mut bench = Bench::new();
    bench.app.playback.playing = true;
    bench.app.playback.track = Some(Track {
        uri: "spotify:track:9".into(),
        duration_ms: 200_000,
        ..Default::default()
    });
    for _ in 0..4 {
        bench.press(Key::Tab, egui::Modifiers::NONE);
    }
    bench.step(vec![]);
    let focused = bench.ctx.memory(|m| m.focused());
    assert!(focused.is_some() && !bench.ctx.text_edit_focused());
    bench.asked();
    let page = bench.app.page().to_owned();
    bench.press(Key::Space, egui::Modifiers::NONE);
    bench.step(vec![]);
    let asked = bench.asked();
    assert!(matches!(asked[..], [Ask::Player(Cmd::Pause)]), "{asked:?}");
    assert_eq!(bench.app.page(), page, "Space pressed the button too");
    bench.press(Key::U, egui::Modifiers::COMMAND);
    assert!(bench.app.queue_open);
}

#[test]
fn tab_never_stops_at_the_empty_title_bar() {
    let mut bench = Bench::new();
    for _ in 0..30 {
        bench.press(Key::Tab, egui::Modifiers::NONE);
        bench.step(vec![]);
        let focused = bench.ctx.memory(|m| m.focused());
        let area = focused.and_then(|id| bench.ctx.read_response(id)).unwrap();
        assert!(area.rect.width() < 1000.0, "{:?}", area.rect);
    }
}

#[test]
fn a_question_mark_shows_the_shortcuts_unless_it_is_typed() {
    let mut bench = Bench::new();
    bench.press(Key::Questionmark, egui::Modifiers::SHIFT);
    assert!(bench.shows("Keyboard shortcuts"));
    bench.press(Key::Escape, egui::Modifiers::NONE);
    assert!(!bench.shows("Keyboard shortcuts"));

    bench.press(Key::F, egui::Modifiers::COMMAND);
    bench.step(vec![]);
    bench.press(Key::Questionmark, egui::Modifiers::SHIFT);
    assert!(!bench.shows("Keyboard shortcuts"));
    bench.press(Key::Slash, egui::Modifiers::COMMAND);
    assert!(bench.shows("Keyboard shortcuts"));
}

#[test]
fn a_held_key_presses_once() {
    let mut bench = Bench::new();
    bench.app.playback = Playback {
        track: Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        }),
        playing: true,
        ..Default::default()
    };
    bench.asked();
    let key = |key, repeat, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers,
    };
    let ctrl = egui::Modifiers::COMMAND;
    for i in 0..6 {
        bench.step(vec![key(Key::Space, i > 0, Default::default())]);
    }
    assert!(matches!(&bench.asked()[..], [Ask::Player(Cmd::Pause)]));
    for i in 0..6 {
        bench.step(vec![
            egui::Event::ModifiersChanged(ctrl),
            key(Key::ArrowRight, i > 0, ctrl),
        ]);
    }
    assert_eq!(
        bench
            .asked()
            .iter()
            .filter(|a| matches!(a, Ask::Player(Cmd::Next)))
            .count(),
        1
    );
}
