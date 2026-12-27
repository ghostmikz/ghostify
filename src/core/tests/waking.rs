//! Tests of what happens after the computer slept, and when Spotify can't reach the player.
use super::*;

type Commands = mpsc::UnboundedReceiver<Cmd>;
type Tell = mpsc::UnboundedSender<Event>;

/// Lets the time of day be moved on, as if the computer slept.
fn settable_clock(core: &mut Core) -> Arc<Mutex<Duration>> {
    let slept: Arc<Mutex<Duration>> = Default::default();
    let ahead = slept.clone();
    let clock = move || SystemTime::now() + *lock(&ahead);
    Arc::get_mut(core).unwrap().clock = Box::new(clock);
    slept
}

/// A Spotify that has our player and refuses the first `refusals` songs like after a sleep.
fn with_our_player(line: &str, times: usize, refusals: usize) -> (u16, Value) {
    match line {
        "POST /token" => token(),
        "GET /me/player/devices" => (
            200,
            json!({"devices":[{"id":"d","name":soloist::device_name()}]}),
        ),
        l if l.starts_with("PUT /me/player/play") && times <= refusals => (502, Value::Null),
        _ => (204, Value::Null),
    }
}

/// Waits for the restart, then acts like a player that does it.
async fn restart_when_asked(cmds: &mut Commands, tell: &Tell) {
    let asked = async { while cmds.recv().await.unwrap() != Cmd::Restart {} };
    tokio::time::timeout(Duration::from_secs(5), asked)
        .await
        .expect("asked to restart");
    for event in [
        Event::Pid(None),
        Event::Status(Status::Starting),
        Event::Status(Status::Ready),
    ] {
        tell.send(event).unwrap();
    }
}

fn is_restart_asked(cmds: &mut Commands) -> bool {
    std::iter::from_fn(|| cmds.try_recv().ok()).any(|cmd| cmd == Cmd::Restart)
}

