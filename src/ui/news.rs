//! What the window does with each [`News`] from the core.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub enum MoreResults {
    Loading,
    Failed,
}

impl App {
    fn add_results(&mut self, key: &str, from: usize, results: Option<Content>) {
        // A newer search may have replaced the page that asked for these.
        let Some(page) = self
            .pages
            .get_mut(key)
            .filter(|page| page.more_from == Some(from))
        else {
            return;
        };
        let Some(results) = results else {
            self.more_results
                .insert(key.to_owned(), MoreResults::Failed);
            return;
        };
        self.more_results.remove(key);
        page.more_from = results.more_from;
        let known: HashSet<String> = page.tracks.iter().map(|t| t.uri.clone()).collect();
        page.tracks.extend(
            results
                .tracks
                .into_iter()
                .filter(|t| !known.contains(&t.uri)),
        );
        for (name, cards) in results.shelves {
            match page.shelves.iter_mut().find(|(shelf, _)| *shelf == name) {
                Some((_, shown)) => {
                    let known: HashSet<String> = shown.iter().map(|c| c.uri.clone()).collect();
                    shown.extend(cards.into_iter().filter(|c| !known.contains(&c.uri)));
                }
                None => page.shelves.push((name, cards)),
            }
        }
    }

    pub fn receive_news(&mut self, ctx: &egui::Context) {
        let Some(core) = &self.core else { return };
        let news: Vec<_> = core.news.try_iter().collect();
        for news in news {
            self.handle_news(ctx, news);
        }
    }

    pub fn handle_news(&mut self, ctx: &egui::Context, news: News) {
        match news {
            News::Account(account) => {
                let new = self.account.as_ref() != Some(&account);
                self.account = Some(account);
                self.signed_out = false;
                self.signing_in = false;
                self.sign_in_error = None;
                self.sign_in_delay = None;
                if new {
                    let key = self.page().to_owned();
                    self.reload_page(&key);
                    self.on_track_change();
                }
            }
            News::SignedOut => {
                self.signed_out = true;
                self.signing_in = false;
                self.sign_in_delay = None;
                self.account = None;
                self.pages.clear();
                self.more_results.clear();
                self.query.clear();
                self.playlists.clear();
                self.liked.clear();
                self.goes_to_playing_song = false;
            }
            News::SignInFailed(why) => {
                self.signing_in = false;
                self.sign_in_error = Some(why);
            }
            News::SignInDelayed(why) => self.sign_in_delay = Some(why),
            News::Playlists(list) => {
                self.liked.retain(|uri, _| uri_kind(uri) != "playlist");
                self.playlists = list;
            }
            News::Page(key, content) => self.receive_page(ctx, key, content),
            News::PlaylistChanged(playlist) => {
                if self.page() == playlist {
                    self.reload_page(&playlist);
                } else {
                    self.pages.remove(&playlist);
                }
            }
            News::SongsRemoved(key, songs) => self.offer_undo(key, songs),
            News::AlreadyInPlaylist(playlist, uris) => self.offer_to_add_anyway(playlist, uris),
            News::MoreTracks(key, tracks, done) => {
                self.row_order = None;
                if let Some(page) = self.pages.get_mut(&key) {
                    page.tracks.extend(tracks);
                    page.done = done;
                }
            }
            News::MoreTracksFailed(key) => {
                self.more_results.insert(key, MoreResults::Failed);
            }
            News::MoreResults(key, from, results) => self.add_results(&key, from, results),
            News::Liked(uri, on) => {
                self.liked.insert(uri, on);
            }
            News::Lyrics(uri, result) => {
                if self.lyrics.as_ref().is_some_and(|(u, _)| *u == uri) {
                    self.lyrics = Some((uri, Some(result)));
                }
            }
            News::Toast(text) => self.toast(text),
            News::PlayFailed => {
                self.commit_position();
                self.playback.playing = false;
            }
            News::Queue(own) => {
                self.hand_queued = own;
                self.dragged_queue_row = None;
            }
            News::SleepEnded => {
                self.sleep = None;
                // Don't save the volume while the sleep timer fades out.
                self.volume_hold = Some(Instant::now() + Duration::from_secs(6));
            }
            News::PictureSaved(path) => {
                let folder = path.as_ref().and_then(|path| path.parent()?.file_name());
                self.toast(match folder {
                    Some(folder) => format!("Saved in {}", folder.to_string_lossy()),
                    None => "Couldn't save the picture.".into(),
                });
            }
            News::CoverReady(playlist, cover) => self.receive_cover(ctx, &playlist, cover),
            News::Update(update) => self.updates.found = Some(update),
            News::Devices(devices) => self.devices = Some(devices),
            News::Route(route) => {
                let place = route
                    .as_ref()
                    .map_or("this computer".to_owned(), |d| d.name.clone());
                if self.route != route && !self.signed_out {
                    self.toast(format!("Playing on {place}"));
                }
                self.route = route;
                if self.route.is_some() {
                    self.queue.clear();
                }
            }
            News::Quit => self.quit(ctx),
            News::TrayLost => {
                if self.settings.tray {
                    self.raised = true;
                }
            }
            News::Raise => {
                self.raised = true;
                self.show_big_window(ctx);
            }
            News::Player(event) => self.handle_player_event(event),
        }
    }

