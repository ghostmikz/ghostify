//! Reading the formats that lyrics come in.
use super::*;

/// Without singing for this long, a line of dots shows that the song goes on.
const LONG_PAUSE_MS: u64 = 4_000;
/// A word before a pause doesn't last until the next one.
const LONGEST_WORD_MS: u64 = 1_500;
/// Nobody sings two words this close together, so times like these are wrong.
const RUSHED_MS: u64 = 50;

/// A line as it is in LRCLIB's own format.
#[derive(Default)]
struct TimedLine {
    text: String,
    start_ms: u64,
    end_ms: u64,
    /// The text and start time of each. Together, the texts are the whole line.
    words: Vec<(String, u64)>,
}

impl TimedLine {
    /// Empty if the times can't be right.
    fn placed_words(&self) -> Vec<Word> {
        let joined: String = self.words.iter().map(|(text, _)| text.as_str()).collect();
        let is_sorted = self.words.is_sorted_by_key(|(_, at)| *at);
        let steps = self.words.windows(2).map(|pair| (pair[0].1, pair[1].1));
        let rushed = steps.filter(|(a, b)| b.saturating_sub(*a) < RUSHED_MS);
        if joined.trim_end() != self.text.trim_end()
            || !is_sorted
            || rushed.count() * 2 > self.words.len()
        {
            return vec![];
        }
        let mut start = 0;
        let mut placed = Vec::with_capacity(self.words.len());
        for (i, (text, start_ms)) in self.words.iter().enumerate() {
            let next = self.words.get(i + 1).map_or(self.end_ms, |(_, at)| *at);
            placed.push(Word {
                start,
                start_ms: *start_ms,
                end_ms: next.clamp(start_ms + 1, start_ms + LONGEST_WORD_MS),
            });
            start += text.len();
        }
        placed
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

pub fn parse_result(value: &Value) -> Option<Lyrics> {
    if value["instrumental"] == true {
        return Some(Lyrics {
            instrumental: true,
            ..Default::default()
        });
    }
    if let Some(lyrics) = value["lyricsfile"].as_str().and_then(parse_lyricsfile) {
        return Some(lyrics);
    }
    let synced = value["syncedLyrics"]
        .as_str()
        .map(parse)
        .filter(|l| !l.is_empty());
    if let Some(lines) = synced {
        return Some(Lyrics {
            lines,
            synced: true,
            ..Default::default()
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

/// Reads LRCLIB's own format, which is simple YAML. `None` if the words have no times, or if it has
/// something in it that this doesn't know.
fn parse_lyricsfile(file: &str) -> Option<Lyrics> {
    let (_, list) = file.split_once("\nlines:\n")?;
    let mut lines: Vec<TimedLine> = vec![];
    for row in list.lines() {
        let entry = row.trim_start();
        let indent = row.len() - entry.len();
        let (starts_item, entry) = match entry.strip_prefix("- ") {
            Some(entry) => (true, entry),
            None => (false, entry),
        };
        if indent == 0 && !starts_item {
            break; // The lines are over, and the plain text follows.
        }
        let (key, value) = entry.split_once(':')?;
        let value = value.trim();
        match (indent, starts_item, key) {
            (0, true, "text") => lines.push(TimedLine {
                text: parse_text(value)?,
                ..Default::default()
            }),
            (2, false, "start_ms") => lines.last_mut()?.start_ms = value.parse().ok()?,
            (2, false, "end_ms") => lines.last_mut()?.end_ms = value.parse().ok()?,
            (2, true, "text") => lines.last_mut()?.words.push((parse_text(value)?, 0)),
            (4, false, "start_ms") => {
                lines.last_mut()?.words.last_mut()?.1 = value.parse().ok()?;
            }
            _ => {}
        }
    }
    let in_order = lines.is_sorted_by_key(|line| line.start_ms);
    let lyrics = with_pauses(lines);
    (in_order && lyrics.has_words()).then_some(lyrics)
}

fn with_pauses(timed: Vec<TimedLine>) -> Lyrics {
    let mut lyrics = Lyrics {
        synced: true,
        ..Default::default()
    };
    let mut sung_until = None;
    for line in timed {
        if let Some(end) = sung_until
            && line.start_ms > end + LONG_PAUSE_MS
        {
            lyrics.lines.push((end, String::new()));
            lyrics.words.push(vec![]);
        }
        sung_until = Some(line.end_ms.max(line.start_ms));
        lyrics.words.push(line.placed_words());
        lyrics.lines.push((line.start_ms, line.text));
    }
    lyrics
}

/// Text in YAML, if it is on one line.
fn parse_text(value: &str) -> Option<String> {
    match value.chars().next() {
        Some('\'') => {
            let inside = value.strip_prefix('\'')?.strip_suffix('\'')?;
            Some(inside.replace("''", "'"))
        }
        Some('"') => serde_json::from_str(value).ok(),
        Some('|' | '>' | '&' | '*' | '!') => None,
        _ => Some(value.to_owned()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Two lines whose words have times.
    pub const FILE: &str = "version: '1.0'\nmetadata:\n  title: A\nlines:\n\
        - text: Don't stop\n  start_ms: 1000\n  end_ms: 2500\n  words:\n\
        \x20 - text: 'Don''t '\n    start_ms: 1000\n\
        \x20 - text: stop\n    start_ms: 1400\n\
        - text: \"Go: on\"\n  start_ms: 9000\n  end_ms: 20000\n  words:\n\
        \x20 - text: \"Go: \"\n    start_ms: 9000\n\
        \x20 - text: on\n    start_ms: 9500\n\
        plain: |-\n  Don't stop\n";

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
            ..Default::default()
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
    fn the_times_of_words_are_read_and_a_long_pause_gets_its_own_line() {
        let lyrics = parse_lyricsfile(FILE).unwrap();
        let lines = [(1000, "Don't stop"), (2500, ""), (9000, "Go: on")];
        assert_eq!(lyrics.lines, lines.map(|(t, l)| (t, l.to_owned())));
        let word = |start, start_ms, end_ms| Word {
            start,
            start_ms,
            end_ms,
        };
        assert_eq!(
            lyrics.words_of(0),
            [word(0, 1000, 1400), word(6, 1400, 2500)]
        );
        assert!(lyrics.words_of(1).is_empty() && lyrics.words_of(9).is_empty());
        let last = word(4, 9500, 9500 + LONGEST_WORD_MS);
        assert_eq!(
            lyrics.words_of(2)[1],
            last,
            "it doesn't last for ten seconds"
        );
    }

    #[test]
    fn words_with_impossible_times_are_ignored() {
        let backwards = FILE.replace("start_ms: 1400", "start_ms: 400");
        let lyrics = parse_lyricsfile(&backwards);
        assert!(lyrics.is_none_or(|l| l.words_of(0).is_empty()));
        let other_words = FILE.replace("- text: stop", "- text: go");
        let lyrics = parse_lyricsfile(&other_words);
        assert!(lyrics.is_none_or(|l| l.words_of(0).is_empty()));
        for broken in [
            "",
            "\nlines:\n",
            "\nlines:\n- text",
            "\nlines:\n  - text: a\n",
        ] {
            assert!(parse_lyricsfile(broken).is_none());
        }
    }
}
