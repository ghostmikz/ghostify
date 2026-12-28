//! Tests of playing on other devices.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_player_is_reported_and_an_outage_isnt_hammered() {
    let (core, heard, seen, mut cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            token()
        } else {
            (200, json!({"devices":[]}))
        }
    })
    .await;
    play(
        core.clone(),
        "spotify:album:a".into(),
        Some("spotify:track:b".into()),
        false,
        vec![],
        0,
    )
    .await;
    assert!(matches!(cmds.try_recv(), Ok(Cmd::Activate)));
    assert!(matches!(heard.try_iter().next(), Some(News::PlayFailed)));
    assert!(lock(&seen).len() < 10);
    done(&core);

    let (core, _heard, seen, _cmds) = pretend(|_, _, _| (503, json!({}))).await;
    for _ in 0..50 {
        assert_eq!(core.api.get("/me").await, Err(ApiError::Offline));
    }
    assert_eq!(lock(&seen).len(), 1);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_device_is_asked_less_often_when_nothing_is_about_to_change() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        _ => (204, Value::Null),
    })
    .await;
    let gap = |position_ms: u64, playing: bool| {
        *lock(&core.state) = Playback {
            playing,
            ..at("spotify:track:a", position_ms)
        };
        *lock(&core.state_updated_at) = Instant::now();
        remote_poll_gap(&core).as_secs()
    };
    assert_eq!(gap(60_000, true), 15);
    assert_eq!(gap(198_000, true), 4);
    assert_eq!(gap(198_000, false), 15);

    transfer_playback(core.clone(), Some(phone())).await;
    *lock(&core.remote_changed_at) = None;
    assert_eq!(gap(60_000, true), 15);
    send_command(&core, Cmd::Pause).await;
    assert_eq!(gap(60_000, true), 4);
    *lock(&core.remote_changed_at) = Some(Instant::now() - Duration::from_secs(11));
    assert_eq!(gap(60_000, true), 15);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_follow_the_music_to_another_device() {
    let (core, heard, seen, mut cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player" => (
            200,
            json!({
                "device": {
                    "id": "p", "name": "Phone", "type": "Smartphone", "volume_percent": 30,
                },
                "is_playing": true,
                "progress_ms": 5000,
                "item": song(1),
            }),
        ),
        _ => (204, Value::Null),
    })
    .await;
    let phone = Device {
        id: "p".into(),
        name: "Phone".into(),
        kind: "Smartphone".into(),
        active: false,
    };
    *lock(&core.state) = at("a", 0);
    transfer_playback(core.clone(), Some(phone)).await;
    assert!(
        heard
            .try_iter()
            .any(|n| matches!(n, News::Route(Some(d)) if d.name == "Phone"))
    );
    send_command(&core, Cmd::Seek(9000)).await;
    play(
        core.clone(),
        "spotify:album:z".into(),
        None,
        false,
        vec![],
        0,
    )
    .await;
    assert!(cmds.try_recv().is_err(), "nothing goes to the player here");
    let log = lock(&seen).clone();
    assert!(
        log.iter()
            .any(|l| l.starts_with("PUT /me/player ") && l.contains(r#""play":true"#)),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.starts_with("PUT /me/player/seek?device_id=p&position_ms=9000")),
        "{log:?}"
    );
    assert!(
        log.last()
            .unwrap()
            .contains(r#""context_uri":"spotify:album:z""#),
        "{log:?}"
    );
    let (far, mut states) = mpsc::unbounded_channel();
    poll_remote_playback(core.clone(), far).await;
    let state = states.try_recv().unwrap();
    assert_eq!(
        (
            state.volume,
            state.position_ms,
            state.track.unwrap().name.as_str()
        ),
        (30, 5000, "Song 1")
    );
    done(&core);
}

/// Runs the real main loop; the test plays the part of the player.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_from_before_a_press_doesnt_undo_it() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        "GET /me/player" => {
            think(300);
            let device = json!({"id": "p", "name": "Phone", "type": "Smartphone"});
            (
                200,
                json!({"device": device, "is_playing": times == 1, "item": song(1)}),
            )
        }
        _ => (200, json!({})),
    })
    .await;
    *lock(&core.route) = Some(phone());
    let (tell, mut states) = mpsc::unbounded_channel();
    let poll = tokio::spawn(poll_remote_playback(core.clone(), tell.clone()));
    nap(100).await;
    send_command(&core, Cmd::Pause).await;
    poll.await.unwrap();
    assert!(states.try_recv().is_err(), "it still said playing");
    poll_remote_playback(core.clone(), tell).await;
    assert!(states.try_recv().is_ok(), "later answers count");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_slow_to_pause_isnt_shown_playing_again() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        "PUT /me/player/pause?device_id=p" if times == 2 => (403, json!({})),
        "GET /me/player" => {
            let device = json!({"id": "p", "name": "Phone", "type": "Smartphone"});
            let state = json!({"device": device, "is_playing": true, "item": song(1)});
            (200, state)
        }
        _ => (200, json!({})),
    })
    .await;
    *lock(&core.route) = Some(phone());
    let (tell, mut states) = mpsc::unbounded_channel();
    send_command(&core, Cmd::Pause).await;
    poll_remote_playback(core.clone(), tell.clone()).await;
    assert!(states.try_recv().is_err(), "Spotify hadn't caught up");

    send_command(&core, Cmd::Pause).await;
    poll_remote_playback(core.clone(), tell).await;
    assert!(states.try_recv().is_ok(), "the phone refused to pause");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dragged_volume_doesnt_flood_spotify_and_ends_where_it_was_left() {
    let (core, _heard, seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            return token();
        }
        think(30);
        (204, Value::Null)
    })
    .await;
    let (ask, _tell) = live(&core);
    nap(50).await;
    *lock(&core.route) = Some(phone());
    let drag_started_at = Instant::now();
    for v in 20..80 {
        ask.send(Ask::Player(Cmd::Volume(v))).unwrap();
        nap(8).await;
    }
    // Each answer takes 30 ms, and only one request may be on its way.
    let most = drag_started_at.elapsed().as_millis() as usize / 30 + 4;
    ask.send(Ask::Player(Cmd::Pause)).unwrap();
    nap(600).await;
    let log: Vec<_> = lock(&seen)
        .iter()
        .filter(|l| l.starts_with("PUT"))
        .cloned()
        .collect();
    assert!(log.len() <= most, "{} requests", log.len());
    assert!(
        log[log.len() - 2].contains("volume_percent=79") && log[log.len() - 1].contains("/pause"),
        "{log:?}"
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_keeps_the_music_while_spotify_still_names_this_computer() {
    let (core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player" => (
            200,
            json!({
                "device": {
                    "id": "us", "name": soloist::device_name(), "type": "Computer",
                },
                "is_playing": true,
                "item": song(1),
            }),
        ),
        _ => (204, Value::Null),
    })
    .await;
    transfer_playback(core.clone(), Some(phone())).await;
    poll_remote_playback(core.clone(), mpsc::unbounded_channel().0).await;
    assert_eq!(lock(&core.route).as_ref().map(|d| d.id.as_str()), Some("p"));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_comes_next_is_known_again_after_a_visit_to_the_phone() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| {
        if line == "POST /token" {
            token()
        } else {
            (204, Value::Null)
        }
    })
    .await;
    let (_ask, tell) = live(&core);
    tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
    tell.send(Event::Queue(vec![])).unwrap();
    nap(50).await;
    *lock(&core.route) = Some(phone());
    *lock(&core.route_changed_at) = Instant::now() - Duration::from_secs(9);
    tell.send(Event::Queue(vec![named("spotify:track:b")]))
        .unwrap();
    tell.send(Event::State(at("spotify:track:a", 0))).unwrap();
    nap(100).await;
    assert!(
        !core.is_playing_elsewhere() && final_track(&core).is_none(),
        "one more is coming"
    );
    assert!(
        heard
            .try_iter()
            .skip_while(|n| !matches!(n, News::Route(None)))
            .any(|n| matches!(n, News::Player(Event::Queue(q)) if q.len() == 1))
    );
    done(&core);
}

