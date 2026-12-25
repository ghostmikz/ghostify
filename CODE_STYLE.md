# Code style

Run `./check.sh` before every commit. It must pass: formatting, lints, tests and a part in `CHANGELOG.md` for the current version.

## Formatting

- Use `cargo fmt` with its default settings. Never format by hand.
- `cargo fmt` skips code inside `tokio::select!` and any statement with a very long string. Keep `select!` arms to a function call, and split long strings with `\`.

## Names

- A name says what the thing is or does: `cancel_autoplay`, not `hands_off`.
- Functions that do something start with a verb: `load_library`, `parse_devices`. Ones that only return a value may be named after it: `final_track`. Yes-or-no names read like a question or a fact: `is_playing`, `has_room`, `can_remove`, `stays_in_tray`.
- A function that draws a part of the window may be named after that part: `sidebar`, `title_bar`.
- Times end in `_at`, durations in milliseconds in `_ms`.
- One-letter names are only for coordinates (`x`, `y`), animation progress (`t`), loop counters (`i`, `n`) and one-line closures.
- Don't rename fields of types that derive `Serialize`. They are the names in people's saved settings and pages.

## Comments

- Explain why, not what: a Spotify quirk, a limit, or a reason the obvious way doesn't work.
- If a comment only repeats the code, delete it. If the code needs one to be understood, try a better name first.
- Use plain, short sentences.

## Functions

- One function does one job. Split it when it grows past about 100 lines. A plain list, such as one line per field or one arm per finish, may be longer.
- Give a number a named constant when it is repeated or its meaning isn't obvious. One-off positions and sizes in drawing code can stay as they are.

## Files

- One file covers one subject. Split it when it grows past about 600 lines, or when things in it get hard to find.
- A subject with several files is a folder. Its `mod.rs` has what those files share, such as `App` in `src/ui/` and `Ask` in `src/core/`.
- Every file has the same order: a `//!` line about what it is for, `mod`, `use`, constants, types with their `impl`, functions, tests. `impl App` comes after the file's own types.
- One blank line goes between two functions or types. Constants stand together without one.
- A file in a folder starts with `use super::*;`. The `mod.rs` takes in its files with `use playback::*;`, and lists what the rest of the app may use: `pub use playlists::{PlacedSong, plan_moves};`.
- Tests go at the end of their file. Past about 150 lines, they go in `tests.rs`, or in a `tests/` folder with one file per subject.

## Linux, macOS and Windows

- Code that talks to the operating system goes in `src/linux/`, `src/macos/` and `src/windows/`. All three offer the same functions, and the rest of the app calls them through `crate::platform`.
- Add a function to all three folders at once. What all of them share goes in `src/platform.rs`, what Linux and macOS share in `src/unix.rs`, and the tray menu of macOS and Windows in `src/tray_menu.rs`.
- Don't use `#[cfg(windows)]` or `#[cfg(target_os)]` anywhere else, except in tests and for compiler settings.
- `check.sh` checks Linux and Windows. GitHub checks the Mac version, and installs the Windows setup on a real Windows.

## Behaviour

- The window never waits for the network or the disk. Send an `Ask` and handle the `News`.
- A failed request must not replace saved data with less data.
- Anything remembered between frames must be cleared when the data behind it changes.

## Tests

- Reproduce a bug with a failing test before fixing it.
- Test names are sentences: `the_library_lists_every_followed_artist`.
- Tests that need the internet, PipeWire or a session bus are marked `#[ignore]` with the reason.

## Releases

- To release, raise the version in `Cargo.toml`, run `cargo update --offline -p ghostify`, and add a part for it at the top of `CHANGELOG.md`. Commit those as `Version 0.1.X` and push. GitHub does the rest once every check has passed.
- Write the changelog for people who use the app: what they notice, not what changed in the code.
- What every release says, such as how to install it, is in `docs/release.md`.
- If GitHub had no Mac free, start that part again: `gh run rerun --failed`.
