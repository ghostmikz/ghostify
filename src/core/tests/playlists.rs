//! Tests of changing playlists and Liked Songs.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn big_playlist_edits_go_a_hundred_at_a_time() {
    let (core, _heard, seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            token()
        } else {
            (200, json!({"snapshot_id":"s"}))
        }
    })
    .await;
    let uris: Vec<String> = (0..230).map(|n| format!("spotify:track:{n}")).collect();
    edit_playlist(&core, Method::DELETE, "spotify:playlist:p", &uris)
        .await
        .unwrap();
    let log = lock(&seen).clone();
    let edits: Vec<_> = log
        .iter()
        .filter(|l| l.starts_with("DELETE /playlists/p/items "))
        .collect();
    assert_eq!(
        edits
            .iter()
            .map(|l| l.matches("spotify:track:").count())
            .collect::<Vec<_>>(),
        [100, 100, 30]
    );
    assert!(edits[0].contains(r#""items":[{"uri":"spotify:track:0"}"#));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_taken_off_a_list_doesnt_flash_back() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "DELETE /playlists/p/items" => (200, json!({"snapshot_id":"v2"})),
        "GET /playlists/p" => (
            200,
            json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v2"}),
        ),
        l if l.starts_with("GET /playlists/p/items") => songs_of(&["a", "c"]),
        l if l.starts_with("GET /me/tracks") => songs_of(&["a", "c"]),
        _ => (200, json!({})),
    })
    .await;
    for key in ["spotify:playlist:p", "liked"] {
        kept(&core, key, &["a", "b", "c"]);
    }
    let (ask, _tell) = live(&core);
    ask.send(Ask::RemoveFromPlaylist {
        playlist: "spotify:playlist:p".into(),
        songs: vec![(1, named("spotify:track:b"))],
        copies_left: vec![],
    })
    .unwrap();
    ask.send(Ask::Like(vec!["spotify:track:b".into()], false))
        .unwrap();
    nap(300).await;
    ask.send(Ask::Load("liked".into())).unwrap();
    nap(300).await;
    let pages: Vec<_> = heard
        .try_iter()
        .filter_map(|n| {
            if let News::Page(key, page) = n {
                Some((key, page))
            } else {
                None
            }
        })
        .collect();
    for key in ["spotify:playlist:p", "liked"] {
        let pages: Vec<_> = pages
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, p)| (uris(&p.tracks), p.card.count))
            .collect();
        assert!(
            !pages.is_empty()
                && pages
                    .iter()
                    .all(|p| *p == (vec!["spotify:track:a", "spotify:track:c"], 2)),
            "{key}: {pages:?}"
        );
    }
    done(&core);
}

/// A playlist that behaves like Spotify's: removing a song removes all its copies.
fn pretend_playlist(
    list: &Arc<Mutex<Vec<String>>>,
    most_adds: usize,
) -> impl Fn(&str, &str, usize) -> (u16, Value) + Send + Sync + 'static {
    let list = list.clone();
    move |line: &str, body: &str, times: usize| {
        let mut list = lock(&list);
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        match line {
            "POST /token" => token(),
            "DELETE /playlists/p/items" => {
                let gone = body["items"].as_array().unwrap();
                list.retain(|uri| gone.iter().all(|item| item["uri"] != uri.as_str()));
                (200, json!({}))
            }
            "POST /playlists/p/items" if times <= most_adds => {
                let place = body["position"].as_u64().unwrap() as usize;
                let uris = body["uris"].as_array().unwrap();
                let uris = uris.iter().map(|uri| uri.as_str().unwrap().to_owned());
                list.splice(place..place, uris);
                (200, json!({}))
            }
            "POST /playlists/p/items" => (403, json!({})),
            "GET /playlists/p" => (
                200,
                json!({"uri": "spotify:playlist:p", "snapshot_id": format!("new{times}")}),
            ),
            line if line.starts_with("GET /playlists/p/items") => {
                let names: Vec<&str> = list.iter().map(|uri| uri_id(uri)).collect();
                songs_of(&names)
            }
            _ => (200, json!({})),
        }
    }
}

fn list_of(names: &[&str]) -> Arc<Mutex<Vec<String>>> {
    let uri = |name: &&str| format!("spotify:track:{name}");
    Arc::new(Mutex::new(names.iter().map(uri).collect()))
}

fn placed(songs: &[(usize, &str)]) -> Vec<PlacedSong> {
    let song = |(place, name): &(usize, &str)| (*place, named(&format!("spotify:track:{name}")));
    songs.iter().map(song).collect()
}