fn playing_on_phone(n: usize) -> Value {
    json!({
        "device": {
            "id": "p", "name": "Phone", "type": "Smartphone", "volume_percent": 30,
        },
        "is_playing": true,
        "item": song(n),
    })
}

/// What the player here reports while another device has the music.
fn seen_elsewhere(uri: &str, playing: bool) -> Event {
    Event::State(Playback {
        active: false,
        playing,
        volume: 100,
        ..at(uri, 1_000)
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn music_started_on_a_phone_is_followed_there() {
    let (core, heard, seen, mut cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        "GET /me/player" => (200, playing_on_phone(1)),
        _ => (204, Value::Null),
    })
    .await;
    *lock(&core.route_changed_at) = Instant::now() - Duration::from_secs(9);
    let (ask, tell) = live(&core);
    tell.send(seen_elsewhere("spotify:track:1", true)).unwrap();
    nap(300).await;
    assert_eq!(lock(&core.route).as_ref().map(|d| d.id.as_str()), Some("p"));
    assert!(lock(&core.state).playing);
    let last_shown = heard.try_iter().filter_map(|n| match n {
        News::Player(Event::State(state)) => Some(state.playing),
        _ => None,
    });
    assert_eq!(last_shown.last(), Some(true));

    ask.send(Ask::Player(Cmd::Pause)).unwrap();
    nap(200).await;
    assert!(sent(&mut cmds).is_empty(), "the phone has the music");
    assert!(
        lock(&seen)
            .iter()
            .any(|l| l.starts_with("PUT /me/player/pause?device_id=p"))
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_on_the_phone_shows_at_once() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        _ => (503, json!({})),
    })
    .await;
    *lock(&core.route) = Some(phone());
    *lock(&core.route_changed_at) = Instant::now() - Duration::from_secs(9);
    *lock(&core.state) = at("spotify:track:1", 0);
    let (_ask, tell) = live(&core);
    let shown = || {
        heard.try_iter().filter_map(|n| match n {
            News::Player(Event::State(s)) => Some((s.track.unwrap().uri, s.playing, s.volume)),
            _ => None,
        })
    };
    tell.send(seen_elsewhere("spotify:track:2", true)).unwrap();
    nap(100).await;
    let next = ("spotify:track:2".to_owned(), true, 40);
    assert_eq!(shown().collect::<Vec<_>>(), [next], "with its own volume");
    tell.send(seen_elsewhere("spotify:track:2", true)).unwrap();
    nap(100).await;
    assert_eq!(shown().count(), 0, "nothing new");
    tell.send(seen_elsewhere("spotify:track:2", false)).unwrap();
    nap(100).await;
    assert_eq!(shown().map(|s| s.1).collect::<Vec<_>>(), [false]);
    assert!(core.is_playing_elsewhere());
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn many_skips_stop_once_spotify_refuses_one() {
    let (core, heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.starts_with("POST /me/player/next") => {
            think(50);
            (403, json!({"error": {"message": "Too many"}}))
        }
        _ => (204, Value::Null),
    })
    .await;
    let (ask, _tell) = live(&core);
    nap(50).await;
    *lock(&core.route) = Some(phone());
    for _ in 0..20 {
        ask.send(Ask::Player(Cmd::Next)).unwrap();
    }
    nap(600).await;
    let skips = lock(&seen).iter().filter(|l| l.contains("/next")).count();
    assert!(skips <= 2, "{skips} skips");
    let toasts = heard.try_iter().filter(|n| matches!(n, News::Toast(_)));
    assert!(toasts.count() <= 2);
    done(&core);
}
