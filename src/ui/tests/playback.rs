//! Tests of the player bar and the full player.
use super::*;

#[test]
fn a_report_from_before_a_jump_doesnt_undo_it() {
    let mut bench = Bench::new();
    let report = |position_ms| Playback {
        track: Some(Track {
            uri: "spotify:track:1".into(),
            duration_ms: 200_000,
            ..Default::default()
        }),
        position_ms,
        ..Default::default()
    };
    bench.app.apply_playback(report(10_000));
    bench.app.seek(150_000);
    bench.app.apply_playback(report(10_500));
    assert_eq!(bench.app.position(), 150_000);

    bench.app.apply_playback(report(150_300));
    assert_eq!(bench.app.position(), 150_300);

    // A song on repeat starts again right after a jump to its end.
    bench.app.seek(199_500);
    bench.app.apply_playback(report(0));
    assert_eq!(bench.app.position(), 0);
}

#[test]
fn every_record_can_be_picked_from_the_look_buttons_menu() {
    let mut bench = Bench::new();
    bench.app.settings.look = Look::Vinyl;
    bench.app.playback.track = Some(Track::default());
    bench.app.player_open = true;
    for _ in 0..30 {
        bench.step(vec![]);
    }
    let look_button = pos2(74.0, 28.0);
    bench.step(vec![egui::Event::PointerMoved(look_button)]);
    for pressed in [true, false] {
        bench.step(vec![egui::Event::PointerButton {
            pos: look_button,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    bench.settle();
    let mut picked = vec![];
    for (x, y) in (0..8).flat_map(|x| [(x, 0), (x, 1)]) {
        let at = pos2(110.0 + x as f32 * 54.0, 110.0 + y as f32 * 54.0);
        bench.step(vec![egui::Event::PointerMoved(at)]);
        bench.button(at, true);
        bench.button(at, false);
        if !picked.contains(&bench.app.settings.finish) {
            picked.push(bench.app.settings.finish);
        }
    }
    assert_eq!(picked.len(), 16, "{picked:?}");
    assert!(bench.app.player_open);
    assert_eq!(bench.app.settings.look, Look::Vinyl);
}

#[test]
fn the_phones_volume_isnt_kept_for_this_computer() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let state = |volume| {
        News::Player(Event::State(Playback {
            track: Some(Track {
                uri: "spotify:track:1".into(),
                ..Default::default()
            }),
            playing: true,
            active: true,
            volume,
            ..Default::default()
        }))
    };
    bench.app.handle_news(&ctx, state(35));
    assert_eq!(bench.app.settings.volume, 35);
    bench.app.handle_news(
        &ctx,
        News::Route(Some(Device {
            id: "p".into(),
            name: "Phone".into(),
            ..Default::default()
        })),
    );
    bench.app.handle_news(&ctx, state(100));
    assert_eq!(
        (bench.app.playback.volume, bench.app.settings.volume),
        (100, 35)
    );
    bench.app.set_volume(90, true);
    assert_eq!(
        (bench.app.playback.volume, bench.app.settings.volume),
        (90, 35)
    );
}

#[test]
fn falling_asleep_doesnt_leave_the_volume_down() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let state = |volume| {
        News::Player(Event::State(Playback {
            track: Some(Track {
                uri: "spotify:track:1".into(),
                ..Default::default()
            }),
            playing: true,
            active: true,
            volume,
            ..Default::default()
        }))
    };
    bench.app.handle_news(&ctx, state(60));
    bench.app.handle_news(&ctx, News::SleepEnded);
    std::thread::sleep(Duration::from_millis(1100));
    for volume in [40, 20, 6] {
        bench.app.handle_news(&ctx, state(volume));
    }
    assert_eq!(bench.app.settings.volume, 60);
}

#[test]
fn play_on_a_page_answers_at_once_and_only_names_a_song_it_knows() {
    for shuffle in [false, true] {
        let mut bench = Bench::new();
        bench.app.playback.shuffle = shuffle;
        let play = pos2(236.0 + 30.0 + 208.0 + 30.0 + 50.0, 242.0);
        bench.step(vec![egui::Event::PointerMoved(play)]);
        bench.button(play, true);
        bench.button(play, false);
        assert!(bench.asked().iter().any(|a| matches!(a, Ask::Play { .. })));
        assert_eq!(
            bench.app.playback.track.as_ref().map(|t| t.name.as_str()),
            (!shuffle).then_some("Song 0")
        );
    }
}

#[test]
fn while_the_phone_plays_the_list_from_here_isnt_shown() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench
        .app
        .handle_news(&ctx, News::Player(Event::Queue(vec![Track::default()])));
    bench
        .app
        .handle_news(&ctx, News::Route(Some(Device::default())));
    assert!(bench.app.queue.is_empty());
}

#[test]
fn every_artist_of_the_playing_song_can_be_opened() {
    let mut bench = Bench::new();
    let artist = |n: usize| Named {
        name: format!("Artist {n}"),
        uri: format!("spotify:artist:{n}"),
    };
    bench.app.playback.track = Some(Track {
        artists: (0..3).map(artist).collect(),
        ..Default::default()
    });
    for n in [0, 2] {
        bench.step(vec![]);
        let link = Id::unique("bar-song").with(("artist", n as usize));
        let at = bench.ctx.read_response(link).unwrap().rect.center();
        bench.step(vec![egui::Event::PointerMoved(at)]);
        bench.button(at, true);
        bench.button(at, false);
        assert_eq!(bench.app.page(), format!("spotify:artist:{n}"));
    }
}

#[test]
fn the_volume_shows_as_a_number_for_a_moment_after_it_changed() {
    let mut bench = Bench::new();
    assert!(!bench.shows("37%"));
    bench.app.set_volume(37, true);
    for _ in 0..5 {
        bench.step(vec![]);
    }
    assert!(bench.shows("37%"));
    std::thread::sleep(Duration::from_millis(1100));
    for _ in 0..5 {
        bench.step(vec![]);
    }
    assert!(!bench.shows("37%"));
}

/// How visible each of these texts is, in every frame until nothing moves anymore.
fn watch_texts(bench: &mut Bench, texts: [&str; 2]) -> Vec<[f32; 2]> {
    let mut seen = vec![];
    for _ in 0..40 {
        let drawn = bench.draw(vec![]);
        seen.push(texts.map(|text| {
            let shown = drawn.iter().filter_map(|drawn| match &drawn.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.fallback_color.to_normalized_gamma_f32()[3])
                }
                _ => None,
            });
            shown.fold(0.0, f32::max)
        }));
        std::thread::sleep(Duration::from_millis(10));
    }
    seen
}