fn names_in(list: &Mutex<Vec<String>>) -> String {
    lock(list).iter().map(|uri| uri_id(uri)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_one_copy_keeps_the_others_in_place_even_twice_in_a_row() {
    let list = list_of(&["a", "b", "a", "c", "a"]);
    let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, usize::MAX)).await;
    let key = "spotify:playlist:p";
    kept(&core, key, &["a", "b", "a", "c", "a"]);
    let (ask, _tell) = live(&core);
    ask.send(Ask::RemoveFromPlaylist {
        playlist: key.into(),
        songs: placed(&[(2, "a")]),
        copies_left: placed(&[(0, "a"), (4, "a")]),
    })
    .unwrap();
    ask.send(Ask::RemoveFromPlaylist {
        playlist: key.into(),
        songs: placed(&[(0, "a")]),
        copies_left: placed(&[(3, "a")]),
    })
    .unwrap();
    nap(500).await;
    assert_eq!(names_in(&list), "bca");
    let saved: Content = store::load_json(&core.page_path(key));
    assert_eq!(
        uris(&saved.tracks),
        ["spotify:track:b", "spotify:track:c", "spotify:track:a"]
    );
    let removed: Vec<_> = heard
        .try_iter()
        .filter_map(|news| match news {
            News::SongsRemoved(_, songs) => Some(songs),
            _ => None,
        })
        .collect();
    assert_eq!(removed, [placed(&[(2, "a")]), placed(&[(0, "a")])]);
    for songs in removed.into_iter().rev() {
        let key = key.into();
        ask.send(Ask::RestoreSongs { key, songs }).unwrap();
    }
    nap(500).await;
    assert_eq!(names_in(&list), "abaca");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_offers_the_copies_that_couldnt_be_put_back() {
    let list = list_of(&["a", "b", "a"]);
    let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, 0)).await;
    let key = "spotify:playlist:p";
    remove_from_playlist(
        core.clone(),
        key.into(),
        placed(&[(2, "a")]),
        placed(&[(0, "a")]),
    )
    .await;
    assert_eq!(names_in(&list), "b");
    let offered = heard.try_iter().find_map(|news| match news {
        News::SongsRemoved(_, songs) => Some(songs),
        _ => None,
    });
    assert_eq!(offered, Some(placed(&[(0, "a"), (2, "a")])));
    nap(200).await;
    done(&core);
}

