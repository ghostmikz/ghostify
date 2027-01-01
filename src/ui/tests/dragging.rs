//! Tests of dragging songs, windows and the place in a song.
use super::*;

#[test]
fn holding_the_button_after_a_drag_is_not_another_drag() {
    let mut bench = Bench::new();
    let (title, elsewhere) = (pos2(320.0, 14.0), pos2(600.0, 500.0));
    bench.settle();
    bench.step(vec![egui::Event::PointerMoved(title)]);
    bench.button(title, true);
    for x in [340.0, 360.0] {
        bench.step(vec![egui::Event::PointerMoved(pos2(x, 14.0))]);
    }
    assert_eq!(bench.app.dragged_window, Some(ViewportId::ROOT));
    bench.button(pos2(360.0, 14.0), false);
    bench.step(vec![egui::Event::PointerMoved(elsewhere)]);
    bench.button(elsewhere, true);
    bench.step(vec![]);
    assert_eq!(bench.app.dragged_window, None);
}

#[test]
fn dragging_through_the_song_is_not_undone_by_the_other_window() {
    let mut bench = Bench::new();
    bench.app.playback.track = Some(Track {
        uri: "spotify:track:1".into(),
        duration_ms: 200_000,
        ..Default::default()
    });
    let ctx = bench.ctx.clone();
    bench.app.open_mini(&ctx);
    bench.app.mini_hidden_frames = 0;
    bench.step(vec![]);
    let seek_bar = pos2(600.0, 770.0 - PLAYER_BAR_HEIGHT / 2.0 + 23.0);
    bench.step(vec![egui::Event::PointerMoved(seek_bar)]);
    bench.button(seek_bar, true);
    for x in [610.0, 630.0, 650.0] {
        bench.step(vec![egui::Event::PointerMoved(pos2(x, seek_bar.y))]);
        let held = bench.app.seeking;
        assert!(held.is_some());
        draw_mini_beside_big(&mut bench);
        assert_eq!(bench.app.seeking, held);
    }
    bench.button(pos2(650.0, seek_bar.y), false);
    assert_eq!(bench.app.seeking, None);
    assert!(
        bench
            .asked()
            .iter()
            .any(|a| matches!(a, Ask::Player(Cmd::Seek(_))))
    );
}

#[test]
fn a_drag_whose_window_closed_is_forgotten() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.playback.track = Some(Track::default());
    bench.app.open_mini(&ctx);
    bench.app.seeking = Some(0.5);
    bench.app.seeking_in = mini_viewport_id();
    bench.step(vec![]);
    assert_eq!(bench.app.seeking, None);
}

#[test]
fn songs_can_be_dragged_within_a_list_and_onto_others() {
    let mut bench = Bench::new();
    bench.asked();
    bench.drag(row(0), row(3) - vec2(0.0, 20.0));
    assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
    assert!(matches!(
        &bench.asked()[..],
        [Ask::MoveInPlaylist { version, moves, .. }]
            if version == "v1" && moves[..] == [(0, 1, 3)]
    ));
    // No reordering until Spotify confirms the previous move.
    bench.drag(row(0), row(3));
    assert!(bench.asked().is_empty());
    assert_eq!(bench.songs(), ["1", "2", "0", "3", "4", "5"]);
    bench.app.reorder_pending = false;
    // Own playlist, Liked Songs, someone else's playlist, and the source playlist.
    bench.drag(row(1), list(2));
    assert!(matches!(
        &bench.asked()[..],
        [Ask::AddToPlaylist { playlist, uris, allow_copies: false }]
            if playlist.uri == "spotify:playlist:1" && uris[..] == ["spotify:track:2"]
    ));
    bench.drag(row(1), list(0));
    assert!(
        matches!(&bench.asked()[..], [Ask::Like(uris, true)] if uris[..] == ["spotify:track:2"])
    );
    bench.drag(row(1), list(3));
    bench.drag(row(1), list(1));
    assert!(bench.asked().is_empty() && bench.app.dragged.is_none());
    bench.app.sort = Some((Sort::Title, true));
    bench.drag(row(0), row(3));
    assert!(bench.asked().is_empty());
    bench.app.sort = None;
    for _ in 0..2 {
        bench.button(row(2), true);
        bench.button(row(2), false);
    }
    assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
}
