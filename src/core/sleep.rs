//! The sleep timer.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    At(Instant),
    EndOfSong,
}

/// Restores the volume after pausing.
pub fn fade_out_and_pause(core: Core) {
    const STEPS: u32 = 10;
    cancel_autoplay(&core);
    let sleep = lock(&core.sleep).take();
    core.send_news(News::SleepEnded);
    tokio::spawn(async move {
        let state = lock(&core.state).clone();
        if !state.playing {
            return;
        }
        if !matches!(sleep, Some(Sleep::At(_))) || core.is_playing_elsewhere() {
            return send_command(&core, Cmd::Pause).await;
        }
        *lock(&core.sleep_fade) = Some(state.volume);
        let volumes = (0..STEPS).rev().map(|step| {
            let volume = state.volume as u32 * step / STEPS;
            (Cmd::Volume(volume as u8), Duration::from_millis(400))
        });
        // The last wait is for the player to report the old volume again.
        let ending = [Cmd::Pause, Cmd::Volume(state.volume)];
        let ending = ending.map(|cmd| (cmd, Duration::from_millis(500)));
        for (cmd, wait) in volumes.chain(ending) {
            if !send_while_fading(&core, cmd) {
                return;
            }
            tokio::time::sleep(wait).await;
        }
        *lock(&core.sleep_fade) = None;
    });
}

/// Returns false once the fade was stopped. Holds the lock, so nothing is sent after that.
fn send_while_fading(core: &Core, cmd: Cmd) -> bool {
    let fade = lock(&core.sleep_fade);
    if fade.is_some() {
        let _ = core.player.send(cmd);
    }
    fade.is_some()
}

/// Someone who uses the player while it fades out is still awake.
pub fn stop_fade(core: &Core, ask: &Ask) {
    let keeps_volume = match ask {
        Ask::Player(Cmd::Volume(_)) => false,
        Ask::Player(Cmd::Play | Cmd::Next | Cmd::Previous | Cmd::Seek(_))
        | Ask::Play { .. }
        | Ask::UseDevice(_) => true,
        _ => return,
    };
    let Some(volume) = lock(&core.sleep_fade).take() else {
        return;
    };
    if keeps_volume {
        let _ = core.player.send(Cmd::Volume(volume));
    }
    *lock(&core.autoplay) = Autoplay::default();
    if lock(&core.state).playing {
        core.send_news(News::Toast("Sleep timer cancelled".into()));
    }
}
