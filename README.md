# Ghostly for desktop

A Spotify player for Linux with the look of Ghostly for Android. Written from scratch in Rust.

## What it does

- Home, search, library, liked songs, playlists, albums and artists
- A full player with three looks (cover, spinning record, poster) and large lyrics that follow the song
- Three calm visualizers: bars, wave and glow, as sharp or blurred as you like
- A mini player in its own window, with the current lyric line. Shrink it to just the cover or a thin strip
- Light and dark themes, following the desktop if you like, and windows that open at the size you left them
- A queue you can rearrange, "Play next", and a sleep timer
- Make, rename and delete playlists, sort them, and pick several songs at once
- Drag songs onto a playlist in the sidebar, or up and down inside your own playlists
- Save albums and follow artists
- Keeps playing similar songs when the music runs out (can be turned off)
- Plays on your phone or speakers too
- Replay: your top songs, artists and albums
- Stays in the top bar when you close the window
- Lossless sound, if your plan has it
- If Soloist won't play, it can use Spotify's own app instead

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
| Ctrl+click, Shift+click, Ctrl+A | Pick several songs |
| Delete | Take the picked songs off your playlist |
| Enter | Play the selected song |
| Ctrl+Q | Quit |
| Esc | Close the big player |

## How it works

Sound comes from Soloist, Spotify's own player, which Ghostly downloads, starts, updates and restarts if it stops. It plays straight to your speakers. The visualizer only listens to a copy, so it can't disturb the music. Lyrics come from LRCLIB.

- `src/soloist.rs` runs the player
- `src/spotify.rs` signs in and asks Spotify's Web API
- `src/core.rs` connects those to the window
- `src/tray.rs` is the icon in the top bar
- `src/backup.rs` opens Spotify's own app
- `src/history.rs` counts what you play here, for Replay. It stays on your computer
- `src/ui/` is the window

## Tests

    cargo test
    cargo test real_ -- --ignored

The second line downloads the real player, plays a test tone to a silent output and asks LRCLIB for lyrics.

GPL-3.0-or-later. The font is Inter, under the SIL Open Font License. The record and its arm come from Ghostly for Android, which adapted them from [ReChord](https://github.com/dabestakoh/ReChord) (GPLv3).
