//! MPRIS: media keys, the desktop's media controls and playerctl.
use crate::{
    core::{Ask, News},
    model::{Playback, Repeat},
    soloist::Cmd,
};
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time, TrackId};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc::UnboundedSender, watch};

pub fn start(
    now: watch::Receiver<Playback>,
    ask: UnboundedSender<Ask>,
    news: std::sync::mpsc::Sender<News>,
    wake: impl Fn() + Send + 'static,
) {
    let result = std::thread::Builder::new()
        .name("media-keys".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            // Playback works without a session bus, just not the media keys.
            if let Err(error) = tokio::task::LocalSet::new()
                .block_on(&runtime, serve("ghostify", now, ask, news, wake))
            {
                log::warn!("No media keys: {error}");
            }
        });
    if let Err(error) = result {
        log::warn!("No media keys: {error}");
    }
}

pub fn raise_running_instance() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let bus = mpris_server::zbus::Connection::session().await?;
            bus.call_method(
                Some("org.mpris.MediaPlayer2.ghostify"),
                "/org/mpris/MediaPlayer2",
                Some("org.mpris.MediaPlayer2"),
                "Raise",
                &(),
            )
            .await?;
            Ok(())
        })
}

async fn serve(
    name: &str,
    mut now: watch::Receiver<Playback>,
    ask: UnboundedSender<Ask>,
    news: std::sync::mpsc::Sender<News>,
    wake: impl Fn() + 'static,
) -> mpris_server::zbus::Result<()> {
    let player = Player::builder(name)
        .identity("Ghostify")
        .desktop_entry("dev.ghostmikz.Ghostify")
        .can_play(true)
        .can_pause(true)
        .can_go_next(true)
        .can_go_previous(true)
        .can_seek(true)
        .can_control(true)
        .can_raise(true)
        .build()
        .await?;
    let send = |cmd: Cmd| {
        let ask = ask.clone();
        move || {
            let _ = ask.send(Ask::Player(cmd.clone()));
        }
    };
    let (play, pause, stop, next, previous) = (
        send(Cmd::Play),
        send(Cmd::Pause),
        send(Cmd::Pause),
        send(Cmd::Next),
        send(Cmd::Previous),
    );
    player.connect_play(move |_| play());
    player.connect_pause(move |_| pause());
    player.connect_stop(move |_| stop());
    player.connect_next(move |_| next());
    player.connect_previous(move |_| previous());
    let to = |ask: &UnboundedSender<Ask>| ask.clone();
    let sender = to(&ask);
    player.connect_play_pause(move |p| {
        let cmd = if p.playback_status() == PlaybackStatus::Playing {
            Cmd::Pause
        } else {
            Cmd::Play
        };
        let _ = sender.send(Ask::Player(cmd));
    });
    let (sender, state) = (to(&ask), now.clone());
    player.connect_seek(move |p, by| {
        let at = (p.position().as_millis() + by.as_millis()).max(0) as u64;
        let end = state.borrow().track.as_ref().map_or(0, |t| t.duration_ms);
        // MPRIS defines seeking past the end as Next.
        let _ = sender.send(Ask::Player(if end > 0 && at >= end {
            Cmd::Next
        } else {
            Cmd::Seek(at)
        }));
    });
    let sender = to(&ask);
    player.connect_set_position(move |_, _, at| {
        let _ = sender.send(Ask::Player(Cmd::Seek(at.as_millis().max(0) as u64)));
    });
    let sender = to(&ask);
    player.connect_set_volume(move |_, v| {
        let _ = sender.send(Ask::Player(Cmd::Volume(
            (v.clamp(0.0, 1.0) * 100.0).round() as u8,
        )));
    });
    let sender = to(&ask);
    player.connect_set_shuffle(move |_, on| {
        let _ = sender.send(Ask::Player(Cmd::Shuffle(on)));
    });
    let sender = to(&ask);
    player.connect_set_loop_status(move |_, mode| {
        let mode = match mode {
            LoopStatus::None => Repeat::Off,
            LoopStatus::Track => Repeat::Track,
            LoopStatus::Playlist => Repeat::Context,
        };
        let _ = sender.send(Ask::Player(Cmd::Repeat(mode)));
    });
    player.connect_raise(move |_| {
        let _ = news.send(News::Raise);
        wake();
    });
    tokio::task::spawn_local(player.run());

    let mut shown = String::new();
    loop {
        let state = now.borrow_and_update().clone();
        let since = Instant::now();
        let expected = player.position().as_millis();
        player.set_position(Time::from_millis(state.position_ms as i64));
        let uri = state
            .track
            .as_ref()
            .map(|t| t.uri.clone())
            .unwrap_or_default();
        if uri != shown {
            let mut data = Metadata::new();
            if let Some(track) = &state.track {
                let path = format!(
                    "/dev/ghostmikz/Ghostify/track/{}",
                    crate::model::uri_id(&track.uri)
                        .replace(|c: char| !c.is_ascii_alphanumeric(), "_")
                );
                data.set_trackid(TrackId::try_from(path).ok());
                data.set_title(Some(track.name.clone()));
                data.set_artist(Some(track.artists.iter().map(|a| a.name.clone())));
                data.set_album(Some(track.album.name.clone()));
                data.set_art_url(Some(track.art.large.clone()));
                data.set_length(Some(Time::from_millis(track.duration_ms as i64)));
            }
            player.set_metadata(data).await?;
            shown = uri;
        } else if (state.position_ms as i64 - expected).abs() > 1_500 {
            player
                .seeked(Time::from_millis(state.position_ms as i64))
                .await?;
        }
        player
            .set_playback_status(match (&state.track, state.playing) {
                (None, _) => PlaybackStatus::Stopped,
                (_, true) => PlaybackStatus::Playing,
                _ => PlaybackStatus::Paused,
            })
            .await?;
        player.set_volume(state.volume as f64 / 100.0).await?;
        player.set_shuffle(state.shuffle).await?;
        player
            .set_loop_status(match state.repeat {
                Repeat::Off => LoopStatus::None,
                Repeat::Track => LoopStatus::Track,
                Repeat::Context => LoopStatus::Playlist,
            })
            .await?;
        // Clients read the position at any time, so keep it current between reports.
        let end = state
            .track
            .as_ref()
            .map(|t| t.duration_ms)
            .filter(|ms| *ms > 0)
            .unwrap_or(u64::MAX);
        loop {
            let Ok(changed) = tokio::time::timeout(
                if state.playing {
                    Duration::from_millis(500)
                } else {
                    Duration::MAX
                },
                now.changed(),
            )
            .await
            else {
                player.set_position(Time::from_millis(
                    (state.position_ms + since.elapsed().as_millis() as u64).min(end) as i64,
                ));
                continue;
            };
            if changed.is_err() {
                return Ok(());
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpris_server::zbus;
    /// Run on a bus of its own: dbus-run-session -- cargo test media_keys -- --ignored
    #[tokio::test]
    #[ignore = "needs a session bus"]
    async fn media_keys_know_where_the_song_is_between_reports() {
        let (tell, now) = watch::channel(Playback::default());
        let (ask, mut asks) = tokio::sync::mpsc::unbounded_channel();
        let local = tokio::task::LocalSet::new();
        local.spawn_local(async move {
            serve(
                "ghostify.test",
                now,
                ask,
                std::sync::mpsc::channel().0,
                || {},
            )
            .await
            .unwrap()
        });
        local
            .run_until(async move {
                tokio::time::sleep(Duration::from_millis(400)).await;
                let track = crate::model::Track {
                    uri: "spotify:track:a".into(),
                    duration_ms: 200_000,
                    ..Default::default()
                };
                tell.send(Playback {
                    track: Some(track),
                    playing: true,
                    position_ms: 10_000,
                    ..Default::default()
                })
                .unwrap();
                tokio::time::sleep(Duration::from_millis(2_300)).await;
                let bus = zbus::Connection::session().await.unwrap();
                let player = zbus::Proxy::new(
                    &bus,
                    "org.mpris.MediaPlayer2.ghostify.test",
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                )
                .await
                .unwrap();
                let at: i64 = player.get_property("Position").await.unwrap();
                assert!((11_700_000..12_600_000).contains(&at), "{at}");
                player.call_method("Seek", &(5_000_000i64,)).await.unwrap();
                player
                    .call_method("Seek", &(500_000_000i64,))
                    .await
                    .unwrap();
                let Some(Ask::Player(Cmd::Seek(ms))) = asks.recv().await else {
                    panic!("expected a seek");
                };
                assert!((16_700..17_800).contains(&ms), "{ms}");
                assert!(matches!(asks.recv().await, Some(Ask::Player(Cmd::Next))));
            })
            .await;
    }
}
