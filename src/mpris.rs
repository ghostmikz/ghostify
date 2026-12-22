//! Media keys, the GNOME player in the notification list, and playerctl.
use crate::{core::{Ask, News}, model::{Playback, Repeat}, soloist::Cmd};
use mpris_server::{LoopStatus, Metadata, PlaybackStatus, Player, Time, TrackId};
use tokio::sync::{mpsc::UnboundedSender, watch};

pub fn start(now: watch::Receiver<Playback>, ask: UnboundedSender<Ask>, news: std::sync::mpsc::Sender<News>, wake: impl Fn() + Send + 'static) {
    let result = std::thread::Builder::new().name("media-keys".into()).spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        // Without a session bus there are no media keys; the music still plays.
        if let Err(error) = tokio::task::LocalSet::new().block_on(&runtime, serve(now, ask, news, wake)) {
            log::warn!("No media keys: {error}");
        }
    });
    if let Err(error) = result {
        log::warn!("No media keys: {error}");
    }
}

/// Asks the Ghostly that's already running to show its window.
pub fn raise() -> anyhow::Result<()> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let bus = mpris_server::zbus::Connection::session().await?;
        bus.call_method(Some("org.mpris.MediaPlayer2.ghostly"), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2"), "Raise", &()).await?;
        Ok(())
    })
}

async fn serve(mut now: watch::Receiver<Playback>, ask: UnboundedSender<Ask>, news: std::sync::mpsc::Sender<News>, wake: impl Fn() + 'static) -> mpris_server::zbus::Result<()> {
    let player = Player::builder("ghostly")
        .identity("Ghostly").desktop_entry("dev.ghostmikz.Ghostly")
        .can_play(true).can_pause(true).can_go_next(true).can_go_previous(true).can_seek(true).can_control(true).can_raise(true)
        .build().await?;
    let send = |cmd: Cmd| {
        let ask = ask.clone();
        move || { let _ = ask.send(Ask::Player(cmd.clone())); }
    };
    let (play, pause, stop, next, previous) = (send(Cmd::Play), send(Cmd::Pause), send(Cmd::Pause), send(Cmd::Next), send(Cmd::Previous));
    player.connect_play(move |_| play());
    player.connect_pause(move |_| pause());
    player.connect_stop(move |_| stop());
    player.connect_next(move |_| next());
    player.connect_previous(move |_| previous());
    let to = |ask: &UnboundedSender<Ask>| ask.clone();
    let a = to(&ask);
    player.connect_play_pause(move |p| {
        let cmd = if p.playback_status() == PlaybackStatus::Playing { Cmd::Pause } else { Cmd::Play };
        let _ = a.send(Ask::Player(cmd));
    });
    let (a, state) = (to(&ask), now.clone());
    player.connect_seek(move |_, by| {
        let at = state.borrow().position_ms as i64 + by.as_millis();
        let _ = a.send(Ask::Player(Cmd::Seek(at.max(0) as u64)));
    });
    let a = to(&ask);
    player.connect_set_position(move |_, _, at| { let _ = a.send(Ask::Player(Cmd::Seek(at.as_millis().max(0) as u64))); });
    let a = to(&ask);
    player.connect_set_volume(move |_, v| { let _ = a.send(Ask::Player(Cmd::Volume((v.clamp(0.0, 1.0) * 100.0).round() as u8))); });
    let a = to(&ask);
    player.connect_set_shuffle(move |_, on| { let _ = a.send(Ask::Player(Cmd::Shuffle(on))); });
    let a = to(&ask);
    player.connect_set_loop_status(move |_, mode| {
        let mode = match mode { LoopStatus::None => Repeat::Off, LoopStatus::Track => Repeat::Track, LoopStatus::Playlist => Repeat::Context };
        let _ = a.send(Ask::Player(Cmd::Repeat(mode)));
    });
    player.connect_raise(move |_| { let _ = news.send(News::Raise); wake(); });
    tokio::task::spawn_local(player.run());

    let mut shown = String::new();
    loop {
        let state = now.borrow_and_update().clone();
        player.set_position(Time::from_millis(state.position_ms as i64));
        let uri = state.track.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
        if uri != shown {
            let mut data = Metadata::new();
            if let Some(track) = &state.track {
                let path = format!("/dev/ghostmikz/Ghostly/track/{}", crate::model::id(&track.uri).replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
                data.set_trackid(TrackId::try_from(path).ok());
                data.set_title(Some(track.name.clone()));
                data.set_artist(Some(track.artists.iter().map(|a| a.name.clone())));
                data.set_album(Some(track.album.name.clone()));
                data.set_art_url(Some(track.art.large.clone()));
                data.set_length(Some(Time::from_millis(track.duration_ms as i64)));
            }
            player.set_metadata(data).await?;
            shown = uri;
        } else {
            player.seeked(Time::from_millis(state.position_ms as i64)).await?;
        }
        player.set_playback_status(match (&state.track, state.playing) {
            (None, _) => PlaybackStatus::Stopped,
            (_, true) => PlaybackStatus::Playing,
            _ => PlaybackStatus::Paused,
        }).await?;
        player.set_volume(state.volume as f64 / 100.0).await?;
        player.set_shuffle(state.shuffle).await?;
        player.set_loop_status(match state.repeat { Repeat::Off => LoopStatus::None, Repeat::Track => LoopStatus::Track, Repeat::Context => LoopStatus::Playlist }).await?;
        if now.changed().await.is_err() {
            return Ok(());
        }
    }
}