fn song_of(name: &str, artist: &str) -> Track {
    Track {
        uri: format!("spotify:track:{name}"),
        name: name.into(),
        artists: vec![Named {
            name: artist.into(),
            ..Default::default()
        }],
        duration_ms: 200_000,
        ..Default::default()
    }
}

fn report_song(bench: &mut Bench, track: Track) {
    let playback = Playback {
        track: Some(track),
        ..Default::default()
    };
    let ctx = bench.ctx.clone();
    let news = News::Player(Event::State(playback));
    bench.app.handle_news(&ctx, news);
}

#[test]
fn the_name_of_a_song_fades_into_the_next_one_in_the_bar_and_the_full_player() {
    for player_open in [false, true] {
        let mut bench = Bench::new();
        bench.app.player_open = player_open;
        for texts in [["First", "Second"], ["Somebody", "Somebody else"]] {
            report_song(&mut bench, song_of("First", "Somebody"));
            bench.settle();
            report_song(&mut bench, song_of("Second", "Somebody else"));
            let seen = watch_texts(&mut bench, texts);
            // Slow computers draw only a few frames of the fade.
            let both_show =
                |[old, new]: &[f32; 2]| (0.1..0.9).contains(old) && (0.1..0.9).contains(new);
            assert!(seen[0][0] > 0.6 && seen[0][1] < 0.1, "{:?}", seen[0]);
            assert!(seen.iter().any(both_show), "{seen:?}");
            let [old, new] = seen[seen.len() - 1];
            assert!(old == 0.0 && new > 0.6, "{old} {new}");
        }
    }
}

#[test]
fn an_artist_who_also_made_the_next_song_stays_in_place() {
    let mut bench = Bench::new();
    report_song(&mut bench, song_of("First", "Somebody"));
    bench.settle();
    report_song(&mut bench, song_of("Second", "Somebody"));
    let seen = watch_texts(&mut bench, ["Somebody", "Second"]);
    let artist = seen[0][0];
    assert!(
        artist > 0.6 && seen.iter().all(|[now, _]| *now == artist),
        "{seen:?}"
    );
}

#[test]
fn a_paused_window_stops_drawing_once_the_name_has_faded() {
    let mut bench = Bench::new();
    report_song(&mut bench, song_of("First", "Somebody"));
    bench.settle();
    report_song(&mut bench, song_of("Second", "Somebody else"));
    bench.step(vec![]);
    assert!(bench.next_frame_in < Duration::from_millis(20));
    bench.settle();
    assert!(
        bench.next_frame_in > Duration::from_millis(200),
        "{:?}",
        bench.next_frame_in
    );
}

