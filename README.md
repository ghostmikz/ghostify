<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/icons/logo_dark.svg">
  <img src="assets/icons/logo_light.svg" width="96" alt="">
</picture>

# Ghostify

**A Spotify player for Linux, Windows and Mac, written from scratch in Rust.**<br>
The player takes its colours from the album you're listening to.

[Download](#download) &nbsp;·&nbsp; [First start](#first-start) &nbsp;·&nbsp; [Shortcuts](#shortcuts) &nbsp;·&nbsp; [How it works](#how-it-works)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero-dark.webp">
  <img src="docs/readme/hero-light.webp" width="100%" alt="Ghostify's home page, with the mini player floating in front">
</picture>

</div>

## Download

<table align="center">
  <tr>
    <td align="center" valign="top" width="33%">
      <br>
      <img src="docs/readme/download/linux.png" width="56" alt=""><br><br>
      <b>Linux</b><br>
      <sub>Debian 13, Ubuntu 24.04,<br>Mint 22 or newer</sub><br><br>
      <a href="https://github.com/ghostmikz/ghostify/releases/download/v0.3.0/ghostify_0.3.0_amd64.deb"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/download/download-dark.png"><img src="docs/readme/download/download-light.png" width="150" alt="Download for Linux"></picture></a><br>
      <sub><a href="#linux">How to install</a> · <a href="#fedora-and-arch">Fedora and Arch</a></sub><br><br>
    </td>
    <td align="center" valign="top" width="33%">
      <br>
      <img src="docs/readme/download/windows.png" width="56" alt=""><br><br>
      <b>Windows</b><br>
      <sub>Windows 10 or newer,<br>Intel or AMD</sub><br><br>
      <a href="https://github.com/ghostmikz/ghostify/releases/download/v0.3.0/Ghostify-Setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/download/download-dark.png"><img src="docs/readme/download/download-light.png" width="150" alt="Download for Windows"></picture></a><br>
      <sub><a href="#windows">How to install</a> · <a href="https://github.com/ghostmikz/ghostify/releases/download/v0.3.0/Ghostify.exe">Without installing</a></sub><br><br>
    </td>
    <td align="center" valign="top" width="33%">
      <br>
      <picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/download/mac-dark.png"><img src="docs/readme/download/mac-light.png" width="56" alt=""></picture><br><br>
      <b>Mac</b><br>
      <sub>Apple chip (M1 or newer),<br>macOS 13 or newer</sub><br><br>
      <a href="https://github.com/ghostmikz/ghostify/releases/download/v0.2.0/Ghostify-mac.zip"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/readme/download/download-dark.png"><img src="docs/readme/download/download-light.png" width="150" alt="Download for Mac"></picture></a><br>
      <sub><a href="#mac">How to install</a></sub><br><br>
    </td>
  </tr>
</table>

<div align="center">

You need **Spotify Premium**. The Windows and Mac versions are new and still being tested.<br>
[What's new in 0.3.0](https://github.com/ghostmikz/ghostify/releases/tag/v0.3.0) &nbsp;·&nbsp; [All versions](https://github.com/ghostmikz/ghostify/releases)

</div>

## The player

<img src="docs/readme/player.webp" width="100%" alt="The full player: a spinning record, lyrics that follow the song and a visualizer, changing colour with each album">

Lyrics follow the song, word by word if their times are known, and clicking a line jumps to it. If they come too early or too late for a song, buttons below them put that right. The record turns while the music plays, and you can pick up the needle and put it down anywhere in the song.

<br>

<img src="docs/readme/looks.webp" width="100%" alt="Four albums in the full player, each in its own colours">

Show the album as a **cover**, a **record** or a **poster**. Behind it, pick a visualizer: **bars**, **wave** or **glow**, as sharp or as soft as you like.

The record comes in 16 finishes, from plain black to marbled, galaxy and gold, and can take its colour from the cover. Right-click the look button to change it.

## The mini player

<img src="docs/readme/mini.webp" width="100%" alt="The mini player as a card, a small square cover and a thin strip">

A window of its own that shows the line being sung. Shrink it down to just the cover, or to a thin strip.

## Your library

<table>
  <tr>
    <td width="50%"><img src="docs/readme/playlist.webp" alt="A playlist page"></td>
    <td width="50%"><img src="docs/readme/queue.webp" alt="The queue beside a playlist, in the light theme"></td>
  </tr>
  <tr>
    <td valign="top"><b>Playlists</b><br>Make, sort, filter and delete them, or change their name, description and cover. Save albums and follow artists.</td>
    <td valign="top"><b>Queue, light or dark</b><br>Rearrange what's next, or drop a song in with "Play next". The theme can follow your desktop.</td>
  </tr>
  <tr>
    <td><img src="docs/readme/drag.webp" alt="Dragging three songs onto a playlist in the sidebar"></td>
    <td><img src="docs/readme/replay.webp" alt="Replay, showing the top song and top artists"></td>
  </tr>
  <tr>
    <td valign="top"><b>Drag and drop</b><br>Pick several songs and drop them on a playlist, or move them around inside your own.</td>
    <td valign="top"><b>Replay</b><br>Your top songs, artists and albums, over 4 weeks, 6 months or a year.</td>
  </tr>
</table>

**And the rest**

- **Lossless sound**, if your plan has it
- **Radio**: right-click a song, album, artist or playlist for a mix of songs like it
- **Share as picture**: save or copy a picture of the song, with a line of its lyrics if you like
- **Keeps playing** similar songs when the music runs out, unless you turn that off
- **Other devices**: send the music to your phone or speakers
- **Sleep timer**, media keys and a top bar icon, so closing the window doesn't stop the music
- **New versions**: Ghostify tells you when there is one and what's new, unless you turn that off
- **A backup**: if Spotify's player component won't run, Ghostify can use Spotify's own app instead

## Install

Download the file for your computer [above](#download). To update, do the same with the newer file; your settings stay.

### Linux

You need a 64-bit Intel or AMD computer and a desktop with **PipeWire**. Open a terminal in the folder with the download:

```sh
sudo apt install ./ghostify_*_amd64.deb
```

`sudo apt remove ghostify` takes it out again. If you used `./install.sh` before, run `./install.sh remove` first.

#### Fedora and Arch

These two packages are new, and **nobody has tested them yet**. If one doesn't work, please [open an issue](https://github.com/ghostmikz/ghostify/issues).

On **Fedora**, download [the `.rpm`](https://github.com/ghostmikz/ghostify/releases/download/v0.3.0/ghostify-0.3.0.x86_64.rpm) and install it:

```sh
sudo dnf install ./ghostify-*.x86_64.rpm
```

On **Arch**, put [the `PKGBUILD`](https://github.com/ghostmikz/ghostify/releases/download/v0.3.0/PKGBUILD) in an empty folder and run this there. It needs `base-devel`:

```sh
makepkg -si
```

`sudo dnf remove ghostify` or `sudo pacman -R ghostify-bin` takes it out again. On other systems, [build it yourself](#build-it-yourself).

### Windows

You need Windows 10 (version 2004) or newer, on a 64-bit Intel or AMD computer. Open `Ghostify-Setup.exe`. It adds Ghostify to your Start menu, without an administrator password.

- Windows may warn about an unknown app, because it isn't signed. Choose **More info**, then **Run anyway**.
- The first time the player starts, Windows asks whether `soloist` may use the network. Choose **Allow**, so the Spotify app can find it.

To remove it, use Windows' list of installed apps; it asks whether to delete your settings too.

### Mac

Open `Ghostify-mac.zip` and move Ghostify to your Applications folder. The visualizer needs macOS 14.2.

- The first time, your Mac refuses to open it, because it isn't registered with Apple. Go to **System Settings**, **Privacy & Security**, scroll down and choose **Open Anyway**.
- Your Mac may ask whether Ghostify may find devices on your network, so the Spotify app can see it, and record sound, for the visualizer. Choose **Allow** for both.

### Build it yourself

You need **Rust 1.95** or newer.

```sh
git clone https://github.com/ghostmikz/ghostify
cd ghostify
```

| For | Run | What you get |
| :-- | :-- | :-- |
| Any Linux | `./install.sh` | Ghostify among your apps. `./install.sh remove` takes it out again |
| Debian, Ubuntu, Mint | `./make-linux-deb.sh` | The `.deb`, in `target/linux/` |
| Fedora | `./make-linux-rpm.sh` | The `.rpm`, made from the `.deb`. Needs `rpmbuild` |
| Arch | `./make-linux-arch.sh` | A `PKGBUILD` that downloads the released `.deb` |
| Mac | `./make-mac-app.sh` | The app, in `target/mac/`. Needs a Mac with Apple's command line tools (`xcode-select --install`) |
| Windows | `./make-windows-setup.sh` | The setup and the program, in `target/windows/`. Runs on Linux, after the commands below |

```sh
sudo apt install gcc-mingw-w64-x86-64 nsis
rustup target add x86_64-pc-windows-gnu
```

## First start

Ghostify works with your own keys from Spotify, so the first start takes a few steps. You only do them once.

1. **Connect your account.** Create an app in the [Spotify dashboard](https://developer.spotify.com/dashboard) and set its redirect address to exactly this:

   ```
   http://127.0.0.1:8989/login
   ```

   Then copy the app's **Client ID**, 32 letters and numbers, and paste it into Ghostify.
2. **Turn on the sound.** Get a free key from the [Soloist page](https://developer.spotify.com/dashboard/soloist) and paste it into Ghostify, which then downloads the player.
3. **Choose Ghostify once.** Open the list of devices in the Spotify app and pick Ghostify. After that it remembers.

Something doesn't work? [Open an issue](https://github.com/ghostmikz/ghostify/issues) and say which system you use.

## Shortcuts

| Playing | | Getting around | |
| :-- | :-- | :-- | :-- |
| Play or pause | <kbd>Space</kbd> | Search | <kbd>Ctrl</kbd> <kbd>F</kbd> |
| Previous, next | <kbd>Ctrl</kbd> <kbd>←</kbd> <kbd>→</kbd> | Lyrics | <kbd>Ctrl</kbd> <kbd>L</kbd> |
| Volume | <kbd>Ctrl</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | Queue | <kbd>Ctrl</kbd> <kbd>U</kbd> |
| Play the selected song | <kbd>Enter</kbd> | Mini player | <kbd>Ctrl</kbd> <kbd>M</kbd> |
| Full screen | <kbd>F11</kbd> | Back, forward | <kbd>Alt</kbd> <kbd>←</kbd> <kbd>→</kbd> |
| Close the big player | <kbd>Esc</kbd> | Quit | <kbd>Ctrl</kbd> <kbd>Q</kbd> |

In a list, <kbd>Ctrl</kbd> or <kbd>Shift</kbd> click picks several songs, <kbd>Ctrl</kbd> <kbd>A</kbd> picks them all, and <kbd>Delete</kbd> takes them off your playlist. <kbd>Ctrl</kbd> <kbd>Z</kbd> puts them back.

On a Mac, use <kbd>Cmd</kbd> instead of <kbd>Ctrl</kbd>, <kbd>Option</kbd> instead of <kbd>Alt</kbd>, and <kbd>Fn</kbd> <kbd>Delete</kbd> instead of <kbd>Delete</kbd>.

Press <kbd>?</kbd> in Ghostify to see this list. <kbd>Tab</kbd> moves between the buttons, and <kbd>Enter</kbd> presses the outlined one.

Paste a Spotify link into the search box to open it.

## How it works

```mermaid
flowchart LR
    S([Spotify]) --> P[Soloist<br>Spotify's own player] --> O([Your speakers])
    P -. a copy .-> V[Visualizer]
    S --> G[Ghostify]
    L([LRCLIB lyrics]) --> G
    G -- runs and controls --> P
    V --> G
```

The sound comes from Soloist, Spotify's own player. Ghostify downloads it, starts it, keeps it up to date and restarts it if it stops. It plays straight to your speakers, and the visualizer only listens to a copy, so it can't disturb the music.

Ghostify only talks to Spotify, to [LRCLIB](https://lrclib.net) for lyrics, and to GitHub to look for new versions. Your sign-in stays on your computer, in the system's own password store.

<details>
<summary><b>For developers</b></summary>

<br>

| File | What it does |
| :-- | :-- |
| `src/soloist/` | Runs the player |
| `src/spotify.rs` | Signs in and talks to Spotify's Web API |
| `src/core/` | Connects those to the window: playing, playlists, other devices and what the pages load |
| `src/spectrum.rs` | Turns the sound into the visualizer |
| `src/lyrics/` | Finds and times the lyrics |
| `src/linux/`, `src/macos/`, `src/windows/` | What differs between the three: tray icon, media keys, saved sign-in, sound for the visualizer |
| `src/platform.rs` | Picks one of those, and holds what they share |
| `src/ui/` | The window, drawn with [egui](https://github.com/emilk/egui). `pages/` has the pages, and `player/` the player bar, the full player and the mini player |

```sh
./check.sh
cargo test real_ -- --ignored
```

`check.sh` checks formatting, lints and tests; run it before every commit. How to write the code is in [CODE_STYLE.md](CODE_STYLE.md). The second line downloads the real player, plays a test tone to a silent output and asks LRCLIB for lyrics.

</details>

## Credits

Ghostify is free software under the [GPL, version 3 or later](LICENSE). It isn't made or endorsed by Spotify.

The record and its arm come from [Ghostly for Android](https://github.com/ghostmikz/ghostly), which adapted them from [ReChord](https://github.com/dabestakoh/ReChord) (GPLv3). The system logos come from [Devicon](https://github.com/devicons/devicon) (MIT) and belong to their owners. The typeface is [Inter](https://rsms.me/inter/), under the [SIL Open Font License](assets/fonts/LICENSE.txt). The music in the pictures is Creative Commons: see [who made it](docs/readme/CREDITS.md).
