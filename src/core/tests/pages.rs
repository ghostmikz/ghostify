//! Tests of what the pages load.
use super::*;

#[tokio::test]
async fn the_old_list_of_played_songs_is_deleted_and_nothing_else() {
    let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    let old = [
        core.dirs.state.join("history.jsonl"),
        core.page_path("replay:here"),
    ];
    let kept = [
        core.dirs.state.join("last.json"),
        core.page_path("replay:short_term"),
    ];
    for file in old.iter().chain(&kept) {
        std::fs::write(file, "{}").unwrap();
    }
    delete_play_count(&core);
    delete_play_count(&core);
    assert!(old.iter().all(|f| !f.exists()));
    assert!(kept.iter().all(|f| f.exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_library_lists_every_followed_artist() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            return token();
        }
        if line.contains("/me/albums") {
            return (200, json!({"items": []}));
        }
        let first = line
            .split_once("after=")
            .map_or(0, |(_, last)| last.parse::<usize>().unwrap() + 1);
        let last = (first + 50).min(130);
        let items: Vec<_> = (first..last)
            .map(|n| json!({"uri": format!("spotify:artist:{n}"), "name": format!("Artist {n}")}))
            .collect();
        let next = (last < 130).then_some("more");
        let after = (last < 130).then(|| (last - 1).to_string());
        (
            200,
            json!({"artists": {"items": items, "next": next, "cursors": {"after": after}}}),
        )
    })
    .await;
    let library = load_library(&core).await.unwrap().unwrap();
    let (name, artists) = &library.shelves[0];
    assert_eq!((name.as_str(), artists.len()), ("Artists", 130));
    assert_eq!(artists[129].name, "Artist 129");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_half_loaded_library_never_replaces_the_saved_one() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.contains("/me/albums") => (200, json!({"items": []})),
        l if l.contains("after=") => (500, json!({})),
        _ => (
            200,
            json!({"artists": {
                "items": [{"uri": "spotify:artist:0", "name": "Artist 0"}],
                "next": "more",
                "cursors": {"after": "0"},
            }}),
        ),
    })
    .await;
    let artist = |n: usize| Card {
        uri: format!("spotify:artist:{n}"),
        name: format!("Artist {n}"),
        ..Default::default()
    };
    let saved = Content {
        shelves: vec![("Artists".into(), (0..60).map(artist).collect())],
        done: true,
        ..Default::default()
    };
    store::save_json(&core.page_path("library"), &saved);
    load_page(core.clone(), "library".into()).await;
    let kept: Content = store::load_json(&core.page_path("library"));
    assert_eq!(kept.shelves[0].1.len(), 60);
    assert_eq!(heard.try_iter().count(), 1);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn long_playlists_arrive_whole_and_in_order_even_when_spotify_stumbles() {
    let (core, heard, seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        "GET /playlists/p" => (
            200,
            json!({"uri":"spotify:playlist:p","name":"Mine","snapshot_id":"v1","images":[]}),
        ),
        l if l.contains("offset=50") && times == 1 => (429, json!({})),
        l if l.contains("offset=100") && times == 1 => (502, json!({})),
        l if l.contains("offset=0") && times == 1 => (401, json!({})),
        l => {
            let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
            let items: Vec<_> = (offset..(offset + 50).min(130))
                .map(|n| json!({"item":song(n)}))
                .collect();
            (200, json!({"items":items,"total":130}))
        }
    })
    .await;
    load_page(core.clone(), "spotify:playlist:p".into()).await;
    let mut names = vec![];
    let mut finished = false;
    for news in heard.try_iter() {
        match news {
            News::Page(_, page) => names = page.tracks,
            News::MoreTracks(_, more, end) => {
                names.extend(more);
                finished |= end;
            }
            _ => {}
        }
    }
    assert!(finished);
    assert_eq!(
        names.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        (0..130).map(|n| format!("Song {n}")).collect::<Vec<_>>()
    );
    let before = lock(&seen).len();
    load_page(core.clone(), "spotify:playlist:p".into()).await;
    assert_eq!(lock(&seen).len(), before + 1);
    assert!(
        matches!(heard.try_iter().next(), Some(News::Page(_, page)) if page.tracks.len() == 130)
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_failure_still_gets_its_pause() {
    let (core, _heard, seen, _cmds) = pretend(|_, _, _| {
        think(3_200);
        (503, json!({}))
    })
    .await;
    for _ in 0..5 {
        assert_eq!(core.api.get("/me").await, Err(ApiError::Offline));
    }
    assert_eq!(lock(&seen).len(), 1);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_opened_twice_while_it_loads_has_each_song_once() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /playlists/p" => (
            200,
            json!({"uri": "spotify:playlist:p", "name": "Mine", "snapshot_id": "v1"}),
        ),
        l => {
            think(40);
            let offset: usize = l.rsplit('=').next().unwrap().parse().unwrap();
            let items: Vec<_> = (offset..(offset + 50).min(330))
                .map(|n| json!({"item": song(n)}))
                .collect();
            (200, json!({"items": items, "total": 330}))
        }
    })
    .await;
    let (ask, _tell) = live(&core);
    for _ in 0..2 {
        ask.send(Ask::Load("spotify:playlist:p".into())).unwrap();
        nap(70).await;
    }
    nap(1200).await;
    let mut shown = vec![];
    for news in heard.try_iter() {
        match news {
            News::Page(_, page) => shown = page.tracks,
            News::MoreTracks(_, more, _) => shown.extend(more),
            _ => {}
        }
    }
    assert_eq!(shown.len(), 330);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_goes_on_where_it_stopped() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            return token();
        }
        let offset: usize = line.rsplit("offset=").next().unwrap().parse().unwrap();
        if offset == 50 {
            return (500, json!({}));
        }
        let songs: Vec<Value> = (offset..(offset + 10).min(55))
            .map(|n| json!({"uri":format!("spotify:track:{n}"),"name":"Song"}))
            .collect();
        (200, json!({"tracks":{"items":songs,"total":55}}))
    })
    .await;
    let first = load_search(&core, "rain").await.unwrap().unwrap();
    assert_eq!((first.tracks.len(), first.more_from), (20, Some(20)));
    load_more_results(core.clone(), "search:rain".into(), 40).await;
    load_more_results(core.clone(), "search:rain".into(), 50).await;
    let news: Vec<_> = heard.try_iter().collect();
    let [
        News::MoreResults(_, 40, Some(half)),
        News::MoreResults(_, 50, None),
    ] = &news[..]
    else {
        panic!("{} news", news.len());
    };
    assert_eq!((half.tracks.len(), half.more_from), (10, Some(50)));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_song_link_shows_the_song_and_its_album() {
    const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /tracks/4uLU6hMCjMI75M1A2tKUQC" => (
            200,
            json!({"uri":"spotify:track:x","name":"Song",
                "album":{"uri":"spotify:album:y","name":"Album"}}),
        ),
        _ => (500, json!({})),
    })
    .await;
    let link = format!("https://open.spotify.com/track/{ID}?si=1");
    let page = load_search(&core, &link).await.unwrap().unwrap();
    assert_eq!(uris(&page.tracks), ["spotify:track:x"]);
    assert_eq!(page.shelves[0].1[0].name, "Album");
    done(&core);
}

