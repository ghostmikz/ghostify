//! Playing songs, and following what the player does.
use super::*;

pub const QUEUE_FILE: &str = "queue.json";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastPlayed {
    pub track: Option<Track>,
    pub context: String,
    pub position_ms: u64,
}

/// What the local player had when it stopped. A new one starts without it.
#[derive(Clone)]
pub struct BeforeExit {
    pub shuffle: bool,
    pub repeat: Repeat,
    pub upcoming: Vec<String>,
}

pub async fn skip_to_next(
    core: Core,
    remote_commands: mpsc::UnboundedSender<Cmd>,
    is_remote: bool,
) {
    if hand_over_next(&core).await {
        tokio::time::sleep(Duration::from_millis(250)).await;
    } else if let Some(track) = final_track(&core) {
        let request = core.play_request.fetch_add(1, Ordering::SeqCst) + 1;
        let similar =
            tokio::time::timeout(Duration::from_secs(8), find_similar_track(&core, &track)).await;
        if core.play_request.load(Ordering::SeqCst) != request {
            return;
        }
        if let Ok(Some(uri)) = similar {
            return send_command(&core, Cmd::PlayUri(uri)).await;
        }
    }
    if is_remote {
        let _ = remote_commands.send(Cmd::Next);
    } else {
        send_command(&core, Cmd::Next).await;
    }
}

/// Extrapolates from the last report, since reports come up to 20 seconds apart.
pub fn current_position(core: &Core, state: &Playback) -> u64 {
    state.position_ms
        + if state.playing {
            lock(&core.state_updated_at).elapsed().as_millis() as u64
        } else {
            0
        }
}

pub fn record_position(core: &Core) {
    let state = lock(&core.state).clone();
    let Some(track) = &state.track else { return };
    let mut last = lock(&core.last_played);
    if last.track.as_ref().is_some_and(|t| t.uri == track.uri) {
        let at = current_position(core, &state);
        last.position_ms = if track.duration_ms > 0 {
            at.min(track.duration_ms)
        } else {
            at
        };
    }
}

pub fn on_playback_change(
    core: &Core,
    state: &Playback,
    playback_tx: &watch::Sender<Playback>,
    last_saved_at: &mut Instant,
) {
    let previous = std::mem::replace(&mut *lock(&core.state), state.clone());
    let track_ended = previous.track.as_ref().is_some_and(|t| {
        t.duration_ms > 0 && current_position(core, &previous) + 1_500 >= t.duration_ms
    });
    *lock(&core.state_updated_at) = Instant::now();
    let _ = playback_tx.send(state.clone());
    let Some(track) = &state.track else { return };
    let track_changed = previous.track.as_ref().map(|t| &t.uri) != Some(&track.uri);
    let mut last = lock(&core.last_played);
    let new = LastPlayed {
        track: Some(track.clone()),
        context: state.context.clone(),
        position_ms: state.position_ms,
    };
    let has_changed = *last != new;
    *last = new;
    if has_changed
        && (track_changed || !state.playing || last_saved_at.elapsed() > Duration::from_secs(30))
    {
        *last_saved_at = Instant::now();
        store::save_json(&core.dirs.state.join("last.json"), &*last);
    }
    drop(last);
    // The same song can be queued twice in a row.
    if track_changed || track_ended && state.position_ms < 5_000 {
        lock(&core.handed_over_during).clear();
    }
    if track_changed {
        let mut recent = lock(&core.recent_uris);
        recent.push_back(track.uri.clone());
        if recent.len() > 100 {
            recent.pop_front();
        }
        drop(recent);
        let picked_by_user = {
            let autoplay = lock(&core.autoplay);
            autoplay.cancelled
                && previous
                    .track
                    .as_ref()
                    .is_some_and(|t| t.uri == autoplay.after_uri)
        };
        if previous.track.is_some()
            && !picked_by_user
            && *lock(&core.sleep) == Some(Sleep::EndOfSong)
        {
            fade_out_and_pause(core.clone());
        }
    }
}

