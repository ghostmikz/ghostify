//! Takes each [`Ask`] and starts the work for it.
use super::*;

struct Worker {
    core: Core,
    settings: Settings,
    playback_tx: watch::Sender<Playback>,
    audio_tap: Arc<AudioTap>,
    remote_commands: mpsc::UnboundedSender<Cmd>,
    /// The player went down mid-song, so playback resumes once it's back.
    resume_when_ready: bool,
    sleep_watch: SleepWatch,
    last_played_saved_at: Instant,
    sign_in_task: Option<JoinHandle<()>>,
    library_task: Option<JoinHandle<()>>,
    lyrics_task: Option<JoinHandle<()>>,
    remote_states: mpsc::UnboundedSender<Playback>,
    follow_task: Option<JoinHandle<()>>,
    /// What the player here last said about another device: the song, and whether it plays.
    seen_elsewhere: Option<(String, bool)>,
}

impl Worker {
    fn handle_remote_state(&mut self, state: Playback) {
        if !self.core.is_playing_elsewhere() {
            return;
        }
        self.on_playback_change(&state);
        self.core.send_news(News::Player(Event::State(state)));
    }

    pub fn on_playback_change(&mut self, state: &Playback) {
        on_playback_change(
            &self.core,
            state,
            &self.playback_tx,
            &mut self.last_played_saved_at,
        );
    }

    fn handle_event(&mut self, mut event: Event) {
        let core = self.core.clone();
        // The window shows and saves the volume it had before the fade.
        if let Event::State(state) = &mut event
            && let Some(volume) = *lock(&core.sleep_fade)
        {
            state.volume = volume;
        }
        match &mut event {
            Event::Pid(pid) => {
                self.audio_tap
                    .pid
                    .store(pid.unwrap_or(0), Ordering::Relaxed);
                if pid.is_none() {
                    self.on_player_exit();
                }
            }
            Event::Status(status) => {
                // Read first: once the status is known, the new song starts and clears it.
                let new_song_waits = core.new_song_waits.load(Ordering::SeqCst);
                *lock(&core.status) = status.clone();
                if *status == Status::Ready {
                    self.on_player_ready(new_song_waits);
                }
            }
            Event::State(state) => {
                if core.is_playing_elsewhere() {
                    // Reports from just before a transfer still arrive after it.
                    let is_stale = lock(&core.route_changed_at).elapsed() < TRANSFER_GRACE;
                    if is_stale {
                        return;
                    }
                    if state.active && state.playing {
                        return_to_this_computer(&core);
                    } else if state.active || !self.is_change_elsewhere(state) {
                        return;
                    } else {
                        // It doesn't know how loud the other device is.
                        state.volume = lock(&core.state).volume;
                    }
                } else if !state.active && state.playing {
                    self.follow_other_device();
                    state.playing = false;
                }
                self.on_playback_change(state);
            }
            Event::Queue(tracks) => {
                *lock(&core.player_queue) = Some(tracks.clone());
                if core.is_playing_elsewhere() {
                    return;
                }
            }
            _ => {}
        }
        core.send_news(News::Player(event));
    }

    fn follow_other_device(&mut self) {
        if self
            .follow_task
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
        {
            let states = self.remote_states.clone();
            self.follow_task = Some(tokio::spawn(follow_other_device(self.core.clone(), states)));
        }
    }

    /// The player repeats itself, also when it has lost its connection, so only changes count.
    fn is_change_elsewhere(&mut self, state: &Playback) -> bool {
        let Some(track) = &state.track else {
            return false;
        };
        let seen = Some((track.uri.clone(), state.playing));
        if seen == self.seen_elsewhere || is_from_before_press(&self.core, state.playing) {
            return false;
        }
        self.seen_elsewhere = seen;
        true
    }

    fn on_player_ready(&mut self, new_song_waits: bool) {
        let core = &self.core;
        let resumes = std::mem::take(&mut self.resume_when_ready);
        if resumes && !new_song_waits && !core.is_playing_elsewhere() {
            log::info!("Picking up where the music stopped");
            tokio::spawn(resume_last_played(core.clone()));
        }
    }

