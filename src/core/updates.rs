//! Finds out whether there is a newer Ghostify.
use super::*;

const RELEASES: &str = "https://api.github.com/repos/ghostmikz/ghostify/releases?per_page=20";
const RELEASE_PAGE: &str = "https://github.com/ghostmikz/ghostify/releases/tag/";
/// The parts of the notes that say what changed. The rest is about installing.
const HEADINGS: [&str; 3] = ["New", "Fixed", "Improved"];

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// Where it can be downloaded.
    pub page: String,
    /// What changed since this version, under headings such as "New" and "Fixed".
    pub changes: Vec<(String, Vec<String>)>,
}

pub async fn look_for_update(core: Core) {
    match newest_release(&core.api.http).await {
        Ok(Some(update)) => core.send_news(News::Update(update)),
        Ok(None) => {}
        Err(error) => log::info!("Couldn't look for updates: {}", error.without_url()),
    }
}

async fn newest_release(http: &reqwest::Client) -> Result<Option<Update>, reqwest::Error> {
    let answer = http.get(RELEASES).send().await?.error_for_status()?;
    let releases = answer.json().await?;
    Ok(find_update(&releases, env!("CARGO_PKG_VERSION")))
}

fn find_update(releases: &Value, current: &str) -> Option<Update> {
    let current = parse_version(current)?;
    let mut newer: Vec<_> = releases
        .as_array()?
        .iter()
        // The files are added after the release is made.
        .filter(|r| r["draft"] != true && r["assets"].as_array().is_some_and(|a| !a.is_empty()))
        .filter_map(|r| Some((parse_version(r["tag_name"].as_str()?)?, r)))
        .filter(|(version, _)| *version > current)
        .collect();
    newer.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    let (_, newest) = newer.first()?;
    let tag = newest["tag_name"].as_str()?;
    let mut changes = vec![];
    for (_, release) in &newer {
        read_changes(release["body"].as_str().unwrap_or_default(), &mut changes);
    }
    changes.sort_by_key(|(heading, _)| HEADINGS.iter().position(|known| known == heading));
    Some(Update {
        version: tag.trim_start_matches('v').to_owned(),
        page: format!("{RELEASE_PAGE}{tag}"),
        changes,
    })
}

fn parse_version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.trim_start_matches('v').split('.').map(str::parse);
    let version = [
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ];
    parts.next().is_none().then_some(version)
}

fn read_changes(notes: &str, changes: &mut Vec<(String, Vec<String>)>) {
    let mut heading = None;
    for line in notes.lines() {
        if let Some(title) = line.strip_prefix('#') {
            let title = title.trim_start_matches('#').trim();
            heading = HEADINGS.into_iter().find(|known| *known == title);
        } else if let Some(heading) = heading
            && let Some(change) = line.strip_prefix("- ")
        {
            let change = without_markdown(change);
            match changes.iter_mut().find(|(known, _)| known == heading) {
                Some((_, list)) => list.push(change),
                None => changes.push((heading.to_owned(), vec![change])),
            }
        }
    }
}

fn without_markdown(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, link)) = rest.split_once('[') {
        plain += before;
        rest = match link.split_once("](") {
            Some((name, address)) if !name.contains('[') => {
                plain += name;
                address.split_once(')').map_or("", |(_, after)| after)
            }
            _ => {
                plain.push('[');
                link
            }
        };
    }
    (plain + rest)
        .replace("**", "")
        .replace('`', "")
        .trim()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, notes: &str) -> Value {
        json!({"tag_name": tag, "draft": false, "prerelease": true, "body": notes,
               "assets": [{"name": "Ghostify.exe"}]})
    }

    #[test]
    fn an_update_lists_what_changed_in_every_version_since() {
        let newest = "Intro.\n\n### New\n\n- Press `?` for **help**, see [here](http://x).\n\n\
                      ### Windows\n\n- Open it.";
        let releases = json!([
            release("v0.1.9", "### New\r\n\r\n- Old."),
            release("v0.2.0", newest),
            release("v0.3.0", "### Fixed\n- Newest."),
            release(
                "v0.1.10",
                "### Fixed\n- A bug.\n### New\n- A list [of] things"
            ),
        ]);
        let update = find_update(&releases, "0.1.9").unwrap();
        assert_eq!(update.version, "0.3.0");
        assert!(update.page.ends_with("/ghostify/releases/tag/v0.3.0"));
        let new = ["Press ? for help, see here.", "A list [of] things"].map(String::from);
        let fixed = ["Newest.", "A bug."].map(String::from);
        assert_eq!(
            update.changes,
            [
                ("New".to_owned(), new.to_vec()),
                ("Fixed".to_owned(), fixed.to_vec())
            ]
        );
    }

    #[test]
    fn nothing_is_offered_without_a_newer_version_that_can_be_downloaded() {
        assert!(find_update(&json!([release("v0.1.9", "")]), "0.1.10").is_none());
        assert!(find_update(&json!([release("v0.1.9", "")]), "0.1.9").is_none());
        assert!(find_update(&json!({"message": "Not Found"}), "0.1.9").is_none());
        let mut unfinished = release("v0.2.0", "");
        unfinished["assets"] = json!([]);
        let mut draft = release("v0.3.0", "");
        draft["draft"] = true.into();
        let odd = release("nightly", "");
        assert!(find_update(&json!([unfinished, draft, odd]), "0.1.9").is_none());
    }

    #[tokio::test]
    #[ignore = "asks GitHub"]
    async fn real_releases_can_be_read() {
        let http = Spotify::new().unwrap().http;
        let releases = http.get(RELEASES).send().await.unwrap();
        let update = find_update(&releases.json().await.unwrap(), "0.1.11").unwrap();
        println!("{update:#?}");
        assert!(update.changes.len() > 1);
    }
}
