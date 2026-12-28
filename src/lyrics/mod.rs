//! Lyrics from LRCLIB, kept on disk once found.
mod formats;

use crate::model::Track;
pub use formats::parse;
use formats::parse_result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::Path, time::Duration};

pub const LRCLIB: &str = "https://lrclib.net";

/// A word of a line, which goes on until the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Word {
    /// The byte of the line's text where it starts.
    pub start: usize,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    /// Start time in ms and text. All times are 0 when `synced` is false.
    pub lines: Vec<(u64, String)>,
    pub synced: bool,
    pub instrumental: bool,
    /// The words of each line. Empty for a line, or for all of them, if their times aren't known.
    #[serde(default)]
    pub words: Vec<Vec<Word>>,
    /// Older versions saved lyrics without looking for the times of the words.
    #[serde(default)]
    pub searched_for_words: bool,
}

impl Lyrics {
    pub fn words_of(&self, line: usize) -> &[Word] {
        self.words.get(line).map_or(&[], Vec::as_slice)
    }

    fn has_words(&self) -> bool {
        let sung = self.lines.iter().filter(|(_, text)| !text.is_empty());
        let timed = self.words.iter().filter(|words| !words.is_empty());
        timed.count() * 2 > sung.count()
    }

    pub fn line_at(&self, ms: u64) -> Option<usize> {
        self.synced
            .then(|| self.lines.partition_point(|(t, _)| *t <= ms).checked_sub(1))
            .flatten()
    }
}

/// Of the results that are about as long as the song, prefers ones with times, and most of all
/// ones that also have the times of the words and agree with `known`.
fn best_match(results: &Value, seconds: u64, known: Option<&Lyrics>) -> Option<Lyrics> {
    let mut close: Vec<_> = results
        .as_array()?
        .iter()
        .filter_map(|r| Some(((r["duration"].as_f64()? - seconds as f64).abs(), r)))
        .filter(|(difference, _)| *difference <= 3.0)
        .collect();
    close.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut found: Vec<_> = close.iter().filter_map(|(_, r)| parse_result(r)).collect();
    found.retain(|l| !l.has_words() || known.is_none_or(|known| is_same_recording(l, known)));
    found.sort_by_key(|l| (!l.has_words(), !l.synced));
    found.into_iter().next()
}

