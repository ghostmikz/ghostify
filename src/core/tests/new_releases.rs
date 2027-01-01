//! Tests of the new releases on Home.
use super::*;
use jiff::{ToSpan, civil::Date, tz::TimeZone};

const TODAY: &str = "2027-01-01";

/// Sets the time to noon, `days` after [`TODAY`].
pub fn set_day(core: &mut Core, days: i32) {
    let day = TODAY.parse::<Date>().unwrap() + days.days();
    let noon = day.at(12, 0, 0, 0);
    let seconds = TimeZone::system().to_timestamp(noon).unwrap().as_second();
    let noon = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds as u64);
    Arc::get_mut(core).unwrap().clock = Box::new(move || noon);
}

fn release(name: &str, artist: &str, date: &str) -> Value {
    json!({
        "uri": format!("spotify:album:{name}-{artist}"),
        "name": name,
        "artists": [{"name": artist}],
        "release_date": date,
        "release_date_precision": if date.len() == 10 { "day" } else { "year" },
        "total_tracks": 1,
        "images": [],
    })
}

fn followed(artists: usize) -> (u16, Value) {
    let items: Vec<_> = (0..artists)
        .map(|n| json!({"uri": format!("spotify:artist:{n}"), "name": format!("Artist {n}")}))
        .collect();
    (200, json!({"artists": {"items": items, "next": null}}))
}

fn releases(list: &[Value]) -> (u16, Value) {
    (200, json!({"items": list, "next": null}))
}

/// Loads them like Home does, and returns the names on the shelf.
async fn load(core: &Core) -> Vec<String> {
    load_page(core.clone(), NEW_RELEASES.into()).await;
    let page: Content = store::load_json(&core.page_path(NEW_RELEASES));
    let cards = page.shelves.into_iter().flat_map(|(_, cards)| cards);
    cards.map(|c| c.name).collect()
}

fn asked_artists(seen: &Mutex<Vec<String>>) -> usize {
    let is_about_artist = |line: &&String| line.starts_with("GET /artists/");
    lock(seen).iter().filter(is_about_artist).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn new_releases_come_newest_first_without_old_ones_or_copies() {
    let (mut core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(2),
        l if l.contains("/artists/0/") => releases(&[
            release("Older", "A", "2026-11-20"),
            release("Shared", "A, B", "2026-12-24"),
            release("Too old", "A", "2026-09-01"),
            release("Only a year", "A", "2027"),
        ]),
        _ => releases(&[
            release("Newest", "B", "2027-01-01"),
            release("Shared", "A, B", "2026-12-24"),
        ]),
    })
    .await;
    set_day(&mut core, 0);
    assert_eq!(load(&core).await, ["Newest", "Shared", "Older"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn artists_are_asked_for_new_releases_once_a_day() {
    let (mut core, _heard, seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(3),
        l if l.contains("/artists/0/") && times > 1 => {
            releases(&[release("Out today", "A", "2027-01-02")])
        }
        _ => releases(&[]),
    })
    .await;
    set_day(&mut core, 0);
    assert!(load(&core).await.is_empty());
    assert!(load(&core).await.is_empty());
    assert_eq!(asked_artists(&seen), 3);
    set_day(&mut core, 1);
    assert_eq!(load(&core).await, ["Out today"]);
    assert_eq!(asked_artists(&seen), 6);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_single_is_found_behind_many_albums() {
    let (mut core, _heard, _seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(1),
        l if l.contains("include_groups=album,single") => {
            let albums: Vec<_> = (0..10)
                .map(|n| release(&format!("Album {n}"), "A", "2019-05-01"))
                .collect();
            (200, json!({"items": albums, "next": "more"}))
        }
        _ => releases(&[release("Single", "A", "2026-12-30")]),
    })
    .await;
    set_day(&mut core, 0);
    assert_eq!(load(&core).await, ["Single"]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_artist_spotify_refuses_keeps_known_releases_and_doesnt_stop_the_others() {
    let (mut core, _heard, seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(3),
        // Spotify refuses on the second day.
        l if l.contains("/artists/1/") && times > 1 => (403, json!({})),
        l if l.contains("/artists/1/") => releases(&[release("Known", "B", "2026-12-30")]),
        l if l.contains("/artists/2/") && times > 1 => {
            releases(&[release("New", "C", "2027-01-02")])
        }
        _ => releases(&[]),
    })
    .await;
    set_day(&mut core, 0);
    assert_eq!(load(&core).await, ["Known"]);
    set_day(&mut core, 1);
    assert_eq!(load(&core).await, ["New", "Known"]);
    assert_eq!(asked_artists(&seen), 3 + 3);
    assert_eq!(load(&core).await, ["New", "Known"]);
    assert_eq!(
        asked_artists(&seen),
        3 + 3 + 1,
        "only the refused one again"
    );
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_check_stops_when_spotify_wants_a_break_and_goes_on_later() {
    let (mut core, _heard, seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(3),
        l if l.contains("/artists/0/") => releases(&[release("First", "A", "2026-12-30")]),
        l if l.contains("/artists/1/") && times <= 3 => (429, json!({})),
        _ => releases(&[release("Last", "C", "2026-12-29")]),
    })
    .await;
    set_day(&mut core, 0);
    assert_eq!(load(&core).await, ["First"]);
    assert_eq!(asked_artists(&seen), 1 + 3, "the last artist waits");
    assert_eq!(load(&core).await, ["First", "Last"]);
    assert_eq!(asked_artists(&seen), 1 + 3 + 2);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_home_again_doesnt_ask_the_same_artists_twice() {
    let (mut core, _heard, seen, _cmds) = pretend(|line, _, _| match line {
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(6),
        _ => {
            think(100);
            releases(&[release("One", "A", "2026-12-30")])
        }
    })
    .await;
    set_day(&mut core, 0);
    let first = tokio::spawn(load_page(core.clone(), NEW_RELEASES.into()));
    nap(350).await;
    assert_eq!(load(&core).await, ["One"]);
    first.await.unwrap();
    assert_eq!(asked_artists(&seen), 6);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_sign_in_sends_no_list_of_releases() {
    let (mut core, heard, _seen, _cmds) = pretend(|line, _, times| match line {
        "POST /token" if times > 1 => (400, json!({"error": "invalid_grant"})),
        "POST /token" => token(),
        l if l.contains("/me/following") => followed(3),
        l if l.contains("/artists/1/") => (401, json!({})),
        _ => releases(&[release("One", "A", "2026-12-30")]),
    })
    .await;
    set_day(&mut core, 0);
    load_page(core.clone(), NEW_RELEASES.into()).await;
    let news: Vec<_> = heard.try_iter().collect();
    assert!(matches!(news[..], [News::SignedOut]), "{news:?}");
    done(&core);
}
