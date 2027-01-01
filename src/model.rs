//! Music data parsed leniently from Spotify's JSON: missing fields become blank instead of failing
//! the page.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub uri: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Art {
    pub small: String,
    pub medium: String,
    pub large: String,
}

impl Art {
    pub fn from_images(images: &Value) -> Self {
        let mut sizes: Vec<(u64, String)> = images
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                Some((
                    i["width"].as_u64().unwrap_or(640),
                    i["url"].as_str()?.to_owned(),
                ))
            })
            .collect();
        sizes.sort_by_key(|(width, _)| *width);
        let at_least = |want: u64| {
            sizes
                .iter()
                .find(|(w, _)| *w >= want)
                .or(sizes.last())
                .map(|(_, u)| u.clone())
                .unwrap_or_default()
        };
        // 64 px covers look blurry on high-resolution screens.
        Self {
            small: at_least(120),
            medium: at_least(300),
            large: at_least(640),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub uri: String,
    pub name: String,
    pub artists: Vec<Named>,
    pub album: Named,
    pub duration_ms: u64,
    pub explicit: bool,
    pub art: Art,
}

impl Track {
    pub fn artist_names(&self) -> String {
        self.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Album pages omit the album from each track, so it can be passed in.
    pub fn from_api(value: &Value, album: Option<&Card>) -> Option<Self> {
        let uri = value["uri"].as_str().filter(|u| !u.is_empty())?;
        let mut track = Self {
            uri: uri.to_owned(),
            name: string_or_empty(&value["name"]),
            artists: value["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .map(parse_named)
                .collect(),
            album: parse_named(&value["album"]),
            duration_ms: value["duration_ms"].as_u64().unwrap_or(0),
            explicit: value["explicit"].as_bool().unwrap_or(false),
            art: Art::from_images(&value["album"]["images"]),
        };
        if value["show"].is_object() {
            track.artists = vec![parse_named(&value["show"])];
            track.art = Art::from_images(&value["images"]);
        }
        if let Some(album) = album {
            track.album = Named {
                name: album.name.clone(),
                uri: album.uri.clone(),
            };
            track.art = album.art.clone();
        }
        Some(track)
    }

    pub fn from_soloist(value: &Value) -> Option<Self> {
        let uri = value["uri"].as_str().filter(|u| !u.is_empty())?;
        let entity = |v: &Value| Named {
            name: string_or_empty(&v["decorations"]["identity"]["name"]),
            uri: string_or_empty(&v["uri"]),
        };
        let decorations = &value["decorations"];
        let covers = &decorations["visual_identity"]["cover"];
        let cover = |want: &[&str]| {
            want.iter()
                .find_map(|size| {
                    covers.as_array()?.iter().find(|c| c["size"] == **size)?["url"].as_str()
                })
                .unwrap_or_default()
                .to_owned()
        };
        Some(Self {
            uri: uri.to_owned(),
            name: entity(value).name,
            artists: decorations["creators"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| entity(&c["entity"]))
                .collect(),
            album: entity(&decorations["parent"]["entity"]),
            duration_ms: decorations["playback"]["duration_ms"].as_u64().unwrap_or(0),
            explicit: decorations["playback"]["content_ratings"]
                .as_array()
                .is_some_and(|r| r.iter().any(|r| r == "explicit")),
            art: Art {
                small: cover(&["default", "large", "small", "xlarge"]),
                medium: cover(&["default", "large", "xlarge", "small"]),
                large: cover(&["large", "xlarge", "default", "small"]),
            },
        })
    }
}

/// A playlist, album or artist shown as a cover with two lines of text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub uri: String,
    pub name: String,
    pub subtitle: String,
    pub art: Art,
    /// Spotify's snapshot ID, which changes with the playlist's songs.
    pub version: String,
    pub count: u32,
    /// What its owner wrote about a playlist.
    #[serde(default)]
    pub description: String,
    /// The account ID of a playlist's owner. Names aren't unique.
    #[serde(default)]
    pub owner: String,
}

impl Card {
    pub fn liked_songs() -> Self {
        Self {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            ..Default::default()
        }
    }

