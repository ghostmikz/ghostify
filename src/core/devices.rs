//! Playing on other devices, such as a phone.
use super::*;

/// How long Spotify may keep reporting the old device after a transfer.
pub const TRANSFER_GRACE: Duration = Duration::from_secs(4);

fn parse_devices(answer: &Value) -> Vec<Device> {
    answer["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Device::from_api)
        .collect()
}

pub async fn list_devices(core: Core) {
    match core.api.get("/me/player/devices").await {
        Ok(answer) => {
            let own_name = soloist::device_name();
            let mut devices = parse_devices(&answer);
            devices.retain(|d| d.name != own_name);
            core.send_news(News::Devices(devices));
        }
        Err(error) => core.report_error(error),
    }
}

pub fn return_to_this_computer(core: &Core) {
    *lock(&core.route) = None;
    core.send_news(News::Route(None));
    let ahead = lock(&core.player_queue).clone().unwrap_or_default();
    core.send_news(News::Player(Event::Queue(ahead)));
}

pub fn expect_on_remote(core: &Core, cmd: &Cmd) {
    let now = Instant::now();
    *lock(&core.remote_changed_at) = Some(now);
    let mut expected = lock(&core.remote_expected);
    *expected = match cmd {
        Cmd::Play => Some((true, now)),
        Cmd::Pause => Some((false, now)),
        Cmd::Volume(_) | Cmd::Seek(_) | Cmd::Shuffle(_) | Cmd::Repeat(_) => *expected,
        _ => None,
    };
}

/// Whether an answer asked for at `asked_at` still describes the time before a button was pressed.
fn is_old_answer(core: &Core, asked_at: Instant, playing: bool) -> bool {
    let was_changed_since = lock(&core.remote_changed_at).is_some_and(|at| at > asked_at);
    was_changed_since || is_from_before_press(core, playing)
}

/// Every poll counts towards Spotify's limit, so they are only frequent when something is about to
/// change: after a command, and around the end of a song.
pub fn remote_poll_gap(core: &Core) -> Duration {
    const USUAL: Duration = Duration::from_secs(15);
    const WHEN_CHANGING: Duration = Duration::from_secs(4);
    const COMMAND_SETTLES_IN: Duration = Duration::from_secs(10);
    let was_told =
        lock(&core.remote_changed_at).is_some_and(|at| at.elapsed() < COMMAND_SETTLES_IN);
    let state = lock(&core.state).clone();
    let is_ending = state.playing
        && state.track.as_ref().is_some_and(|t| {
            t.duration_ms > 0
                && current_position(core, &state) + WHEN_CHANGING.as_millis() as u64 > t.duration_ms
        });
    if was_told || is_ending {
        WHEN_CHANGING
    } else {
        USUAL
    }
}

pub async fn poll_remote_playback(core: Core, states: mpsc::UnboundedSender<Playback>) {
    let asked_at = Instant::now();
    let Ok(answer) = core.api.get("/me/player").await else {
        return;
    };
    if is_old_answer(&core, asked_at, answer["is_playing"] == true) {
        return;
    }
    let Some(device) = Device::from_api(&answer["device"]) else {
        return;
    };
    let Some(known) = lock(&core.route).clone() else {
        return;
    };
    if known.id != device.id && lock(&core.route_changed_at).elapsed() < TRANSFER_GRACE {
        return;
    }
    if device.name == soloist::device_name() {
        return return_to_this_computer(&core);
    }
    if known.id != device.id {
        *lock(&core.route) = Some(device.clone());
        core.send_news(News::Route(Some(device)));
    }
    let _ = states.send(Playback::from_api(&answer));
}

/// Finds out which device plays the music that was started there, and goes along with it.
pub async fn follow_other_device(core: Core, states: mpsc::UnboundedSender<Playback>) {
    let since_transfer = lock(&core.route_changed_at).elapsed();
    tokio::time::sleep(TRANSFER_GRACE.saturating_sub(since_transfer)).await;
    let request = core.play_request.load(Ordering::SeqCst);
    let asked_at = Instant::now();
    let Ok(answer) = core.api.get("/me/player").await else {
        return;
    };
    let Some(device) = Device::from_api(&answer["device"]) else {
        return;
    };
    let was_overruled = core.play_request.load(Ordering::SeqCst) != request
        || is_old_answer(&core, asked_at, true)
        || lock(&core.route_changed_at).elapsed() < TRANSFER_GRACE;
    if was_overruled
        || answer["is_playing"] != true
        || device.name == soloist::device_name()
        || core.is_playing_elsewhere()
    {
        return;
    }
    *lock(&core.route) = Some(device.clone());
    core.send_news(News::Route(Some(device)));
    let _ = states.send(Playback::from_api(&answer));
}

/// Whether Spotify may not have carried out the last press of play or pause yet.
pub fn is_from_before_press(core: &Core, playing: bool) -> bool {
    /// Spotify may repeat the old state for a moment after it took a command.
    const SPOTIFY_CATCHES_UP_IN: Duration = Duration::from_secs(3);
    lock(&core.remote_expected)
        .is_some_and(|(expected, at)| expected != playing && at.elapsed() < SPOTIFY_CATCHES_UP_IN)
}

pub async fn start_backup_player(core: Core) {
    let fetch_devices = async || {
        core.api
            .get("/me/player/devices")
            .await
            .map(|answer| parse_devices(&answer))
    };
    let before = fetch_devices().await.unwrap_or_default();
    let computer_name = platform::computer_name();
    let find_spotify = |found: &[Device], new: bool| {
        found
            .iter()
            .find(|d| d.name == computer_name)
            .or_else(|| {
                found.iter().find(|d| {
                    new && d.kind == "Computer"
                        && d.name != soloist::device_name()
                        && !before.contains(d)
                })
            })
            .cloned()
    };
    let mut device = find_spotify(&before, false);
    if device.is_none() {
        if let Err(error) = platform::spotify_app::open() {
            return core.send_news(News::Toast(error.to_string()));
        }
        core.send_news(News::Toast("Opening Spotify's app".into()));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            device = fetch_devices()
                .await
                .ok()
                .and_then(|found| find_spotify(&found, true));
            if device.is_some() {
                break;
            }
        }
    }
    match device {
        Some(device) => transfer_playback(core, Some(device)).await,
        None => core.send_news(News::Toast(
            "Spotify's app didn't show up. Is it signed in to the same account?".into(),
        )),
    }
}

