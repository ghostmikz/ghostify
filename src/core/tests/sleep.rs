//! Tests of the sleep timer.
use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn the_sleep_timer_waits_for_the_end_of_the_song_or_fades_and_restores_the_volume() {
    let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (now, _rx) = watch::channel(Playback::default());
    let mut saved = Instant::now();
    *lock(&core.sleep) = Some(Sleep::EndOfSong);
    on_playback_change(&core, &at("a", 100_000), &now, &mut saved);
    on_tick(&core);
    assert!(lock(&core.sleep).is_some());
    on_playback_change(&core, &at("a", 199_600), &now, &mut saved);
    on_tick(&core);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(cmds.try_recv(), Ok(Cmd::Pause));
    assert!(heard.try_iter().any(|n| matches!(n, News::SleepEnded)));
    *lock(&core.sleep) = Some(Sleep::At(Instant::now()));
    on_tick(&core);
    tokio::time::sleep(Duration::from_millis(5200)).await;
    let sent: Vec<_> = std::iter::from_fn(|| cmds.try_recv().ok()).collect();
    assert_eq!(sent.first(), Some(&Cmd::Volume(36)));
    assert_eq!(sent[sent.len() - 2..], [Cmd::Pause, Cmd::Volume(40)]);
    done(&core);
}

/// Starts the fade and does `ask` in the middle of it. Returns what the player was told after.
async fn during_the_fade(ask: Ask) -> Vec<Cmd> {
    let (core, heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (asks, tell) = live(&core);
    let playing = at("spotify:track:a", 100_000);
    tell.send(Event::State(playing.clone())).unwrap();
    nap(100).await;
    asks.send(Ask::Sleep(Some(Sleep::At(Instant::now()))))
        .unwrap();
    nap(1500).await;
    assert!(sent(&mut cmds).contains(&Cmd::Volume(36)));

    let quieter = Playback {
        volume: 36,
        ..playing
    };
    tell.send(Event::State(quieter)).unwrap();
    nap(50).await;
    let shown = heard.try_iter().filter_map(|news| match news {
        News::Player(Event::State(state)) => Some(state.volume),
        _ => None,
    });
    assert_eq!(shown.last(), Some(40), "the slider stays where it was");

    sent(&mut cmds);
    asks.send(ask).unwrap();
    nap(4500).await;
    done(&core);
    sent(&mut cmds)
}

#[tokio::test(flavor = "multi_thread")]
async fn using_the_player_while_it_fades_out_cancels_the_sleep_timer() {
    let (played, turned_up) = tokio::join!(
        during_the_fade(Ask::Player(Cmd::Play)),
        during_the_fade(Ask::Player(Cmd::Volume(70))),
    );
    assert_eq!(played, [Cmd::Volume(40), Cmd::Play]);
    assert_eq!(turned_up, [Cmd::Volume(70)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_after_this_song_doesnt_stop_a_song_picked_by_hand() {
    let (core, _heard, _seen, mut cmds) = pretend(|_, _, _| token()).await;
    let (ask, tell) = live(&core);
    tell.send(Event::State(at("spotify:track:a", 60_000)))
        .unwrap();
    nap(50).await;
    ask.send(Ask::Sleep(Some(Sleep::EndOfSong))).unwrap();
    ask.send(Ask::Play {
        context: "spotify:album:z".into(),
        from: None,
        shuffle: false,
        around: vec![],
    })
    .unwrap();
    nap(50).await;
    tell.send(Event::State(at("spotify:track:b", 0))).unwrap();
    nap(200).await;
    assert_eq!(sent(&mut cmds), [Cmd::PlayUri("spotify:album:z".into())]);
    tell.send(Event::State(at("spotify:track:c", 0))).unwrap();
    nap(200).await;
    assert_eq!(sent(&mut cmds), [Cmd::Pause]);
    done(&core);
}