pub fn on_tick(core: &Core) {
    let state = lock(&core.state).clone();
    prepare_autoplay(core, &state);
    let Some(track) = &state.track else { return };
    let position = current_position(core, &state);
    let remaining = track.duration_ms.saturating_sub(position);
    if state.playing
        && state.repeat != Repeat::Track
        && remaining < 12_000
        && *lock(&core.handed_over_during) != track.uri
        && !lock(&core.queue).is_empty()
    {
        *lock(&core.handed_over_during) = track.uri.clone();
        let core = core.clone();
        tokio::spawn(async move { hand_over_next(&core).await });
    }
    let sleep = *lock(&core.sleep);
    if matches!(sleep, Some(Sleep::At(at)) if Instant::now() >= at)
        || sleep == Some(Sleep::EndOfSong)
            && state.playing
            && track.duration_ms > 0
            && remaining < 700
    {
        fade_out_and_pause(core.clone());
    }
}

/// The current song, if it is the last one and autoplay should follow it.
pub fn final_track(core: &Core) -> Option<Track> {
    let state = lock(&core.state);
    let is_last = core.keep_playing.load(Ordering::Relaxed)
        && state.repeat == Repeat::Off
        && lock(&core.player_queue).as_ref().is_some_and(Vec::is_empty)
        && !core.is_playing_elsewhere()
        && lock(&core.queue).is_empty()
        && *lock(&core.sleep) != Some(Sleep::EndOfSong);
    state
        .track
        .clone()
        .filter(|t| is_last && uri_kind(&t.uri) == "track")
}

/// Returns false when the queue is empty.
async fn hand_over_next(core: &Core) -> bool {
    let next = edit_queue(core, |queue| (!queue.is_empty()).then(|| queue.remove(0)));
    let Some(track) = next else {
        return false;
    };
    send_command(core, Cmd::Enqueue(track.uri)).await;
    true
}

/// Saves the queue too, so that it's still there after quitting.
pub fn edit_queue<T>(core: &Core, edit: impl FnOnce(&mut Vec<Track>) -> T) -> T {
    let mut queue = lock(&core.queue);
    let before = queue.clone();
    let result = edit(&mut queue);
    if *queue != before {
        store::save_json(&core.dirs.state.join(QUEUE_FILE), &*queue);
        core.send_news(News::Queue(queue.clone()));
    }
    result
}

/// Sends to the remote device when there is one, else to the local player.
pub async fn send_command(core: &Core, cmd: Cmd) {
    if let Err(error) = try_command(core, cmd).await {
        core.report_error(error);
    }
}

async fn try_command(core: &Core, cmd: Cmd) -> Result<(), ApiError> {
    let Some(device) = lock(&core.route).clone() else {
        let _ = core.player.send(cmd);
        return Ok(());
    };
    expect_on_remote(core, &cmd);
    let to = |path: &str, more: String| format!("/me/player/{path}?device_id={}{more}", device.id);
    let (method, path, body) = match cmd {
        Cmd::Play => (Method::PUT, to("play", String::new()), None),
        Cmd::Pause => (Method::PUT, to("pause", String::new()), None),
        Cmd::Next => (Method::POST, to("next", String::new()), None),
        Cmd::Previous => (Method::POST, to("previous", String::new()), None),
        Cmd::Seek(ms) => (Method::PUT, to("seek", format!("&position_ms={ms}")), None),
        Cmd::Volume(v) => (
            Method::PUT,
            to("volume", format!("&volume_percent={v}")),
            None,
        ),
        Cmd::Shuffle(on) => (Method::PUT, to("shuffle", format!("&state={on}")), None),
        Cmd::Repeat(mode) => (
            Method::PUT,
            to(
                "repeat",
                format!(
                    "&state={}",
                    match mode {
                        Repeat::Off => "off",
                        Repeat::Context => "context",
                        Repeat::Track => "track",
                    }
                ),
            ),
            None,
        ),
        Cmd::Enqueue(uri) => (Method::POST, to("queue", format!("&uri={uri}")), None),
        Cmd::PlayUri(uri) => (
            Method::PUT,
            to("play", String::new()),
            Some(if matches!(uri_kind(&uri), "track" | "episode") {
                json!({"uris":[uri]})
            } else {
                json!({"context_uri":uri})
            }),
        ),
        other => {
            let _ = core.player.send(other);
            return Ok(());
        }
    };
    let result = core.api.call(method, &path, body).await;
    *lock(&core.remote_changed_at) = Some(Instant::now());
    if result.is_err() {
        *lock(&core.remote_expected) = None;
    }
    result.map(|_| ())
}

