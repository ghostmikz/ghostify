//! Tests of playing songs.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_list_that_wont_open_in_the_middle_is_played_song_by_song() {
    let (core, heard, seen, _cmds) = pretend(|line, body, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
        _ => (204, Value::Null),
    })
    .await;
    let around = ["a", "b", "c"]
        .map(|n| format!("spotify:track:{n}"))
        .to_vec();
    play(
        core.clone(),
        "liked".into(),
        Some("spotify:track:b".into()),
        false,
        around,
        0,
    )
    .await;
    let last = lock(&seen).last().unwrap().clone();
    assert!(
        last.starts_with("PUT /me/player/play?device_id=d ")
            && last.contains(r#""uris":["spotify:track:b","spotify:track:c"]"#),
        "{last}"
    );
    assert!(heard.try_iter().next().is_none());
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn our_queue_is_handed_over_one_song_at_a_time_near_the_end() {
    let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (now, _rx) = watch::channel(Playback::default());
    let mut saved = Instant::now();
    *lock(&core.queue) = vec![named("x"), named("y")];
    on_playback_change(&core, &at("a", 100_000), &now, &mut saved);
    on_tick(&core);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(cmds.try_recv().is_err(), "too early");
    on_playback_change(&core, &at("a", 192_000), &now, &mut saved);
    for _ in 0..4 {
        on_tick(&core);
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(cmds.try_recv(), Ok(Cmd::Enqueue("x".into())));
    assert!(cmds.try_recv().is_err(), "only one per song");
    assert!(
        heard
            .try_iter()
            .any(|n| matches!(n, News::Queue(q) if q.len() == 1))
    );
    on_playback_change(&core, &at("x", 195_000), &now, &mut saved);
    on_tick(&core);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(cmds.try_recv(), Ok(Cmd::Enqueue("y".into())));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_player_goes_on_where_the_music_was() {
    let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ => (204, Value::Null),
    })
    .await;
    let (_ask, tell) = live(&core);
    tell.send(Event::State(Playback {
        context: "spotify:album:z".into(),
        ..at("spotify:track:a", 60_000)
    }))
    .unwrap();
    nap(1500).await;
    tell.send(Event::Pid(None)).unwrap();
    tell.send(Event::Status(Status::Ready)).unwrap();
    nap(300).await;
    let log = lock(&seen).last().unwrap().clone();
    let body: Value = serde_json::from_str(
        log.split_once(" {")
            .map(|(_, b)| format!("{{{b}"))
            .unwrap()
            .as_str(),
    )
    .unwrap();
    assert!(body["position_ms"].as_u64().unwrap() >= 61_400, "{body}");
    *lock(&core.state) = at("spotify:track:a", 0);
    tell.send(Event::Pid(None)).unwrap();
    nap(50).await;
    *lock(&core.route) = Some(phone());
    let before = lock(&seen).len();
    tell.send(Event::Status(Status::Ready)).unwrap();
    nap(300).await;
    assert_eq!(
        lock(&seen)[before..]
            .iter()
            .filter(|l| l.contains("/play?"))
            .count(),
        0
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_through_the_last_song_before_pressing_play_counts() {
    let (core, _heard, seen, mut cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ => (204, Value::Null),
    })
    .await;
    *lock(&core.last_played) = LastPlayed {
        track: Some(named("spotify:track:a")),
        context: "spotify:album:z".into(),
        position_ms: 5_000,
    };
    let (ask, _tell) = live(&core);
    ask.send(Ask::Player(Cmd::Seek(90_000))).unwrap();
    ask.send(Ask::Player(Cmd::Play)).unwrap();
    nap(300).await;
    assert!(sent(&mut cmds).is_empty());
    assert!(
        lock(&seen)
            .last()
            .unwrap()
            .contains(r#""position_ms":90000"#),
        "{:?}",
        lock(&seen).last()
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_queued_twice_doesnt_hold_up_the_ones_after_it() {
    let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (now, _rx) = watch::channel(Playback::default());
    let mut saved = Instant::now();
    *lock(&core.queue) = ["x", "x", "y"].map(named).to_vec();
    for (uri, from) in [("a", 0), ("x", 0), ("x", 0)] {
        for position in [from, 195_000] {
            on_playback_change(&core, &at(uri, position), &now, &mut saved);
            on_tick(&core);
            nap(30).await;
        }
        on_playback_change(&core, &at(uri, 199_900), &now, &mut saved);
    }
    assert_eq!(
        sent(&mut cmds),
        ["x", "x", "y"].map(|u| Cmd::Enqueue(u.into()))
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_similar_song_found_late_doesnt_replace_what_was_picked_since() {
    let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.contains("top-tracks") => {
            think(300);
            (200, json!({"tracks":[song(7)]}))
        }
        _ => (500, json!({})),
    })
    .await;
    let (ask, tell) = live(&core);
    let mut last = at("spotify:track:a", 60_000);
    last.track.as_mut().unwrap().artists = vec![Named {
        name: "Z".into(),
        uri: "spotify:artist:z".into(),
    }];
    tell.send(Event::State(last)).unwrap();
    tell.send(Event::Queue(vec![])).unwrap();
    nap(50).await;
    ask.send(Ask::Player(Cmd::Next)).unwrap();
    nap(100).await;
    ask.send(Ask::Play {
        context: "spotify:album:mine".into(),
        from: None,
        shuffle: false,
        around: vec![],
    })
    .unwrap();
    nap(700).await;
    assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:mine".into())]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_picked_up_again_goes_on_after_its_first_song() {
    let (core, _heard, seen, _cmds) = pretend(|line, body, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ if body.contains("context_uri") => (403, json!({"error":{"message":"no"}})),
        _ => (204, Value::Null),
    })
    .await;
    kept(&core, "liked", &["a", "b", "c"]);
    *lock(&core.last_played) = LastPlayed {
        track: Some(named("spotify:track:b")),
        context: "spotify:user:me:collection".into(),
        position_ms: 5_000,
    };
    resume_last_played(core.clone()).await;
    assert!(
        lock(&seen)
            .last()
            .unwrap()
            .contains(r#""uris":["spotify:track:b","spotify:track:c"]"#),
        "{:?}",
        lock(&seen).last()
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_radio_is_picked_up_again_at_its_last_song() {
    let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ => (204, Value::Null),
    })
    .await;
    *lock(&core.last_played) = LastPlayed {
        track: Some(named("spotify:track:b")),
        context: "spotify:station:track:a".into(),
        position_ms: 5_000,
    };
    resume_last_played(core.clone()).await;
    let request = lock(&seen).last().unwrap().clone();
    assert!(
        request.contains(r#""uris":["spotify:track:b"]"#),
        "{request}"
    );
    assert!(request.contains(r#""position_ms":5000"#), "{request}");
    assert!(!request.contains("station"), "{request}");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_a_song_doesnt_start_the_one_still_playing_shows() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            token()
        } else {
            (200, json!({"devices":[]}))
        }
    })
    .await;
    *lock(&core.state) = at("spotify:track:a", 60_000);
    *lock(&core.state_updated_at) = Instant::now();
    play(
        core.clone(),
        "spotify:album:b".into(),
        Some("spotify:track:b".into()),
        false,
        vec![],
        0,
    )
    .await;
    let shown = heard
        .try_iter()
        .skip_while(|news| !matches!(news, News::PlayFailed))
        .any(|news| match news {
            News::Player(Event::State(state)) => {
                state.playing
                    && state.position_ms > 60_000
                    && state.track.unwrap().uri == "spotify:track:a"
            }
            _ => false,
        });
    assert!(shown);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_isnt_lost_from_the_queue_while_the_player_is_down() {
    let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    let (ask, tell) = live(&core);
    tell.send(Event::Status(Status::Ready)).unwrap();
    tell.send(Event::Pid(None)).unwrap();
    nap(50).await;
    ask.send(Ask::Queue {
        tracks: vec![named("x")],
        first: false,
    })
    .unwrap();
    ask.send(Ask::Player(Cmd::Next)).unwrap();
    nap(100).await;
    assert_eq!(lock(&core.queue).len(), 1);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_picked_while_the_player_starts_plays_once_it_can() {
    let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (ask, tell) = live(&core);
    tell.send(Event::Status(Status::Starting)).unwrap();
    nap(50).await;
    for n in ["a", "b"] {
        ask.send(Ask::Play {
            context: format!("spotify:album:{n}"),
            from: None,
            shuffle: false,
            around: vec![],
        })
        .unwrap();
        nap(50).await;
    }
    assert!(!sent(&mut cmds).iter().any(|c| matches!(c, Cmd::PlayUri(_))));
    tell.send(Event::Status(Status::Ready)).unwrap();
    nap(300).await;
    assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:b".into())]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_song_isnt_written_down_over_and_over() {
    let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    let (now, _rx) = watch::channel(Playback::default());
    let mut saved = Instant::now();
    let paused = Playback {
        playing: false,
        ..at("a", 5_000)
    };
    let file = core.dirs.state.join("last.json");
    on_playback_change(&core, &paused, &now, &mut saved);
    std::fs::remove_file(&file).unwrap();
    for _ in 0..3 {
        on_playback_change(&core, &paused, &now, &mut saved);
    }
    assert!(!file.exists(), "written again");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_music_goes_on_when_the_list_runs_out_unless_the_listener_stopped_it() {
    let (core, _heard, _seen, mut cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /artists/z/top-tracks" => (200, json!({"tracks":[song(1), song(2)]})),
        _ => (500, json!({})),
    })
    .await;
    let (now, _rx) = watch::channel(Playback::default());
    let mut saved = Instant::now();
    let playing = |n: usize, position| {
        let mut state = at(&format!("spotify:track:{n}"), position);
        state.track.as_mut().unwrap().artists = vec![crate::model::Named {
            name: "Z".into(),
            uri: "spotify:artist:z".into(),
        }];
        state
    };
    let wait = || tokio::time::sleep(Duration::from_millis(300));
    *lock(&core.player_queue) = Some(["x", "y", "z"].map(named).to_vec());
    on_playback_change(&core, &playing(1, 195_000), &now, &mut saved);
    on_tick(&core);
    assert!(lock(&core.autoplay).after_uri.is_empty());
    // Finds a song near the end, but waits for the end to play it.
    *lock(&core.player_queue) = Some(vec![]);
    on_tick(&core);
    wait().await;
    on_tick(&core);
    assert!(lock(&core.autoplay).next_uri.is_some() && cmds.try_recv().is_err());
    let ended = Playback {
        playing: false,
        ..playing(1, 199_900)
    };
    on_playback_change(&core, &ended, &now, &mut saved);
    for _ in 0..3 {
        on_tick(&core);
    }
    wait().await;
    assert_eq!(cmds.try_recv(), Ok(Cmd::PlayUri("spotify:track:2".into())));
    assert!(cmds.try_recv().is_err());
    lock(&core.recent_uris).clear();
    on_playback_change(&core, &playing(3, 195_000), &now, &mut saved);
    on_tick(&core);
    wait().await;
    assert!(lock(&core.autoplay).next_uri.is_some());
    cancel_autoplay(&core);
    on_playback_change(
        &core,
        &Playback {
            playing: false,
            ..playing(3, 199_000)
        },
        &now,
        &mut saved,
    );
    on_tick(&core);
    wait().await;
    assert!(cmds.try_recv().is_err());
    core.keep_playing.store(false, Ordering::Relaxed);
    on_playback_change(&core, &playing(4, 195_000), &now, &mut saved);
    on_tick(&core);
    assert!(lock(&core.autoplay).after_uri != "spotify:track:4");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_queued_by_hand_are_still_there_after_quitting() {
    let (core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    let (ask, _tell) = live(&core);
    let file = core.dirs.state.join(QUEUE_FILE);
    let queue = |names: &[&str], first| Ask::Queue {
        tracks: names.iter().map(|name| named(name)).collect(),
        first,
    };
    ask.send(queue(&["b", "c"], false)).unwrap();
    ask.send(queue(&["a"], true)).unwrap();
    nap(100).await;
    let saved: Vec<Track> = store::load_json(&file);
    assert_eq!(uris(&saved), ["a", "b", "c"]);
    skip_to_next(core.clone(), mpsc::unbounded_channel().0, false).await;
    let saved: Vec<Track> = store::load_json(&file);
    assert_eq!(uris(&saved), ["b", "c"], "a song that was played is gone");
    ask.send(Ask::Quit).unwrap();
    nap(100).await;

    let settings = Settings::default();
    let handle = Handle::start(core.dirs.clone(), settings, || {}).unwrap();
    let shown = loop {
        let news = handle.news.recv_timeout(Duration::from_secs(5)).unwrap();
        if let News::Queue(tracks) = news {
            break tracks;
        }
    };
    assert_eq!(uris(&shown), ["b", "c"]);
    tokio::task::block_in_place(|| drop(handle));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn forgotten_songs_are_sent_to_spotify_one_by_one() {
    let (core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        _ => (204, Value::Null),
    })
    .await;
    kept(&core, "forgotten", &["a", "b", "c"]);
    play(core.clone(), "forgotten".into(), None, false, vec![], 0).await;
    let request = lock(&seen).last().unwrap().clone();
    assert!(
        request.contains(r#""uris":["spotify:track:a","spotify:track:b","spotify:track:c"]"#),
        "{request}"
    );
    play(core.clone(), "forgotten".into(), None, true, vec![], 0).await;
    let request = lock(&seen).last().unwrap().clone();
    assert!(
        ["a", "b", "c"]
            .iter()
            .all(|n| request.contains(&format!("spotify:track:{n}"))),
        "{request}"
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_picked_after_the_player_failed_plays_once_it_can() {
    for is_fixed in [true, false] {
        let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
        let (ask, tell) = live(&core);
        let failed = Event::Status(Status::Failed("no internet".into()));
        tell.send(failed.clone()).unwrap();
        nap(50).await;
        ask.send(Ask::Play {
            context: "spotify:album:a".into(),
            from: None,
            shuffle: false,
            around: vec![],
        })
        .unwrap();
        nap(200).await;
        assert_eq!(sent(&mut cmds), [Cmd::Retry]);
        tell.send(Event::Status(Status::Starting)).unwrap();
        tell.send(if is_fixed {
            Event::Status(Status::Ready)
        } else {
            failed
        })
        .unwrap();
        nap(300).await;
        let is_failure = |news: News| matches!(news, News::PlayFailed);
        assert_eq!(heard.try_iter().any(is_failure), !is_fixed);
        let expected = is_fixed.then(|| Cmd::PlayUri("spotify:album:a".into()));
        assert_eq!(sent(&mut cmds), Vec::from_iter(expected));
        done(&core);
    }
}
