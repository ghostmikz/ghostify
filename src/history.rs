//! What was played on this computer, one line per song. Stays here.
use crate::model::{Playback, Track};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, io::Write, path::Path, time::{SystemTime, UNIX_EPOCH}};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Play {
    at: u64,
    track: Track,
}
/// The song that's on, for as long as it stays on.
#[derive(Clone)]
struct Current {
    uri: String,
    counted: bool,
    at: u64,
    /// How much of it was really heard, in ms.
    heard: u64,
}
#[derive(Default)]
pub struct History {
    plays: Vec<Play>,
    current: Option<Current>,
}
impl History {
    pub fn load(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        // A line cut short by a crash is skipped, the rest still counts.
        Self { plays: text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect(), current: None }
    }
    /// Counts a song once half of it, or half a minute, has been heard.
    pub fn see(&mut self, state: &Playback, path: &Path) {
        let Some(track) = &state.track else { return };
        let enough = (track.duration_ms / 2).clamp(1, 30_000);
        let new = Current { uri: track.uri.clone(), counted: false, at: state.position_ms, heard: 0 };
        let current = self.current.get_or_insert_with(|| new.clone());
        // Another song, or the same one from the start again.
        if current.uri != track.uri || current.counted && state.position_ms < 5_000 && current.at >= enough { *current = new; }
        // Reports come at least every 20 seconds, so a longer step is a jump.
        let step = state.position_ms.saturating_sub(current.at);
        if step < 25_000 { current.heard += step; }
        current.at = state.position_ms;
        if current.counted || current.heard < enough { return }
        current.counted = true;
        let play = Play { at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()), track: track.clone() };
        let saved = serde_json::to_string(&play).map_err(std::io::Error::from).and_then(|line| {
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
            writeln!(file, "{line}")
        });
        if let Err(error) = saved { log::warn!("Couldn't save the listening history: {error}"); }
        self.plays.push(play);
    }
    /// The most played songs, and how many plays there are in all.
    pub fn top(&self) -> (Vec<Track>, usize) {
        let mut counts: HashMap<&str, (usize, u64, &Track)> = HashMap::new();
        for play in &self.plays {
            let entry = counts.entry(&play.track.uri).or_insert((0, 0, &play.track));
            entry.0 += 1;
            entry.1 = play.at;
        }
        let mut songs: Vec<_> = counts.into_values().collect();
        songs.sort_by_key(|(count, at, _)| std::cmp::Reverse((*count, *at)));
        (songs.into_iter().take(100).map(|(_, _, t)| t.clone()).collect(), self.plays.len())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_a_song_once_and_survives_a_broken_line() {
        let path = std::env::temp_dir().join(format!("ghostly-history-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut history = History::default();
        let mut state = Playback { playing: true, track: Some(Track { uri: "spotify:track:a".into(), duration_ms: 200_000, ..Default::default() }), ..Default::default() };
        for at in [0, 10_000, 31_000, 50_000] { state.position_ms = at; history.see(&state, &path); }
        assert_eq!(history.top().1, 1);
        // Played again from the start: a second play.
        for at in [0, 20_000, 31_000] { state.position_ms = at; history.see(&state, &path); }
        assert_eq!(history.top().1, 2);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"at\":1,").unwrap();
        assert_eq!(History::load(&path).top().1, 2);
        std::fs::remove_file(&path).unwrap();
    }
    #[test]
    fn only_what_was_really_heard_counts_and_short_songs_count_each_time() {
        let path = std::env::temp_dir().join(format!("ghostly-heard-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let song = |duration_ms| Playback { playing: true, track: Some(Track { uri: "spotify:track:a".into(), duration_ms, ..Default::default() }), ..Default::default() };
        let mut history = History::default();
        // Picked up near the end after a restart: it was counted the first time.
        for at in [175_000, 190_000, 199_000] { history.see(&Playback { position_ms: at, ..song(200_000) }, &path); }
        assert_eq!(history.top().1, 0);
        // A short one on repeat, three times round.
        let mut history = History::default();
        for at in [0, 15_000, 24_000, 100, 15_000, 24_000, 100, 15_000] { history.see(&Playback { position_ms: at, ..song(25_000) }, &path); }
        assert_eq!(history.top().1, 3);
        let _ = std::fs::remove_file(&path);
    }
}
