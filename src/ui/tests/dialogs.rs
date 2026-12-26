//! Tests of the questions and notices.
use super::*;
use crate::core::{NewCover, PlaylistEdit};

fn update(version: &str) -> News {
    News::Update(Update {
        version: version.into(),
        page: String::new(),
        changes: vec![("New".into(), vec!["Something nice.".into()])],
    })
}

#[test]
fn a_new_version_is_shown_until_the_user_skips_it() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.app.handle_news(&ctx, update("7.0.0"));
    assert!(bench.shows("Ghostify 7.0.0"));
    bench.click("update");
    bench.settle();
    assert!(bench.shows("Something nice."));
    bench.app.dialog = None;
    assert!(
        bench.shows("Ghostify 7.0.0"),
        "closing it isn't skipping it"
    );

    bench.app.settings.skipped_update = "7.0.0".into();
    assert!(!bench.shows("Ghostify 7.0.0"));
    bench.app.handle_news(&ctx, update("7.0.1"));
    assert!(bench.shows("Ghostify 7.0.1"));

    bench.app.settings.look_for_updates = false;
    bench.app.look_for_update(&ctx);
    assert!(!bench.shows("Ghostify 7.0.1"));
}

#[test]
fn updates_are_looked_for_once_in_a_while_and_never_when_switched_off() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    bench.asked();
    let looks = |bench: &mut Bench| {
        bench.app.look_for_update(&ctx);
        let asked = bench.asked();
        asked
            .iter()
            .filter(|a| matches!(a, Ask::LookForUpdate))
            .count()
    };
    assert_eq!(looks(&mut bench), 0, "not while it starts");
    bench.app.updates.next_look_at = Some(Instant::now());
    assert_eq!([looks(&mut bench), looks(&mut bench)], [1, 0]);
    bench.app.settings.look_for_updates = false;
    bench.app.updates.next_look_at = Some(Instant::now());
    assert_eq!(looks(&mut bench), 0);
}

#[test]
fn only_what_was_changed_about_a_playlist_is_sent() {
    let mut bench = Bench::new();
    let ctx = bench.ctx.clone();
    let edit = |bench: &mut Bench| {
        bench.app.playlists[0].description = "Old words".into();
        let form = PlaylistForm::new(&bench.app.playlists[0]);
        bench.app.dialog = Some(Dialog::Edit(form));
        bench.settle();
        bench.asked();
    };
    let sent = |bench: &mut Bench| {
        bench.press(Key::Enter, Default::default());
        assert!(bench.app.dialog.is_none());
        let mut asked = bench.asked();
        asked.retain(|ask| matches!(ask, Ask::EditPlaylist { .. }));
        asked.pop().map(|ask| match ask {
            Ask::EditPlaylist { uri, edit } => (uri, edit),
            _ => unreachable!(),
        })
    };
    let playlist = "spotify:playlist:0";

    edit(&mut bench);
    assert!(sent(&mut bench).is_none(), "nothing was changed");

    edit(&mut bench);
    bench.step(vec![egui::Event::Text("!".into())]);
    let name = Some("List 0!".to_owned());
    let expected = PlaylistEdit {
        name,
        ..Default::default()
    };
    assert_eq!(sent(&mut bench), Some((playlist.into(), expected)));

    edit(&mut bench);
    let cover = |jpeg| NewCover {
        jpeg,
        side: 1,
        pixels: vec![0; 3],
    };
    bench
        .app
        .receive_cover(&ctx, "spotify:playlist:1", Some(cover(vec![1])));
    bench
        .app
        .receive_cover(&ctx, playlist, Some(cover(vec![2])));
    let expected = PlaylistEdit {
        cover: Some(vec![2]),
        ..Default::default()
    };
    assert_eq!(sent(&mut bench), Some((playlist.into(), expected)));
}

#[test]
fn a_new_playlist_needs_a_name() {
    let mut bench = Bench::new();
    let uris = vec!["spotify:track:1".to_owned()];
    bench.app.dialog = Some(Dialog::New {
        uris: uris.clone(),
        name: " ".into(),
    });
    bench.settle();
    bench.asked();
    bench.press(Key::Enter, Default::default());
    assert!(bench.app.dialog.is_some() && bench.asked().is_empty());

    bench.settle();
    bench.step(vec![egui::Event::Text("Rain".into())]);
    bench.press(Key::Enter, Default::default());
    assert!(bench.app.dialog.is_none());
    let asked = bench.asked();
    let made = |ask: &Ask| matches!(ask, Ask::NewPlaylist { name, uris: songs } if name == "Rain" && *songs == uris);
    assert!(asked.iter().any(made), "{asked:?}");
}

/// Where this text is in the window.
fn middle_of(bench: &mut Bench, text: &str) -> Pos2 {
    let drawn = bench.draw(vec![]);
    let place = drawn.iter().find_map(|drawn| match &drawn.shape {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    place.unwrap()
}

#[test]
fn a_playlist_is_only_deleted_after_a_yes() {
    let mut bench = Bench::new();
    let playlist = bench.app.playlists[1].clone();
    for (button, left) in [("Cancel", 3), ("Delete", 2)] {
        bench.app.dialog = Some(Dialog::Drop(playlist.clone()));
        bench.settle();
        assert!(bench.shows("Delete List 1?"));
        bench.asked();
        let at = middle_of(&mut bench, button);
        bench.step(vec![egui::Event::PointerMoved(at)]);
        bench.button(at, true);
        bench.button(at, false);
        assert!(bench.app.dialog.is_none());
        assert_eq!(bench.app.playlists.len(), left);
        let asked = bench.asked();
        let is_deleted = asked.iter().any(|a| matches!(a, Ask::UnfollowPlaylist(_)));
        assert_eq!(is_deleted, button == "Delete");
    }
}
