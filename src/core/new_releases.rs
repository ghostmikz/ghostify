//! New Releases: what the artists the user follows brought out lately.
use super::*;
use jiff::{ToSpan, ZonedDateTime};

pub const NEW_RELEASES: &str = "releases";
const MOST_RELEASES: usize = 30;
const NEW_FOR_DAYS: i32 = 90;
/// After too many requests Spotify refuses everything for a while, also what the user clicks on.
const PAUSE: Duration = Duration::from_millis(300);

/// What one artist brought out, and the day Ghostify asked.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ArtistCheck {
    checked_on: String,
    releases: Vec<Release>,
}

#[derive(Serialize, Deserialize)]
struct Release {
    /// Year, month and day, so that the order of the text is the order in time.
    date: String,
    card: Card,
}

impl Release {
    fn from_api(album: &Value) -> Option<Self> {
        // Old albums may only have a year.
        if album["release_date_precision"] != "day" {
            return None;
        }
        Some(Self {
            date: album["release_date"].as_str()?.to_owned(),
            card: Card::from_api(album)?,
        })
    }
}

/// Spotify has no list of these, so this asks about every artist, once a day.
pub async fn load_new_releases(core: &Core) -> Result<Option<Content>, ApiError> {
    // If Home opens again meanwhile, that load waits here and then finds the answers.
    let _only_one = core.release_check.lock().await;
    let artists = load_followed_artists(core).await?;
    let artists: Vec<&str> = artists.iter().filter_map(|a| a["uri"].as_str()).collect();
    let now = ZonedDateTime::try_from((core.clock)()).unwrap_or_else(|_| ZonedDateTime::now());
    let today = now.date().to_string();
    let oldest = now.date().saturating_sub(NEW_FOR_DAYS.days()).to_string();
    let file = core.page_path("releases:artists");
    let mut checks: HashMap<String, ArtistCheck> = store::load_json(&file);
    for &artist in &artists {
        if checks.get(artist).is_some_and(|c| c.checked_on == today) {
            continue;
        }
        match load_releases(core, artist).await {
            Ok(releases) => {
                let check = ArtistCheck {
                    checked_on: today.clone(),
                    releases,
                };
                checks.insert(artist.to_owned(), check);
            }
            Err(ApiError::SignedOut) => return Err(ApiError::SignedOut),
            // This may be about one artist only, so the others still get their turn.
            Err(error @ ApiError::Refused(..)) => {
                log::warn!("Couldn't load an artist's new releases: {error}");
            }
            Err(error) => {
                log::warn!("Stopped looking for new releases: {error}");
                break;
            }
        }
        tokio::time::sleep(PAUSE).await;
    }
    store::save_json(&file, &checks);
    Ok(Some(releases_page(&artists, &checks, &oldest)))
}

async fn load_releases(core: &Core, artist: &str) -> Result<Vec<Release>, ApiError> {
    let id = uri_id(artist);
    let newest = |groups| format!("/artists/{id}/albums?include_groups={groups}&limit=10");
    let page = core.api.get(&newest("album,single")).await?;
    let mut albums = page["items"].as_array().cloned().unwrap_or_default();
    // The singles may only come after all the albums, on a later page.
    if page["next"].is_string() {
        let singles = core.api.get(&newest("single")).await?;
        albums.extend(singles["items"].as_array().cloned().unwrap_or_default());
    }
    Ok(albums.iter().filter_map(Release::from_api).collect())
}

fn releases_page(artists: &[&str], checks: &HashMap<String, ArtistCheck>, oldest: &str) -> Content {
    let mut releases: Vec<&Release> = artists
        .iter()
        .filter_map(|a| checks.get(*a))
        .flat_map(|c| &c.releases)
        .filter(|r| r.date.as_str() >= oldest)
        .collect();
    releases.sort_by(|a, b| b.date.cmp(&a.date));
    // Artists may share an album, and its version without swear words has its own address.
    let mut seen = HashSet::new();
    releases.retain(|r| seen.insert((&r.card.name, &r.card.subtitle, r.card.count)));
    let cards = releases.iter().take(MOST_RELEASES);
    let cards = cards.map(|r| r.card.clone()).collect();
    Content {
        shelves: non_empty_shelves(vec![("New Releases", cards)]),
        done: true,
        ..Default::default()
    }
}