    pub fn from_api(value: &Value) -> Option<Self> {
        let uri = value["uri"].as_str()?;
        let subtitle = match uri_kind(uri) {
            "album" => {
                let artists: Vec<_> = value["artists"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a["name"].as_str())
                    .collect();
                artists.join(", ")
            }
            "playlist" => string_or_empty(&value["owner"]["display_name"]),
            "artist" => "Artist".into(),
            _ => String::new(),
        };
        let count = ["items", "tracks"]
            .iter()
            .find_map(|k| value[*k]["total"].as_u64())
            .or(value["total_tracks"].as_u64());
        let version = match uri_kind(uri) {
            "album" => string_or_empty(&value["release_date"])
                .chars()
                .take(4)
                .collect(),
            _ => string_or_empty(&value["snapshot_id"]),
        };
        Some(Self {
            uri: uri.to_owned(),
            name: string_or_empty(&value["name"]),
            subtitle,
            art: Art::from_images(&value["images"]),
            version,
            count: count.unwrap_or(0) as u32,
            description: plain_text(value["description"].as_str().unwrap_or_default()),
            owner: string_or_empty(&value["owner"]["id"]),
        })
    }
}

/// Spotify writes descriptions as HTML, some with links in them.
fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut is_tag = false;
    for letter in html.chars() {
        match letter {
            '<' => is_tag = true,
            '>' if is_tag => is_tag = false,
            _ if !is_tag => text.push(letter),
            _ => {}
        }
    }
    // The last one makes the others, so it has to come last.
    for (code, letter) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#34;", "\""),
        ("&#x27;", "'"),
        ("&#39;", "'"),
        ("&#x2F;", "/"),
        ("&#x60;", "`"),
        ("&#x3D;", "="),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        text = text.replace(code, letter);
    }
    text
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    Context,
    Track,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playback {
    pub track: Option<Track>,
    pub playing: bool,
    /// Whether this is about the device that reports it. Soloist also tells what others play.
    pub active: bool,
    pub position_ms: u64,
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub context: String,
}

impl Playback {
    pub fn from_api(state: &Value) -> Self {
        Self {
            track: Track::from_api(&state["item"], None),
            playing: state["is_playing"].as_bool().unwrap_or(false),
            active: true,
            position_ms: state["progress_ms"].as_u64().unwrap_or(0),
            volume: state["device"]["volume_percent"]
                .as_u64()
                .unwrap_or(50)
                .min(100) as u8,
            shuffle: state["shuffle_state"].as_bool().unwrap_or(false),
            repeat: match state["repeat_state"].as_str() {
                Some("track") => Repeat::Track,
                Some("context") => Repeat::Context,
                _ => Repeat::Off,
            },
            context: string_or_empty(&state["context"]["uri"]),
        }
    }

    pub fn from_soloist(state: &Value, now_ms: u64) -> Self {
        let position = &state["position"];
        let speed = position["speed"].as_f64().unwrap_or(0.0).clamp(0.0, 4.0);
        let at = position["timestamp_ms"].as_u64().unwrap_or(0);
        let elapsed = if at == 0 {
            0
        } else {
            now_ms.saturating_sub(at)
        };
        let active = state["is_active"].as_bool().unwrap_or(false);
        let track = Track::from_soloist(&state["item"]);
        let end = track.as_ref().map_or(u64::MAX, |t| {
            if t.duration_ms == 0 {
                u64::MAX
            } else {
                t.duration_ms
            }
        });
        Self {
            track,
            playing: state["status"] == "playing",
            active,
            position_ms: (position["position_ms"].as_u64().unwrap_or(0)
                + (elapsed as f64 * speed) as u64)
                .min(end),
            volume: state["volume"].as_u64().unwrap_or(40).min(100) as u8,
            shuffle: state["options"]["shuffle"].as_bool().unwrap_or(false),
            repeat: match state["options"]["repeat"].as_str() {
                Some("track") => Repeat::Track,
                Some("context") => Repeat::Context,
                _ => Repeat::Off,
            },
            context: string_or_empty(&state["context"]["uri"]),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

impl Device {
    pub fn from_api(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["id"].as_str()?.to_owned(),
            name: string_or_empty(&value["name"]),
            kind: string_or_empty(&value["type"]),
            active: value["is_active"].as_bool().unwrap_or(false),
        })
    }
}

pub fn uri_kind(uri: &str) -> &str {
    if uri.ends_with(":collection") {
        return "collection";
    }
    uri.split(':').nth(1).unwrap_or_default()
}

pub fn uri_id(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or_default()
}

/// Spotify's mix of songs like the given song, album, artist or playlist.
pub fn radio_uri(seed: &str) -> Option<String> {
    let kind = uri_kind(seed);
    let has_radio = matches!(kind, "track" | "album" | "artist" | "playlist");
    has_radio.then(|| format!("spotify:station:{kind}:{}", uri_id(seed)))
}

pub fn is_radio(uri: &str) -> bool {
    uri_kind(uri) == "station"
}

/// Turns a pasted Spotify link or URI into the key of its page, or a song's URI.
pub fn parse_link(text: &str) -> Option<String> {
    let text = text.trim();
    let parts: Vec<&str> = if let Some(uri) = text.strip_prefix("spotify:") {
        uri.split(':').collect()
    } else {
        let address = text
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let path = address.strip_prefix("open.spotify.com/")?;
        path.split(['?', '#']).next()?.split('/').collect()
    };
    if parts.starts_with(&["collection", "tracks"]) {
        return Some("liked".into());
    }
    // Links can carry a language or an old user name before the part that matters.
    let (kind, id) = parts
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .find(|(kind, _)| matches!(*kind, "track" | "album" | "artist" | "playlist"))?;
    let is_id = id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric());
    is_id.then(|| format!("spotify:{kind}:{id}"))
}

