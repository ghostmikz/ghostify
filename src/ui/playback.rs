//! What the buttons and keys do to the music.
use super::*;

/// The last time the user moved to another place in the song.
pub struct Jump {
    pub at: Instant,
    from_ms: u64,
}

impl App {
    pub fn position(&self) -> u64 {
        let moved = if self.playback.playing {
            self.playback_updated_at.elapsed().as_millis() as u64
        } else {
            0
        };
        let end = self.playback.track.as_ref().map_or(0, |t| t.duration_ms);
        (self.playback.position_ms + moved).min(if end == 0 { u64::MAX } else { end })
    }

    pub fn commit_position(&mut self) {
        self.playback.position_ms = self.position();
        self.playback_updated_at = Instant::now();
    }

    /// Buttons update the UI at once; the player's next report corrects it.
    pub fn play_pause(&mut self) {
        if self.playback.track.is_none() {
            return;
        }
        self.commit_position();
        self.playback.playing = !self.playback.playing;
        self.send_command(if self.playback.playing {
            Cmd::Play
        } else {
            Cmd::Pause
        });
    }

    pub fn seek(&mut self, ms: u64) {
        self.last_jump = Some(Jump {
            at: Instant::now(),
            from_ms: self.position(),
        });
        self.playback.position_ms = ms;
        self.playback_updated_at = Instant::now();
        self.send_command(Cmd::Seek(ms));
    }

    /// The player may still report the old place for a moment after a jump, which would move the
    /// position back and forth.
    pub fn is_from_before_jump(&self, reported_ms: u64) -> bool {
        const PLAYER_CATCHES_UP_IN: Duration = Duration::from_secs(2);
        const PLAYED_ON_MS: u64 = 3_000;
        self.last_jump.as_ref().is_some_and(|jump| {
            let from_old_place = reported_ms.abs_diff(jump.from_ms);
            jump.at.elapsed() < PLAYER_CATCHES_UP_IN
                && from_old_place < PLAYED_ON_MS
                && from_old_place < reported_ms.abs_diff(self.position())
        })
    }

    pub fn set_volume(&mut self, volume: u8, done: bool) {
        if volume != self.playback.volume {
            self.send_command(Cmd::Volume(volume));
        }
        self.playback.volume = volume;
        if self.route.is_none() {
            self.settings.volume = volume;
        }
        self.volume_hold = Some(Instant::now());
        self.volume_set_at = Some(Instant::now());
        if done {
            self.save_settings();
        }
    }

    pub fn toggle_shuffle(&mut self) {
        self.playback.shuffle = !self.playback.shuffle;
        self.send_command(Cmd::Shuffle(self.playback.shuffle));
    }

    pub fn cycle_repeat(&mut self) {
        self.playback.repeat = match self.playback.repeat {
            Repeat::Off => Repeat::Context,
            Repeat::Context => Repeat::Track,
            Repeat::Track => Repeat::Off,
        };
        self.send_command(Cmd::Repeat(self.playback.repeat));
    }

    pub fn play_from(&mut self, context: &str, tracks: &[Track], at: usize) {
        let Some(track) = tracks.get(at) else { return };
        let lone = !matches!(uri_kind(context), "playlist" | "album") && context != "liked";
        let from = (!lone).then(|| track.uri.clone());
        let around = if lone {
            vec![]
        } else {
            tracks[at..]
                .iter()
                .take(500)
                .map(|t| t.uri.clone())
                .collect()
        };
        self.send(Ask::Play {
            context: if lone {
                track.uri.clone()
            } else {
                context.into()
            },
            from,
            shuffle: false,
            around,
        });
        self.show_track(track.clone());
    }

    pub fn play_all(&mut self, context: &str, shuffle: bool) {
        self.send(Ask::Play {
            context: context.into(),
            from: None,
            shuffle,
            around: vec![],
        });
        if !shuffle
            && !self.playback.shuffle
            && let Some(track) = self
                .pages
                .get(context)
                .and_then(|p| p.tracks.first())
                .cloned()
        {
            self.show_track(track);
        }
    }

    pub fn play_tracks(&mut self, tracks: Vec<Track>) {
        let Some(first) = tracks.first().cloned() else {
            return;
        };
        self.send(Ask::Play {
            context: String::new(),
            from: Some(first.uri.clone()),
            shuffle: false,
            around: tracks.into_iter().take(500).map(|t| t.uri).collect(),
        });
        self.show_track(first);
    }

    pub fn enqueue(&mut self, tracks: Vec<Track>, first: bool) {
        let many = tracks.len();
        self.send(Ask::Queue { tracks, first });
        self.toast(match (many, first) {
            (1, true) => "Plays next".into(),
            (1, false) => "Added to the queue".into(),
            (n, true) => format!("{n} songs play next"),
            (n, false) => format!("{n} songs added to the queue"),
        });
    }

    pub fn set_sleep(&mut self, sleep: Option<Sleep>) {
        self.sleep = sleep;
        self.send(Ask::Sleep(sleep));
        self.toast(match sleep {
            None => "Sleep timer off".into(),
            Some(Sleep::EndOfSong) => "Music stops after this song".into(),
            Some(Sleep::At(_)) => format!("Music stops in {}", self.sleep_left()),
        });
    }

    pub fn sleep_left(&self) -> String {
        match self.sleep {
            Some(Sleep::At(at)) => {
                let left = at.saturating_duration_since(Instant::now()).as_secs();
                if left >= 60 {
                    format!("{} min", left.div_ceil(60))
                } else {
                    format!("{left} s")
                }
            }
            Some(Sleep::EndOfSong) => "After this song".into(),
            None => String::new(),
        }
    }

    pub fn show_track(&mut self, track: Track) {
        let before = self.playback.track.replace(track);
        self.song_fade = before.map(player::SongFade::new);
        self.playback.position_ms = 0;
        self.playback.playing = true;
        self.playback_updated_at = Instant::now();
        self.on_track_change();
    }

    pub fn on_track_change(&mut self) {
        let Some(track) = self.playback.track.clone() else {
            return;
        };
        if !self.liked.contains_key(&track.uri) && self.account.is_some() {
            self.send(Ask::CheckLiked(track.uri.clone()));
        }
        self.request_lyrics();
    }
}