    fn on_player_exit(&mut self) {
        let core = &self.core;
        let woke = self.sleep_watch.woke.take();
        *lock(&core.player_stopped_at) = Some(Instant::now());
        *lock(&core.device_id) = None;
        let upcoming = lock(&core.player_queue).take().unwrap_or_default();
        {
            let mut status = lock(&core.status);
            if *status == Status::Ready {
                *status = Status::Restarting;
            }
        }
        if core.is_playing_elsewhere() {
            return;
        }
        record_position(core);
        *lock(&core.autoplay) = Autoplay::default();
        let previous = std::mem::take(&mut *lock(&core.state));
        if let Some(woke) = woke.filter(|_| previous.playing) {
            woke.restore_place(core);
        }
        if previous.track.is_some() {
            *lock(&core.before_exit) = Some(BeforeExit {
                shuffle: previous.shuffle,
                repeat: previous.repeat,
                upcoming: upcoming.into_iter().map(|track| track.uri).collect(),
            });
        }
        self.resume_when_ready |= previous.playing;
        let _ = self.playback_tx.send(Playback::default());
    }

    /// What the user does now overrules what Ghostify was going to do by itself.
    fn overrule_plans(&mut self, ask: &Ask) {
        let core = &self.core;
        stop_fade(core, ask);
        match ask {
            Ask::Player(Cmd::Play) => *lock(&core.autoplay) = Autoplay::default(),
            Ask::Player(Cmd::Shuffle(on)) => {
                if let Some(before) = &mut *lock(&core.before_exit) {
                    before.shuffle = *on;
                }
            }
            Ask::Player(Cmd::Repeat(mode)) => {
                if let Some(before) = &mut *lock(&core.before_exit) {
                    before.repeat = *mode;
                }
            }
            Ask::Player(Cmd::Pause | Cmd::Next | Cmd::Previous)
            | Ask::Play { .. }
            | Ask::UseDevice(_)
            | Ask::SignOut => cancel_autoplay(core),
            _ => {}
        }
        if matches!(
            ask,
            Ask::Player(Cmd::Play | Cmd::Pause)
                | Ask::Play { .. }
                | Ask::UseDevice(_)
                | Ask::SignOut
        ) {
            self.resume_when_ready = false;
        }
        if matches!(
            ask,
            Ask::Player(Cmd::Play | Cmd::Pause | Cmd::Next | Cmd::Previous | Cmd::Seek(_))
                | Ask::Play { .. }
                | Ask::UseDevice(_)
        ) {
            self.sleep_watch.forget_place();
        }
    }