/// Sends commands to the remote device in order. Repeated volume and seek commands are collapsed
/// into the latest, because Spotify limits requests.
pub async fn relay_commands(
    core: Core,
    mut commands: mpsc::UnboundedReceiver<Cmd>,
    states: mpsc::UnboundedSender<Playback>,
) {
    let mut pending = VecDeque::new();
    let mut needs_poll = false;
    loop {
        if pending.is_empty() {
            let next = tokio::time::timeout(
                if needs_poll {
                    Duration::from_millis(500)
                } else {
                    Duration::MAX
                },
                commands.recv(),
            )
            .await;
            match next {
                Ok(Some(cmd)) => pending.push_back(cmd),
                Ok(None) => return,
                Err(_) => {
                    needs_poll = false;
                    tokio::spawn(poll_remote_playback(core.clone(), states.clone()));
                    continue;
                }
            }
        }
        while let Ok(cmd) = commands.try_recv() {
            if matches!(
                (pending.back(), &cmd),
                (Some(Cmd::Volume(_)), Cmd::Volume(_)) | (Some(Cmd::Seek(_)), Cmd::Seek(_))
            ) {
                pending.pop_back();
            }
            pending.push_back(cmd);
        }
        if let Some(cmd) = pending.pop_front()
            && let Err(error) = try_command(&core, cmd).await
        {
            core.report_error(error);
            // The other presses would fail too, and make a break that Spotify wants even longer.
            pending.extend(std::iter::from_fn(|| commands.try_recv().ok()));
            pending.retain(|cmd| !matches!(cmd, Cmd::Next | Cmd::Previous));
        }
        needs_poll = true;
    }
}

pub async fn resume_last_played(core: Core) {
    let last = lock(&core.last_played).clone();
    let Some(track) = last.track else {
        return core.send_news(News::PlayFailed);
    };
    // A radio is mixed anew each time, so it can't be opened at the song that was playing.
    let context = if last.context.is_empty() || is_radio(&last.context) {
        track.uri.clone()
    } else {
        last.context
    };
    // Fallback for contexts that can't be opened at a given song.
    let page: Content = store::load_json(&core.page_path(if uri_kind(&context) == "collection" {
        "liked"
    } else {
        &context
    }));
    let mut around: Vec<String> = page
        .tracks
        .iter()
        .skip_while(|t| t.uri != track.uri)
        .take(500)
        .map(|t| t.uri.clone())
        .collect();
    let upcoming = lock(&core.before_exit)
        .as_ref()
        .map(|before| before.upcoming.clone())
        .unwrap_or_default();
    if around.is_empty() && !upcoming.is_empty() {
        around = std::iter::once(track.uri.clone()).chain(upcoming).collect();
    }
    // Spotify can't open a list it doesn't know, such as Replay, so it gets the songs themselves.
    let context = if context == track.uri && !around.is_empty() {
        String::new()
    } else {
        context
    };
    play(
        core,
        context,
        Some(track.uri),
        false,
        around,
        last.position_ms,
    )
    .await;
}