/// The top songs of the year are 0 to 19. This month 0 to 4 were played, and lately 5.
fn top_songs(line: &str) -> (u16, Value) {
    let songs = |range: std::ops::Range<usize>| range.map(song).collect::<Vec<_>>();
    match line {
        "POST /token" => token(),
        l if l.contains("long_term") => (200, json!({"items": songs(0..20)})),
        l if l.contains("short_term") => (200, json!({"items": songs(0..5)})),
        l if l.contains("recently-played") => (200, json!({"items": [{"track": song(5)}]})),
        _ => (200, json!({"items": []})),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_played_lately_are_not_forgotten() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| top_songs(line)).await;
    let home = load_home(&core, &Content::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(home.forgotten.unwrap().count, 14);
    let page = load_forgotten(&core).await.unwrap().unwrap();
    let names: Vec<_> = page.tracks.iter().map(|t| t.name.clone()).collect();
    assert_eq!(
        names,
        (6..20).map(|n| format!("Song {n}")).collect::<Vec<_>>()
    );
    let kept: Content = store::load_json(&core.page_path("forgotten"));
    assert_eq!(kept, page, "Home keeps the list for its Play button");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn home_has_no_card_for_a_few_forgotten_songs() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        l if l.contains("long_term") => (200, json!({"items": [song(6), song(7)]})),
        l => top_songs(l),
    })
    .await;
    let home = load_home(&core, &Content::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(home.forgotten, None);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_request_never_makes_played_songs_look_forgotten() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        l if l.contains("short_term") => (404, json!({})),
        l => top_songs(l),
    })
    .await;
    let saved = Content {
        forgotten: Some(Card {
            uri: "forgotten".into(),
            count: 12,
            ..Default::default()
        }),
        done: true,
        ..Default::default()
    };
    let home = load_home(&core, &saved).await.unwrap().unwrap();
    assert_eq!(home.forgotten, saved.forgotten);
    assert!(!core.page_path("forgotten").exists());
    done(&core);
}