    async fn handle_ask(&mut self, ask: Ask) {
        let core = self.core.clone();
        self.overrule_plans(&ask);
        match ask {
            Ask::Quit => {}
            Ask::SignIn(client_id) => {
                if let Some(previous) = self.sign_in_task.take() {
                    previous.abort();
                    let _ = previous.await;
                }
                self.sign_in_task = Some(tokio::spawn(sign_in(core, client_id)));
            }
            Ask::SignOut => {
                let _ = core.player.send(Cmd::Pause);
                core.api.sign_out().await;
                if core.is_playing_elsewhere() {
                    let _ = self.playback_tx.send(Playback::default());
                }
                forget_account(&core);
            }
            Ask::Player(cmd) => self.handle_player_command(cmd),
            Ask::Play {
                context,
                from,
                shuffle,
                around,
            } => {
                tokio::spawn(play(core, context, from, shuffle, around, 0));
            }
            Ask::Load(key) => {
                if key == "home" {
                    tokio::spawn(load_page(core.clone(), NEW_RELEASES.into()));
                }
                tokio::spawn(load_page(core, key));
            }
            Ask::LoadMoreResults(key, from) => {
                tokio::spawn(load_more_results(core, key, from));
            }
            Ask::CheckLiked(uri) => {
                tokio::spawn(check_liked(core, uri));
            }
            Ask::Queue { tracks, first } => {
                edit_queue(&core, |queue| {
                    let start_index = if first { 0 } else { queue.len() };
                    queue.splice(start_index..start_index, tracks);
                });
            }
            Ask::SetQueue(tracks) => {
                edit_queue(&core, |queue| *queue = tracks);
            }
            Ask::Sleep(sleep) => *lock(&core.sleep) = sleep,
            Ask::Devices => {
                tokio::spawn(list_devices(core));
            }
            Ask::OpenBackupPlayer => {
                tokio::spawn(start_backup_player(core));
            }
            Ask::UseDevice(target) => {
                tokio::spawn(transfer_playback(core, target));
            }
            Ask::Lyrics(track) => {
                // Skipping through songs would ask for the lyrics of each.
                if let Some(previous) = self.lyrics_task.take() {
                    previous.abort();
                }
                self.lyrics_task = Some(tokio::spawn(fetch_lyrics(core, track)));
            }
            Ask::Settings(settings) => self.apply_settings(settings),
            Ask::SavePicture { name, size, pixels } => {
                tokio::task::spawn_blocking(move || save_picture(&core, &name, size, &pixels));
            }
            Ask::PrepareCover { playlist, picture } => {
                tokio::task::spawn_blocking(move || prepare_cover(&core, playlist, &picture));
            }
            Ask::LookForUpdate => {
                tokio::spawn(look_for_update(core));
            }
            Ask::Like(..)
            | Ask::AddToPlaylist { .. }
            | Ask::RemoveFromPlaylist { .. }
            | Ask::RestoreSongs { .. }
            | Ask::MoveInPlaylist { .. }
            | Ask::NewPlaylist { .. }
            | Ask::EditPlaylist { .. }
            | Ask::UnfollowPlaylist(_) => self.edit_library(ask),
        }
    }

    fn edit_library(&mut self, edit: Ask) {
        let core = self.core.clone();
        match edit {
            Ask::Like(uris, on) => {
                self.edit_in_turn(set_liked(core, uris, on));
            }
            Ask::AddToPlaylist {
                playlist,
                uris,
                allow_copies,
            } => {
                self.edit_in_turn(add_to_playlist(core, playlist, uris, allow_copies));
            }
            Ask::RemoveFromPlaylist {
                playlist,
                songs,
                copies_left,
            } => {
                self.edit_in_turn(remove_from_playlist(core, playlist, songs, copies_left));
            }
            Ask::RestoreSongs { key, songs } => {
                self.edit_in_turn(restore_songs(core, key, songs));
            }
            Ask::MoveInPlaylist {
                playlist,
                version,
                moves,
            } => {
                tokio::spawn(move_in_playlist(core, playlist, version, moves));
            }
            Ask::NewPlaylist { name, uris } => {
                tokio::spawn(create_playlist(core, name, uris));
            }
            Ask::EditPlaylist { uri, edit } => {
                tokio::spawn(edit_details(core, uri, edit));
            }
            Ask::UnfollowPlaylist(uri) => {
                tokio::spawn(unfollow_playlist(core, uri));
            }
            _ => {}
        }
    }

