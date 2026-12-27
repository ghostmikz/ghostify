//! Signing in, and what is loaded once that worked.
use super::*;

pub async fn restore_sign_in(core: Core, client_id: String) {
    match platform::sign_in::read_token().await {
        Ok(Some(token)) => {
            core.api.resume(&client_id, token).await;
            on_signed_in(core).await;
        }
        Ok(None) => core.send_news(News::SignedOut),
        Err(error) => {
            log::warn!("Keyring: {error:#}");
            core.send_news(News::SignInFailed(
                "Couldn't read your sign-in from the keyring. Unlock it, then sign in.".into(),
            ));
            core.send_news(News::SignedOut);
        }
    }
}

pub async fn sign_in(core: Core, client_id: String) {
    match core.api.sign_in(&client_id).await {
        Ok(()) => on_signed_in(core).await,
        Err(error) => core.send_news(News::SignInFailed(format!("{error:#}"))),
    }
}

pub async fn on_signed_in(core: Core) {
    let known = lock(&core.account).clone();
    if !known.id.is_empty() {
        core.send_news(News::Account(known));
    }
    let mut backoff = crate::spotify::Backoff::new(Duration::from_secs(3), Duration::from_secs(60));
    loop {
        match core.api.get("/me").await {
            Ok(me) => {
                let id = me["id"].as_str().unwrap_or_default().to_owned();
                let account = Account {
                    name: me["display_name"].as_str().unwrap_or(&id).to_owned(),
                    premium: me["product"].as_str().is_none_or(|p| p == "premium"),
                    id,
                };
                store::save_json(&core.dirs.cache.join("account.json"), &account);
                *lock(&core.account) = account.clone();
                core.send_news(News::Account(account));
                break;
            }
            Err(ApiError::SignedOut) => return core.send_news(News::SignedOut),
            Err(ApiError::Refused(code, why)) => {
                core.send_news(News::SignInFailed(format!(
                    "Spotify said no: {why} ({code})"
                )));
                return core.send_news(News::SignedOut);
            }
            Err(error) => {
                core.send_news(News::SignInDelayed(error.to_string()));
                tokio::time::sleep(backoff.next_delay()).await;
            }
        }
    }
    let known: Vec<Card> = store::load_json(&core.page_path("playlists"));
    if !known.is_empty() {
        core.send_news(News::Playlists(known));
    }
    load_playlists(core).await;
}

/// The next account has other devices, and the queue was picked by this one.
pub fn forget_account(core: &Core) {
    *lock(&core.account) = Account::default();
    let _ = std::fs::remove_file(core.dirs.cache.join("account.json"));
    core.send_news(News::SignedOut);
    edit_queue(core, Vec::clear);
    if lock(&core.route).take().is_some() {
        *lock(&core.state) = Playback::default();
        core.send_news(News::Route(None));
        core.send_news(News::Player(Event::State(Playback::default())));
    }
}