pub async fn transfer_playback(core: Core, target: Option<Device>) {
    let playing = lock(&core.state).playing;
    *lock(&core.route_changed_at) = Instant::now();
    *lock(&core.remote_changed_at) = Some(Instant::now());
    *lock(&core.remote_expected) = None;
    let result = async {
        let id = match &target {
            Some(there) => there.id.clone(),
            None => {
                let _ = core.player.send(Cmd::Activate);
                local_device_id(&core).await?
            }
        };
        core.api
            .call(
                Method::PUT,
                "/me/player",
                Some(json!({"device_ids":[id],"play":playing})),
            )
            .await
            .map(|_| ())
    }
    .await;
    match result {
        Ok(()) => {
            *lock(&core.route_changed_at) = Instant::now();
            if target.is_none() {
                return return_to_this_computer(&core);
            }
            *lock(&core.route) = target.clone();
            core.send_news(News::Route(target));
        }
        Err(error) => core.report_error(error),
    }
}

pub const PLAYER_NOT_LISTED: &str = "the player isn't connected yet";

pub async fn target_device_id(core: &Core) -> Result<String, ApiError> {
    if let Some(device) = lock(&core.route).clone() {
        return Ok(device.id);
    }
    local_device_id(core).await
}

async fn local_device_id(core: &Core) -> Result<String, ApiError> {
    if let Some(id) = lock(&core.device_id).clone() {
        return Ok(id);
    }
    let name = soloist::device_name();
    for attempt in 0..6 {
        let answer = core.api.get("/me/player/devices").await?;
        let found = answer["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|d| d["name"] == name.as_str())
            .and_then(|d| d["id"].as_str());
        if let Some(found) = found {
            *lock(&core.device_id) = Some(found.to_owned());
            return Ok(found.to_owned());
        }
        if attempt == 0 {
            let _ = core.player.send(Cmd::Activate);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(ApiError::Refused(404, PLAYER_NOT_LISTED.into()))
}