/// Whether the lines are sung at the same times. Another recording can be just as long.
fn is_same_recording(one: &Lyrics, other: &Lyrics) -> bool {
    const SAME_MOMENT_MS: u64 = 1_000;
    if !other.synced {
        return true;
    }
    let letters = |text: &str| -> String {
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let known: Vec<(u64, String)> = other.lines.iter().map(|(t, l)| (*t, letters(l))).collect();
    let (mut found, mut agreeing) = (0, 0);
    for (time, line) in &one.lines {
        let line = letters(line);
        let same = known
            .iter()
            .filter(|(_, l)| !line.is_empty() && *l == line)
            .map(|(t, _)| t.abs_diff(*time))
            .min();
        found += usize::from(same.is_some());
        agreeing += usize::from(same.is_some_and(|apart| apart <= SAME_MOMENT_MS));
    }
    // Two people may write down the same song a little differently.
    found * 3 >= one.lines.len() && agreeing * 4 >= found * 3
}

/// `Ok(None)` means there are no lyrics; an error means LRCLIB couldn't be reached, even after
/// trying again. Looking for the
/// times of the words takes a while, so `show_early` gets lyrics without them first.
pub async fn fetch(
    http: &reqwest::Client,
    address: &str,
    cache: &Path,
    track: &Track,
    show_early: impl Fn(Lyrics),
) -> anyhow::Result<Option<Lyrics>> {
    let file = cache.join(format!("{}.json", crate::model::uri_id(&track.uri)));
    let saved: Option<Lyrics> = std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    if saved.as_ref().is_some_and(|l| l.searched_for_words) {
        return Ok(saved);
    }
    if let Some(saved) = &saved {
        show_early(saved.clone());
    }
    let exact = match ask_for_song(http, address, track).await {
        Err(_) if saved.is_some() => return Ok(saved),
        answer => answer?.or(saved),
    };
    let is_complete = |l: &Lyrics| l.instrumental || l.has_words();
    let mut searched = true;
    let mut found = exact;
    if !found.as_ref().is_some_and(is_complete) {
        if let Some(lyrics) = found.as_ref().filter(|l| l.synced) {
            show_early(lyrics.clone());
        }
        match search(http, address, track, found.as_ref()).await {
            Ok(other) => {
                let is_better = |l: &Lyrics| match &found {
                    Some(known) => l.has_words() || l.synced && !known.synced,
                    None => true,
                };
                if other.as_ref().is_some_and(is_better) {
                    found = other;
                }
            }
            // LRCLIB did answer that it doesn't know this song.
            Err(error) => {
                log::warn!("Couldn't search for more lyrics: {error}");
                searched = false;
            }
        }
    }
    if let Some(lyrics) = &mut found {
        lyrics.searched_for_words = searched;
        let _ = std::fs::create_dir_all(cache);
        crate::store::save_json(&file, lyrics);
    }
    Ok(found)
}

/// LRCLIB fails now and then, most of all after skipping through songs. `None` means it doesn't have
/// what was asked for.
async fn ask(http: &reqwest::Client, url: &str) -> reqwest::Result<Option<Value>> {
    const WAITS: [Duration; 2] = [Duration::from_millis(500), Duration::from_secs(2)];
    for wait in WAITS {
        if let Ok(answer) = ask_once(http, url).await {
            return Ok(answer);
        }
        tokio::time::sleep(wait).await;
    }
    ask_once(http, url)
        .await
        .map_err(reqwest::Error::without_url)
}

async fn ask_once(http: &reqwest::Client, url: &str) -> reqwest::Result<Option<Value>> {
    const LONGEST_ANSWER: Duration = Duration::from_secs(10);
    let response = http.get(url).timeout(LONGEST_ANSWER).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    response.error_for_status()?.json().await.map(Some)
}

fn first_artist(track: &Track) -> &str {
    track.artists.first().map_or("", |artist| &artist.name)
}

async fn ask_for_song(
    http: &reqwest::Client,
    address: &str,
    track: &Track,
) -> anyhow::Result<Option<Lyrics>> {
    let encode = urlencoding::encode;
    let exact = format!(
        "{address}/api/get?track_name={}&artist_name={}&album_name={}&duration={}",
        encode(&track.name),
        encode(first_artist(track)),
        encode(&track.album.name),
        track.duration_ms / 1000
    );
    Ok(ask(http, &exact).await?.as_ref().and_then(parse_result))
}

async fn search(
    http: &reqwest::Client,
    address: &str,
    track: &Track,
    known: Option<&Lyrics>,
) -> anyhow::Result<Option<Lyrics>> {
    // LRCLIB lists "Song - Remastered 2011" and "Song (feat. X)" as "Song".
    let title = track.name.split(" - ").next().unwrap_or_default();
    let title = title.split(" (").next().unwrap_or_default();
    let search = format!(
        "{address}/api/search?track_name={}&artist_name={}",
        urlencoding::encode(title),
        urlencoding::encode(first_artist(track))
    );
    let results = ask(http, &search).await?.unwrap_or_default();
    Ok(best_match(&results, track.duration_ms / 1000, known))
}

#[cfg(test)]
mod tests {
    use super::{formats::tests::FILE, *};
    use serde_json::json;

    #[test]
    fn search_prefers_synced_lyrics_of_the_right_length() {
        let results = json!([
            {"duration": 300, "syncedLyrics": "[00:01.00]wrong"},
            {"duration": 200, "plainLyrics": "plain"},
            {"duration": 201, "syncedLyrics": "[00:01.00]right"},
        ]);
        assert_eq!(best_match(&results, 200, None).unwrap().lines[0].1, "right");
        assert!(best_match(&json!([]), 200, None).is_none());
    }

    #[test]
    fn words_come_from_a_result_with_the_same_times_only() {
        let known = |first, second| Lyrics {
            lines: vec![(first, "Don't stop".into()), (second, "Go on".into())],
            synced: true,
            ..Default::default()
        };
        let results = json!([
            {"duration": 200, "syncedLyrics": "[00:01.00]no words"},
            {"duration": 201, "syncedLyrics": "[00:01.00]x", "lyricsfile": FILE},
        ]);
        let find = |known: &Lyrics| best_match(&results, 200, Some(known)).unwrap();
        assert!(find(&known(1200, 8900)).has_words());
        assert!(!find(&known(15_000, 23_000)).has_words());
    }

    #[test]
    fn lyrics_saved_by_an_older_version_can_still_be_read() {
        let old = r#"{"lines":[[5,"a"]],"synced":true,"instrumental":false}"#;
        let lyrics: Lyrics = serde_json::from_str(old).unwrap();
        assert!(lyrics.synced && !lyrics.searched_for_words && lyrics.words_of(0).is_empty());
    }

    #[tokio::test]
    #[ignore = "asks LRCLIB"]
    async fn real_words_have_times() {
        let cache = std::env::temp_dir().join(format!("ghostify-words-{}", std::process::id()));
        let song = |name: &str, artist: &str, album: &str, seconds: u64| Track {
            uri: format!("spotify:track:{seconds}"),
            name: name.into(),
            artists: vec![crate::model::Named {
                name: artist.into(),
                ..Default::default()
            }],
            album: crate::model::Named {
                name: album.into(),
                ..Default::default()
            },
            duration_ms: seconds * 1000,
            ..Default::default()
        };
        let http = reqwest::Client::new();
        for track in [
            song("505", "Arctic Monkeys", "Favourite Worst Nightmare", 253),
            song("Mr. Brightside", "The Killers", "Hot Fuss", 222),
        ] {
            let early = std::cell::Cell::new(0);
            let show = |_| early.set(early.get() + 1);
            let lyrics = fetch(&http, LRCLIB, &cache, &track, show)
                .await
                .unwrap()
                .unwrap();
            assert!(lyrics.has_words(), "{}", track.name);
            println!("{}: shown early {} times", track.name, early.get());
        }
        std::fs::remove_dir_all(cache).unwrap();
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
        let lyrics = fetch(&http, LRCLIB, &cache, &track, |_| {})
            .await
            .unwrap()
            .unwrap();
        assert!(lyrics.synced && lyrics.lines.len() > 20);
        assert_eq!(
            fetch(&http, LRCLIB, &cache, &track, |_| {})
                .await
                .unwrap()
                .unwrap(),
            lyrics
        );
        assert!(cache.join("test.json").exists());
        std::fs::remove_dir_all(cache).unwrap();
    }

    /// A pretend LRCLIB, which gets the path and how many requests came before.
    async fn pretend(answer: impl Fn(&str, usize) -> (u16, Value) + Send + 'static) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut before = 0;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0; 4096];
                let length = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..length]).into_owned();
                let (code, body) = answer(request.split(' ').nth(1).unwrap_or_default(), before);
                let body = body.to_string();
                let response = format!(
                    "HTTP/1.1 {code} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                before += 1;
            }
        });
        address
    }

    async fn fetch_from(address: &str) -> anyhow::Result<Option<Lyrics>> {
        let name = format!("ghostify-lyrics-{:016x}", rand::random::<u64>());
        let cache = std::env::temp_dir().join(name);
        let track = Track {
            uri: "spotify:track:a".into(),
            name: "Song".into(),
            duration_ms: 200_000,
            ..Default::default()
        };
        let result = fetch(&reqwest::Client::new(), address, &cache, &track, |_| {}).await;
        let _ = std::fs::remove_dir_all(cache);
        result
    }

    #[tokio::test]
    async fn one_failed_answer_doesnt_hide_the_lyrics() {
        let address = pretend(|_, before| match before {
            0 => (503, Value::Null),
            _ => (200, json!({"duration": 200, "plainLyrics": "la"})),
        })
        .await;
        let lyrics = fetch_from(&address).await.unwrap().unwrap();
        assert_eq!(lyrics.lines[0].1, "la");
    }

    #[tokio::test]
    async fn a_song_without_lyrics_says_so_even_if_the_search_fails() {
        let address = pretend(|path, _| match path {
            path if path.starts_with("/api/get") => (404, json!({"name": "TrackNotFound"})),
            _ => (503, Value::Null),
        })
        .await;
        assert_eq!(fetch_from(&address).await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_outage_isnt_shown_as_a_song_without_lyrics() {
        let address = pretend(|_, _| (503, Value::Null)).await;
        assert!(fetch_from(&address).await.is_err());
    }
}
