//! Media keys and Windows' own media controls.
use super::instance;
use crate::{
    model::{Playback, Repeat, Track},
    platform::Remote,
    soloist::Cmd,
};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        MediaPlaybackAutoRepeatMode, MediaPlaybackStatus, MediaPlaybackType, Playback::MediaPlayer,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Storage::Streams::RandomAccessStreamReference,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
    core::{HSTRING, Result},
};

/// How often Windows wants to hear where the song is.
const POSITION_EVERY: Duration = Duration::from_secs(5);

pub fn start(now: watch::Receiver<Playback>, remote: Remote) {
    instance::listen(remote.clone());
    let result = std::thread::Builder::new()
        .name("media-keys".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            if let Err(error) = runtime.block_on(serve(now, remote)) {
                log::warn!("No media keys: {error}");
            }
        });
    if let Err(error) = result {
        log::warn!("No media keys: {error}");
    }
}

fn time_span(ms: u64) -> TimeSpan {
    TimeSpan {
        Duration: ms as i64 * 10_000,
    }
}

async fn serve(mut now: watch::Receiver<Playback>, remote: Remote) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    // This player never plays anything. Its controls work without a window, unlike the usual ones,
    // so they stay when the window is closed.
    let player = MediaPlayer::new()?;
    player.CommandManager()?.SetIsEnabled(false)?;
    let controls = player.SystemMediaTransportControls()?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    connect(&controls, remote)?;
    let mut shown = String::new();
    loop {
        let state = now.borrow_and_update().clone();
        let since = Instant::now();
        let uri = state.track.as_ref().map(|t| t.uri.as_str());
        if uri.unwrap_or_default() != shown {
            shown = uri.unwrap_or_default().to_owned();
            show_track(&controls, state.track.as_ref())?;
        }
        controls.SetPlaybackStatus(match (&state.track, state.playing) {
            (None, _) => MediaPlaybackStatus::Closed,
            (_, true) => MediaPlaybackStatus::Playing,
            _ => MediaPlaybackStatus::Paused,
        })?;
        controls.SetShuffleEnabled(state.shuffle)?;
        controls.SetAutoRepeatMode(match state.repeat {
            Repeat::Off => MediaPlaybackAutoRepeatMode::None,
            Repeat::Track => MediaPlaybackAutoRepeatMode::Track,
            Repeat::Context => MediaPlaybackAutoRepeatMode::List,
        })?;
        show_position(&controls, &state, Duration::ZERO)?;
        let wait = if state.playing {
            POSITION_EVERY
        } else {
            Duration::MAX
        };
        loop {
            match tokio::time::timeout(wait, now.changed()).await {
                Ok(Ok(())) => break,
                Ok(Err(_)) => return Ok(()),
                Err(_) => show_position(&controls, &state, since.elapsed())?,
            }
        }
    }
}

fn connect(controls: &SystemMediaTransportControls, remote: Remote) -> Result<()> {
    let keys = remote.clone();
    controls.ButtonPressed(&TypedEventHandler::new(
        move |_,
              event: windows::core::Ref<
            windows::Media::SystemMediaTransportControlsButtonPressedEventArgs,
        >| {
            match event.ok()?.Button()? {
                Button::Play => keys.send(Cmd::Play),
                Button::Pause | Button::Stop => keys.send(Cmd::Pause),
                Button::Next => keys.send(Cmd::Next),
                Button::Previous => keys.send(Cmd::Previous),
                _ => {}
            }
            Ok(())
        },
    ))?;
    let seek = remote.clone();
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
        move |_,
              event: windows::core::Ref<
            windows::Media::PlaybackPositionChangeRequestedEventArgs,
        >| {
            let at = event.ok()?.RequestedPlaybackPosition()?;
            seek.send(Cmd::Seek((at.Duration / 10_000).max(0) as u64));
            Ok(())
        },
    ))?;
    let shuffle = remote.clone();
    controls.ShuffleEnabledChangeRequested(
        &TypedEventHandler::new(
            move |_,
                  event: windows::core::Ref<
                windows::Media::ShuffleEnabledChangeRequestedEventArgs,
            >| {
                shuffle.send(Cmd::Shuffle(event.ok()?.RequestedShuffleEnabled()?));
                Ok(())
            },
        ),
    )?;
    controls.AutoRepeatModeChangeRequested(
        &TypedEventHandler::new(
            move |_,
                  event: windows::core::Ref<
                windows::Media::AutoRepeatModeChangeRequestedEventArgs,
            >| {
                remote.send(Cmd::Repeat(
                    match event.ok()?.RequestedAutoRepeatMode()? {
                        MediaPlaybackAutoRepeatMode::Track => Repeat::Track,
                        MediaPlaybackAutoRepeatMode::List => Repeat::Context,
                        _ => Repeat::Off,
                    },
                ));
                Ok(())
            },
        ),
    )?;
    Ok(())
}

fn show_track(controls: &SystemMediaTransportControls, track: Option<&Track>) -> Result<()> {
    let display = controls.DisplayUpdater()?;
    display.ClearAll()?;
    controls.SetIsEnabled(track.is_some())?;
    if let Some(track) = track {
        display.SetType(MediaPlaybackType::Music)?;
        let song = display.MusicProperties()?;
        song.SetTitle(&HSTRING::from(&track.name))?;
        song.SetArtist(&HSTRING::from(track.artist_names()))?;
        song.SetAlbumTitle(&HSTRING::from(&track.album.name))?;
        if let Ok(cover) = Uri::CreateUri(&HSTRING::from(&track.art.large)) {
            display.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&cover)?)?;
        }
    }
    display.Update()
}

fn show_position(
    controls: &SystemMediaTransportControls,
    state: &Playback,
    since: Duration,
) -> Result<()> {
    let end = state.track.as_ref().map_or(0, |t| t.duration_ms);
    let at = (state.position_ms + since.as_millis() as u64).min(end);
    let timeline = Timeline::new()?;
    timeline.SetStartTime(time_span(0))?;
    timeline.SetMinSeekTime(time_span(0))?;
    timeline.SetEndTime(time_span(end))?;
    timeline.SetMaxSeekTime(time_span(end))?;
    timeline.SetPosition(time_span(at))?;
    controls.UpdateTimelineProperties(&timeline)
}
