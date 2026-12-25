//! Lyrics from LRCLIB, kept on disk once found.
use crate::model::Track;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    /// Start time in ms and text. All times are 0 when `synced` is false.
    pub lines: Vec<(u64, String)>,
    pub synced: bool,
    pub instrumental: bool,
}

impl Lyrics {
    pub fn line_at(&self, ms: u64) -> Option<usize> {
        self.synced
            .then(|| self.lines.partition_point(|(t, _)| *t <= ms).checked_sub(1))
            .flatten()
    }
}

pub fn parse(text: &str) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    let mut shift = 0i64;
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(ms) = parse_timestamp(tag) {
                times.push(ms);
            } else if let Some(offset) = tag.strip_prefix("offset:") {
                shift = offset.trim().parse().unwrap_or(0);
            } else if times.is_empty() && !tag.contains(':') {
                break; // Words in brackets, not a tag.
            }
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|t| (t, rest.to_owned())));
    }
    for (time, _) in &mut lines {
        *time = time.saturating_add_signed(-shift);
    }
    lines.sort_by_key(|(t, _)| *t);
    lines
}

fn parse_timestamp(tag: &str) -> Option<u64> {
    let (minutes, seconds) = tag.split_once(':')?;
    let seconds: f64 = seconds.replace(':', ".").parse().ok()?;
    let minutes = minutes.trim().parse::<u64>().ok()?.checked_mul(60_000)?;
    (seconds.is_finite() && seconds >= 0.0)
        .then_some(minutes.saturating_add((seconds * 1000.0).round() as u64))
}

fn parse_result(value: &Value) -> Option<Lyrics> {
    if value["instrumental"] == true {
        return Some(Lyrics {
            instrumental: true,
            ..Default::default()
        });
    }
    let synced = value["syncedLyrics"]
        .as_str()
        .map(parse)
        .filter(|l| !l.is_empty());
    if let Some(lines) = synced {
        return Some(Lyrics {
            lines,
            synced: true,
            instrumental: false,
        });
    }
    let plain = value["plainLyrics"]
        .as_str()
        .filter(|t| !t.trim().is_empty())?;
    Some(Lyrics {
        lines: plain.lines().map(|l| (0, l.trim().to_owned())).collect(),
        ..Default::default()
    })
}

/// Prefers synced lyrics whose length is close to the song's.
fn best_match(results: &Value, seconds: u64) -> Option<Lyrics> {
    let close = results.as_array()?.iter().filter(|r| {
        r["duration"]
            .as_f64()
            .is_some_and(|d| (d - seconds as f64).abs() <= 3.0)
    });
    let mut found: Vec<_> = close.filter_map(parse_result).collect();
    found.sort_by_key(|l| !l.synced);
    found.into_iter().next()
}

/// `Ok(None)` means there are no lyrics; an error means LRCLIB couldn't be reached.
pub async fn fetch(
    http: &reqwest::Client,
    cache: &Path,
    track: &Track,
) -> anyhow::Result<Option<Lyrics>> {
    let file = cache.join(format!("{}.json", crate::model::uri_id(&track.uri)));
    if let Some(saved) = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        return Ok(Some(saved));
    }
    let artist = track
        .artists
        .first()
        .map(|a| a.name.as_str())
        .unwrap_or_default();
    let seconds = track.duration_ms / 1000;
    let encode = urlencoding::encode;
    let exact = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}&album_name={}&duration={seconds}",
        encode(&track.name),
        encode(artist),
        encode(&track.album.name)
    );
    let response = http.get(exact).send().await?;
    let mut found = if response.status().is_success() {
        parse_result(&response.json().await?)
    } else {
        None
    };
    if !found.as_ref().is_some_and(|l| l.synced || l.instrumental) {
        // LRCLIB lists "Song - Remastered 2011" and "Song (feat. X)" as "Song".
        let title = track
            .name
            .split(" - ")
            .next()
            .unwrap_or_default()
            .split(" (")
            .next()
            .unwrap_or_default();
        let search = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            encode(title),
            encode(artist)
        );
        let results: Value = http
            .get(search)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let other = best_match(&results, seconds);
        if other.as_ref().is_some_and(|l| l.synced) || found.is_none() {
            found = other;
        }
    }
    if let Some(lyrics) = &found {
        let _ = std::fs::create_dir_all(cache);
        crate::store::save_json(&file, lyrics);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn synced_lines_are_read_sorted_and_found_by_time() {
        let lines = parse(
            "[ar:Someone]\n[00:10.50]Second\n[00:01.2][00:20.00]Chorus\n[02:00:30]End\nno time",
        );
        assert_eq!(
            lines,
            [
                (1200, "Chorus".into()),
                (10_500, "Second".into()),
                (20_000, "Chorus".into()),
                (120_300, "End".into())
            ]
        );
        let lyrics = Lyrics {
            lines,
            synced: true,
            instrumental: false,
        };
        assert_eq!(
            (
                lyrics.line_at(0),
                lyrics.line_at(1200),
                lyrics.line_at(19_999),
                lyrics.line_at(u64::MAX)
            ),
            (None, Some(0), Some(1), Some(3))
        );
    }

    #[test]
    fn broken_lyrics_never_panic() {
        for text in [
            "[",
            "[]",
            "[::]",
            "[aa:bb]x",
            "[00:-1]x",
            "[99999999999999999999:00]x",
            "[999999999999999999:00]x",
            "[1:99999999999999999999999]x",
            "[00:1e999]x",
            "[Chorus]\nla",
        ] {
            parse(text);
        }
    }

    #[test]
    fn search_prefers_synced_lyrics_of_the_right_length() {
        let results = json!([
            {"duration": 300, "syncedLyrics": "[00:01.00]wrong"},
            {"duration": 200, "plainLyrics": "plain"},
            {"duration": 201, "syncedLyrics": "[00:01.00]right"},
        ]);
        assert_eq!(best_match(&results, 200).unwrap().lines[0].1, "right");
        assert!(best_match(&json!([]), 200).is_none());
    }

    #[tokio::test]
    #[ignore = "asks LRCLIB"]
    async fn real_lyrics_arrive_and_are_kept() {
        let cache = std::env::temp_dir().join(format!("ghostify-lyrics-{}", std::process::id()));
        let named = |n: &str| crate::model::Named {
            name: n.into(),
            uri: String::new(),
        };
        let track = Track {
            uri: "spotify:track:test".into(),
            name: "Bohemian Rhapsody - Remastered 2011".into(),
            artists: vec![named("Queen")],
            album: named("A Night at the Opera"),
            duration_ms: 354_000,
            ..Default::default()
        };
        let http = reqwest::Client::new();
        let lyrics = fetch(&http, &cache, &track).await.unwrap().unwrap();
        assert!(lyrics.synced && lyrics.lines.len() > 20);
        assert_eq!(fetch(&http, &cache, &track).await.unwrap().unwrap(), lyrics);
        assert!(cache.join("test.json").exists());
        std::fs::remove_dir_all(cache).unwrap();
    }
}
