//! Tests of the lists of songs.
use super::*;
use crate::ui::pages::SLIM_HEADER_HEIGHT;

#[test]
fn a_sorted_or_filtered_list_keeps_up_with_its_songs() {
    let mut bench = Bench::new();
    let key = "spotify:playlist:0";
    let shown = |bench: &mut Bench| {
        bench.step(vec![]);
        let rows = &bench.app.row_order.as_ref().unwrap().rows;
        rows.iter()
            .map(|&row| bench.app.pages[key].tracks[row].name.clone())
            .collect::<Vec<_>>()
    };
    bench.app.sort = Some((Sort::Title, false));
    assert_eq!(shown(&mut bench)[0], "Song 9");
    let ctx = bench.ctx.clone();
    let extra = Track {
        name: "Song 99".into(),
        uri: "spotify:track:99".into(),
        ..Default::default()
    };
    bench
        .app
        .handle_news(&ctx, News::MoreTracks(key.into(), vec![extra], true));
    assert_eq!(shown(&mut bench)[0], "Song 99");
    bench.app.removed_rows = Some((key.into(), vec![40]));
    bench.step(vec![]);
    assert_eq!(shown(&mut bench)[0], "Song 9");
    let mut page = bench.app.pages[key].clone();
    page.tracks[3].name = "Zebra".into();
    bench.app.handle_news(&ctx, News::Page(key.into(), page));
    assert_eq!(shown(&mut bench)[0], "Zebra");
    bench.app.filter = "zeb".into();
    assert_eq!(shown(&mut bench), ["Zebra"]);
    bench.app.filter = "song 1".into();
    assert_eq!(shown(&mut bench).len(), 13);
    bench.app.sort = None;
    assert_eq!(shown(&mut bench)[0], "Song 1");
}

#[test]
fn a_removed_song_can_be_put_back_with_the_button_or_ctrl_z() {
    for use_keyboard in [false, true] {
        let mut bench = Bench::new();
        let ctx = bench.ctx.clone();
        let playlist = "spotify:playlist:0";
        bench.asked();
        bench.app.removed_rows = Some((playlist.into(), vec![3, 7]));
        bench.step(vec![]);
        assert_eq!(bench.songs(), ["0", "1", "2", "4", "5", "6"]);
        let asked = bench.asked();
        let [Ask::RemoveFromPlaylist { songs, .. }] = &asked[..] else {
            panic!("{asked:?}");
        };
        let places: Vec<usize> = songs.iter().map(|(place, _)| *place).collect();
        assert_eq!(places, [3, 7]);
        assert!(bench.app.toasts.is_empty(), "offered before it was removed");
        bench
            .app
            .handle_news(&ctx, News::SongsRemoved(playlist.into(), songs.clone()));
        bench.step(vec![]);
        std::thread::sleep(Duration::from_millis(250));
        bench.step(vec![]);
        if use_keyboard {
            bench.press(Key::Z, egui::Modifiers::COMMAND);
        } else {
            let area = ctx
                .memory(|m| m.area_rect(Id::unique(("toast button", 0usize))))
                .unwrap();
            bench.step(vec![egui::Event::PointerMoved(area.center())]);
            bench.button(area.center(), true);
            bench.button(area.center(), false);
        }
        let asked = bench.asked();
        assert!(
            matches!(&asked[..], [Ask::RestoreSongs { key, songs }]
                if key == playlist && songs.len() == 2 && songs[1].0 == 7),
            "{use_keyboard} {asked:?}"
        );
        assert!(bench.app.toasts.is_empty());
    }
}

#[test]
fn unliking_from_the_liked_page_offers_an_undo_that_likes_again() {
    let mut bench = Bench::new();
    let page = bench.app.pages["spotify:playlist:0"].clone();
    bench.app.open_page("liked");
    bench.app.pages.insert("liked".into(), page);
    bench.app.removed_rows = Some(("liked".into(), vec![3]));
    bench.step(vec![]);
    assert_eq!(bench.app.liked.get("spotify:track:3"), Some(&false));
    assert_eq!(bench.app.toasts.len(), 1);
    bench.asked();
    bench.app.press_toast_button(0);
    assert_eq!(bench.app.liked.get("spotify:track:3"), Some(&true));
    assert!(matches!(&bench.asked()[..], [Ask::RestoreSongs { key, .. }] if key == "liked"));
}

