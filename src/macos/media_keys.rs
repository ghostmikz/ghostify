//! Media keys and the "Now Playing" controls.
use super::{instance, main_thread};
use crate::{
    model::{Playback, Repeat, Track},
    platform::Remote,
    soloist::Cmd,
};
use block2::RcBlock;
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSImage;
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSData, NSMutableDictionary, NSNumber, NSString};
use objc2_media_player::*;
use std::{ptr::NonNull, time::Duration};
use tokio::sync::watch;

pub fn start(now: watch::Receiver<Playback>, remote: Remote) {
    instance::listen(remote.clone());
    main_thread::run_later(move |_| unsafe { connect(&remote) });
    let result = std::thread::Builder::new()
        .name("media-keys".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(serve(now)),
                Err(error) => log::warn!("No media keys: {error}"),
            }
        });
    if let Err(error) = result {
        log::warn!("No media keys: {error}");
    }
}

unsafe fn connect(remote: &Remote) {
    let on = |command: &MPRemoteCommand, answer: fn(&MPRemoteCommandEvent) -> Option<Cmd>| {
        let remote = remote.clone();
        let handler = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            match answer(unsafe { event.as_ref() }) {
                Some(cmd) => {
                    remote.send(cmd);
                    MPRemoteCommandHandlerStatus::Success
                }
                None => MPRemoteCommandHandlerStatus::CommandFailed,
            }
        });
        unsafe {
            command.setEnabled(true);
            command.addTargetWithHandler(&handler);
        }
    };
    unsafe {
        let center = MPRemoteCommandCenter::sharedCommandCenter();
        on(&center.playCommand(), |_| Some(Cmd::Play));
        on(&center.pauseCommand(), |_| Some(Cmd::Pause));
        on(&center.stopCommand(), |_| Some(Cmd::Pause));
        on(&center.togglePlayPauseCommand(), |_| {
            let state = MPNowPlayingInfoCenter::defaultCenter().playbackState();
            Some(if state == MPNowPlayingPlaybackState::Playing {
                Cmd::Pause
            } else {
                Cmd::Play
            })
        });
        on(&center.nextTrackCommand(), |_| Some(Cmd::Next));
        on(&center.previousTrackCommand(), |_| Some(Cmd::Previous));
        on(&center.changePlaybackPositionCommand(), |event| {
            let event = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>()?;
            Some(Cmd::Seek((event.positionTime().max(0.0) * 1000.0) as u64))
        });
        on(&center.changeShuffleModeCommand(), |event| {
            let event = event.downcast_ref::<MPChangeShuffleModeCommandEvent>()?;
            Some(Cmd::Shuffle(event.shuffleType() != MPShuffleType::Off))
        });
        on(&center.changeRepeatModeCommand(), |event| {
            let event = event.downcast_ref::<MPChangeRepeatModeCommandEvent>()?;
            Some(Cmd::Repeat(match event.repeatType() {
                MPRepeatType::One => Repeat::Track,
                MPRepeatType::All => Repeat::Context,
                _ => Repeat::Off,
            }))
        });
    }
}

async fn serve(mut now: watch::Receiver<Playback>) {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_default();
    let mut cover: (String, Vec<u8>) = Default::default();
    loop {
        let state = now.borrow_and_update().clone();
        // The Mac counts on by itself while a song plays.
        show(state.clone(), cover.1.clone());
        let url = state.track.map(|t| t.art.medium).unwrap_or_default();
        if url != cover.0 {
            let picture = if url.is_empty() {
                None
            } else {
                download(&http, &url).await
            };
            cover = (url, picture.unwrap_or_default());
            // The song may have changed meanwhile.
            show(now.borrow().clone(), cover.1.clone());
            continue;
        }
        if now.changed().await.is_err() {
            return;
        }
    }
}
async fn download(http: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    let response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    Some(response.bytes().await.ok()?.to_vec())
}

fn show(state: Playback, cover: Vec<u8>) {
    main_thread::run_later(move |_| unsafe {
        let center = MPNowPlayingInfoCenter::defaultCenter();
        let commands = MPRemoteCommandCenter::sharedCommandCenter();
        commands
            .changeShuffleModeCommand()
            .setCurrentShuffleType(if state.shuffle {
                MPShuffleType::Items
            } else {
                MPShuffleType::Off
            });
        commands
            .changeRepeatModeCommand()
            .setCurrentRepeatType(match state.repeat {
                Repeat::Off => MPRepeatType::Off,
                Repeat::Track => MPRepeatType::One,
                Repeat::Context => MPRepeatType::All,
            });
        let info = state
            .track
            .as_ref()
            .map(|track| describe(track, &state, &cover));
        center.setNowPlayingInfo(info.as_deref().map(|info| &**info));
        center.setPlaybackState(match (&state.track, state.playing) {
            (None, _) => MPNowPlayingPlaybackState::Stopped,
            (_, true) => MPNowPlayingPlaybackState::Playing,
            _ => MPNowPlayingPlaybackState::Paused,
        });
    });
}
unsafe fn describe(
    track: &Track,
    state: &Playback,
    cover: &[u8],
) -> Retained<NSMutableDictionary<NSString, AnyObject>> {
    let info = NSMutableDictionary::<NSString, AnyObject>::new();
    let text = |key: &NSString, value: &str| info.insert(key, &*NSString::from_str(value));
    let number = |key: &NSString, value: f64| info.insert(key, &*NSNumber::new_f64(value));
    unsafe {
        text(MPMediaItemPropertyTitle, &track.name);
        text(MPMediaItemPropertyArtist, &track.artist_names());
        text(MPMediaItemPropertyAlbumTitle, &track.album.name);
        let seconds = |ms: u64| ms as f64 / 1000.0;
        number(
            MPMediaItemPropertyPlaybackDuration,
            seconds(track.duration_ms),
        );
        number(
            MPNowPlayingInfoPropertyElapsedPlaybackTime,
            seconds(state.position_ms),
        );
        number(
            MPNowPlayingInfoPropertyPlaybackRate,
            if state.playing { 1.0 } else { 0.0 },
        );
        if let Some(picture) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(cover)) {
            let size = picture.size();
            let draw = RcBlock::new(move |_: CGSize| {
                NonNull::new(Retained::as_ptr(&picture).cast_mut()).expect("a picture")
            });
            let artwork = MPMediaItemArtwork::initWithBoundsSize_requestHandler(
                MPMediaItemArtwork::alloc(),
                size,
                &draw,
            );
            info.insert(MPMediaItemPropertyArtwork, &*artwork);
        }
    }
    info
}