fn play_requests(seen: &Mutex<Vec<String>>) -> Vec<String> {
    let is_play = |line: &&String| line.starts_with("PUT /me/player/play");
    lock(seen).iter().filter(is_play).cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_sleep_the_song_goes_on_where_it_was() {
    let (mut core, _heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 0)).await;
    let slept = settable_clock(&mut core);
    *lock(&core.queue) = vec![named("queued")];
    let (_ask, tell) = live(&core);
    let before = Playback {
        shuffle: true,
        ..at("spotify:track:b", 60_000)
    };
    tell.send(Event::State(before.clone())).unwrap();
    nap(700).await;
    *lock(&slept) = Duration::from_secs(1_300);
    // The player counts the sleep as playing time.
    let at_the_end = Playback {
        position_ms: 200_000,
        ..before
    };
    tell.send(Event::State(at_the_end)).unwrap();
    restart_when_asked(&mut cmds, &tell).await;
    nap(400).await;
    let requests = play_requests(&seen);
    assert_eq!(requests.len(), 1, "{requests:?}");
    let (_, body) = requests[0].split_once("device_id=d ").unwrap();
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["uris"], json!(["spotify:track:b"]));
    let position = body["position_ms"].as_u64().unwrap();
    assert!((60_000..70_000).contains(&position), "{position}");
    assert_eq!(cmds.try_recv(), Ok(Cmd::Shuffle(true)));
    assert_eq!(lock(&core.queue).len(), 1, "the queue is still there");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_song_stays_paused_after_a_sleep() {
    let (mut core, _heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 0)).await;
    let slept = settable_clock(&mut core);
    let (_ask, tell) = live(&core);
    let paused = Playback {
        playing: false,
        ..at("spotify:track:b", 60_000)
    };
    tell.send(Event::State(paused)).unwrap();
    nap(700).await;
    *lock(&slept) = Duration::from_secs(1_300);
    restart_when_asked(&mut cmds, &tell).await;
    nap(400).await;
    assert!(play_requests(&seen).is_empty());
    assert_eq!(lock(&core.last_played).position_ms, 60_000);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_sleep_leaves_the_player_alone() {
    let (mut core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let slept = settable_clock(&mut core);
    let (_ask, _tell) = live(&core);
    nap(200).await;
    *lock(&slept) = Duration::from_secs(30);
    nap(1_500).await;
    assert!(!is_restart_asked(&mut cmds));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_sleep_the_player_waits_for_the_internet() {
    let (mut core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let slept = settable_clock(&mut core);
    Arc::get_mut(&mut core).unwrap().api = Spotify::with_address("http://127.0.0.1:1");
    let (_ask, _tell) = live(&core);
    nap(200).await;
    *lock(&slept) = Duration::from_secs(1_300);
    nap(1_500).await;
    assert!(!is_restart_asked(&mut cmds));
    done(&core);
}

/// Asks for a song while another one plays.
fn choose(ask: &mpsc::UnboundedSender<Ask>, uri: &str) {
    ask.send(Ask::Play {
        context: String::new(),
        from: Some(uri.into()),
        shuffle: false,
        around: vec![uri.into()],
    })
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_cant_reach_the_player_starts_after_a_restart() {
    let (core, heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 2)).await;
    let (ask, tell) = live(&core);
    let old = at("spotify:track:old", 60_000);
    tell.send(Event::State(old)).unwrap();
    nap(200).await;
    choose(&ask, "spotify:track:new");
    restart_when_asked(&mut cmds, &tell).await;
    nap(600).await;
    let requests = play_requests(&seen);
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(requests.iter().all(|r| r.contains("spotify:track:new")));
    let is_failure = |news: News| matches!(news, News::PlayFailed | News::Toast(_));
    assert!(!heard.try_iter().any(is_failure));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_a_restart_doesnt_help_the_player_isnt_restarted_again() {
    let (core, heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, usize::MAX)).await;
    let (ask, tell) = live(&core);
    choose(&ask, "spotify:track:new");
    restart_when_asked(&mut cmds, &tell).await;
    nap(1_000).await;
    choose(&ask, "spotify:track:new");
    nap(1_000).await;
    assert_eq!(play_requests(&seen).len(), 6);
    assert!(!is_restart_asked(&mut cmds));
    let failures = heard.try_iter().filter(|n| matches!(n, News::PlayFailed));
    assert_eq!(failures.count(), 2);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_spotify_doesnt_know_goes_on_after_a_sleep() {
    let (mut core, _heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 0)).await;
    let slept = settable_clock(&mut core);
    let (_ask, tell) = live(&core);
    tell.send(Event::State(at("spotify:track:a", 60_000)))
        .unwrap();
    let upcoming = ["spotify:track:b", "spotify:track:c"].map(named).to_vec();
    tell.send(Event::Queue(upcoming)).unwrap();
    nap(700).await;
    *lock(&slept) = Duration::from_secs(1_300);
    restart_when_asked(&mut cmds, &tell).await;
    nap(400).await;
    let requests = play_requests(&seen);
    let songs = r#""uris":["spotify:track:a","spotify:track:b","spotify:track:c"]"#;
    assert!(requests[0].contains(songs), "{requests:?}");
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_problem_at_spotify_doesnt_restart_the_player() {
    let (core, heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 1)).await;
    let (ask, _tell) = live(&core);
    choose(&ask, "spotify:track:new");
    nap(1_200).await;
    assert_eq!(play_requests(&seen).len(), 2);
    assert!(!is_restart_asked(&mut cmds));
    assert!(!heard.try_iter().any(|n| matches!(n, News::PlayFailed)));
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_chosen_during_a_restart_isnt_shuffled_by_the_one_before() {
    let (core, _heard, seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 2)).await;
    let (ask, tell) = live(&core);
    ask.send(Ask::Play {
        context: "spotify:playlist:p".into(),
        from: Some("spotify:track:first".into()),
        shuffle: true,
        around: vec!["spotify:track:first".into()],
    })
    .unwrap();
    let asked = async { while cmds.recv().await.unwrap() != Cmd::Restart {} };
    tokio::time::timeout(Duration::from_secs(5), asked)
        .await
        .expect("asked to restart");
    choose(&ask, "spotify:track:second");
    nap(200).await;
    for event in [
        Event::Pid(None),
        Event::Status(Status::Starting),
        Event::Status(Status::Ready),
    ] {
        tell.send(event).unwrap();
    }
    nap(600).await;
    let requests = play_requests(&seen);
    assert!(requests.last().unwrap().contains("spotify:track:second"));
    let shuffles = std::iter::from_fn(|| cmds.try_recv().ok()).any(|c| c == Cmd::Shuffle(true));
    assert!(!shuffles);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_player_isnt_told_to_shuffle_or_repeat() {
    let (mut core, _heard, _seen, mut cmds) =
        pretend(|line, _, times| with_our_player(line, times, 0)).await;
    let slept = settable_clock(&mut core);
    let (ask, tell) = live(&core);
    let paused = Playback {
        playing: false,
        shuffle: true,
        repeat: Repeat::Context,
        ..at("spotify:track:b", 60_000)
    };
    tell.send(Event::State(paused)).unwrap();
    nap(700).await;
    *lock(&slept) = Duration::from_secs(1_300);
    restart_when_asked(&mut cmds, &tell).await;
    nap(300).await;
    assert!(cmds.try_recv().is_err(), "nothing plays yet");
    ask.send(Ask::Player(Cmd::Play)).unwrap();
    nap(400).await;
    let sent: Vec<Cmd> = std::iter::from_fn(|| cmds.try_recv().ok()).collect();
    assert_eq!(sent, [Cmd::Shuffle(true), Cmd::Repeat(Repeat::Context)]);
    done(&core);
}
