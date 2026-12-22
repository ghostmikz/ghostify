//! What Ghostly knows about music, read leniently out of Spotify's JSON: a
//! missing or renamed field becomes a blank, never a failed page.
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

/// Anything shown as a cover with two lines of text: a playlist, album or artist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub uri: String,
    pub name: String,
    pub subtitle: String,
    pub art: Art,
    /// Changes whenever a playlist's songs do.
    pub version: String,
    pub count: u32,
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
    pub active: bool,
    pub position_ms: u64,
    pub volume: u8,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub context: String,
}

pub fn kind(uri: &str) -> &str {
    if uri.ends_with(":collection") {
        return "collection";
    }
    uri.split(':').nth(1).unwrap_or_default()
}
pub fn id(uri: &str) -> &str {
    uri.rsplit(':').next().unwrap_or_default()
}
fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}
fn named(value: &Value) -> Named {
    Named { name: text(&value["name"]), uri: text(&value["uri"]) }
}

impl Art {
    pub fn from_images(images: &Value) -> Self {
        let mut sizes: Vec<(u64, String)> = images
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| Some((i["width"].as_u64().unwrap_or(640), i["url"].as_str()?.to_owned())))
            .collect();
        sizes.sort_by_key(|(width, _)| *width);
        let at_least = |want: u64| {
            sizes.iter().find(|(w, _)| *w >= want).or(sizes.last()).map(|(_, u)| u.clone()).unwrap_or_default()
        };
        // The 64 px size is too soft for list rows on a sharp screen.
        Self { small: at_least(120), medium: at_least(300), large: at_least(640) }
    }
}

impl Track {
    pub fn artist_line(&self) -> String {
        self.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
    }
    /// A track from the Web API. Album pages leave the album out of each row,
    /// so it can be filled in from `album`.
    pub fn from_api(value: &Value, album: Option<&Card>) -> Option<Self> {
        let uri = value["uri"].as_str().filter(|u| !u.is_empty())?;
        let mut track = Self {
            uri: uri.to_owned(),
            name: text(&value["name"]),
            artists: value["artists"].as_array().into_iter().flatten().map(named).collect(),
            album: named(&value["album"]),
            duration_ms: value["duration_ms"].as_u64().unwrap_or(0),
            explicit: value["explicit"].as_bool().unwrap_or(false),
            art: Art::from_images(&value["album"]["images"]),
        };
        if value["show"].is_object() {
            track.artists = vec![named(&value["show"])];
            track.art = Art::from_images(&value["images"]);
        }
        if let Some(album) = album {
            track.album = Named { name: album.name.clone(), uri: album.uri.clone() };
            track.art = album.art.clone();
        }
        Some(track)
    }
    /// A track as Soloist's websocket describes it.
    pub fn from_soloist(value: &Value) -> Option<Self> {
        let uri = value["uri"].as_str().filter(|u| !u.is_empty())?;
        let entity = |v: &Value| Named { name: text(&v["decorations"]["identity"]["name"]), uri: text(&v["uri"]) };
        let d = &value["decorations"];
        let covers = &d["visual_identity"]["cover"];
        let cover = |want: &[&str]| {
            want.iter()
                .find_map(|size| covers.as_array()?.iter().find(|c| c["size"] == **size)?["url"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        Some(Self {
            uri: uri.to_owned(),
            name: entity(value).name,
            artists: d["creators"].as_array().into_iter().flatten().map(|c| entity(&c["entity"])).collect(),
            album: entity(&d["parent"]["entity"]),
            duration_ms: d["playback"]["duration_ms"].as_u64().unwrap_or(0),
            explicit: d["playback"]["content_ratings"].as_array().is_some_and(|r| r.iter().any(|r| r == "explicit")),
            art: Art {
                small: cover(&["default", "large", "small", "xlarge"]),
                medium: cover(&["default", "large", "xlarge", "small"]),
                large: cover(&["large", "xlarge", "default", "small"]),
            },
        })
    }
}

impl Card {
    pub fn from_api(value: &Value) -> Option<Self> {
        let uri = value["uri"].as_str()?;
        let subtitle = match kind(uri) {
            "album" => {
                let artists: Vec<_> = value["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
                artists.join(", ")
            }
            "playlist" => text(&value["owner"]["display_name"]),
            "artist" => "Artist".into(),
            _ => String::new(),
        };
        let count = ["items", "tracks"].iter().find_map(|k| value[*k]["total"].as_u64()).or(value["total_tracks"].as_u64());
        let version = match kind(uri) {
            "album" => text(&value["release_date"]).chars().take(4).collect(),
            _ => text(&value["snapshot_id"]),
        };
        Some(Self {
            uri: uri.to_owned(),
            name: text(&value["name"]),
            subtitle,
            art: Art::from_images(&value["images"]),
            version,
            count: count.unwrap_or(0) as u32,
        })
    }
}

/// Somewhere Spotify can play: this computer, a phone, a speaker.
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
            name: text(&value["name"]),
            kind: text(&value["type"]),
            active: value["is_active"].as_bool().unwrap_or(false),
        })
    }
}