    fn receive_page(&mut self, ctx: &egui::Context, key: String, content: Content) {
        // Trying to load the rest of a list again may fail as well. Its first songs stay.
        if let Some(why) = &content.error
            && let Some(shown) = self.pages.get(&key)
            && !shown.done
            && !shown.tracks.is_empty()
        {
            self.toast(why.clone());
            self.more_results.insert(key, MoreResults::Failed);
            return;
        }
        if key == "liked" {
            self.liked
                .extend(content.tracks.iter().map(|t| (t.uri.clone(), true)));
        }
        if key == "library" {
            for card in content.shelves.iter().flat_map(|(_, cards)| cards) {
                self.liked.entry(card.uri.clone()).or_insert(true);
            }
        }
        if uri_kind(&key) == "playlist" {
            self.reorder_pending = false;
        }
        if self.dragged.as_ref().is_some_and(|h| h.key == key) {
            self.dragged = None;
        }
        // The selection is stored by position, which may now be a different song.
        if self
            .pages
            .get(&key)
            .is_some_and(|old| old.tracks != content.tracks)
        {
            if self.selection.0 == key {
                self.selection = Default::default();
            }
            if self.page() == key {
                egui::Popup::close_all(ctx);
            }
        }
        // A page that loads at once comes in with the page's own transition.
        let has_waited = self.page_transition.0 == key
            && self.page_transition.1.elapsed().as_secs_f32() > PAGE_TRANSITION_TIME;
        if has_waited && !self.pages.contains_key(&key) {
            self.page_came_at = Some(Instant::now());
        }
        self.row_order = None;
        self.more_results.remove(&key);
        self.pages.insert(key, content);
    }

    fn handle_player_event(&mut self, event: Event) {
        match event {
            Event::Status(status) => {
                if matches!(status, Status::NeedsKey | Status::Failed(_)) {
                    self.key_sent = false;
                }
                if status == Status::NeedsKey && self.settings.player_key_saved {
                    self.settings.player_key_saved = false;
                    self.save_settings();
                }
                if status == Status::Ready {
                    self.setup_hidden = false;
                }
                if matches!(status, Status::Restarting | Status::Failed(_)) && self.route.is_none()
                {
                    self.commit_position();
                    self.playback.playing = false;
                }
                self.status = status;
            }
            Event::KeySaved => {
                self.settings.player_key_saved = true;
                self.player_key.clear();
                self.key_sent = false;
                self.changing_key = false;
                self.save_settings();
            }
            Event::State(state) => self.apply_playback(state),
            Event::Queue(queue) => self.queue = queue,
            Event::Problem(text) => {
                self.key_sent = false;
                if self.status != Status::Ready && self.route.is_none() {
                    self.commit_position();
                    self.playback.playing = false;
                }
                self.toast(text);
            }
            Event::Pid(_) => {}
        }
    }

    pub fn apply_playback(&mut self, state: Playback) {
        // An idle player reports no track; keep showing the last one.
        if state.track.is_none() {
            self.commit_position();
            self.playback.playing = false;
            return;
        }
        let changed =
            self.playback.track.as_ref().map(|t| &t.uri) != state.track.as_ref().map(|t| &t.uri);
        let volume = if self
            .volume_hold
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            self.playback.volume
        } else {
            state.volume
        };
        // Don't save another device's volume as this computer's.
        if self.route.is_none() && volume != self.settings.volume {
            self.settings.volume = volume;
            self.save_settings();
        }
        let position_ms = if !changed && self.is_from_before_jump(state.position_ms) {
            self.position()
        } else {
            state.position_ms
        };
        let playback = Playback {
            volume,
            position_ms,
            ..state
        };
        let before = std::mem::replace(&mut self.playback, playback);
        self.playback_updated_at = Instant::now();
        if changed {
            self.song_fade = before.track.map(player::SongFade::new);
            self.on_track_change();
        }
    }
}