fn offered_to_undo(heard: &std_mpsc::Receiver<News>) -> Vec<PlacedSong> {
    let songs = heard.try_iter().find_map(|news| match news {
        News::SongsRemoved(_, songs) => Some(songs),
        _ => None,
    });
    songs.unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_leaves_out_the_copies_that_are_already_back() {
    let list = list_of(&["a", "b", "a", "c", "a"]);
    let (core, heard, _seen, _cmds) = pretend(pretend_playlist(&list, 1)).await;
    let key = "spotify:playlist:p";
    let copies_left = placed(&[(0, "a"), (4, "a")]);
    remove_from_playlist(core.clone(), key.into(), placed(&[(2, "a")]), copies_left).await;
    assert_eq!(names_in(&list), "abc");
    assert_eq!(offered_to_undo(&heard), placed(&[(2, "a"), (4, "a")]));
    nap(200).await;
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_spotify_refused_to_remove_arent_offered_to_undo() {
    let names: Vec<String> = (0..150).map(|n| format!("{n:03}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let list = list_of(&names);
    let answer = pretend_playlist(&list, usize::MAX);
    let (core, heard, _seen, _cmds) = pretend(move |line, body, times| {
        if line.starts_with("DELETE") && times == 2 {
            return (403, json!({}));
        }
        answer(line, body, times)
    })
    .await;
    let all: Vec<_> = names.iter().copied().enumerate().collect();
    let key = "spotify:playlist:p";
    remove_from_playlist(core.clone(), key.into(), placed(&all), vec![]).await;
    assert_eq!(lock(&list).len(), 50);
    assert_eq!(offered_to_undo(&heard), placed(&all[..100]));
    nap(200).await;
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_file_doesnt_stop_the_other_songs_from_being_removed() {
    let list = list_of(&["a", "b"]);
    let answer = pretend_playlist(&list, usize::MAX);
    let (core, heard, _seen, _cmds) = pretend(move |line, body, times| {
        if body.contains("spotify:local:") {
            return (400, json!({}));
        }
        answer(line, body, times)
    })
    .await;
    let mut songs = placed(&[(0, "a")]);
    songs.push((1, named("spotify:local:::Mine:100")));
    let key = "spotify:playlist:p";
    remove_from_playlist(core.clone(), key.into(), songs, vec![]).await;
    assert_eq!(names_in(&list), "b");
    assert_eq!(offered_to_undo(&heard), placed(&[(0, "a")]));
    nap(200).await;
    done(&core);
}

#[test]
fn songs_that_were_neighbours_go_back_together() {
    let song = |position: usize| (position, named(&format!("spotify:track:{position}")));
    let starts = |songs: &[PlacedSong], length| -> Vec<(usize, usize)> {
        let groups = group_neighbours(songs, length);
        groups.iter().map(|(at, uris)| (*at, uris.len())).collect()
    };
    assert_eq!(starts(&[song(1), song(2), song(5)], 9), [(1, 2), (5, 1)]);
    // The list got shorter in the meantime.
    assert_eq!(starts(&[song(8), song(9)], 3), [(3, 2)]);
    let many: Vec<_> = (0..90).map(song).collect();
    assert_eq!(starts(&many, 9), [(0, 40), (40, 40), (80, 10)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn removed_songs_go_back_to_their_old_places() {
    let (core, heard, _seen, _cmds) = pretend(|line, body, _| match line {
        "POST /token" => token(),
        "POST /playlists/p/items" => {
            let sent = body.to_string();
            assert!(
                sent.contains("\"position\":0") && sent.contains("track:a")
                    || sent.contains("\"position\":2") && sent.contains("track:c"),
                "{sent}"
            );
            (200, json!({"snapshot_id":"v3"}))
        }
        "GET /playlists/p" => (
            200,
            json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v3"}),
        ),
        l if l.starts_with("GET /playlists/p/items") => songs_of(&["a", "b", "c"]),
        l if l.starts_with("PUT /me/library") => (200, json!({})),
        l if l.starts_with("GET /me/tracks") => songs_of(&["a", "c", "b"]),
        _ => (200, json!({})),
    })
    .await;
    for key in ["spotify:playlist:p", "liked"] {
        kept(&core, key, &["b"]);
    }
    let (ask, _tell) = live(&core);
    for (key, expected) in [
        ("spotify:playlist:p", ["a", "b", "c"]),
        ("liked", ["a", "c", "b"]),
    ] {
        let songs = [(0, "a"), (2, "c")]
            .map(|(position, name)| (position, named(&format!("spotify:track:{name}"))));
        ask.send(Ask::RestoreSongs {
            key: key.into(),
            songs: songs.to_vec(),
        })
        .unwrap();
        nap(300).await;
        let pages: Vec<_> = heard
            .try_iter()
            .filter_map(|news| match news {
                News::Page(at, page) if at == key => {
                    Some(page.tracks.into_iter().map(|t| t.uri).collect::<Vec<_>>())
                }
                _ => None,
            })
            .collect();
        let expected = expected.map(|name| format!("spotify:track:{name}"));
        assert!(
            !pages.is_empty() && pages.iter().all(|page| *page == expected),
            "{key}: {pages:?}"
        );
    }
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_playlist_doesnt_flash_back_and_a_new_name_shows() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /playlists/p" => (
            200,
            json!({"uri":"spotify:playlist:p","name":"New name","snapshot_id":"v1"}),
        ),
        l if l.starts_with("GET /me/playlists") => (
            200,
            json!({"items":[{"uri":"spotify:playlist:p","name":"New name"}]}),
        ),
        _ => (200, json!({})),
    })
    .await;
    let card = |n: &str| Card {
        uri: format!("spotify:playlist:{n}"),
        name: "Old name".into(),
        ..Default::default()
    };
    store::save_json(&core.page_path("playlists"), &vec![card("p"), card("q")]);
    kept(&core, "spotify:playlist:p", &["a"]);
    let (ask, _tell) = live(&core);
    ask.send(Ask::UnfollowPlaylist("spotify:playlist:q".into()))
        .unwrap();
    nap(300).await;
    let lists: Vec<_> = heard
        .try_iter()
        .filter_map(|n| {
            if let News::Playlists(l) = n {
                Some(l.len())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(lists, [1]);
    ask.send(Ask::EditPlaylist {
        uri: "spotify:playlist:p".into(),
        edit: PlaylistEdit {
            name: Some("New name".into()),
            ..Default::default()
        },
    })
    .unwrap();
    nap(300).await;
    let Some(News::Page(_, page)) = heard
        .try_iter()
        .filter(|n| matches!(n, News::Page(..)))
        .last()
    else {
        panic!()
    };
    assert_eq!(
        (page.card.name.as_str(), page.tracks.len()),
        ("New name", 1)
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn likes_reach_spotify_one_after_the_other_and_a_failure_takes_back_all_the_rest() {
    let busy = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let most = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (b, m) = (busy.clone(), most.clone());
    let (core, heard, _seen, _cmds) = pretend(move |line, _, _| {
        if line == "POST /token" {
            return token();
        }
        m.fetch_max(b.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        think(60);
        b.fetch_sub(1, Ordering::SeqCst);
        if line.contains("spotify:track:45") {
            (500, json!({}))
        } else {
            (200, json!({}))
        }
    })
    .await;
    let (ask, _tell) = live(&core);
    for on in [true, false, true] {
        ask.send(Ask::Like(vec!["spotify:track:x".into()], on))
            .unwrap();
    }
    nap(400).await;
    assert_eq!(most.load(Ordering::SeqCst), 1, "at the same time");
    ask.send(Ask::Like(
        (0..130).map(|n| format!("spotify:track:{n}")).collect(),
        true,
    ))
    .unwrap();
    let mut taken_back = 0;
    // A busy computer can take seconds.
    for _ in 0..100 {
        nap(100).await;
        taken_back += heard
            .try_iter()
            .filter(|n| matches!(n, News::Liked(_, false)))
            .count();
        if taken_back >= 90 {
            break;
        }
    }
    assert_eq!(taken_back, 90);
    done(&core);
}

#[test]
fn moving_songs_brings_them_together_in_order() {
    for (picked, to) in [
        (vec![0], 3),
        (vec![5], 0),
        (vec![1, 2, 5, 7], 4),
        (vec![2, 3, 4], 3),
        (vec![0, 9], 10),
        (vec![0, 4, 9], 0),
        (vec![3], 3),
        (vec![3], 4),
    ] {
        let mut list: Vec<usize> = (0..10).collect();
        let all = plan_moves(&picked, to);
        apply_moves(&mut list, &all);
        let rest = |range: std::ops::Range<usize>| {
            range.filter(|n| !picked.contains(n)).collect::<Vec<_>>()
        };
        assert_eq!(
            list,
            [rest(0..to), picked.clone(), rest(to..10)].concat(),
            "{picked:?} to {to}"
        );
    }
    assert!(
        plan_moves(&[3], 3).is_empty()
            && plan_moves(&[3], 4).is_empty()
            && plan_moves(&[2, 3], 3).is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn moved_songs_stay_moved_without_reading_the_playlist_again() {
    let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        "PUT /playlists/p/items" => (200, json!({"snapshot_id":format!("v{}", times + 1)})),
        _ => (500, json!({})),
    })
    .await;
    let page = Content {
        card: Card {
            uri: "spotify:playlist:p".into(),
            version: "v1".into(),
            count: 5,
            ..Default::default()
        },
        tracks: ["a", "b", "c", "d", "e"].map(named).to_vec(),
        done: true,
        ..Default::default()
    };
    store::save_json(&core.page_path("spotify:playlist:p"), &page);
    move_in_playlist(
        core.clone(),
        "spotify:playlist:p".into(),
        "v1".into(),
        plan_moves(&[0, 4], 2),
    )
    .await;
    let sent: Vec<Value> = lock(&seen)
        .iter()
        .filter_map(|l| serde_json::from_str(l.strip_prefix("PUT /playlists/p/items ")?).ok())
        .collect();
    assert_eq!(
        sent,
        [
            json!({"range_start":0,"range_length":1,"insert_before":2,"snapshot_id":"v1"}),
            json!({"range_start":4,"range_length":1,"insert_before":2,"snapshot_id":"v2"})
        ]
    );
    let Some(News::Page(_, page)) = heard.try_iter().last() else {
        panic!()
    };
    assert_eq!(
        page.tracks
            .iter()
            .map(|t| t.uri.as_str())
            .collect::<Vec<_>>(),
        ["b", "a", "e", "c", "d"]
    );
    assert_eq!(page.card.version, "v3");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_description_and_cover_are_sent_and_an_old_sign_in_is_explained() {
    let (core, heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "PUT /playlists/p/images" => (403, json!({"error": {"message": "Insufficient scope"}})),
        l if l.starts_with("GET /me/playlists") => (200, json!({"items": []})),
        _ => (200, json!({})),
    })
    .await;
    let edit = PlaylistEdit {
        description: Some("Rock & roll".into()),
        cover: Some(b"picture".to_vec()),
        ..Default::default()
    };
    edit_details(core.clone(), "spotify:playlist:p".into(), edit).await;
    let changes: Vec<_> = lock(&seen)
        .iter()
        .filter(|line| line.starts_with("PUT"))
        .cloned()
        .collect();
    let expected = [
        r#"PUT /playlists/p {"description":"Rock & roll"}"#,
        "PUT /playlists/p/images cGljdHVyZQ==",
    ];
    assert_eq!(changes, expected);
    let is_explained = |news| matches!(news, News::Toast(text) if text.contains("sign in again"));
    assert!(heard.try_iter().any(is_explained));
    done(&core);
}