impl Playback {
    /// What another device is doing, as the Web API tells it.
    pub fn from_api(state: &Value) -> Self {
        Self {
            track: Track::from_api(&state["item"], None),
            playing: state["is_playing"].as_bool().unwrap_or(false),
            active: true,
            position_ms: state["progress_ms"].as_u64().unwrap_or(0),
            volume: state["device"]["volume_percent"].as_u64().unwrap_or(50).min(100) as u8,
            shuffle: state["shuffle_state"].as_bool().unwrap_or(false),
            repeat: match state["repeat_state"].as_str() {
                Some("track") => Repeat::Track,
                Some("context") => Repeat::Context,
                _ => Repeat::Off,
            },
            context: text(&state["context"]["uri"]),
        }
    }
    pub fn from_soloist(state: &Value, now_ms: u64) -> Self {
        let position = &state["position"];
        let speed = position["speed"].as_f64().unwrap_or(0.0).clamp(0.0, 4.0);
        let at = position["timestamp_ms"].as_u64().unwrap_or(0);
        let elapsed = if at == 0 { 0 } else { now_ms.saturating_sub(at) };
        let active = state["is_active"].as_bool().unwrap_or(false);
        let track = Track::from_soloist(&state["item"]);
        let end = track.as_ref().map_or(u64::MAX, |t| if t.duration_ms == 0 { u64::MAX } else { t.duration_ms });
        Self {
            track,
            playing: active && state["status"] == "playing",
            active,
            position_ms: (position["position_ms"].as_u64().unwrap_or(0) + (elapsed as f64 * speed) as u64).min(end),
            volume: state["volume"].as_u64().unwrap_or(40).min(100) as u8,
            shuffle: state["options"]["shuffle"].as_bool().unwrap_or(false),
            repeat: match state["options"]["repeat"].as_str() {
                Some("track") => Repeat::Track,
                Some("context") => Repeat::Context,
                _ => Repeat::Off,
            },
            context: text(&state["context"]["uri"]),
        }
    }
}

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn soloist_state_moves_on_with_the_clock_but_never_past_the_end() {
        let mut state = json!({"is_active":true,"status":"playing","volume":52,
            "position":{"position_ms":1000,"timestamp_ms":10_000,"speed":1.0},
            "options":{"shuffle":true,"repeat":"track"},"context":{"uri":"spotify:playlist:p"},
            "item":{"uri":"spotify:track:t","decorations":{"identity":{"name":"Song"},"playback":{"duration_ms":5000},
            "creators":[{"entity":{"uri":"spotify:artist:a","decorations":{"identity":{"name":"Artist"}}}}]}}});
        let got = Playback::from_soloist(&state, 12_000);
        assert_eq!((got.position_ms, got.volume, got.repeat), (3000, 52, Repeat::Track));
        assert_eq!(got.track.as_ref().unwrap().artist_line(), "Artist");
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
        let art = Art::from_images(&json!([{"url":"l","width":640},{"url":"s","width":64},{"url":"m","width":300}]));
        assert_eq!((art.small.as_str(), art.medium.as_str(), art.large.as_str()), ("m", "m", "l"));
    }
}