#[test]
fn chosen_songs_stay_the_same_songs_when_the_list_changes() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.step(vec![egui::Event::PointerMoved(row(2))]);
    bench.button(row(2), true);
    bench.button(row(2), false);
    assert_eq!(bench.app.selection.1, [2].into());
    let mut page = bench.app.pages["spotify:playlist:0"].clone();
    page.tracks.insert(
        0,
        Track {
            uri: "spotify:track:new".into(),
            ..Default::default()
        },
    );
    bench
        .app
        .handle_news(&ctx, News::Page("spotify:playlist:0".into(), page));
    bench.asked();
    bench.step(vec![egui::Event::Key {
        key: Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    assert!(
        !bench
            .asked()
            .iter()
            .any(|a| matches!(a, Ask::RemoveFromPlaylist { songs, .. }
            if songs.len() != 1 || songs[0].1.uri != "spotify:track:2"))
    );
}

#[test]
fn removing_one_copy_of_a_song_leaves_the_others() {
    let mut bench = Bench::new();
    let key = "spotify:playlist:0";
    let page = bench.app.pages.get_mut(key).unwrap();
    page.tracks[5] = page.tracks[3].clone();
    bench.asked();
    bench.app.selection = (key.into(), [5].into());
    bench.press(Key::Delete, Default::default());
    assert_eq!(bench.songs(), ["0", "1", "2", "3", "4", "6"]);
    assert_eq!(bench.app.pages[key].card.count, 39);
    let asked = bench.asked();
    assert!(
        matches!(&asked[..], [Ask::RemoveFromPlaylist { songs, copies_left, .. }]
            if songs.len() == 1 && songs[0].0 == 5
                && copies_left.len() == 1 && copies_left[0].0 == 3),
        "{asked:?}"
    );
}

#[test]
fn songs_stay_on_a_playlist_that_is_still_loading() {
    let mut bench = Bench::new();
    let key = "spotify:playlist:0";
    bench.app.pages.get_mut(key).unwrap().done = false;
    bench.asked();
    bench.app.selection = (key.into(), [5].into());
    bench.press(Key::Delete, Default::default());
    assert_eq!(bench.app.pages[key].tracks.len(), 40);
    assert!(bench.asked().is_empty());
    assert_eq!(bench.app.toasts.len(), 1);
}

#[test]
fn the_count_follows_songs_taken_off_liked_songs() {
    let mut bench = Bench::new();
    let page = Content {
        card: Card {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            count: 40,
            ..Default::default()
        },
        ..bench.app.pages["spotify:playlist:0"].clone()
    };
    bench.app.open_page("liked");
    bench.app.pages.insert("liked".into(), page);
    bench.settle();
    bench.app.selection = ("liked".into(), [1, 3].into());
    bench.step(vec![egui::Event::Key {
        key: Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }]);
    let page = &bench.app.pages["liked"];
    assert_eq!((page.tracks.len(), page.card.count), (38, 38));
}

#[test]
fn songs_stay_on_a_playlist_whose_end_didnt_load_and_it_can_be_tried_again() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let key = "spotify:playlist:0";
    let page = bench.app.pages.get_mut(key).unwrap();
    page.done = false;
    page.tracks.truncate(4);
    bench.settle();
    assert!(bench.shows("Loading more"));
    let news = News::MoreTracksFailed(key.into());
    bench.app.handle_news(&ctx, news);
    bench.asked();
    bench.app.selection = (key.into(), [2].into());
    bench.press(Key::Delete, Default::default());
    assert_eq!(bench.app.pages[key].tracks.len(), 4);
    assert!(bench.asked().is_empty());
    let button = middle_of(&mut bench, "Try again");
    bench.step(vec![egui::Event::PointerMoved(button)]);
    bench.button(button, true);
    bench.button(button, false);
    assert!(matches!(&bench.asked()[..], [Ask::Load(page)] if page == key));
    assert!(bench.shows("Loading more"));
    let failed = Content {
        error: Some("no internet".into()),
        done: true,
        ..Default::default()
    };
    bench.app.handle_news(&ctx, News::Page(key.into(), failed));
    assert_eq!(bench.app.pages[key].tracks.len(), 4);
    assert!(bench.shows("Try again"));
}

#[test]
fn a_playlist_of_somebody_with_the_same_name_isnt_the_users_own() {
    let bench = Bench::new();
    let is_own = |owner: serde_json::Value| {
        let playlist = serde_json::json!({"uri": "spotify:playlist:x", "owner": owner});
        bench
            .app
            .is_own_playlist(&Card::from_api(&playlist).unwrap())
    };
    assert!(!is_own(
        serde_json::json!({"id": "other", "display_name": "me"})
    ));
    assert!(is_own(
        serde_json::json!({"id": "me", "display_name": "Old name"})
    ));
    assert!(is_own(
        serde_json::json!({"id": "me", "display_name": null})
    ));
}

#[test]
fn the_header_shrinks_into_a_bar_that_stays_at_the_top() {
    let mut bench = Bench::new();
    let key = "spotify:playlist:0";
    assert!(bench.shows("Shuffle") && bench.shows("40 songs"));
    bench.app.next_scroll = Some((key.into(), 800.0));
    bench.step(vec![]);
    bench.step(vec![]);
    assert!(!bench.shows("Shuffle") && !bench.shows("Find in list"));
    let play = middle_of(&mut bench, "Play");
    assert!(play.y < TOP_BAR_HEIGHT + SLIM_HEADER_HEIGHT, "{play}");

    // The songs under the bar can't be clicked through it.
    let beside_play = play - vec2(200.0, 0.0);
    bench.step(vec![egui::Event::PointerMoved(beside_play)]);
    bench.button(beside_play, true);
    bench.button(beside_play, false);
    assert!(bench.app.selection.1.is_empty());

    bench.asked();
    bench.step(vec![egui::Event::PointerMoved(play)]);
    bench.button(play, true);
    bench.button(play, false);
    assert!(!bench.asked().is_empty());
    bench.app.next_scroll = Some((key.into(), 0.0));
    bench.step(vec![]);
    bench.step(vec![]);
    assert!(bench.shows("Shuffle"));
}

#[test]
fn the_mark_beside_the_scroll_bar_goes_to_the_playing_song() {
    let mut bench = Bench::new();
    let mark = Id::unique("song-mark");
    let row = Id::unique(("row", "spotify:playlist:0", 30_usize));
    assert!(bench.ctx.read_response(mark).is_none());
    play_a_song(&mut bench);
    let playing = bench.app.pages["spotify:playlist:0"].tracks[30].clone();
    bench.app.playback.track = Some(playing);
    bench.step(vec![]);
    assert!(bench.ctx.read_response(row).is_none());
    bench.click_id(mark);
    for _ in 0..20 {
        bench.step(vec![]);
    }
    let song = bench.ctx.read_response(row).unwrap().rect.center();
    let middle = (TOP_BAR_HEIGHT + SLIM_HEADER_HEIGHT + bench.size.y - PLAYER_BAR_HEIGHT) / 2.0;
    assert!((song.y - middle).abs() < 5.0, "{song} {middle}");

    bench.app.playback.track.as_mut().unwrap().uri = "spotify:track:elsewhere".into();
    bench.step(vec![]);
    bench.step(vec![]);
    assert!(bench.ctx.read_response(mark).is_none());
}

#[test]
fn explicit_songs_have_an_e_after_their_name() {
    let mut bench = Bench::new();
    assert!(!bench.shows("E"));
    let page = bench.app.pages.get_mut("spotify:playlist:0").unwrap();
    page.tracks[1].explicit = true;
    page.tracks[1].name = "A very long name ".repeat(20);
    bench.step(vec![]);
    let mark = middle_of(&mut bench, "E");
    let album = middle_of(&mut bench, "Album");
    assert!(mark.x < album.x, "{mark} {album}");
}

#[test]
fn the_name_never_touches_the_buttons_while_the_header_shrinks() {
    let mut bench = Bench::new();
    for size in [vec2(1200.0, 770.0), vec2(600.0, 600.0)] {
        bench.size = size;
        bench.settle();
        for scrolled in (0..200).step_by(10) {
            let key = "spotify:playlist:0".to_owned();
            bench.app.next_scroll = Some((key, scrolled as f32));
            bench.step(vec![]);
            let drawn = bench.draw(vec![]);
            let places = |text: &str| -> Vec<Rect> {
                let texts = drawn.iter().filter_map(|drawn| match &drawn.shape {
                    egui::Shape::Text(t) if t.galley.text() == text => {
                        Some(t.visual_bounding_rect())
                    }
                    _ => None,
                });
                texts.collect()
            };
            // The sidebar has the name too, further left.
            let name = *places("List 0").last().unwrap();
            for play in places("Play") {
                let button = play.expand2(vec2(30.0, 12.0));
                assert!(!button.intersects(name), "{size} {scrolled}: {name} {play}");
            }
        }
    }
}

#[test]
fn typing_in_the_filter_goes_on_after_scrolling() {
    let mut bench = Bench::new();
    let key = "spotify:playlist:0";
    let filter = Id::unique(("filter", key));
    bench.ctx.memory_mut(|m| m.request_focus(filter));
    bench.step(vec![egui::Event::Text("song".into())]);
    assert_eq!(bench.app.filter, "song");
    bench.app.next_scroll = Some((key.into(), 800.0));
    bench.step(vec![]);
    bench.step(vec![]);
    assert!(!bench.shows("40 songs"));
    bench.step(vec![egui::Event::Text(" 3".into())]);
    assert_eq!(bench.app.filter, "song 3");
}