pub async fn play(
    core: Core,
    context: String,
    from: Option<String>,
    shuffle: bool,
    around: Vec<String>,
    position: u64,
) {
    let load_id = core.play_request.fetch_add(1, Ordering::SeqCst) + 1;
    let (context, around) = match context.as_str() {
        "liked" => (core.liked_songs_uri(), around),
        "forgotten" => (String::new(), forgotten_uris(&core, shuffle)),
        _ => (context, around),
    };
    let single = matches!(uri_kind(&context), "track" | "episode");
    let has_failed = || matches!(*lock(&core.status), Status::Failed(_));
    let is_here = || !core.is_playing_elsewhere();
    if is_here() && has_failed() {
        // Until the player reports that itself, the song has to wait.
        *lock(&core.status) = Status::Restarting;
    }
    let must_wait = || is_here() && is_player_starting(&core);
    if must_wait() {
        let _ = core.player.send(Cmd::Retry);
    }
    for _ in 0..300 {
        if !must_wait() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        if core.play_request.load(Ordering::SeqCst) != load_id {
            return;
        }
    }
    if must_wait() || (is_here() && has_failed()) {
        core.send_news(News::PlayFailed);
        return core.send_news(News::Toast("The player isn't ready".into()));
    }
    restore_modes(&core, shuffle).await;
    // The local player is faster and works when the Web API is down. It continues with similar
    // songs afterwards, so skip it when playback should stop.
    let must_stop_after = uri_kind(&context) == "track"
        && !core.keep_playing.load(Ordering::Relaxed)
        && !core.is_playing_elsewhere();
    if position == 0 && !context.is_empty() && (single || from.is_none()) && !must_stop_after {
        return send_command(&core, Cmd::PlayUri(context)).await;
    }
    let is_custom_order = context.is_empty();
    let mut body = if is_custom_order {
        json!({"uris":around})
    } else if single {
        json!({"uris":[context]})
    } else {
        json!({"context_uri":context})
    };
    if let (false, false, Some(from)) = (single, is_custom_order, &from) {
        body["offset"] = json!({"uri":from});
    }
    if position > 0 {
        body["position_ms"] = json!(position);
    }
    let start = || start_or_send_songs(&core, load_id, &body, from.as_deref(), &around, position);
    let mut result = start().await;
    if let Err(error) = &result
        && is_player_lost(&core, error)
        && core.play_request.load(Ordering::SeqCst) == load_id
        && restart_for_new_song(&core).await
        && core.play_request.load(Ordering::SeqCst) == load_id
    {
        restore_modes(&core, shuffle).await;
        result = start().await;
    }
    if let Err(error) = result
        && core.play_request.load(Ordering::SeqCst) == load_id
    {
        core.send_news(News::PlayFailed);
        let mut state = lock(&core.state).clone();
        if state.track.is_some() {
            state.position_ms = current_position(&core, &state);
            core.send_news(News::Player(Event::State(state)));
        }
        core.report_error(error);
    }
}

/// Shuffles if asked to, or if the player did before it stopped. The same goes for repeat.
async fn restore_modes(core: &Core, shuffle: bool) {
    let before = if core.is_playing_elsewhere() {
        None
    } else {
        lock(&core.before_exit).take()
    };
    if shuffle || before.as_ref().is_some_and(|b| b.shuffle) {
        send_command(core, Cmd::Shuffle(true)).await;
    }
    if let Some(before) = before
        && before.repeat != Repeat::Off
    {
        send_command(core, Cmd::Repeat(before.repeat)).await;
    }
}

pub fn is_player_starting(core: &Core) -> bool {
    matches!(
        *lock(&core.status),
        Status::Starting | Status::Restarting | Status::Downloading(_)
    )
}

async fn start_or_send_songs(
    core: &Core,
    request: u64,
    body: &Value,
    from: Option<&str>,
    around: &[String],
    position: u64,
) -> Result<(), ApiError> {
    let result = start_playback(core, request, body).await;
    let (Err(ApiError::Refused(400 | 403, _)), Some(from)) = (&result, from) else {
        return result;
    };
    // This context can't be opened at a given song, so send the songs themselves.
    let at = around.iter().position(|u| u == from).unwrap_or(0);
    let uris: Vec<_> = if around.is_empty() {
        vec![from]
    } else {
        around[at..].iter().take(500).map(String::as_str).collect()
    };
    let songs = json!({"uris": uris, "position_ms": position});
    start_playback(core, request, &songs).await
}

async fn start_playback(core: &Core, request: u64, body: &Value) -> Result<(), ApiError> {
    for attempt in 0..2 {
        let device = target_device_id(core).await?;
        *lock(&core.remote_changed_at) = Some(Instant::now());
        *lock(&core.remote_expected) = None;
        if core.play_request.load(Ordering::SeqCst) != request {
            return Ok(());
        }
        match core
            .api
            .call(
                Method::PUT,
                &format!("/me/player/play?device_id={device}"),
                Some(body.clone()),
            )
            .await
        {
            Err(ApiError::Refused(404, _)) if attempt == 0 => *lock(&core.device_id) = None,
            // Often over at once.
            Err(ApiError::Refused(500..=599, _)) if attempt == 0 => {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            other => return other.map(|_| ()),
        }
    }
    Ok(())
}