    /// Waits for the edit before this one, so the last press wins.
    fn edit_in_turn(&mut self, edit: impl Future<Output = ()> + Send + 'static) {
        let previous = self.library_task.take();
        self.library_task = Some(tokio::spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            edit.await;
        }));
    }

    fn handle_player_command(&self, cmd: Cmd) {
        let core = self.core.clone();
        let is_remote = core.is_playing_elsewhere();
        let nothing_loaded = lock(&core.state).track.is_none();
        match cmd {
            Cmd::Play if nothing_loaded => {
                tokio::spawn(resume_last_played(core));
            }
            Cmd::Seek(ms) if !is_remote && nothing_loaded => {
                lock(&core.last_played).position_ms = ms;
            }
            // A song handed over while the player is down would be lost.
            Cmd::Next if !is_remote && *lock(&core.status) != Status::Ready => {
                let _ = core.player.send(Cmd::Retry);
            }
            Cmd::Next => {
                tokio::spawn(skip_to_next(core, self.remote_commands.clone(), is_remote));
            }
            Cmd::SetKey(_) | Cmd::Configure(_) | Cmd::Retry | Cmd::Restart | Cmd::Quit => {
                let _ = core.player.send(cmd);
            }
            _ if is_remote => {
                expect_on_remote(&core, &cmd);
                let _ = self.remote_commands.send(cmd);
            }
            _ => {
                let _ = core.player.send(cmd);
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        let core = &self.core;
        core.keep_playing
            .store(settings.keep_playing, Ordering::Relaxed);
        let prefs = player_prefs(&settings);
        if prefs != player_prefs(&self.settings) {
            let _ = core.player.send(Cmd::Configure(prefs));
        }
        store::save_json(&core.dirs.config.join("settings.json"), &settings);
        self.settings = settings;
    }
}

pub fn player_prefs(settings: &Settings) -> soloist::Prefs {
    soloist::Prefs {
        name: soloist::device_name(),
        volume: settings.volume,
        quality: settings.quality,
        normalize: settings.normalize,
        key_saved: settings.player_key_saved,
    }
}

pub async fn run(
    core: Core,
    settings: Settings,
    mut asks: mpsc::UnboundedReceiver<Ask>,
    mut events: mpsc::UnboundedReceiver<Event>,
    playback_tx: watch::Sender<Playback>,
    audio_tap: Arc<AudioTap>,
    supervisor: soloist::Player,
) {
    let _ = std::fs::create_dir_all(core.dirs.cache.join("pages"));
    let queue = lock(&core.queue).clone();
    if !queue.is_empty() {
        core.send_news(News::Queue(queue));
    }
    let player = tokio::spawn(supervisor.run());
    if settings.client_id.is_empty() {
        core.send_news(News::SignedOut);
    } else {
        tokio::spawn(restore_sign_in(core.clone(), settings.client_id.clone()));
    }
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let (remote_tx, mut remote_states) = mpsc::unbounded_channel::<Playback>();
    let mut last_polled_at = Instant::now();
    let (remote_commands, commands_to_relay) = mpsc::unbounded_channel();
    tokio::spawn(relay_commands(
        core.clone(),
        commands_to_relay,
        remote_tx.clone(),
    ));
    let mut worker = Worker {
        core: core.clone(),
        settings,
        playback_tx,
        audio_tap,
        remote_commands,
        resume_when_ready: false,
        sleep_watch: SleepWatch::new(&core),
        last_played_saved_at: Instant::now(),
        sign_in_task: None,
        library_task: None,
        lyrics_task: None,
        remote_states: remote_tx.clone(),
        follow_task: None,
        seen_elsewhere: None,
    };
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                worker.sleep_watch.tick(&core);
                // Right after a sleep the player reports a wrong position, which would end songs.
                if worker.sleep_watch.woke.is_none() {
                    on_tick(&core);
                }
                let is_due = last_polled_at.elapsed() > remote_poll_gap(&core);
                if core.is_playing_elsewhere() && is_due {
                    last_polled_at = Instant::now();
                    tokio::spawn(poll_remote_playback(core.clone(), remote_tx.clone()));
                }
            }
            state = remote_states.recv() => {
                if let Some(state) = state {
                    worker.handle_remote_state(state);
                }
            }
            event = events.recv() => match event {
                Some(event) => worker.handle_event(event),
                None => break,
            },
            ask = asks.recv() => match ask {
                Some(Ask::Quit) | None => break,
                Some(ask) => worker.handle_ask(ask).await,
            },
        }
    }
    record_position(&core);
    store::save_json(
        &core.dirs.state.join("last.json"),
        &*lock(&core.last_played),
    );
    let _ = core.player.send(Cmd::Quit);
    let _ = player.await;
}
