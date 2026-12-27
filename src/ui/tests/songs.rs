//! Tests of the lists of songs.
use super::*;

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
                .memory(|m| m.area_rect(Id::unique(("undo", 0usize))))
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
    bench.app.undo_removal(0);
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
