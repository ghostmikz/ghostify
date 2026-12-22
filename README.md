# Ghostly for desktop

A Spotify player for Linux with the look of Ghostly for Android. Written from scratch in Rust.

## What it does

- Home, search, library, liked songs, playlists, albums and artists
- A full player with large lyrics that follow the song. Click a line to jump to it
- Three calm visualizers: bars, wave and glow
- A mini player in its own window, with the current lyric line
- Queue, likes, adding to playlists, media keys and desktop controls
- Lossless sound, if your plan has it

## Install

You need Rust, Spotify Premium and a desktop with PipeWire.

    ./install.sh

## First start

1. Paste the Client ID of your app from https://developer.spotify.com/dashboard. Its redirect address must be `http://127.0.0.1:8989/login`. The app you made for Spotifast works.
2. Paste a Soloist key from https://developer.spotify.com/dashboard/soloist.
3. In the Spotify app, open the list of devices and choose Ghostly. This is needed once.

## Shortcuts

| Key | Does |
| --- | --- |
| Space | Play or pause |
| Ctrl+Left, Ctrl+Right | Previous, next |
| Ctrl+Up, Ctrl+Down | Volume |
| Ctrl+F | Search |
| Ctrl+L | Lyrics |
| Ctrl+U | Queue |
| Ctrl+M | Mini player |
| Alt+Left, Alt+Right | Back, forward |
| F11 | Full screen |
| Enter | Play the selected song |
| Esc | Close the big player |

## How it works

Sound comes from Soloist, Spotify's own player, which Ghostly downloads, starts, updates and restarts if it stops. It plays straight to your speakers. The visualizer only listens to a copy, so it can't disturb the music. Lyrics come from LRCLIB.

- `src/soloist.rs` runs the player
- `src/spotify.rs` signs in and asks Spotify's Web API
- `src/core.rs` connects those to the window
- `src/ui/` is the window

## Tests

    cargo test
    cargo test real_ -- --ignored

The second line downloads the real player, plays a test tone to a silent output and asks LRCLIB for lyrics.

GPL-3.0-or-later. The font is Inter, under the SIL Open Font License.