#[test]
fn the_name_of_a_song_fades_in_the_mini_player_too() {
    for size in [vec2(340.0, 452.0), vec2(340.0, 80.0)] {
        let mut bench = Bench::new();
        bench.app.mini = true;
        bench.app.mini_visibility = 1.0;
        report_song(&mut bench, song_of("First", "Somebody"));
        report_song(&mut bench, song_of("Second", "Somebody else"));
        std::thread::sleep(Duration::from_millis(150));
        let mut input = egui::RawInput {
            viewport_id: mini_viewport_id(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(bench.time),
            ..Default::default()
        };
        input.viewports.entry(mini_viewport_id()).or_default();
        let app = &mut bench.app;
        let mut output = bench
            .ctx
            .clone()
            .run_ui(input, |ui| app.draw_mini_window(ui));
        output.textures_delta.clear();
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|drawn| match &drawn.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        for text in ["First", "Second", "Somebody", "Somebody else"] {
            assert!(texts.contains(&text), "{text} {texts:?}");
        }
    }
}

/// Plays a song from a list and clicks "Playing from ..." in the full player.
fn open_source(bench: &mut Bench, context: &str, song: &str) {
    bench.app.playback.track = Some(Track {
        uri: song.into(),
        duration_ms: 200_000,
        ..Default::default()
    });
    bench.app.playback.context = context.into();
    bench.app.side_panel = Side::None;
    bench.app.player_open = true;
    bench.settle();
    // The player still slides into its place after the first one.
    bench.settle();
    bench.click("playing-from");
    assert!(!bench.app.player_open);
}

#[test]
fn the_list_a_song_plays_from_opens_at_that_song() {
    let mut bench = Bench::new();
    bench.app.filter = "nothing has this name".into();
    open_source(&mut bench, "spotify:playlist:0", "spotify:track:30");
    bench.settle();
    assert_eq!(bench.app.page(), "spotify:playlist:0");
    let row = Id::unique(("row", "spotify:playlist:0", 30_usize));
    assert!(bench.ctx.read_response(row).is_some());
}

/// Opens a list at its song 130, of which only the first 100 have loaded. Returns whether it goes
/// there when the others arrive, after the user did something else.
fn goes_to_a_late_song(meanwhile: fn(&mut Bench)) -> bool {
    let mut bench = Bench::new();
    let key = "spotify:playlist:1";
    open_source(&mut bench, key, "spotify:track:130");
    assert_eq!(bench.app.page(), key);
    let songs = |range: std::ops::Range<usize>| -> Vec<Track> {
        let song = |n| Track {
            uri: format!("spotify:track:{n}"),
            name: format!("Song {n}"),
            ..Default::default()
        };
        range.map(song).collect()
    };
    let first = Content {
        card: bench.app.playlists[1].clone(),
        tracks: songs(0..100),
        ..Default::default()
    };
    let ctx = bench.ctx.clone();
    bench.app.handle_news(&ctx, News::Page(key.into(), first));
    bench.settle();
    meanwhile(&mut bench);
    bench.settle();
    let others = News::MoreTracks(key.into(), songs(100..200), true);
    bench.app.handle_news(&ctx, others);
    bench.settle();
    bench.settle();
    assert!(!bench.app.goes_to_playing_song);
    let row = Id::unique(("row", key, 130_usize));
    bench.ctx.read_response(row).is_some()
}

#[test]
fn a_list_goes_to_the_playing_song_once_that_part_has_loaded() {
    assert!(goes_to_a_late_song(|_| {}));
}

#[test]
fn a_list_stays_where_the_user_went_while_it_loaded() {
    let turn_wheel = |bench: &mut Bench| {
        bench.step(vec![egui::Event::PointerMoved(row(2))]);
        bench.step(vec![egui::Event::MouseWheel {
            source: egui::MouseWheelSource::Wheel,
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -60.0),
            phase: egui::TouchPhase::Move,
            modifiers: Default::default(),
        }]);
    };
    assert!(!goes_to_a_late_song(turn_wheel));
    assert!(!goes_to_a_late_song(|bench| {
        let x = bench.size.x - 6.0;
        bench.drag(pos2(x, 90.0), pos2(x, 300.0));
    }));
    assert!(!goes_to_a_late_song(|bench| bench.drag(row(2), row(2))));
}

#[test]
fn a_radio_has_no_page_to_open() {
    let mut bench = Bench::new();
    play_a_song(&mut bench);
    bench.app.playback.context = "spotify:station:track:0".into();
    bench.app.side_panel = Side::None;
    bench.app.player_open = true;
    bench.settle();
    assert!(bench.shows("Playing from a radio"));
    let link = Id::unique("playing-from");
    assert!(bench.ctx.read_response(link).is_none());
}

#[test]
fn a_click_on_the_length_shows_the_time_left() {
    for (player_open, id) in [(false, "bar"), (true, "np")] {
        let mut bench = Bench::new();
        play_a_song(&mut bench);
        bench.app.playback.playing = false;
        bench.app.playback.position_ms = 65_900;
        bench.app.side_panel = Side::None;
        bench.app.player_open = player_open;
        bench.settle();
        bench.asked();
        assert!(bench.shows("1:05") && bench.shows("3:20"));
        bench.click((id, "length"));
        assert!(bench.shows("-2:15") && !bench.shows("3:20"));
        assert!(bench.app.settings.shows_time_left);
        bench.click((id, "length"));
        assert!(bench.shows("3:20"));
        assert!(bench.asked().is_empty(), "the song stays where it is");
    }
}
