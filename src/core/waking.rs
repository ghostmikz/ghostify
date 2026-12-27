//! Gives the player a new connection to Spotify. Soloist doesn't notice that its old one died while
//! the computer slept: it plays on, but Spotify can't start other songs on it.
use super::*;
use crate::spotify::Backoff;

/// Connections usually survive a shorter sleep.
const SHORTEST_SLEEP: Duration = Duration::from_secs(60);

/// Notices that the computer slept, and remembers where the music was.
pub struct SleepWatch {
    ticked_at: SystemTime,
    place: Option<Place>,
    pub woke: Option<Woke>,
}

/// A song and the position in it.
#[derive(Clone)]
struct Place {
    uri: String,
    position_ms: u64,
}

/// The computer woke up and the player still has its old connection.
pub struct Woke {
    at: Instant,
    /// Where the music was before the sleep. The player counts the sleep as playing time.
    place: Option<Place>,
    online: JoinHandle<()>,
}

impl SleepWatch {
    pub fn new(core: &Core) -> Self {
        Self {
            ticked_at: (core.clock)(),
            place: None,
            woke: None,
        }
    }

    pub fn tick(&mut self, core: &Core) {
        let now = (core.clock)();
        let gap = now.duration_since(self.ticked_at).unwrap_or_default();
        self.ticked_at = now;
        if gap > SHORTEST_SLEEP {
            log::info!("The computer slept for {} s", gap.as_secs());
            self.wake_up(core);
        } else if self.woke.is_none() {
            self.place = current_place(core);
        }
        if self.woke.as_ref().is_some_and(|w| w.online.is_finished()) {
            if *lock(&core.status) == Status::Ready {
                request_restart(core);
            } else if !is_player_starting(core) {
                self.woke = None;
            }
        }
    }

    fn wake_up(&mut self, core: &Core) {
        self.woke = Some(Woke {
            at: Instant::now(),
            place: self.place.clone(),
            online: tokio::spawn(wait_until_online(core.clone())),
        });
    }

    /// The user moved on, so the place from before the sleep no longer counts.
    pub fn forget_place(&mut self) {
        if let Some(woke) = &mut self.woke {
            woke.place = None;
        }
    }
}

impl Woke {
    /// Corrects the position to go on from.
    pub fn restore_place(&self, core: &Core) {
        let Some(place) = &self.place else { return };
        let mut last = lock(&core.last_played);
        if let Some(track) = &last.track
            && track.uri == place.uri
        {
            let played_since = self.at.elapsed().as_millis() as u64;
            last.position_ms = (place.position_ms + played_since).min(track.duration_ms);
        }
    }
}

impl Drop for Woke {
    fn drop(&mut self) {
        self.online.abort();
    }
}

fn current_place(core: &Core) -> Option<Place> {
    let state = lock(&core.state);
    let track = state.track.as_ref()?;
    Some(Place {
        uri: track.uri.clone(),
        position_ms: current_position(core, &state),
    })
}

/// Wi-Fi takes a few seconds to come back, and a player that starts without it looks signed out.
async fn wait_until_online(core: Core) {
    let mut backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(30));
    while !core.api.is_reachable().await {
        tokio::time::sleep(backoff.next_delay()).await;
    }
}

fn request_restart(core: &Core) {
    log::info!("Restarting the player for a new connection");
    // Until it reports that itself, nothing should be sent to the old one.
    *lock(&core.status) = Status::Restarting;
    let _ = core.player.send(Cmd::Restart);
}

/// Whether Spotify can't reach the player on this computer, although it runs.
pub fn is_player_lost(core: &Core, error: &ApiError) -> bool {
    /// Another restart so soon wouldn't help either.
    const RESTART_GAP: Duration = Duration::from_secs(60);
    let is_unreachable = match error {
        ApiError::Refused(500..=599, _) => true,
        ApiError::Refused(404, why) => {
            why == PLAYER_NOT_LISTED || why.eq_ignore_ascii_case("device not found")
        }
        _ => false,
    };
    is_unreachable
        && !core.is_playing_elsewhere()
        && *lock(&core.status) == Status::Ready
        && lock(&core.player_stopped_at).is_none_or(|at| at.elapsed() > RESTART_GAP)
}

/// Returns whether the player is ready again. The song from before doesn't go on by itself.
pub async fn restart_for_new_song(core: &Core) -> bool {
    const LONGEST_START: Duration = Duration::from_secs(30);
    core.new_song_waits.store(true, Ordering::SeqCst);
    request_restart(core);
    let is_ready = tokio::time::timeout(LONGEST_START, async {
        while *lock(&core.status) != Status::Ready {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    let is_ready = is_ready.await.is_ok();
    core.new_song_waits.store(false, Ordering::SeqCst);
    is_ready
}
