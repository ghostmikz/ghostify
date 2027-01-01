//! Tests of an artist's page and its numbers from the website.
use super::new_releases::set_day;
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const ARTIST: &str = "spotify:artist:z";
const WEBSITE: &str = "GET /artist/z";

/// Spotify's website with an artist whose songs 2 and 0 are the most popular.
fn website(listeners: u64) -> (u16, Value) {
    let plays = |n: usize, times: &str| json!({"track": {"uri": format!("spotify:track:{n}"), "playcount": times}});
    let data = json!({"entities": {"items": {ARTIST: {
        "stats": {"monthlyListeners": listeners},
        "discography": {"topTracks": {"items": [plays(2, "3345789786"), plays(0, "1000")]}},
    }}}});
    let data = STANDARD.encode(data.to_string());
    let html = format!(
        "<html><script>1</script>\
         <script id=\"initialState\" type=\"text/plain\">{data}</script></html>"
    );
    (200, Value::String(html))
}

fn web_api(line: &str) -> (u16, Value) {
    match line {
        "POST /token" => token(),
        "GET /artists/z" => (200, json!({"uri": ARTIST, "name": "Z", "images": []})),
        "GET /artists/z/top-tracks" => (200, json!({"tracks": [song(0), song(1), song(2)]})),
        _ => (200, json!({"items": []})),
    }
}

async fn load(core: &Core) -> Content {
    load_page(core.clone(), ARTIST.into()).await;
    store::load_json(&core.page_path(ARTIST))
}

fn listeners(page: &Content) -> Option<u64> {
    page.stats.as_ref().map(|s| s.monthly_listeners)
}

fn times_asked(seen: &Mutex<Vec<String>>) -> usize {
    let is_website = |line: &&String| line.starts_with("GET /artist/z ");
    lock(seen).iter().filter(is_website).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_artist_gets_its_numbers_from_the_website_once_a_day() {
    let (mut core, _heard, seen, _cmds) = pretend(|line, _, times| match line {
        WEBSITE => website(47_464_488 + times as u64),
        _ => web_api(line),
    })
    .await;
    set_day(&mut core, 0);
    let page = load(&core).await;
    assert_eq!(listeners(&page), Some(47_464_489));
    let plays = &page.stats.as_ref().unwrap().plays;
    assert_eq!(plays[0], ("spotify:track:2".to_owned(), 3_345_789_786));
    let order = ["spotify:track:2", "spotify:track:0", "spotify:track:1"];
    assert_eq!(uris(&page.tracks), order);

    assert_eq!(load(&core).await, page);
    assert_eq!(times_asked(&seen), 1);
    set_day(&mut core, 1);
    assert_eq!(listeners(&load(&core).await), Some(47_464_490));
    assert_eq!(times_asked(&seen), 2);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_website_doesnt_hold_up_the_page() {
    let (core, heard, _seen, _cmds) = pretend(|line, _, _| match line {
        WEBSITE => {
            think(600);
            website(5)
        }
        _ => web_api(line),
    })
    .await;
    load(&core).await;
    let pages: Vec<_> = heard
        .try_iter()
        .filter_map(|news| match news {
            News::Page(_, page) => Some((page.tracks.len(), listeners(&page))),
            _ => None,
        })
        .collect();
    assert_eq!(pages, [(3, None), (3, Some(5))]);
    done(&core);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_opens_without_numbers_when_the_website_changes() {
    for html in [
        "",
        "<script id=\"initialState\">",
        "<script id=\"initialState\">?</script>",
        "<script id=\"initialState\">e30=</script>",
    ] {
        let (core, _heard, _seen, _cmds) = pretend(move |line, _, _| match line {
            WEBSITE => (200, Value::String(html.into())),
            _ => web_api(line),
        })
        .await;
        let page = load(&core).await;
        assert_eq!((page.tracks.len(), page.stats), (3, None), "{html}");
        done(&core);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn yesterdays_numbers_stay_when_the_website_fails() {
    let (mut core, _heard, _seen, _cmds) = pretend(|line, _, times| match line {
        WEBSITE if times > 1 => (503, json!({})),
        WEBSITE => website(5),
        _ => web_api(line),
    })
    .await;
    set_day(&mut core, 0);
    let page = load(&core).await;
    set_day(&mut core, 1);
    assert_eq!(load(&core).await, page);
    done(&core);
}

/// Fails when Spotify has changed its website: cargo test real_website -- --ignored
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the internet"]
async fn real_website_has_an_artists_numbers() {
    const RADIOHEAD: &str = "spotify:artist:4Z8W4fKeB5YxbusRsdQVPb";
    let (mut core, _heard, _seen, _cmds) = pretend(|_, _, _| token()).await;
    Arc::get_mut(&mut core).unwrap().api.website = Spotify::new().unwrap().website;
    let html = load_website(&core, RADIOHEAD).await.unwrap();
    let began = Instant::now();
    let stats = parse_stats(&html, RADIOHEAD).unwrap();
    println!("{} bytes, read in {:?}", html.len(), began.elapsed());
    assert!(stats.monthly_listeners > 1_000_000);
    assert!(stats.plays.len() >= 5, "{:?}", stats.plays);
    done(&core);
}