fn string_or_empty(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn parse_named(value: &Value) -> Named {
    Named {
        name: string_or_empty(&value["name"]),
        uri: string_or_empty(&value["uri"]),
    }
}

/// Puts a comma after every third digit from the end.
pub fn format_count(count: u64) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (i, digit) in digits.char_indices() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub fn format_time(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_have_a_comma_after_every_third_digit() {
        let counts = [0, 999, 1_000, 30_243, 3_345_789_786].map(format_count);
        assert_eq!(counts, ["0", "999", "1,000", "30,243", "3,345,789,786"]);
    }

    #[test]
    fn soloist_state_moves_on_with_the_clock_but_never_past_the_end() {
        let mut state = json!({"is_active":true,"status":"playing","volume":52,
            "position":{"position_ms":1000,"timestamp_ms":10_000,"speed":1.0},
            "options":{"shuffle":true,"repeat":"track"},"context":{"uri":"spotify:playlist:p"},
            "item": {"uri": "spotify:track:t", "decorations": {
                "identity": {"name": "Song"},
                "playback": {"duration_ms": 5000},
                "creators": [{"entity": {
                    "uri": "spotify:artist:a",
                    "decorations": {"identity": {"name": "Artist"}},
                }}],
            }},
        });
        let got = Playback::from_soloist(&state, 12_000);
        assert_eq!(
            (got.position_ms, got.volume, got.repeat),
            (3000, 52, Repeat::Track)
        );
        assert_eq!(got.track.as_ref().unwrap().artist_names(), "Artist");
        assert_eq!(Playback::from_soloist(&state, 99_000).position_ms, 5000);
        state["position"]["speed"] = json!(0);
        assert_eq!(Playback::from_soloist(&state, 99_000).position_ms, 1000);
    }

    #[test]
    fn odd_responses_become_blanks_instead_of_failures() {
        assert!(Track::from_api(&json!(null), None).is_none());
        let track = Track::from_api(&json!({"uri":"spotify:track:x","album":null}), None).unwrap();
        assert_eq!(track.name, "");
        assert!(track.art == Art::default());
        assert!(Playback::from_soloist(&json!({}), 5).track.is_none());
    }

    #[test]
    fn covers_pick_the_smallest_that_is_big_enough() {
        let art = Art::from_images(
            &json!([{"url":"l","width":640},{"url":"s","width":64},{"url":"m","width":300}]),
        );
        assert_eq!(
            (art.small.as_str(), art.medium.as_str(), art.large.as_str()),
            ("m", "m", "l")
        );
    }

    #[test]
    fn descriptions_are_shown_as_they_were_written() {
        let description = |text: &str| {
            let playlist = json!({"uri": "spotify:playlist:a", "description": text});
            Card::from_api(&playlist).unwrap().description
        };
        assert_eq!(
            description("Rock &amp; roll, it&#x27;s &lt;3"),
            "Rock & roll, it's <3"
        );
        let link = "By <a href=\"spotify:user:me\">me</a>.";
        assert_eq!(description(link), "By me.");
        assert_eq!(description("&amp;lt;"), "&lt;");
        let none = json!({"uri": "spotify:playlist:a", "description": null});
        assert_eq!(Card::from_api(&none).unwrap().description, "");
    }

    #[test]
    fn songs_albums_artists_and_playlists_have_a_radio() {
        for kind in ["track", "album", "artist", "playlist"] {
            let radio = radio_uri(&format!("spotify:{kind}:x")).unwrap();
            assert_eq!(radio, format!("spotify:station:{kind}:x"));
            assert!(is_radio(&radio));
            assert_eq!(radio_uri(&radio), None);
        }
        for uri in [
            "",
            "liked",
            "spotify:episode:x",
            "spotify:user:me:collection",
        ] {
            assert_eq!(radio_uri(uri), None, "{uri}");
            assert!(!is_radio(uri), "{uri}");
        }
    }

    #[test]
    fn spotify_links_are_recognised_in_every_form() {
        const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
        for (text, kind) in [
            (
                format!("https://open.spotify.com/track/{ID}?si=abc123"),
                "track",
            ),
            (
                format!("  https://open.spotify.com/intl-de/album/{ID}\n"),
                "album",
            ),
            (format!("open.spotify.com/artist/{ID}"), "artist"),
            (
                format!("https://open.spotify.com/embed/playlist/{ID}#x"),
                "playlist",
            ),
            (
                format!("https://open.spotify.com/user/me/playlist/{ID}"),
                "playlist",
            ),
            (format!("spotify:track:{ID}"), "track"),
        ] {
            assert_eq!(
                parse_link(&text),
                Some(format!("spotify:{kind}:{ID}")),
                "{text}"
            );
        }
        assert_eq!(
            parse_link("https://open.spotify.com/collection/tracks").as_deref(),
            Some("liked")
        );
        for text in [
            "",
            "rain",
            "album rain",
            "https://open.spotify.com/",
            "https://open.spotify.com/album/short",
            "https://open.spotify.com/episode/4uLU6hMCjMI75M1A2tKUQC",
            "https://example.com/track/4uLU6hMCjMI75M1A2tKUQC",
        ] {
            assert_eq!(parse_link(text), None, "{text}");
        }
    }
}
